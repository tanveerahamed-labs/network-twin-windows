"""Manual Windows validation of exact, immutable Network Twin repair commits."""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time
import tomllib

sys.path.insert(0, str(Path(__file__).resolve().parent))
from worker_image import fingerprint
import desktop
import stable_imports

HOST = "x86_64-pc-windows-gnu"
WASM = "wasm32-unknown-unknown"
TOOLCHAIN = "1.100.1-" + HOST
ZONE_EAST = "Eastern Standard Time"
ZONE_ARAB = "Arab Standard Time"


def require(condition, reason):
    if not condition:
        raise RuntimeError(reason)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def report(kind, **fields):
    print("NT", kind, json.dumps(fields, separators=(",", ":"), sort_keys=True), flush=True)


def decode(data):
    return data.decode("utf-8", errors="replace").replace("\r\n", "\n")


def fresh(directory):
    directory.mkdir(parents=True, exist_ok=False)
    require(directory.resolve(strict=True) == directory and directory.drive == "C:", "Unsafe working path")
    return directory


def monitored(command, cwd, env, label, timeout, start):
    # Only ordinary Cargo commands use this stream. Don't print arbitrary program output.
    where = root/"progress"
    where.mkdir(exist_ok=True)
    std, err = where/(label+".out"), where/(label+".err")
    with std.open("xb") as stdout, err.open("xb") as stderr:
        p = subprocess.Popen(command, env=env, cwd=cwd, stdin=subprocess.DEVNULL,
                             stdout=stdout, stderr=stderr)
        while True:
            remaining=timeout-(time.monotonic()-start)
            if remaining<=0:
                p.kill()
                p.wait()
                raise subprocess.TimeoutExpired(command,timeout)
            try:
                p.wait(timeout=min(45,remaining))
                break
            except subprocess.TimeoutExpired:
                lines=decode(err.read_bytes())
                progress=re.findall(r"^\s*(Compiling|Checking|Running|Finished)\s+([A-Za-z0-9._-]+)",lines,re.M)
                summary=" ".join(progress[-1]) if progress else "working"
                report("PROGRESS",gate=label,seconds=round(time.monotonic()-start),
                       messages=len(progress),latest=summary,passed_so_far=std.read_bytes().count(b" ... ok"),
                       freeMiB=shutil.disk_usage(root).free//2**20)
    return subprocess.CompletedProcess(command,p.returncode,std.read_bytes(),err.read_bytes())


def execute(label, argv, cwd=None, extra=None, timeout=1500):
    env = {**environment, **(extra or {})}
    command = [str(s) for s in argv]
    if not Path(command[0]).is_absolute():
        command[0] = shutil.which(command[0], path=env["PATH"])
    require(command[0], "Missing command for " + label)
    free = shutil.disk_usage(root).free
    require(free > 1024**3, "Insufficient disk reserve")
    report("START", gate=label, program=Path(command[0]).name, freeMiB=free // 2**20)
    start = time.monotonic()
    if Path(command[0]).stem.lower()=="cargo":
        result=monitored(command,cwd or source,env,label,timeout,start)
    else:
        result = subprocess.run(command, env=env, cwd=cwd or source, stdin=subprocess.DEVNULL,
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=timeout)
    report("GATE", gate=label, seconds=round(time.monotonic()-start, 3), exit=result.returncode,
           stdout=digest(result.stdout), stderr=digest(result.stderr))
    out, err = decode(result.stdout), decode(result.stderr)
    for line in err.splitlines():
        if line.lstrip().startswith(("warning:", "error:","error[")):
            report("DIAGNOSTIC", gate=label, message=line[:260])
    if result.returncode:
        # Synthetic fixtures only. Keep the first meaningful failure and bounded context.
        for stream in (out, err):
            relevant = [s for s in stream.splitlines() if not s.lstrip().startswith(
                ("Compiling ", "Checking ", "Downloading ", "Downloaded ", "Running ", "test "))]
            for line in relevant[-28:]:
                if line.strip():
                    report("DETAIL", gate=label, detail=line[:380])
        if label == "test":
            for name in re.findall(r"^test (.+?) \.\.\. FAILED$", out, re.M):
                report("FAILED_TEST", name=name)
        raise RuntimeError(label + " exited " + str(result.returncode))
    return out


def command(label, *args, **kwargs):
    return execute(label, list(args), **kwargs).strip()


def verify_sources(phase):
    require(command(phase+"-head", "git", "rev-parse", "HEAD") == spec["head"], "Wrong repair commit")
    require(command(phase+"-tree", "git", "rev-parse", "HEAD^{tree}") == spec["tree"], "Wrong tree")
    require(not command(phase+"-state", "git", "status", "--porcelain", "--untracked-files=all"),
            "The checkout has changes")
    names = command(phase+"-files", "git", "ls-files", "-z").rstrip("\0").split("\0")
    require(len(names) == len(set(names)) == spec["files"], "Wrong source population")
    rows = []
    for name in sorted(names):
        p = source / name
        require(p.is_file() and not p.is_symlink() and p.resolve() == p, "Unexpected source path")
        rows.append(sha(p)+"  "+name+"\n")
    require(digest("".join(rows).encode()) == spec["source_sha256"], "Working bytes differ")
    require(sha(source/"Cargo.lock") == spec["lock_sha256"], "Wrong dependencies")
    report("IDENTITY", gate=phase, revision=spec["head"], tree=spec["tree"], files=len(rows),
           inventory=spec["source_sha256"], lock=spec["lock_sha256"])


def prepare_inputs():
    global compiler_sha
    fresh(root/"cargo")
    fresh(root/"rust")
    fresh(target)
    fresh(trial)
    fresh(Path(spec["attempts"]))
    command("worktree", "git", "-c", "core.autocrlf=false", "-c", "core.longpaths=true", "worktree",
            "add", "--detach", source, spec["head"], cwd=control)
    verify_sources("before")
    command("install", "rustup", "toolchain", "install", TOOLCHAIN, "--profile", "minimal",
            "--component", "clippy", "--component", "rustfmt", "--target", WASM, "--no-self-update",
            cwd=control, timeout=240)
    environment["RUSTUP_TOOLCHAIN"] = TOOLCHAIN
    folder = Path(command("sysroot", "rustc", "--print", "sysroot"))
    tools = [folder/"bin", folder/"lib"/"rustlib"/HOST/"bin"]
    environment["PATH"] = os.pathsep.join([str(p) for p in tools] + [environment["PATH"]])
    version = command("compiler", "rustc", "-vV")
    require("release: 1.100.1" in version and "host: "+HOST in version, "Unexpected Windows compiler")
    compiler_sha = sha(folder/"bin"/"rustc.exe")
    report("COMPILER", host=HOST, version=version.splitlines()[0],
           cargo=command("cargo-version","cargo","-V"), compiler_sha256=compiler_sha)
    # This is the only dependency download. Build, test and lint run offline.
    command("fetch", "cargo", "fetch", "--locked", "--target", HOST, "--target", WASM, timeout=240)
    environment["CARGO_NET_OFFLINE"] = "true"
    locked = tomllib.loads((source/"Cargo.lock").read_text(encoding="utf8"))["package"]
    registry = {p["name"]+"-"+p["version"]+".crate":p["checksum"] for p in locked if p.get("source")}
    require(all(p.get("source","registry+https://github.com/rust-lang/crates.io-index") ==
                "registry+https://github.com/rust-lang/crates.io-index" for p in locked), "Nonregistry dependency")
    crates = list((root/"cargo"/"registry"/"cache").glob("*/*.crate"))
    require(crates and all(registry.get(p.name)==sha(p) for p in crates), "Crate identity mismatch")
    report("LOCKED", resolved=len(registry), archives_checked=len(crates))


def prepare():
    prepare_inputs()
    command("format","cargo","fmt","--all","--","--check")


def xtask(label, task):
    return command(label,"cargo","run","--locked","--offline","-p","xtask","--",task)


def package(log, label):
    names = re.findall(r"^PAIR=(.+)$",log,re.M)
    require(len(names)==1, "Expected a single staged location")
    folder = Path(names[0].strip())
    require(folder.parent == target/"pairs" and folder.resolve() == folder and
            re.fullmatch(r"[0-9a-f]{64}",folder.name), "Unexpected package directory")
    ordered = ["twin.exe","NetworkTwin.exe","twin-worker.exe","orders-reader.wasm"]
    if stage == "S4":
        ordered.append("extend-reader.wasm")
    components = {s:sha(folder/s) for s in ordered}
    prefix = dict(components)
    for row in (source/"examples"/"INDEX.sha256").read_text(encoding="utf8").splitlines():
        expected,name = row.split("  ",1)
        require(name.startswith("examples/") and name not in prefix and ".." not in Path(name).parts,
                "Unexpected example")
        require(sha(folder/name)==expected==sha(source/name), "Example changed")
        prefix[name]=expected
    entries=list(folder.rglob("*"))
    require(all(not p.is_symlink() and p.resolve()==p for p in entries), "Unexpected staging alias")
    require(set(prefix)=={p.relative_to(folder).as_posix() for p in entries if p.is_file()}, "Package inventory")
    expected_id = digest("".join(name+value for name,value in prefix.items()).encode())
    require(expected_id==folder.name, "Pair ID does not match its members")
    report("PACKAGE", gate=label, pair=expected_id, files=len(prefix), components=components)
    return folder,components


def check_tests(text):
    observed = re.findall(r"^test (\S+) \.\.\. ok$",text,re.M)
    require(observed, "No tests observed")
    groups = re.findall(r"^test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out;",text,re.M)
    require(groups, "Test summaries missing")
    totals = [sum(int(n) for n in col) for col in zip(*groups)]
    roster = digest("".join(n+"\n" for n in sorted(observed)).encode())
    report("ROSTER", count=len(observed), groups=len(groups), totals=totals, sha256=roster,
           expected=spec["count"], expected_sha256=spec["roster_sha256"])
    for name in spec["native"]:
        report("NATIVE", name=name, passes=observed.count(name))
    for i in range(0,len(observed),18):
        report("CASES", position=i, passed=observed[i:i+18])
    require(totals==[len(observed),0,0,0,0] and len(set(observed))==len(observed), "Non-unique or incomplete run")
    require(len(observed)==spec["count"] and roster==spec["roster_sha256"], "Roster differs from expectation")
    require(all(n in observed for n in spec["native"]), "Missing Windows case")


def inventory(folder):
    return {p.relative_to(folder).as_posix():sha(p) for p in folder.rglob("*") if p.is_file()}


def json_run(label, *args, cwd=None):
    return json.loads(execute(label,[binary,*args,"--json"],cwd=cwd or trial,timeout=175))


def check_worker():
    for n,scope in [(1,"full"),(10,"limited"),(201,"full")]:
        data=json_run("demo-"+str(n),"demo","--case",str(n))
        require(data["public_case"]==n and data["scope"]==scope,"Unexpected case or scope")
        response={a["name"]:a for a in data["answers"]}
        if n==10:
            require(set(response)=={"listener","members"} and set(data["sources"])=={"i1","l1"},"Restricted scope")
        else:
            item=response["events"]
            require(item["state"]=="lower" and item["values"]==(["E2"] if n==201 else ["E1"]), "Open population")
        if n==201:
            require(data["join_diagnostics"]==[{"ordinal":1,"key":18,"reason":"conflict"}],"Lost port conflict")
            require({"o1-1","o1-2"}<=set(item["witnesses"]),"Lost event evidence")
        report("DEMO",case=n,scope=scope,identity=data["identity"])
    if stage!="S1":
        for case,verdict in [("dispatch-window","attributed"),("dispatch-unbridged","unresolved"),("dispatch-conflict","conflict")]:
            result=json_run(case,"explain","service","--case",case,"--save",case)
            restored=json_run(case+"-reopen","explain","reopen","--forecast",case)
            require(result==restored and result["complete"],"Service replay differs")
            window=result["analysis"]["result"]["dispatch_windows"][0]
            require(window["status"]==verdict,"Unexpected dispatch")
            report("SERVICE",case=case,status=verdict,digest=result["result_digest"])
        allowed=json_run("restricted","explain","incident","--case","baseline","--restricted","--save","limited.json")
        require(allowed==json.loads((trial/"limited.json").read_bytes())==
                {"visibility":"timeout","permitted":{"timeout_observed":True}}, "Wrong restricted export")


def clock_replay():
    # Only the disposable job VM is touched. Never alter the underlying clock.
    tz=Path(os.environ["SystemRoot"])/"System32"/"tzutil.exe"
    def read_zone():
        return command("zone-read",tz,"/g",timeout=18)
    def switch(name):
        command("zone-change",tz,"/s",name,timeout=18)
        require(read_zone()==name, "Windows default did not change")
    previous=read_zone()
    expected={"fold-offset":([False,True,True,False],(-240,-300)),
              "millisecond":([False,True,False,False],(-240,-240))}
    cases={}
    def check(name,data,zone):
        require(data["zone_source"]=="current_windows_system" and data["projection"]["zone_id"]==zone,
                "Windows system zone not used")
        start,stop=(data["projection"][s]["offset_minutes"] for s in ["from","until"])
        bits=[item["valid"] for item in data["output"]["analysis"]["result"]["decisions"]]
        require(bits==expected[name][0],"Validity endpoint error")
        require((start,stop)==(expected[name][1] if zone==ZONE_EAST else (180,180)), "Projection offset")
        report("ZONE",case=name,zone=zone,start=start,end=stop,valid=bits,digest=data["result_sha256"])
    try:
        switch(ZONE_ARAB)
        for name in expected:
            d=json_run("zone-save-"+name,"tools","run","validity","--case",name,"--save",name)
            check(name,d,ZONE_ARAB)
            cases[name]=(d,inventory(trial/name))
        for zone in (ZONE_EAST,ZONE_ARAB):
            switch(zone)
            for name,(before,files) in cases.items():
                for i in range(2):
                    got=json_run("zone-reopen-"+name,"tools","open",name)
                    check(name,got,zone)
                    for field in ["stored","result_sha256","input_sha256","output"]:
                        require(got[field]==before[field], "Clock replay changed "+field)
                    require(files==inventory(trial/name),"Readback changed saved content")
    finally:
        switch(previous)
        report("ZONE_RESTORED",zone=previous)


def installed_reader(folder,components):
    # The test-only desktop artifact is isolated from both ordinary and capture packages.
    testdir=fresh(trial/"installed")
    env={"TWIN_WORKER_PIN":components["twin-worker.exe"],
         "TWIN_MODULE_PIN":components["orders-reader.wasm"],
         "TWIN_EXTEND_PIN":components["extend-reader.wasm"]}
    messages=execute("paired-actions-compile",["cargo","test","--locked","--offline",
                    "-p","twin-desktop","--bin","NetworkTwin","--features","paired-actions",
                    "--no-run","--message-format=json"],extra=env)
    records=[json.loads(l) for l in messages.splitlines() if l.strip()]
    paths=[Path(c["executable"]) for c in records if c.get("reason")=="compiler-artifact"
           and c.get("executable") and c["target"]["name"]=="NetworkTwin" and c["profile"]["test"]]
    require(len(paths)==1,"Need a unique paired action harness")
    harness=testdir/"actions.exe"
    shutil.copyfile(paths[0],harness)
    for file in env.values():
        require(len(file)==64,"Missing installed component")
    for name in ("twin-worker.exe","orders-reader.wasm","extend-reader.wasm"):
        shutil.copyfile(folder/name,testdir/name)
        require(sha(testdir/name)==components[name],"Wrong staged copy")
    output=execute("paired-actions",[harness,"extend::actions::","--test-threads=1"],cwd=testdir)
    found=re.findall(r"^test (extend::actions::\w+) \.\.\. ok$",output,re.M)
    required={"installed_journey_incident_operation_and_compare_button",
              "replay_actions_preserve_scope_selection_and_undo_through_cancel",
              "full_file_and_expired_permission_remain_visible_together",
              "installed_file_refusals_keep_the_review_and_show_only_safe_guidance"}
    require(len(found)==4 and {n.split("::")[-1] for n in found}==required,"Paired actions missing")
    report("PAIRED_DESKTOP",tests=found,sha256=sha(harness))


def field_workload(folder):
    # This checks functionality and preserves raw intervals for diagnostics, not field timing approval.
    directory=fresh(trial/"field")
    raw=directory/"input"
    shutil.copytree(folder/"examples"/"orders",raw)
    header,event=(raw/"o1.csv").read_bytes().split(b"\n",1)
    def key(i):
        return ("E"+str(i).zfill(5)).ljust(136 if i==65535 else 327,"x")
    with (raw/"o1.csv").open("wb") as stream:
        stream.write(header+b"\n")
        for n in range(1,65536):
            stream.write(event.replace(b",E1,",b","+key(n).encode()+b","))
    require(sum(p.stat().st_size for p in raw.iterdir())==26214400, "Field size")
    require(sha(raw/"o1.csv")=="e54647a33a27b9d3339cfc3b63a0e4d53d5afedc6519934b77f68fd5e29b843c","Wrong field source")
    def check_view(data,original):
        o=data["sources"]["o1"]
        answer=next(a for a in data["answers"] if a["name"]=="events")
        require(data["public_case"]==2501 and data["scope"]=="full" and not data["omissions"],"Wrong field scope")
        require(answer["state"]=="lower" and "Serving backend unknown" in answer["explanation"],"Unsupported dispatch claim")
        require(len(o["rows"])==len(answer["values"])==65535 and len(answer["witnesses"])==65538,"Lost events")
        require(len(o["lines"])==(65535 if original else 0),"Wrong offset population")
        sig=hashlib.sha256()
        for i,(row,value) in enumerate(zip(o["rows"],answer["values"],strict=True),1):
            require(row["ordinal"]==i and row["fact"]["Frontend"]["event"]==value==key(i),"Event mismatch")
            sig.update(value.encode()+b"\n")
            if original:
                start=86+400*(i-1)
                require(o["lines"][i-1]["line"]=={"start":start,"end":start+(208 if i==65535 else 399)},"Offset mismatch")
        require(sig.hexdigest()=="725c5b42d3e6a6b57ff250d33c10ffc1864524445b8d781a261a7cb49deaa5a2","Event digest mismatch")
        return sig.hexdigest()
    for form in ["original","derived"]:
        path=fresh(directory/form)
        sender=fresh(path/"sender")
        receiver=fresh(path/"receiver")
        ref=folder/"examples"/"f25-approval"/form
        start=time.monotonic()
        first=json_run("field-"+form,"run",raw,"--case","2501","--workers","4","--journal","start.jsonl",cwd=path)
        ready=time.monotonic()
        expected=check_view(first["answer"],True)
        del first
        sent=json_run("handoff-"+form,"handoff",raw,"--case","2501","--form",form,
                      "--approval",ref,"--authority",ref/"authority","--profile",sender,
                      "--to","packet","--workers","4",cwd=path)
        require(sent["receiver_matched"] and sent["training_only"],"Handoff failed")
        shutil.copytree(path/"packet",path/"received")
        require(inventory(path/"packet")==inventory(path/"received") and not list(receiver.iterdir()),"Transfer mismatch")
        got=json_run("verify-"+form,"verify","received","--form",form,"--profile",receiver,
                     "--authority",ref/"authority","--workers","4",cwd=path)
        require(got["result_matched"] and sent["manifest_sha256"]==got["manifest_sha256"],"Receipt mismatch")
        require(expected==check_view(got["view"],form=="original"), "Different recipients")
        finish=time.monotonic()
        report("FIELD",form=form,events=65535,ordered_sha256=expected,first_read_s=round(ready-start,3),
               handover_s=round(finish-ready,3),total_s=round(finish-start,3),manifest=got["manifest_sha256"])
        del got



def set_build_time():
    # The repair is pinned and its Git timestamp is identical in all checkouts.
    raw = command("source-time", "git", "show", "-s", "--format=%ct", spec["head"])
    require(re.fullmatch("[0-9]{1,10}", raw) and 0 < int(raw) < 2**32, "Invalid commit time")
    environment["SOURCE_DATE_EPOCH"] = raw
    report("RECIPE", epoch=int(raw), stage=stage, root=root.name, commit=spec["head"])


def build_worker():
    command("worker","cargo","build","--locked","--offline","--jobs","2","-p","twin-worker")
    worker = target/"debug"/"twin-worker.exe"
    image = fingerprint(worker, root)
    report("IMAGE", stage=stage, **image)
    require(image["coff_time"] == int(environment["SOURCE_DATE_EPOCH"]), "Worker link time drifted")
    require(image["checksum_valid"] and image["raw_sha256"] == sha(worker), "Invalid worker image")
    return image["raw_sha256"]


def emit_receipt(lane, folder, markers, distribution):
    # Measure the exact file that the Windows tests ran. No rewriting or exclusions.
    path = folder/"twin-worker.exe"
    require(path.resolve(strict=True) == path and path.is_file(), "Missing staged worker")
    image = fingerprint(path, root)
    epoch = int(environment["SOURCE_DATE_EPOCH"])
    require(image["checksum_valid"] and image["coff_time"] == epoch, "Unexpected staged header")
    require(image["raw_sha256"] == sha(path) == markers["TWIN_WORKER_PIN"], "Worker changed")
    require(sha(folder/"orders-reader.wasm") == markers["TWIN_MODULE_PIN"], "Reader changed")
    runner = os.environ["RUNNER_NAME"]
    require(bool(runner), "Missing runner identity")
    receipt = dict(lane=lane, stage=stage, run=os.environ["GITHUB_RUN_ID"],
                   control=os.environ["GITHUB_SHA"], commit=spec["head"], tree=spec["tree"],
                   inventory=spec["source_sha256"], lock=spec["lock_sha256"],
                   runner=digest(runner.encode()), compiler=compiler_sha,
                   worker=image["raw_sha256"], length=image["bytes"], raw=True,
                   epoch=epoch, time=image["coff_time"], reader=markers["TWIN_MODULE_PIN"])
    if stage == "S4":
        require(sha(folder/"extend-reader.wasm") == markers["TWIN_EXTEND_PIN"], "Extension changed")
        receipt["extension"] = markers["TWIN_EXTEND_PIN"]
    require(not (set(receipt) & set(distribution)), "Receipt field collision")
    require(distribution["pair"] == folder.name and distribution["cli"] == sha(folder/"twin.exe")
            and distribution["desktop"] == sha(folder/"NetworkTwin.exe"), "Wrong front ends")
    receipt.update(distribution)
    report("RECEIPT", **receipt)
    with Path(os.environ["GITHUB_OUTPUT"]).open("a", encoding="utf8", newline="\n") as output:
        output.write(lane + "=" + json.dumps(receipt, separators=(",", ":"), sort_keys=True) + "\n")


def build_inputs():
    # Only populate this job's target directory. The unchanged xtask restages and repins.
    packages = ["-p", "twin-reader"]
    if stage == "S4":
        packages.extend(["-p", "twin-extend"])
    command("readers","cargo","build","--locked","--offline","--jobs","2",
            "--profile","reader","--target",WASM,*packages)
    worker_pin = build_worker()
    modules = target / WASM / "reader"
    markers={"TWIN_WORKER_PIN":worker_pin,
             "TWIN_MODULE_PIN":sha(modules/"twin_reader.wasm")}
    if stage=="S4":
        markers["TWIN_EXTEND_PIN"]=sha(modules/"twin_extend.wasm")
    report("INPUTS",**markers)
    return markers


def warm(marker,scope,label=None):
    common=["--locked","--offline","-j","2"]
    if scope in ["ordinary","capture"]:
        args=["cargo","build",*common,"-p","twin-cli","-p","twin-desktop"]
        if scope=="capture":
            args.extend(["--features","twin-desktop/capture"])
    elif scope=="test":
        args=["cargo","test",*common,"--workspace","--features","twin-cli/paired-tests","--no-run"]
    else:
        raise ValueError("Unknown build step")
    execute(label or "prepare-"+scope,args,extra=marker)


def verify_marker(components, inputs):
    require(components["twin-worker.exe"]==inputs["TWIN_WORKER_PIN"] and
            components["orders-reader.wasm"]==inputs["TWIN_MODULE_PIN"],"Different staged reader or worker")
    if stage=="S4":
        require(components["extend-reader.wasm"]==inputs["TWIN_EXTEND_PIN"],"Different extension build")


def run_native(inputs, gate, folder):
    global binary
    # These narrow tests never substitute for the independently built desktop package.
    library=[n for n in spec["native"] if n.startswith(("windows_time::","intake::"))]
    cli=[n for n in spec["native"] if n not in library]
    def select(label, flags, names, markers):
        data=execute(label,["cargo","test","--locked","--offline","-j","2",*flags,"--",
                            "--exact","--test-threads=1",*names],extra=markers)
        actual=re.findall(r"^test (\S+) \.\.\. ok$",data,re.M)
        counts=re.findall(r"^test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out;",data,re.M)
        require(len(counts)==1 and list(map(int,counts[0][:4]))==[len(names),0,0,0] and
                sorted(actual)==sorted(names), "Incomplete native test set")
        report("FOCUSED",gate=label,names=actual,filtered=int(counts[0][-1]))
    gate("native-library",lambda:select("native-runtime",["-p","twin-runtime","--lib"],library,inputs))
    before=inventory(folder)
    verify_marker(before,inputs)
    report("FOCUS_BINDINGS",cli=before["twin.exe"],pins=inputs,role="packaged diagnostic",pair=folder.name)
    binary=folder/"twin.exe"
    gate("native-paired",lambda:select("native-cli-paired",
         ["-p","twin-cli","--features","paired-tests","--test","paired"],
         cli,{**inputs,"TWIN_PAIR":str(folder)}))
    gate("worker-and-cases",check_worker)
    if stage in ("S3","S4"):
        gate("default-windows-zone",clock_replay)
    require(inventory(folder)==before,"Staged diagnostic changed")


def require_streams(label, folder, total):
    count = command(label, "pwsh", "-NoLogo", "-NoProfile", "-NonInteractive",
                    "-File", control/"ci"/"streams.ps1", "-Folder", folder, timeout=120)
    require(count == str(total), "Unexpected Windows stream count")


def finish_desktop(pair, parts, capture):
    """Measure the ordinary stage and keep the instrumented package separate."""
    capture_path, instrumented = capture
    previous = json.loads((control/"ci"/"desktop-pins.json").read_bytes())["stages"][stage]
    expected = json.loads((control/"ci"/"distribution-pins.json").read_bytes())["stages"][stage]
    files = desktop.inspect_tree(pair)
    report("DESKTOP", stage=stage, pair=pair.name, **desktop.describe(files))
    for role, path in (("cli", pair/"twin.exe"), ("desktop", pair/"NetworkTwin.exe"),
                       ("capture", capture_path/"NetworkTwin.exe")):
        evidence = fingerprint(path, root)
        report("FRONTEND", role=role, **evidence)
        require(evidence["checksum_valid"] and evidence["coff_time"] == int(environment["SOURCE_DATE_EPOCH"]),
                "Unstable front-end image header")
    require_streams("streams-ordinary", pair, len(files))
    measured_capture = desktop.inspect_tree(capture_path)
    require(set(files) == set(measured_capture), "Capture membership differs")
    require([n for n in files if files[n] != measured_capture[n]] == ["NetworkTwin.exe"],
            "Only the capture desktop may differ")
    require_streams("streams-capture", capture_path, len(files))
    for key, identity in parts.items():
        require(files[key][1] == identity and measured_capture[key][1] == instrumented[key],
                "Unexpected staged component")
    # Commit the ordered paths, lengths and full file digests to the verification log.
    rows = [[name, *values] for name, values in files.items()]
    for i in range(0, len(rows), 12):
        report("MEMBERS", position=i, items=rows[i:i+12])
    archive = root/"desktop.zip"
    recipient = fresh(root/"restored"/pair.name)
    proof = desktop.check_archive(pair, files, archive, recipient)
    require_streams("streams-restored", recipient, len(files))
    work = fresh(root/"smoke")
    for n in (1, 10, 201):
        outputs = []
        for name, folder in [("staged", pair), ("restored", recipient)]:
            value = command(name+"-demo-"+str(n), folder/"twin.exe", "demo", "--case",
                            str(n), "--json", cwd=work, timeout=175)
            outputs.append(json.loads(value))
        require(outputs[0] == outputs[1] and outputs[0]["public_case"] == n,
                "The extracted application produced different answers")
        report("RESTORED", case=n, identity=outputs[0]["identity"], scope=outputs[0]["scope"])
    require(desktop.inspect_tree(pair) == desktop.inspect_tree(recipient) == files,
            "Files changed during verification")
    require(desktop.inspect_tree(capture_path) == measured_capture, "Capture changed")
    require(sha(archive) == proof["archive"], "Verification ZIP changed")
    proof.update(pair=pair.name, cli=parts["twin.exe"], desktop=parts["NetworkTwin.exe"],
                 capture_pair=capture_path.name, capture_desktop=instrumented["NetworkTwin.exe"])
    proof.update(profile=sha(control/"ci"/"import_paths.rs"),
                 dlltool=sha(Path(environment["NTW_GNU_DLLTOOL"])))
    calls = (root/"import-count").stat().st_size
    require(calls > 0, "Missing import-library activity")
    report("IMPORT_CALLS", count=calls)
    report("DISTRIBUTION", **proof)
    require(previous["commit"] == spec["head"], "Earlier commit differs")
    unchanged = desktop.compare_earlier(previous, files, parts, instrumented)
    report("PREDECESSOR", run=previous["run"], unchanged=unchanged,
           replaced=["twin.exe", "NetworkTwin.exe"])
    require(expected["commit"] == spec["head"] and expected["run"] != os.environ["GITHUB_RUN_ID"],
            "Wrong independent distribution reference")
    require(set(expected) == set(proof) | {"commit", "run"}, "Missing distribution fields")
    for key in sorted(proof):
        require(proof[key] == expected[key], "Different from prior package: "+key)
    return proof


def initialize(lanes=("native", "package")):
    global root, control, stage, spec, source, trial, target, environment
    require(os.name=="nt" and os.environ.get("GITHUB_ACTIONS")=="true" and
            os.environ.get("RUNNER_ENVIRONMENT")=="github-hosted" and
            os.environ.get("GITHUB_REPOSITORY_ID")=="1509603043" and
            os.environ.get("GITHUB_REPOSITORY")=="tanveerahamed-labs/network-twin-windows" and
            os.environ.get("GITHUB_EVENT_NAME")=="workflow_dispatch" and
            os.environ.get("GITHUB_REF")=="refs/heads/main" and
            os.environ.get("GITHUB_ACTOR_ID")=="150244631" and
            os.environ.get("GITHUB_RUN_ATTEMPT")=="1" and
            os.environ.get("NTW_PUBLIC_DISPATCH")=="verified",
            "Owner-dispatched public Windows jobs only")
    stage=sys.argv[1]
    lane=sys.argv[3]
    require(lane in lanes,"Invalid job type")
    require(stage in ("S1","S2","S3","S4") and sys.version_info >= (3,11), "Invalid stage or runtime")
    root=Path(sys.argv[2]).resolve(strict=True)
    require(root==Path("C:/ntw-"+stage+"-verified") and root.drive=="C:", "Unexpected scratch root")
    control=Path(__file__).resolve().parents[1]
    spec=json.loads((control/"ci"/"candidates.json").read_bytes())[stage]
    source=root/"s"
    target=root/"t"
    trial=root/"e"
    environment={k:v for k,v in os.environ.items() if not k.upper().startswith(
        ("ACTIONS_", "GITHUB_", "RUNNER_", "TWIN_", "S1_", "S2_", "S3_", "S4_"))}
    environment.update(CARGO_HOME=str(root/"cargo"),RUSTUP_HOME=str(root/"rust"),
        CARGO_TARGET_DIR=str(target),CARGO_TERM_COLOR="never",CARGO_BUILD_JOBS="1",
        RUST_TEST_THREADS="1",GIT_TERMINAL_PROMPT="0",CARGO_NET_RETRY="2",
        LIBRARY_PATH=r"C:\Windows\System32",RUST_BACKTRACE="0")
    report("BEGIN",stage=stage,lane=lane,head=spec["head"],control=os.environ["GITHUB_SHA"])
    prepare()
    return lane


def main():
    global binary
    lane=initialize()
    set_build_time()
    stable_imports.apply(sys.modules[__name__])
    issues=[]
    def gate(name, fn):
        try:
            value=fn()
        except Exception as exc:
            report("ISSUE",gate=name,message=str(exc)[:320])
            issues.append(name)
            return None
        report("PASS",gate=name)
        return value
    inputs=build_inputs()
    # Select both front ends in one Cargo invocation for the same dependency features.
    warm(inputs, "ordinary", "native-cli" if lane == "native" else "prepare-ordinary")
    ordinary=xtask("build","build")
    pair,parts=package(ordinary,"ordinary")
    verify_marker(parts,inputs)
    binary=pair/"twin.exe"
    if lane == "native":
        gate("focused-native",lambda:run_native(inputs,gate,pair))
        gate("lint",lambda:xtask("lint","lint"))
    else:
        gate("worker-and-cases",check_worker)
        if stage in ("S3","S4"):
            gate("default-windows-zone",clock_replay)
    def capture():
        warm(inputs,"capture")
        c,compiled=package(xtask("capture","capture"),"capture")
        require(c!=pair and compiled["NetworkTwin.exe"]!=parts["NetworkTwin.exe"],"Missing instrumented GUI")
        for key in parts:
            if key!="NetworkTwin.exe":
                require(compiled[key]==parts[key], "Capture changed "+key)
        return c,compiled
    captured=gate("capture",capture)
    def run_tests():
        warm(inputs,"test")
        data=xtask("test","test")
        check_tests(data)
        tested=package(data,"test")
        require(tested==(pair,parts),"Wrong package under test")
    if lane == "package":
        gate("integrated",run_tests)
    def rebuild():
        again=package(xtask("rebuild","build"),"rebuild")
        require(again==(pair,parts),"Nonidentical ordinary rebuild")
    gate("rebuild",rebuild)
    if stage=="S4" and lane=="package":
        gate("installed-reader-actions",lambda:installed_reader(pair,parts))
        gate("F25-portable-comparison",lambda:field_workload(pair))
    require(package(ordinary,"after")== (pair,parts),"Staged package changed")
    distribution = gate("complete-desktop", lambda:finish_desktop(pair, parts, captured)) if captured else None
    verify_sources("after")
    report("SUMMARY",stage=stage,lane=lane,commit=spec["head"],pair=pair.name,failures=issues)
    require(not issues,"Unresolved checks "+",".join(issues))
    require(distribution is not None, "Desktop evidence missing")
    emit_receipt(lane, pair, inputs, distribution)


if __name__=="__main__":
    main()
