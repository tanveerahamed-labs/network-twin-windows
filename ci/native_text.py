"""Isolated native edit test. Uses the original S1 compiler and two already locked crates."""
from pathlib import Path
import json
import os
import shutil
import subprocess
import sys
import tomllib

sys.path.insert(0,str(Path(__file__).resolve().parent))
import qualify as q

def run():
    q.initialize(("native-text",))
    q.require(q.stage=="S1" and q.spec["head"]=="49d8a90af8f4654b74fd11426a3ea13f832ff38f" and
              q.compiler_sha=="367c3e35a480e00fb9110b175995a2aa4a23693ae71d268bf740debb5eefbab8" and
              q.environment["CARGO_NET_OFFLINE"]=="true","Unknown source or compiler")
    work=q.fresh(q.trial/"native-text-fixture")
    q.fresh(work/"src")
    for name,out in [("native_edit.rs","src/lib.rs"),("native_text.rs","src/main.rs")]:
        source=q.control/"ci"/name
        shutil.copyfile(source,work/out)
        q.require(q.sha(source)==q.sha(work/out),"Probe differs")
    (work/"Cargo.toml").write_bytes(b'''[package]
name="native-text-fixture"
version="0.0.0"
publish=false
edition="2024"
[dependencies]
windows-sys={ version="=0.61.2",features=["Win32_Foundation","Win32_Graphics_Gdi","Win32_UI_Controls","Win32_UI_WindowsAndMessaging","Win32_UI_Input_KeyboardAndMouse"] }
[workspace]
''')
    identity=q.inventory(work)
    q.command("resolve-frozen","cargo","generate-lockfile","--offline",cwd=work)
    pinned={(item['name'],item['version']):item["checksum"]for item in
            tomllib.loads((q.source/"Cargo.lock").read_text(encoding="utf8"))['package'] if "checksum"in item}
    entries=tomllib.loads((work/"Cargo.lock").read_text(encoding="utf8"))['package']
    selected={(p['name'],p['version']):p.get("checksum")for p in entries if p["name"]!="native-text-fixture"}
    q.require(len(entries)==3 and set(selected)=={("windows-sys","0.61.2"),("windows-link","0.2.1")}
              and all(pinned[name]==checksum for name,checksum in selected.items()),"New dependency forbidden")
    q.report("TEXT_INPUTS",sources=identity,locked=sorted(selected.values()),compiler=q.compiler_sha)
    q.command("style","cargo","fmt","--all","--","--check",cwd=work)
    q.command("lint","cargo","clippy","--offline","--locked","--all-targets","--","-D","warnings",cwd=work)
    q.command("build","cargo","build","--offline","--locked",cwd=work)
    exe=q.target/"debug"/"native-text-fixture.exe"
    keys=("GITHUB_REPOSITORY_ID","RUNNER_ENVIRONMENT","RUNNER_OS","GITHUB_EVENT_NAME")
    env={**q.environment,**{k:os.environ[k]for k in keys}}
    outputs=[]
    for index in range(2):
        result=subprocess.run([exe],cwd=work,env=env,stdin=subprocess.DEVNULL,capture_output=True,timeout=60)
        rows=[json.loads(line[7:])for line in q.decode(result.stdout).splitlines()if line.startswith("NATIVE ")]
        q.report("NATIVE_TEXT",attempt=index+1,exit=result.returncode,observations=rows,
                 error=q.decode(result.stderr)[:460],exe=q.sha(exe))
        outputs.append((result.returncode,rows))
    q.verify_sources("after")
    for path,sha in identity.items():
        q.require(q.sha(work/path)==sha,"Fixture source changed")
    q.require(outputs[0]==outputs[1] and outputs[0][0]==0,"Different or failed native text checks")
    rows=outputs[0][1]
    q.require([r["phase"]for r in rows]==["initial","after-edits","recreated","literal-view","directional-view",
              "english-left","english-right","arabic-left","arabic-right","address-left","address-right","english-caret",
              "arabic-caret","address-caret","complete"],"Missing edit phase")
    for r in rows[:5]:
        for name in ["arabic","latin"]:
            xy=r[name]
            q.require(len(xy)==len(set(xy))==4 and xy==sorted(xy,reverse=name=="arabic")and min(xy)>=0,
                      "Invalid positions")
    raw,view=rows[3:5]
    for row in [raw,view]:
        pts=row["address"]
        anchors=row["anchors"]
        q.require(len(anchors)==len(set(anchors))==4 and row["anchors_ordered"]==(anchors==sorted(anchors)),
                  "Missing boundary check")
        q.require(len(pts)==39 and min(pts)>=0 and max(pts)<885 and row["continuous"]==
                  (all(0<y-x<=19 for x,y in zip(pts,pts[1:])) and max(row["arabic"])<pts[0]),"Missing address highlights")
    q.require(all(d["digits"]==raw["anchors"] for d in rows[:3]),"Literal boundary changed")
    q.report("TEXT_BOUNDARY",literal_anchors_pass=raw["anchors_ordered"],literal_rendered_pass=raw["continuous"],
             marked_anchors_pass=view["anchors_ordered"],marked_rendered_pass=view["continuous"])
    q.require(view["continuous"] and view["anchors_ordered"],"Directional view failed")
    for r in rows[5:14]:
        a,b,c=r["x"]
        q.require(a==c and a!=b and r["correct"]==((a>b)==r["left"])and
                  abs(r["before"]-r["after"])==1,"Caret movement mismatch")
        if r["phase"].endswith("-caret"):
            q.require(not r["swapped"],"Plain edit input was remapped")
        else:
            q.require(r["correct"] and r["left"]==r["phase"].endswith("-left")
                      and r["swapped"]==r["phase"].startswith("arabic-"),"Visual policy failed")
    q.report("TEXT_CARET",plain_failures=[r["phase"]for r in rows[11:14]if not r["correct"]],
             visual_failures=[r["phase"]for r in rows[5:11]if not r["correct"]])
    q.require(rows[-1]["units"]==59 and rows[-1]["unchanged"],"Logical value changed")
    q.report("TEXT_RESULT",scope="directional EDIT view only",processes=2,passes=2,
             checkpoints=len(rows),desktop_linked=False)

if __name__=="__main__":
    run()
