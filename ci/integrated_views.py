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


def check_pointer(rows):
    def event(tag):
        values=[(i,v)for i,v in enumerate(rows)if v["status"]==tag]
        require(len(values)==1,"Expected exactly one "+tag)
        return values[0]
    i,target=event("pointer-ready")
    j,press=event("pointer")
    k,cycle=event("lifecycle")
    end,restore=event("pointer-restore")
    labels=[(n,v["text"])for n,v in enumerate(rows)if v["status"]=="label"]
    require([name for _,name in labels]==["S4 / EXTEND","S4 / EXTEND","S5 / SCALE"]
            and labels[1][0]<i<j<labels[2][0]<k<end and restore["ok"] is True
            and not any(v["status"]=="lifecycle-error"for v in rows),
            "Wrong maximize or launch sequence")
    require(all(target[x] is True for x in ("maximized","stable","owned","button")) and
            target["target"]==cycle["route"]=="S5 Scale" and target["before"]==dict(extend=True,scale=False)
            and cycle["after"]==dict(extend=False,scale=True) and cycle["minimized"] is True,
            "S4 to S5 transition not established")
    left,top,width,height=target["rect"]
    x,y=target["point"]
    require(width>=15 and height>=10 and x==round(left+width/2) and y==round(top+height/2)
            and press["method"]=="SendInput" and press["sent"]==2,"Unconfirmed mouse activation")
    frames=[cycle["first"],cycle["resized"],target["surface"],cycle["frame"]]
    require(all(re.fullmatch(r"\d+x\d+/\d+x\d+/\d+/[0-9a-f]{64}",s) and int(s.split("/")[2])>=32
                for s in frames),"Missing lifecycle surface")
    sizes=[s.split("/")[0]for s in frames]
    require(sizes[0]==sizes[2]==sizes[3] and sizes[1]!=sizes[0] and len(set((frames[0],frames[1],frames[3])))==3
            and frames[3]!=frames[2],"Unconfirmed frame change after resize and navigation")
    placement=[(n,v) for n,v in enumerate(rows) if v["status"]=="placement"]
    require([v["step"]for _,v in placement]==["initial","minimize","restore","normal","resize","maximize"]
            and placement[0][0]<labels[0][0]<placement[1][0] and
            placement[4][0]<labels[1][0]<placement[5][0]<i,"Missing state transition")
    states=[v for _,v in placement]
    restored=states[2]["zoomed"]
    require([v["command"] for v in states]==[0,6,9,int(restored),0,3] and
            [v["placement"] for v in states]==[3,2,3 if restored else 1,1,1,3] and
            all(v["posted"] and v["stable"]>=2 and v["iconic"]==(n==1) and
                (n==1 or v["visible"] and v["zoomed"]==(v["placement"]==3)) and
                (n in (1,2) or v["foreground"]) for n,v in enumerate(states)),
            "Unconfirmed window placement or foreground")
    require(states[0]["client"]==states[5]["client"]==sizes[0] and states[3]["client"]!=states[4]["client"]==sizes[1] and
            target["hit"]=="target","Interaction outside verified surface")


def observe(suite,folder,libs=None,case=None):
    mode=suite if suite in ("stock","plain-copy") else ("software" if libs else "native")
    require((libs is not None)==(mode=="software"),"Invalid renderer selection")
    dest=q.trial/("software" if mode=="plain-copy" else mode)
    tag="native-"+suite if mode=="native" else suite
    require(dest.resolve(strict=True)==dest and dest.is_dir(),"Unexpected view directory")
    child={k:v for k,v in q.environment.items() if k not in ("RUSTC_WRAPPER","NTW_GNU_DLLTOOL")}
    child.update({k:os.environ[k] for k in ("GITHUB_REPOSITORY_ID","RUNNER_ENVIRONMENT","RUNNER_OS","GITHUB_JOB")})
    child.update(NTW_APP_ROOT=str(folder), NTW_QA_ROOT=str(dest), NTW_STAGE=q.stage, NTW_SUITE=suite,
                 NTW_MODE=mode, NTW_UI_JOB=os.environ["GITHUB_RUN_ID"])
    if case:
        child["NTW_REVIEW_ID"]=case["identity"]
    if libs:
        child.update(GALLIUM_DRIVER="llvmpipe",LP_NUM_THREADS="2",MESA_SHADER_CACHE_DISABLE="true")
        child["PATH"]=str(libs)+os.pathsep+child["PATH"]
    script=q.control/"ci"/"integrated_ui.ps1"
    shell=Path(os.environ["SystemRoot"])/"System32/WindowsPowerShell/v1.0/powershell.exe"
    proc=subprocess.run([shell,"-NoLogo","-NoProfile","-NonInteractive","-MTA","-File",script],
                        stdin=subprocess.DEVNULL,env=child,cwd=dest,capture_output=True,timeout=360)
    rows=[json.loads(s[5:]) for s in q.decode(proc.stdout).splitlines() if s.startswith("VIEW ")]
    for item in rows:
        report("WINDOW",journey=tag,observation=item)
    if proc.returncode:
        where=re.search(r"integrated_ui\.ps1:(\d+)",q.decode(proc.stderr),re.I)
        report("OBSERVER_ERROR",journey=tag,exit=proc.returncode,stderr_sha256=digest(proc.stderr),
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
    switches={"compare":"--compare","population":"--compare","explain":"--explain","warehouse":"--explain",
              "scale":"--scale","save":"--scale","open":"--scale","room":"--scale","timing":"--native-vsync"}
    arguments=(("--glow " if libs else "")+switches.get(suite,"")).strip()
    require(len(select("arguments"))==1 and select("arguments")[0]["arguments"]==arguments,"Wrong arguments")
    marker=select("presentation")
    require(len(marker)==1 and len(marker[0]["selected"])==1 and not marker[0]["retried"],"Renderer selection unresolved")
    backend=marker[0]["selected"][0]
    if libs:
        require(backend=="glow","GL control selected a different backend")
        require({v["name"].lower():v["sha"] for v in frame["renderer"] if v["location"]}==
                {key:sha(libs/key) for key in DLLS},"Unexpected active renderer")
    else:
        require(backend in ("dx12-cpu","dx12-hardware","dx12-other") and
                {"d3d12.dll","dxgi.dll"}<=set(frame["graphics"]) and not any(v["location"] for v in frame["renderer"]),
                "Windows startup did not use the native D3D12 path")
    report("PRESENTED",journey=tag,backend=backend,desktop=start[0]["desktop"],args=arguments)
    frames=[v["frame"] for v in rows if "frame" in v]
    require(frames and all(re.fullmatch(r"\d+x\d+/\d+x\d+/\d+/[0-9a-f]{64}",s)
                           and int(s.split("/")[2])>=32 for s in frames),"Missing or empty frame")
    if suite in ("stock","plain-copy"):
        require([v["text"] for v in select("label")]==["S4 / EXTEND"],"No stock landing page")
        return
    require(len(select("finished"))==1 and select("finished")[0]["foreground"],"Incomplete window review")
    if suite=="timing":
        check_pointer(rows)
        lifecycle=select("lifecycle")
        require(len(lifecycle)==1 and lifecycle[0]["minimized"] and lifecycle[0]["route"]=="S5 Scale"
                and len(set(frames))>=3,"Surface lifecycle incomplete")
        report("RESUME",backend=backend,views=len(set(frames)),route="S5 Scale")
        return
    if case:
        records=select("decision")
        fragment=("Input "+case["identity"][:12]) if suite=="policy" else case["identity"][:16]
        require(len(records)==1 and records[0]["bound"] and records[0]["identity"]==fragment and
                records[0]["verdict"].lower()==case["decision"] and len(select("native-dialog"))==1
                and len(select("file-check"))==1 and select("file-check")[0]["ok"],
                "Desktop and reopened decision do not agree")
        report("DECISION_VIEW",family=suite,index=case["index"],input=case["input"],identity=case["identity"],
               cli=case["decision"],display=records[0]["verdict"],output=case["digest"],backend=backend)
        return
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
        cli=q.json_run("record-"+tag,*args,cwd=dest)
        require(len(select("record"))==1 and {cli["digest"],cli["source"]}<=set(select("record")[0]["digests"]),
                "Displayed input or report identity missing or different from CLI")
    if suite=="room":
        require(len(select("room"))==1 and len(select("room")[0]["ids"])==1,"Missing session identity")
        name=select("room")[0]["ids"][0]
        require(re.fullmatch(r"review-[0-9]{13}",name),"Unexpected synthetic session")
        data=q.json_run("desktop-"+tag,"scale","room","status",name,cwd=dest)
        require(data["name"]==name and data["flow"]=="lost-ack" and data["cursor"]==2 and data["total"]==19
                and data["revision"]==select("room")[0]["revision"],
                "Displayed session changed on process exit")
        report("VIEW_ROOM",mode=mode,cursor=data["cursor"],total=data["total"],revision=data["revision"])
    invalid=[r["requested"] for r in steps if r["missing"] or min(r["edge"][:2])<1]
    report("VIEW_CHECK",suite=tag,steps=len(steps),distinct_frames=len(set(frames)),
           missing_labels=sum(len(r["missing"]) for r in steps),invalid=invalid)
    require(not invalid,"Focus indication or accessible label missing")


def journeys(stage,libs,sealed,gate):
    mode="software" if libs else "native"
    label="desktop-" if libs else "native-"
    dest=q.trial/mode
    for suite in ("routes","compare","explain","scale","room","save"):
        gate(label+suite,lambda: observe(suite,stage,libs))
    def compare_files():
        for name in ("input.json","report.json"):
            require((dest/name).is_file() and (dest/name).resolve(strict=True)==dest/name,"No desktop "+name)
        args=["scale","study","team"]
        baseline=q.json_run(label+"view-default",*args,"--case","lost-ack",cwd=dest)
        replay=q.json_run(label+"view-files",*args,"--input","input.json","--verify","report.json",cwd=dest)
        require(baseline==replay==json.loads((dest/"report.json").read_bytes()) and
                sha(dest/"input.json")==replay["source"],"Desktop export and CLI disagree")
        report("VIEW_FILES",mode=mode,input=sha(dest/"input.json"),report=sha(dest/"report.json"),review=replay["digest"])
    gate(label+"to-cli",compare_files)
    before=q.inventory(dest)
    gate(label+"open",lambda: observe("open",stage,libs))
    require(q.inventory(dest)==before and q.inventory(stage)==sealed,"Reading modified the review or package")


def windows_views(pair,gate,cases):
    fresh(q.trial/"stock")
    gate("display-measurement",host_graphics)
    gate("desktop-stock",lambda: observe("stock",pair))
    fresh(q.trial/"software")
    staged=plain_copy(pair)
    gate("desktop-plain-copy",lambda: observe("plain-copy",staged))
    dest=fresh(q.trial/"native")
    gate("native-timing",lambda:observe("timing",pair))
    gate("native-journeys",lambda:journeys(pair,None,q.inventory(pair),gate))
    def compare_saved(family):
        case=cases[family]
        require(case is not None,"Prior CLI evidence missing")
        output=dest/family
        shutil.copytree(case["folder"],output)
        before=q.inventory(case["folder"])
        require(q.inventory(output)==before,"Changed saved files")
        observe(family,pair,case=case)
        require(q.inventory(output)==before,"Desktop changed the opened review")
    for family in ("warehouse","population","policy"):
        gate("native-"+family,lambda:compare_saved(family))
    copy=gate("view-renderer",lambda:copy_for_view(pair,staged))
    if copy is None:
        raise RuntimeError("Software views were blocked by provisioning")
    stage,libs,sealed=copy
    gate("gl-journeys",lambda:journeys(stage,libs,sealed,gate))
