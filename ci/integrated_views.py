"""Window, file and cross-reader checks on the ephemeral Windows runner."""
import json
import os
from pathlib import Path
import re
import shutil
import subprocess

import graphics
import qualify as q
from qualify import digest, fresh, report, require, sha

RENDERER = "7105d14e37c3fffbb4898196259c6a715893732ce5a9780592f9e8037c5d3590"
DLLS = ("opengl32.dll","libgallium_wgl.dll")
PLAN = {
    "routes": [("S4",s) for s in ("Incident review","Recovery clock","Inventory cuts","Reader profiles",
               "Operation receipts","Service evidence","Signal history","Coverage priorities",
               "Cloud and receivers","Minimal replay","Client journeys")]
              +[("route","S5 Scale"),("route","S4 Extend"),("route","S3 Compare")],
    "explain": [("S2",s) for s in ("Translation path","Compare policies","Restore policy","Decision strategy",
                "Orders incident","Request timeline","Connection reuse","Joint capacity","Service delivery",
                "Work order","Flow forecast")]+[("route","S1 Evidence"),("route","S2 Explain")],
    "compare": [("S3",s) for s in ("Cohort comparison","Saved questions","Inventory and intent","Port moves",
                "Shared resources","Transitions","Decision strategy","Waves and recovery","Service history",
                "Incident history","Guided investigation","Recipient ledger","Change review")]+[("route","S2 Explain")],
    "scale": [("S5",s) for s in ("Shared procedures","Child transfers","Retention","Capacity planning",
              "Intake & recovery","Query deadlines","Bulk progress","Successor proof","Publication & recovery")]
             +[("record","Record"),("route","S4 Extend")],
    "room": [("session",s) for s in ("Live session","Create session","Advance one step","Refresh","Return to review")],
    "save": [],
    "open": [("before-open","Bulk progress"),("record","Record")],
}


def host_graphics():
    # Measure the default context in another process, on the same disposable VM.
    child={k:v for k,v in q.environment.items() if k not in ("RUSTC_WRAPPER","NTW_GNU_DLLTOOL")}
    child.update({k:os.environ[k] for k in (
        "GITHUB_ACTIONS","GITHUB_ACTOR","GITHUB_ACTOR_ID","GITHUB_TRIGGERING_ACTOR",
        "GITHUB_REPOSITORY","GITHUB_REPOSITORY_ID","GITHUB_RUN_ID","GITHUB_RUN_ATTEMPT",
        "GITHUB_EVENT_NAME","GITHUB_EVENT_PATH","GITHUB_REF","GITHUB_SHA",
        "RUNNER_ENVIRONMENT","RUNNER_ARCH","RUNNER_OS")})
    shell=Path(os.environ["SystemRoot"])/"System32/WindowsPowerShell/v1.0/powershell.exe"
    p=subprocess.run([shell,"-NoLogo","-NoProfile","-NonInteractive","-STA",
                      "-File",q.control/"ci/desktop_probe.ps1"],cwd=q.trial,env=child,
                     stdin=subprocess.DEVNULL,capture_output=True,timeout=80)
    marker="NT DESKPROBE "
    values=[json.loads(s[len(marker):]) for s in q.decode(p.stdout).splitlines() if s.startswith(marker)]
    require(p.returncode==0 and len(values)==1,"Missing stock graphics probe")
    item=values[0]
    report("DISPLAY",gl_observed=bool(item["opengl"] and item["opengl"]!="unavailable"),
           **{k:item[k] for k in ("interactive","session","width","height","remote",
                                  "painted","opengl","renderer","failure","issue")})
    require(item["interactive"] and item["painted"] and item["session"]>0
            and not item["failure"],"Default display measurement incomplete")


def plain_copy(pair):
    stage=q.root/"software"/pair.name
    shutil.copytree(pair,stage)
    require(q.inventory(stage)==q.inventory(pair),"Ordinary copy changed")
    return stage


def copy_for_view(pair,stage):
    # Hold the app bytes, path and working directory fixed for the before/after launches.
    expected=q.inventory(pair)
    require(q.inventory(stage)==expected,"Unmodified copy changed before renderer setup")
    libs=graphics.provision(Path("C:/ntw-"+os.environ["GITHUB_RUN_ID"]))
    manifest={f.name:sha(f) for f in sorted(libs.iterdir())}
    require(digest(json.dumps(manifest,sort_keys=True).encode())==RENDERER,"Unexpected renderer")
    for name in DLLS:
        require(name not in expected,"Renderer in ordinary package")
        shutil.copyfile(libs/name,stage/name)
        expected[name]=manifest[name]
    require(q.inventory(stage)==expected,"Test copy changed")
    report("VIEW_COPY",pair=pair.name,desktop=expected["NetworkTwin.exe"],extras=list(DLLS))
    return stage,libs,expected


def observe(suite,folder,libs=None):
    mode=suite if suite in ("stock","plain-copy") else "software"
    require((libs is not None)==(mode=="software"),"Invalid renderer selection")
    dest=q.trial/("stock" if mode=="stock" else "software")
    require(dest.resolve(strict=True)==dest and dest.is_dir(),"Unexpected view directory")
    child={k:v for k,v in q.environment.items() if k not in ("RUSTC_WRAPPER","NTW_GNU_DLLTOOL")}
    child.update({k:os.environ[k] for k in ("GITHUB_REPOSITORY_ID","RUNNER_ENVIRONMENT","RUNNER_OS","GITHUB_JOB")})
    child.update(NTW_APP_ROOT=str(folder), NTW_QA_ROOT=str(dest), NTW_STAGE=q.stage, NTW_SUITE=suite,
                 NTW_MODE=mode, NTW_UI_JOB=os.environ["GITHUB_RUN_ID"])
    if libs:
        child.update(GALLIUM_DRIVER="llvmpipe",LP_NUM_THREADS="2",MESA_SHADER_CACHE_DISABLE="true")
        child["PATH"]=str(libs)+os.pathsep+child["PATH"]
    script=q.control/"ci"/"integrated_ui.ps1"
    shell=Path(os.environ["SystemRoot"])/"System32/WindowsPowerShell/v1.0/powershell.exe"
    proc=subprocess.run([shell,"-NoLogo","-NoProfile","-NonInteractive","-MTA","-File",script],
                        stdin=subprocess.DEVNULL,env=child,cwd=dest,capture_output=True,timeout=360)
    rows=[json.loads(s[5:]) for s in q.decode(proc.stdout).splitlines() if s.startswith("VIEW ")]
    for item in rows:
        report("WINDOW",journey=suite,observation=item)
    if proc.returncode:
        where=re.search(r"integrated_ui\.ps1:(\d+)",q.decode(proc.stderr),re.I)
        report("OBSERVER_ERROR",journey=suite,exit=proc.returncode,stderr_sha256=digest(proc.stderr),
               script_line=int(where[1]) if where else None)
    def select(status):
        return [v for v in rows if v["status"]==status]
    start=select("startup")
    require(len(start)==1 and start[0]["desktop"]==sha(folder/"NetworkTwin.exe")
            and start[0]["mode"]==mode and sorted(start[0]["bundled"])==sorted(DLLS if libs else []),
            "Startup not bound to the expected desktop and renderer")
    if select("exited"):
        failure=select("exited")[0]
        raise RuntimeError("Exit before window confirmation: "+str(failure["code"])+" / "+
                           failure["detail"]["diagnostic"])
    require(proc.returncode==0 and len(select("window"))==1 and not select("forced-close")
            and len(select("exit"))==1 and select("exit")[0]["code"]==0,"Incomplete desktop process")
    frame=select("window")[0]
    require(frame["active"] and frame["winTitle"]=="Network Twin" and frame["session"]>0,"Window not active")
    frames=[v["frame"] for v in rows if "frame" in v]
    require(frames and all(re.fullmatch(r"\d+x\d+/\d+x\d+/\d+/[0-9a-f]{64}",s)
                           and int(s.split("/")[2])>=32 for s in frames),"Missing or empty frame")
    if suite in ("stock","plain-copy"):
        require([v["text"] for v in select("label")]==["S4 / EXTEND"],"No stock landing page")
        return
    require({v["name"].lower():v["sha"] for v in frame["renderer"] if v["location"]}==
            {key:sha(libs/key) for key in DLLS},"Unexpected active renderer")
    require(len(select("finished"))==1 and select("finished")[0]["foreground"],"Incomplete window review")
    steps=select("study")
    require([(r["area"],r["requested"]) for r in steps]==PLAN[suite] and all(r["confirmed"] and r["observed"] and
            r["named"]>0 and not r["off"] and r["rect"][2]>0 and r["rect"][3]>0 for r in steps),
            "A required view was absent, inaccessible or not confirmed")
    if suite in ("routes","explain","compare","scale"):
        require(len(set(frames))>=4,"Repeated unchanging desktop")
    if suite in ("save","open"):
        require(len(select("native-dialog"))==len(select("file-check"))==2 and
                all(x["ok"] for x in select("file-check")),"Native file journey incomplete")
    if suite in ("scale","open"):
        args=["scale","study","team"]
        if suite=="scale":
            require("Find a control" in [v["text"] for v in select("label")],"Finder did not open")
            args.extend(["--case","lost-ack"])
        else:
            args.extend(["--input","input.json","--verify","report.json"])
        cli=q.json_run("record-"+suite,*args,cwd=dest)
        require(len(select("record"))==1 and {cli["digest"],cli["source"]}<=set(select("record")[0]["digests"]),
                "Displayed input or report identity missing or different from CLI")
    if suite=="room":
        require(len(select("room"))==1 and len(select("room")[0]["ids"])==1,"Missing session identity")
        name=select("room")[0]["ids"][0]
        require(re.fullmatch(r"review-[0-9]{13}",name),"Unexpected synthetic session")
        data=q.json_run("desktop-room","scale","room","status",name,cwd=dest)
        require(data["name"]==name and data["flow"]=="lost-ack" and data["cursor"]==2 and data["total"]==19
                and data["revision"]==select("room")[0]["revision"],
                "Displayed session changed on process exit")
        report("VIEW_ROOM",cursor=data["cursor"],total=data["total"],revision=data["revision"])
    invalid=[r["requested"] for r in steps if r["missing"] or min(r["edge"][:2])<1]
    report("VIEW_CHECK",suite=suite,steps=len(steps),distinct_frames=len(set(frames)),
           missing_labels=sum(len(r["missing"]) for r in steps),invalid=invalid)
    require(not invalid,"Focus indication or accessible label missing")


def windows_views(pair,gate):
    fresh(q.trial/"stock")
    gate("display-measurement",host_graphics)
    gate("desktop-stock",lambda: observe("stock",pair))
    dest=fresh(q.trial/"software")
    staged=plain_copy(pair)
    gate("desktop-plain-copy",lambda: observe("plain-copy",staged))
    copy=gate("view-renderer",lambda: copy_for_view(pair,staged))
    if copy is None:
        raise RuntimeError("Software views were blocked by provisioning")
    stage,libs,sealed=copy
    for suite in ("routes","compare","explain","scale","room","save"):
        gate("desktop-"+suite,lambda: observe(suite,stage,libs))
    def compare_files():
        for name in ("input.json","report.json"):
            require((dest/name).is_file() and (dest/name).resolve(strict=True)==dest/name,"No desktop "+name)
        args=["scale","study","team"]
        baseline=q.json_run("view-default",*args,"--case","lost-ack",cwd=dest)
        replay=q.json_run("view-files",*args,"--input","input.json","--verify","report.json",cwd=dest)
        require(baseline==replay==json.loads((dest/"report.json").read_bytes()) and
                sha(dest/"input.json")==replay["source"],"Desktop export and CLI disagree")
        report("VIEW_FILES",input=sha(dest/"input.json"),report=sha(dest/"report.json"),review=replay["digest"])
    gate("desktop-to-cli",compare_files)
    before=q.inventory(dest)
    gate("desktop-open",lambda: observe("open",stage,libs))
    require(q.inventory(dest)==before and q.inventory(stage)==sealed,"Reading modified the review or package")
