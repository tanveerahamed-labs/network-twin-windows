"""Measure an ordinary frozen Windows application. Run only in an isolated hosted job."""
import json
import os
from pathlib import Path
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import qualify as q
import stable_imports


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


def observe(folder,mode):
    dest=q.fresh(q.trial/mode)
    child={k:v for k,v in q.environment.items() if k not in ("RUSTC_WRAPPER","NTW_GNU_DLLTOOL")}
    child.update({k:os.environ[k] for k in ("GITHUB_REPOSITORY_ID","RUNNER_ENVIRONMENT","RUNNER_OS")})
    child.update(NTW_APP_ROOT=str(folder), NTW_QA_ROOT=str(dest), NTW_STAGE=q.stage,
                 NTW_MODE=mode, NTW_UI_JOB=os.environ["GITHUB_RUN_ID"])
    shell=Path(os.environ["SystemRoot"])/"System32"/"WindowsPowerShell"/"v1.0"/"powershell.exe"
    r=subprocess.run([shell,"-NoLogo","-NoProfile","-NonInteractive","-MTA",
                      "-File",str(q.control/"ci"/"desktop_observe.ps1")],
                     cwd=dest,env=child,stdin=subprocess.DEVNULL,capture_output=True,timeout=110)
    if r.returncode:
        q.report("FAILURE",code=r.returncode,error=q.decode(r.stderr)[:520])
    q.require(r.returncode==0,"Application inspector failed")
    rows=[json.loads(line[5:]) for line in q.decode(r.stdout).splitlines() if line.startswith("VIEW ")]
    q.require(rows, "No desktop observations")
    for item in rows:
        q.report("SCREEN",**item)
    return rows


def main():
    folder=build()
    before=q.inventory(folder)
    rows=observe(folder,"stock")
    q.require(before==q.inventory(folder),"Desktop changed its package")
    q.verify_sources("after")
    q.report("VERDICT",stage=q.stage,mode="observation",observations=len(rows),status=rows[-1]["status"])


if __name__=="__main__":
    main()
