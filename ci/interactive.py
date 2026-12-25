"""Qualify separately identified desktop-only candidates. Never overwrite a repair ref."""
from pathlib import Path
import json
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import desktop_check as ui
import desktop
import qualify as q
import stable_imports
from ui_criteria import assess


def candidate():
    q.initialize(("interactive",))
    original=dict(q.spec)
    q.set_build_time()
    # Keep the frozen worker and CLI build epoch. The UI has a separate revision and digest.
    pin=json.loads((q.control/"ci"/"interactive-candidates.json").read_bytes())[q.stage]
    q.require(pin["base"]==original["head"] and pin["lock_sha256"]==original["lock_sha256"],
              "Different frozen origin")
    branch="refs/remotes/origin/accessibility/"+q.stage
    q.require(q.command("ui-branch","git","rev-parse",branch,cwd=q.control)==pin["head"],
              "Candidate branch moved")
    q.command("ui-ancestry","git","merge-base","--is-ancestor",pin["base"],pin["head"])
    files=q.command("ui-diff","git","diff","--name-only",pin["base"],pin["head"]).splitlines()
    q.require(files==pin["ui_files"] and all(p.startswith("crates/twin-desktop/src/") and p.endswith(".rs")
              for p in files),"A candidate changed non-UI sources")
    q.require(pin["count"]==original["count"]+9 and len(set(pin["tests"]))==9,"New test set missing")
    q.command("ui-switch","git","-c","core.autocrlf=false","-c","core.longpaths=true",
              "switch","--detach",pin["head"])
    q.spec={**original,**pin}
    q.verify_sources("candidate")
    q.command("ui-format","cargo","fmt","--all","--","--check")
    q.report("CANDIDATE",stage=q.stage,base=pin["base"],commit=pin["head"],tree=pin["tree"],
             files=files,source=pin["source_sha256"],tests=pin["tests"])
    stable_imports.apply(q)
    return original


def main():
    original=candidate()
    inputs=q.build_inputs()
    q.warm(inputs,"ordinary")
    ordinary=q.xtask("build","build")
    pair,parts=q.package(ordinary,"ordinary")
    q.verify_marker(parts,inputs)
    refs=json.loads((q.control/"ci"/"distribution-pins.json").read_bytes())["stages"][q.stage]
    worker=json.loads((q.control/"ci"/"worker-pins.json").read_bytes())["stages"][q.stage]
    readers=json.loads((q.control/"ci"/"reader-pins.json").read_bytes())["stages"][q.stage]
    q.require(original["head"]==refs["commit"] and refs["cli"]==parts["twin.exe"] and
              worker["worker"]==parts["twin-worker.exe"] and readers["reader"]==parts["orders-reader.wasm"]
              and (q.stage!="S4" or readers["extension"]==parts["extend-reader.wasm"]),
              "Non-desktop component changed")
    files=desktop.inspect_tree(pair)
    q.require(len(files)==refs["files"],"Unexpected distribution count")
    original_set={n:t[1]for n,t in files.items()}
    original_set["NetworkTwin.exe"]=refs["desktop"]
    q.require(parts["NetworkTwin.exe"]!=refs["desktop"] and
              q.digest("".join(original_set[p]+"  "+p+"\n" for p in sorted(files)).encode())==refs["manifest"],
              "Only NetworkTwin.exe may change")
    q.report("BINDING",frozen=refs["pair"],pair=pair.name,desktop=parts["NetworkTwin.exe"],
             identical=len(files)-1, compiler=q.compiler_sha)
    issues=[]
    def gate(name,work):
        try:
            work()
        except Exception as exc:
            q.report("ISSUE",gate=name,message=str(exc)[:320])
            issues.append(name)
        else:q.report("PASS",gate=name)

    def exercise():
        copy=ui.software_copy(pair)
        sealed=q.inventory(copy)
        results=ui.observe(copy,"software",keyboard=True)
        q.require(q.inventory(copy)==sealed and desktop.inspect_tree(pair)==files,"UI mutated package")
        tests=assess(results,q.stage,parts["NetworkTwin.exe"])
        for name,value in tests.items():
            q.report("UI_CHECK",name=name,ok=value)
        failed=[k for k,v in tests.items() if not v]
        q.report("ACCESS",stage=q.stage,count=len(tests),failed=failed)
        q.require(not failed,"Unverified interactions: "+", ".join(failed))

    def study_views():
        copy=q.root/"software"/pair.name
        q.require(copy.is_dir() and q.sha(copy/"NetworkTwin.exe")==parts["NetworkTwin.exe"],"Missing approved application")
        sealed=q.inventory(copy)
        rows=ui.observe(copy,"software",dialog="study")
        q.require(q.inventory(copy)==sealed and desktop.inspect_tree(pair)==files,"Study views changed distribution")
        windows=[r for r in rows if r["status"]=="window"]
        q.require(len(windows)==1 and windows[0]["active"] and windows[0]["session"]>0 and
                  {r["name"].lower():r["sha"]for r in windows[0]["renderer"]if r["location"]}==
                  {name:q.sha(copy/name)for name in ("opengl32.dll","libgallium_wgl.dll")},"Invalid study session")
        visits=[r for r in rows if r["status"]=="study"]
        scope={"S2":["Translation path","Compare policies","Restore policy","Decision strategy","Orders incident","Request timeline","Connection reuse","Joint capacity","Service delivery","Work order","Flow forecast"],"S3":["Cohort comparison","Saved questions","Inventory and intent","Port moves","Shared resources","Transitions","Decision strategy","Waves and recovery","Service history","Incident history","Guided investigation","Recipient ledger","Change review"],"S4":["Incident review","Recovery clock","Inventory cuts","Reader profiles","Operation receipts","Service evidence","Signal history","Coverage priorities","Cloud and receivers","Minimal replay","Client journeys"]}
        plan=[(q.stage,n)for n in scope[q.stage]]
        if q.stage=="S3":plan.append(("route","S2 Explain"))
        q.require([(r["area"],r["requested"])for r in visits]==plan and rows[-1]["status"]=="study-finished"
                  and rows[-1]["foreground"],"Incomplete study traversal")
        invalid=[]
        for v in visits:
            if not v["confirmed"] or v["missing"] or not v["named"] or min(v["edge"][:2])<1 or v["off"] or len(v["frame"].split("/"))!=4:
                invalid.append(v["area"]+"/"+v["requested"])
        q.report("STUDY_RESULTS",visits=len(visits),failures=invalid)
        q.require(not invalid,"One or more study views failed accessibility checks")

    def native_review():
        import stage_reviews
        stage_reviews.roundtrip(pair,parts)

    def integrated():
        q.warm(inputs,"test")
        text=q.xtask("test","test")
        q.check_tests(text)
        q.require(all(("test "+name+" ... ok") in text for name in q.spec["tests"]),"Missing accessibility control")
        q.require(q.package(text,"test")==(pair,parts),"Wrong test build")

    def capture():
        q.warm(inputs,"capture")
        folder,components=q.package(q.xtask("capture","capture"),"capture")
        q.require(folder!=pair and {n for n,v in components.items()if parts[n]!=v}=={"NetworkTwin.exe"},
                  "Capture must be separate")

    def repeat():
        q.require(q.package(q.xtask("rebuild","build"),"rebuild")==(pair,parts),"Repeat build drift")
        restored=q.fresh(q.root/"restored"/pair.name)
        receipt=desktop.check_archive(pair,files,q.root/"candidate.zip",restored)
        q.report("DISTRIBUTION",pair=pair.name,**receipt)
        for n in (1,10,201):
            before=q.command("before-demo-"+str(n),pair/"twin.exe","demo","--case",str(n),"--json",cwd=q.trial)
            after=q.command("after-demo-"+str(n),restored/"twin.exe","demo","--case",str(n),"--json",cwd=q.trial)
            q.require(json.loads(before)==json.loads(after),"Restored demo changed")
        q.require(desktop.inspect_tree(restored)==files,"Restored files changed")

    q.binary=pair/"twin.exe"
    gate("interactive",exercise)
    if q.stage in ("S2","S3","S4"):
        gate("study-controls",study_views)
    if q.stage=="S4":
        gate("native-review-files",native_review)
    gate("worker-and-cases",q.check_worker)
    if q.stage in ("S3","S4"):
        gate("default-windows-zone",q.clock_replay)
    gate("lint",lambda:q.xtask("lint","lint"))
    gate("capture",capture)
    gate("integrated",integrated)
    gate("rebuild",repeat)
    if q.stage=="S4":
        gate("installed-reader-actions",lambda:q.installed_reader(pair,parts))
        gate("F25-portable-comparison",lambda:q.field_workload(pair))
    q.require(q.package(ordinary,"after")== (pair,parts) and desktop.inspect_tree(pair)==files,"Staged package changed")
    q.verify_sources("after")
    q.report("SUMMARY",stage=q.stage,commit=q.spec["head"],base=original["head"],pair=pair.name,failures=issues)
    q.require(not issues,"Required checks incomplete: "+", ".join(issues))


if __name__=="__main__":
    main()
