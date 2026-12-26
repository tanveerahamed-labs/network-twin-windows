"""Run the public integrated training snapshot. No deployment or capacity claim."""
from collections import Counter
import json
import os
from pathlib import Path
import re
import shutil
import sys
import tempfile
import tomllib

sys.path.insert(0, str(Path(__file__).resolve().parent))
import qualify as q
import desktop
import stable_imports
from integrated_examples import exercise
from qualify import command, execute, require, report, sha, digest, fresh
from pre_fix import check_parent, TESTS_ONLY

HEAD = "59b64057a1d47b08aeb9d021fb978ef8490e872d"
TREE = "b65500cda289e45c55fb1010cdd1238d115d0f4e"
PARENT = "6ddd6303524abe290c5a42f525820958e2dc6eab"
SOURCE = "cb6a1153356c4785a7a7488a0372960b320ef7801e1b8fd07584e6de0e789213"
LOCK = "7b4f70747c5ed9db65bf31410e8c0c3eaf051d193210b4b38233e4b94d8e5f32"
REPLAY_LOCK = "0b652c8fa7825e76163874329d20f97b6c19bee42b4e3fb4d0ff1c857d22054b"
PINS = json.loads(Path(__file__).with_name("repair-pins.json").read_bytes())
REPAIR = PINS["profile"]
REPO = "tanveerahamed-labs/network-twin-windows"
OWNER = "Tanveerahamed-Dev"
LINUX = "x86_64-unknown-linux-gnu"
REPLAY = ["--manifest-path", "qualification/Cargo.toml"]
OFFLINE = ["--locked", "--offline"]
PORTABLE = ("twin-core", "twin-explain", "twin-compare", "twin-extend", "twin-scale")
HARNESSES = {
    "portable-tests": [name.replace("-", "_") for name in PORTABLE],
    "replay-release": ["TwinReplay"],
    "scale-release": ["twin_scale"],
    "action-build": ["NetworkTwin"],
    "workspace": (
        "twin_channel twin explain_local extend_local paired twin_compare bounded_evidence "
        "decision_contract handovers integration review_edges scope_landing_capacity twin_core "
        "NetworkTwin twin_explain bounded_evidence card cross_study network review_regressions "
        "twin_extend twin_reader boundaries large_equivalence orders twin_runtime twin_scale "
        "twin_worker xtask"
    ).split(),
}
ACTIONS = {
    "installed_journey_incident_operation_and_compare_button",
    "replay_actions_preserve_scope_selection_and_undo_through_cancel",
    "full_file_and_expired_permission_remain_visible_together",
    "installed_file_refusals_keep_the_review_and_show_only_safe_guidance",
    "scale_route_is_distinct_from_compare_and_preserves_the_review",
}


def consent(lane, env, event):
    wanted = dict(GITHUB_ACTIONS="true", GITHUB_REPOSITORY=REPO,
                  GITHUB_REPOSITORY_ID="1509603043", GITHUB_REF="refs/heads/main",
                  GITHUB_EVENT_NAME="workflow_dispatch", GITHUB_RUN_ATTEMPT="1",
                  GITHUB_ACTOR_ID="150244631", GITHUB_ACTOR=OWNER,
                  GITHUB_TRIGGERING_ACTOR=OWNER, GITHUB_JOB=lane,
                  RUNNER_ENVIRONMENT="github-hosted", RUNNER_ARCH="X64",
                  RUNNER_OS="Windows" if lane == "windows" else "Linux")
    require(lane in ("windows", "portable") and all(env.get(k) == v for k, v in wanted.items()),
            "Expected a fresh owner dispatch on main")
    repo, actor = event["repository"], event["sender"]
    allowed = ("all", "windows", "reproduce", "r4-baseline") if lane == "windows" else ("all", "portable")
    require(repo["id"] == 1509603043 and repo["full_name"] == REPO and
            repo["fork"] is False and repo["private"] is False and repo["visibility"] == "public"
            and repo["default_branch"] == "main" and actor["id"] == 150244631
            and actor["login"] == OWNER and event["inputs"]["lane"] in allowed,
            "Unexpected event binding")
    require(re.fullmatch("[0-9a-f]{40}", env["GITHUB_SHA"]) and
            re.fullmatch("[1-9][0-9]*", env["GITHUB_RUN_ID"]), "Missing run identity")
    if lane == "windows":
        require(env.get("NTW_PUBLIC_DISPATCH") == "verified", "Missing Windows preflight")


def clean_env():
    # Pass only build prerequisites, the profile directories and the system runtime.
    keys = set(("PATH HOME USER LOGNAME SHELL LANG LC_ALL SYSTEMROOT SYSTEMDRIVE WINDIR OS COMSPEC "
                "PROCESSOR_ARCHITECTURE PROCESSOR_IDENTIFIER NUMBER_OF_PROCESSORS PATHEXT "
                "PROGRAMFILES PROGRAMFILES(X86) PROGRAMDATA ALLUSERSPROFILE USERPROFILE "
                "LOCALAPPDATA APPDATA USERNAME PUBLIC HOMEDRIVE HOMEPATH USERDOMAIN COMPUTERNAME "
                "TMP TEMP TMPDIR COMMONPROGRAMFILES PROGRAMW6432").split())
    env = {k:v for k,v in os.environ.items() if k.upper() in keys}
    env.update(CARGO_TERM_COLOR="never", CARGO_HOME=str(q.root/"cargo"),
               RUSTUP_HOME=str(q.root/"rust"), CARGO_TARGET_DIR=str(q.target),
               CARGO_NET_RETRY="2", CARGO_BUILD_JOBS="2", RUST_TEST_THREADS="1",
               RUST_BACKTRACE="0", GIT_TERMINAL_PROMPT="0")
    return env


def prepare(lane):
    event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_bytes())
    consent(lane, os.environ, event)
    requested = event["inputs"]["lane"]
    reproduce = requested == "reproduce"
    baseline = requested == "r4-baseline"
    require(sys.version_info >= (3, 11), "Python 3.11 required")
    q.control = Path(__file__).resolve().parents[1]
    q.stage = "S5"
    windows = lane == "windows"
    if windows:
        require(os.name == "nt", "Expected Windows")
        q.root = fresh(Path("C:/ntw-S5-verified"))
    else:
        require(sys.platform=="linux", "Expected Linux")
        q.root = Path(tempfile.mkdtemp(prefix="nt-integrated-", dir=os.environ["RUNNER_TEMP"]))
    q.source, q.trial, q.target = q.root/"s", q.root/"e", q.root/"t"
    q.environment = clean_env()
    tmp = q.root/"tmp"
    tmp.mkdir()
    q.environment.update(TMPDIR=str(tmp), TMP=str(tmp), TEMP=str(tmp))
    q.spec = dict(head=HEAD, tree=TREE, source_sha256=SOURCE, lock_sha256=LOCK, files=876,
                  attempts="C:/NetworkTwin/Private/S5/attempts")
    q.spec.update(TESTS_ONLY if reproduce else REPAIR)
    def git(key,*args):
        return command(key,"git",*args,cwd=q.control)
    require(git("control","rev-parse","HEAD")==os.environ["GITHUB_SHA"],"Control drift")
    require(git("current","rev-parse","refs/remotes/origin/integration/S5")==HEAD,"Integration branch advanced")
    require(git("parent","rev-parse","refs/remotes/origin/accessibility/S4")==PARENT,"Parent branch advanced")
    require(git("history","log","-1","--format=%H %T %P",HEAD)==f"{HEAD} {TREE} {PARENT}",
            "Different source history")
    check_parent(git)
    if baseline:
        import r4_baseline
        q.spec.update(r4_baseline.profile(git, PINS, os.environ["GITHUB_SHA"]))
    if not reproduce:
        current=q.spec["head"]
        require(git("repair-tip","rev-parse","refs/remotes/origin/repair/S1-S5")==current,"Repair ref changed")
        require(git("repair-history","log","-1","--format=%H %T %P",current)==
                f'{current} {q.spec["tree"]} {q.spec["parent"]}',"Incorrect repair source")
        git("test-lineage","merge-base","--is-ancestor",TESTS_ONLY["head"],current)
        require(not git("no-merges","rev-list","--merges",HEAD+".."+current),"Unexpected source merge")
        require(q.spec["replay_lock_sha256"]==REPLAY_LOCK,"Replay inputs changed")
    require(not git("control-clean","status","--porcelain","--untracked-files=all"),"Modified control")
    report("RUN",lane=lane,control=os.environ["GITHUB_SHA"],source=q.spec["head"],tree=q.spec["tree"],
           parent=HEAD if reproduce else q.spec["parent"],job=os.environ["GITHUB_RUN_ID"])
    if windows:
        for path in ("C:/NetworkTwin", "C:/NetworkTwin/Private","C:/NetworkTwin/Private/S5",
                     "C:/NetworkTwin/Private/S5/sessions","C:/NetworkTwin/Private/S5/pilots"):
            fresh(Path(path))
        q.environment.update(LIBRARY_PATH=r"C:\Windows\System32")
        if baseline:
            q.prepare_inputs()
            r4_baseline.verify_insertions(q.source)
        else:
            q.prepare()
        if reproduce or baseline:
            # Test-only trees use the corresponding unmodified producer's epoch.
            producer=HEAD if reproduce else q.spec["parent"]
            epoch=git("base-epoch","show","-s","--format=%ct",producer)
            require(epoch.isdigit() and 0<int(epoch)<2**32,"Invalid source epoch")
            q.environment["SOURCE_DATE_EPOCH"]=epoch
            report("RECIPE",epoch=int(epoch),stage=q.stage,root=q.root.name,commit=producer)
        else:
            q.set_build_time()
        stable_imports.apply(q)
        host = q.HOST
    else:
        for p in (q.root/"cargo",q.root/"rust",q.target,q.trial):
            p.mkdir()
        git("source-copy","-c","core.autocrlf=false","worktree","add","--detach",q.source,q.spec["head"])
        q.verify_sources("before")
        host = LINUX
        toolchain = "1.100.1-"+host
        command("install","rustup","toolchain","install",toolchain,"--profile","minimal",
                "--component","clippy","--component","rustfmt","--target",q.WASM,"--no-self-update",
                cwd=q.control,timeout=300)
        q.environment["RUSTUP_TOOLCHAIN"] = toolchain
        version = command("toolchain","rustc","-vV")
        require("release: 1.100.1" in version and "host: "+host in version,"Unexpected compiler")
        report("COMPILER",host=host,version=version.splitlines()[0])
        command("fetch","cargo","fetch","--locked","--target",host,"--target",q.WASM,timeout=300)
        q.environment.update(CARGO_NET_OFFLINE="true")
    require(sha(q.source/"qualification/Cargo.lock")==REPLAY_LOCK,"Replay lock drift")
    if windows:
        command("fetch-replay","cargo","fetch",*REPLAY,"--locked","--target",host,
                extra={"CARGO_NET_OFFLINE":"false"},timeout=300)
    archives=list((q.root/"cargo/registry/cache").glob("*/*.crate"))
    pins={}
    for rel in ("Cargo.lock","qualification/Cargo.lock"):
        for unit in tomllib.loads((q.source/rel).read_text(encoding="utf8"))["package"]:
            if "source" not in unit:
                continue
            require(unit["source"]=="registry+https://github.com/rust-lang/crates.io-index","Unexpected registry")
            name=unit["name"]+"-"+unit["version"]+".crate"
            require(pins.setdefault(name,unit["checksum"])==unit["checksum"],"Inconsistent lock")
    require(archives and all(pins.get(f.name)==sha(f) for f in archives),"Unmatched package bytes")
    report("INPUTS",archives=len(archives),root_lock=q.spec["lock_sha256"],replay_lock=REPLAY_LOCK)
    return requested


def listed(exe,extra):
    listing=command("roster-"+exe.stem,exe,"--list","--format","terse",cwd=q.trial,extra=extra,timeout=120)
    names=re.findall(r"^([^\s]+): test$",listing,re.M)
    rows=[s for s in listing.splitlines() if s.strip()]
    if rows and re.fullmatch(r"(\d+) tests?, 0 benchmarks?",rows[-1]):
        require(int(rows.pop().split()[0])==len(names),"Incorrect listing count")
    require(len(names)==len(set(names)) and len(names)==len(rows),"Unexpected test listing")
    return names


def executables(label,args,extra):
    try:
        text=execute(label,["cargo","test",*args,"--no-run","--message-format=json"],extra=extra,timeout=3600)
    except Exception:
        output=q.root/"progress"/(label+".out")
        if output.is_file():
            for line in q.decode(output.read_bytes()).splitlines():
                if not line.startswith("{"):
                    continue
                try:
                    message=json.loads(line).get("message",{})
                except ValueError:
                    continue
                if isinstance(message,dict) and message.get("level")=="error":
                    report("COMPILE_ERROR",gate=label,message=str(message.get("rendered") or message.get("message"))[:800])
        raise
    targets={}
    for line in text.splitlines():
        item=json.loads(line)
        if item.get("reason")!="compiler-artifact" or not item.get("executable") or not item["profile"]["test"]:
            continue
        exe=Path(item["executable"])
        require(exe.resolve(strict=True).is_relative_to(q.target) and exe not in targets,"Invalid test executable")
        targets[exe]=item["target"]["name"].replace("-","_")
    planned=HARNESSES[label.removesuffix("-prepare")]
    require(Counter(targets.values())==Counter(planned),"Unexpected harnesses: "+str(sorted(targets.values())))
    return targets


def roster(label,targets,extra):
    expected={}
    for exe,name in targets.items():
        names=listed(exe,extra)
        if name=="paired":
            require({"scale::scale_lists_distinct_studies_and_round_trips_a_local_report",
                     "scale::scale_rejects_cross_workspace_inputs_and_ambiguous_profiles"}<=set(names),
                    "Paired CLI feature missing")
        expected[exe]=(name,sha(exe),names)
        report("EXPECT",profile=label,unit=name,executable=exe.name,sha256=sha(exe),tests=len(names),
               names=digest(json.dumps(sorted(names),separators=(",",":")).encode()))
    require(any(x[2]for x in expected.values()),"Empty expected population")
    check_names(label,[(unit,names)for unit,_,names in expected.values()])
    return expected


def check_names(label,groups):
    observed=[]
    for unit,names in groups:
        require(len(names)==len(set(names)),"Duplicate test in "+unit)
        fingerprint=digest(json.dumps(sorted(names),separators=(",",":")).encode())
        observed.append([unit,len(names),fingerprint])
        checks=PINS["regressions"].get(unit,[])
        require(set(checks)<=set(names),"Missing repair checks in "+unit)
    require(sorted(observed)==PINS["targets"][label],"Test names drifted in "+label)
    report("BOUND",profile=label,tests=sum(row[1]for row in observed),binaries=len(groups))


def reconcile(label,expected,text,err):
    # Cargo starts each test binary synchronously. Require the same binary and
    # all of its listed test identities, irrespective of ordering within a group.
    groups=[]
    current=[]
    for line in text.splitlines():
        result=re.fullmatch(r"test (\S+) \.\.\. (ok|FAILED|ignored)(?:,.*)?",line)
        if result:
            require(result[2]=="ok","Non-passing case in "+label)
            current.append(result[1])
        if line.startswith("test result:"):
            match=re.search(r"^test result: ok\. (\d+) passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;",line)
            require(match and int(match[1])==len(current),"Missing, skipped or unaccounted results")
            groups.append(current)
            current=[]
    invoked=[]
    for line in err.splitlines():
        match=re.match(r"^\s*Running .+ \((.+)\)\s*$",line)
        if match:
            p=Path(match[1])
            if not p.is_absolute():
                p=q.source/p
            invoked.append(p.resolve(strict=True))
        if re.match(r"^\s*Doc-tests ",line):
            invoked.append(None)
    require(not current and len(invoked)==len(groups) and
            Counter(x for x in invoked if x is not None)==Counter(expected.keys()),"Executable order or count drift")
    total=0
    for exe,observed in zip(invoked,groups,strict=True):
        if exe is None:
            require(not observed,"Unregistered new doctests")
            continue
        unit,binary,names=expected[exe]
        require(sha(exe)==binary and Counter(names)==Counter(observed),"Test target or roster drift")
        total+=len(observed)
        for i in range(0,len(observed),12):
            report("TESTS",profile=label,unit=unit,exe=exe.name,at=i,passed=observed[i:i+12])
    report("ROSTER",profile=label,tests=total,binaries=len(expected),groups=len(groups))


def cargo_tests(label,args,extra=None,xtask=False):
    targets=executables(label+"-prepare",args,extra)
    expected=roster(label,targets,extra)
    argv=["cargo","run",*OFFLINE,"-p","xtask","--","test"] if xtask else ["cargo","test",*args]
    text=execute(label,argv,extra=extra,timeout=3600)
    err=q.decode((q.root/"progress"/(label+".err")).read_bytes())
    reconcile(label,expected,text,err)
    return text


def package(text):
    records=re.findall("^PAIR=(.+)$",text,re.M)
    require(len(records)==1,"Pair location")
    pair=Path(records[0].strip())
    require(pair.parent==q.target/"pairs" and re.fullmatch("[0-9a-f]{64}",pair.name)
            and pair.resolve(strict=True)==pair,"Unexpected package location")
    files=desktop.inspect_tree(pair)
    names=["twin.exe","NetworkTwin.exe","twin-worker.exe","orders-reader.wasm","extend-reader.wasm"]
    parts={n:sha(pair/n) for n in names}
    required=dict(parts)
    for line in (q.source/"examples/INDEX.sha256").read_text(encoding="utf8").splitlines():
        value,name=line.split("  ",1)
        require(name.startswith("examples/") and name not in required and sha(q.source/name)==value,"Invalid sample")
        required[name]=value
    require({n:h for n,(_,h) in files.items()}==required and
            digest("".join(n+h for n,h in required.items()).encode())==pair.name,"Unexpected package identity")
    report("PACKAGE",id=pair.name,components=parts,files=len(files))
    return pair,parts,files


def paired_actions(context):
    targets=executables("action-build",[*OFFLINE,"-p","twin-desktop","--bin","NetworkTwin",
                                  "--features","paired-actions"],context)
    require(len(targets)==1,"Expected a unique desktop test harness")
    source,=targets.keys()
    where=fresh(q.trial/"paired")
    harness=where/"actions.exe"
    shutil.copyfile(source,harness)
    for key,name in (("TWIN_WORKER_PIN","twin-worker.exe"),("TWIN_MODULE_PIN","orders-reader.wasm"),
                     ("TWIN_EXTEND_PIN","extend-reader.wasm")):
        shutil.copyfile(Path(context["TWIN_PAIR"])/name,where/name)
        require(sha(where/name)==context[key],"Staging mismatch")
    planned=listed(harness,context)
    check_names("paired",[("NetworkTwin",planned)])
    actions={n.split("::")[-1] for n in planned if n.startswith("extend::actions::")}
    require(actions==ACTIONS,"Paired desktop actions missing")
    text=execute("action-tests",[harness,"--test-threads=1"],cwd=where,extra=context,timeout=480)
    actual=re.findall(r"^test (\S+) \.\.\. ok$",text,re.M)
    require(Counter(planned)==Counter(actual) and sha(source)==sha(harness) and
            f"test result: ok. {len(planned)} passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;" in text,
            "Paired suite incomplete")
    report("ACTIONS",sha256=sha(harness),count=len(actual),actions=sorted(actions),passed=actual)


def main(lane):
    requested = prepare(lane)
    if requested == "r4-baseline":
        import r4_baseline
        return r4_baseline.diagnose(q, OFFLINE)
    if requested == "reproduce":
        from pre_fix import reproduce
        return reproduce(package, OFFLINE, REPLAY)
    issues=[]
    def gate(label,fn):
        prior=len(issues)
        try:
            result=fn()
            require(prior==len(issues),"One or more dependent checks failed")
        except Exception as exc:
            report("ISSUE",gate=label,reason=str(exc)[:350])
            issues.append(label)
        else:
            report("PASS",gate=label)
            return result
        return None
    if lane=="portable":
        args=[v for p in PORTABLE for v in ("-p",p)]
        gate("format",lambda: command("format","cargo","fmt","--all","--","--check"))
        gate("portable-lint",lambda: command("portable-lint","cargo","clippy",*OFFLINE,*args,"--lib","--","-D","warnings"))
        gate("portable-tests",lambda: cargo_tests("portable-tests",[*OFFLINE,*args,"--lib"]))
    else:
        gate("replay-format",lambda: command("replay-format","cargo","fmt",*REPLAY,"--all","--","--check"))
        gate("replay-lint",lambda: command("replay-lint","cargo","clippy",*REPLAY,*OFFLINE,"--release","--all-targets","--","-D","warnings"))
        gate("replay-release",lambda: cargo_tests("replay-release",[*REPLAY,*OFFLINE,"--release"]))
        gate("scale-release",lambda: cargo_tests("scale-release",[*OFFLINE,"--release","-p","twin-scale"]))
        def replay_build():
            command("replay-build","cargo","build",*REPLAY,*OFFLINE,"--release")
            exe=q.target/"release"/"TwinReplay.exe"
            require(exe.is_file() and exe.resolve(strict=True)==exe,"No release executable")
            report("REPLAY_BINARY",sha256=sha(exe))
            return exe
        replay=gate("replay-build",replay_build)
        if replay is not None:
            from transfer_check import exercise_roles
            # The executable belongs to the new tree. The other inputs pin the
            # separate old producer used to create actual upgrade fixtures.
            gate("release-transfer",lambda: exercise_roles(replay,commit=HEAD,tree=TREE,inventory=SOURCE,
                                                            lock=LOCK,replay_lock=REPLAY_LOCK,gate=gate))
        gate("lint",lambda: execute("lint",["cargo","run",*OFFLINE,"-p","xtask","--","lint"],timeout=2400))
        first=gate("ordinary",lambda: package(execute("ordinary",["cargo","run",*OFFLINE,"-p","xtask","--","build"],timeout=3600)))
        if first:
            pair,components,files=first
            q.binary=pair/"twin.exe"
            env=dict(TWIN_PAIR=str(pair),TWIN_WORKER_PIN=components["twin-worker.exe"],
                     TWIN_MODULE_PIN=components["orders-reader.wasm"],TWIN_EXTEND_PIN=components["extend-reader.wasm"])
            def root_tests():
                text=cargo_tests("workspace",[*OFFLINE,"--workspace","--features","twin-cli/paired-tests"],env,True)
                require(package(text)==first,"Tested a different package")
            gate("workspace",root_tests)
            gate("paired",lambda: paired_actions(env))
            def repack():
                again=package(execute("repeat",["cargo","run",*OFFLINE,"-p","xtask","--","build"],timeout=1800))
                require(again==first,"Package membership or bytes changed on repeat")
            gate("repeat-build",repack)
            def archive():
                details=desktop.check_archive(pair,files,q.trial/"delivery.zip",fresh(q.trial/"reopened"))
                report("RESTORE",**details)
                return q.trial/"reopened"
            restored=gate("transfer",archive)
            gate("worker",q.check_worker)
            gate("zones",q.clock_replay)
            gate("field",lambda: q.field_workload(pair))
            exercise(pair,restored,gate)
            require(desktop.inspect_tree(pair)==files,"The staged package changed during review")
    q.verify_sources("after")
    report("FINISH",lane=lane,issues=issues,source=q.spec["head"])
    require(not issues,"Some application gates did not pass")


if __name__=="__main__":
    main(sys.argv[1])
