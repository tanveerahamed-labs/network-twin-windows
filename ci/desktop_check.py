"""Measure an ordinary frozen Windows application. Run only in an isolated hosted job."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import qualify as q
import stable_imports
import graphics


def build():
    q.initialize(("ui",))
    q.set_build_time()
    stable_imports.apply(q)
    pins = q.build_inputs()
    q.warm(pins, "ordinary")
    folder, parts = q.package(q.xtask("build","build"),"ordinary")
    q.verify_marker(parts, pins)
    reference=json.loads((q.control/"ci"/"distribution-pins.json").read_bytes())["stages"][q.stage]
    q.require(reference["commit"]==q.spec["head"] and reference["cli"]==parts["twin.exe"]
              and reference["desktop"]==parts["NetworkTwin.exe"] and reference["pair"]==folder.name,
              "Frozen distribution mismatch")
    q.report("FROZEN", stage=q.stage, commit=q.spec["head"], pair=folder.name,
             desktop=parts["NetworkTwin.exe"], files=reference["files"])
    return folder


def software_copy(folder):
    libs=graphics.provision(q.root)
    identities={f.name:q.sha(f) for f in sorted(libs.iterdir())}
    q.require(q.digest(json.dumps(identities,sort_keys=True).encode())==
              "7105d14e37c3fffbb4898196259c6a715893732ce5a9780592f9e8037c5d3590",
              "Unexpected renderer manifest")
    stage=q.root/"software"/folder.name
    shutil.copytree(folder, stage)
    q.require(q.inventory(stage)==q.inventory(folder),"Support copy differs")
    for name in ("opengl32.dll","libgallium_wgl.dll"):
        q.require(not (stage/name).exists(),"Unexpected renderer in sealed package")
        shutil.copyfile(libs/name,stage/name)
        q.require(q.sha(libs/name)==q.sha(stage/name),"Runtime changed")
    q.report("SOFTWARE",stage=q.stage,extras=2,original_files=len(q.inventory(folder)),
             desktop=q.sha(stage/"NetworkTwin.exe"),opengl=q.sha(stage/"opengl32.dll"))
    return stage


def observe(folder,mode,keyboard=False,dialog=None,expected=None,repeat_view=False):
    if repeat_view:
        dest=q.trial/mode
        q.require(os.environ["GITHUB_JOB"]=="rows" and q.stage=="S1" and mode=="software"
                  and keyboard and dialog is None and dest.resolve(strict=True)==dest and
                  not any(dest.iterdir()),"Not an empty repeat observation")
    elif dialog is None:
        dest=q.fresh(q.trial/mode)
    else:
        q.require(dialog in ("save","reopen","handoff","import","out-of-scope","wrong-output","study","stage-save","stage-open")and not keyboard and mode=="software",
                  "Unknown file exercise")
        dest=q.trial/mode
        q.require(dest.resolve(strict=True)==dest and dest.is_dir(),"Unexpected location")
    child={k:v for k,v in q.environment.items() if k not in ("RUSTC_WRAPPER","NTW_GNU_DLLTOOL")}
    child.update({k:os.environ[k] for k in ("GITHUB_REPOSITORY_ID","RUNNER_ENVIRONMENT","RUNNER_OS")})
    child.update(NTW_APP_ROOT=str(folder), NTW_QA_ROOT=str(dest), NTW_STAGE=q.stage,
                 NTW_MODE=mode, NTW_UI_JOB=os.environ["GITHUB_RUN_ID"])
    if dialog is not None:
        child.update(NTW_SUITE=dialog,NTW_INPUT_LABEL=expected or '')
    if keyboard:
        child["NTW_SUITE"]="keyboard"
    if mode=="software":
        child.update(GALLIUM_DRIVER="llvmpipe",LP_NUM_THREADS="2",MESA_SHADER_CACHE_DISABLE="true")
        child["PATH"]=str(q.root/"mesa")+os.pathsep+child["PATH"]
    shell=Path(os.environ["SystemRoot"])/"System32"/"WindowsPowerShell"/"v1.0"/"powershell.exe"
    r=subprocess.run([shell,"-NoLogo","-NoProfile","-NonInteractive","-MTA",
                      "-File",str(q.control/"ci"/"desktop_observe.ps1")],
                     cwd=dest,env=child,stdin=subprocess.DEVNULL,capture_output=True,timeout=300 if keyboard or dialog=="study" else 110)
    if r.returncode:
        q.report("FAILURE",code=r.returncode,error=q.decode(r.stderr)[:520])
    q.require(r.returncode==0,"Application inspector failed")
    rows=[json.loads(line[5:]) for line in q.decode(r.stdout).splitlines() if line.startswith("VIEW ")]
    q.require(rows, "No desktop observations")
    for item in rows:
        channel="STUDY" if dialog=="study" else "SCREEN"
        if dialog in ("stage-save","stage-open") and q.stage=="S4" and os.environ.get("GITHUB_JOB")=="qualify":
            channel="REVIEW_WINDOW"
        q.report(channel,**item)
    return rows


def main():
    folder=build()
    before=q.inventory(folder)
    native=observe(folder,"stock")
    copy=software_copy(folder)
    sealed=q.inventory(copy)
    rows=observe(copy,"software")
    q.require(sealed==q.inventory(copy),"Software test modified package")
    q.require(before==q.inventory(folder),"Desktop changed its package")
    q.verify_sources("after")
    q.report("VERDICT",stage=q.stage,mode="observation",observations=len(rows),stock=native[-1]["status"],status=rows[-1]["status"])


if __name__=="__main__":
    main()
