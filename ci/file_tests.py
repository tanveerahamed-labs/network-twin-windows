"""Test the actual desktop, its Windows dialog provider and two independent readbacks."""
import json
from pathlib import Path
import shutil
import sqlite3
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import interactive
import desktop_check as ui
import desktop
import qualify as q

NOTE="Orders فريق التشغيل 2001:0db8:1234:5678:0001:0002:0003:0004"
EXPECTED={
    "save":["original applied","focus REVIEWER","typed mixed note","draft changed","mixed text exact",
            "B1 selected","accepted save review.sqlite3","reported save","catalog exists"],
    "reopen":["original applied","focus CHOOSE CATA","accepted open review.sqlite3","catalog listed",
              "focus REVISION 1","catalog reapplied","page restored","selected source restored",
              "filter restored","mixed text reopened"],
    "handoff":["original applied","focus WRITE LIM","accepted save limited","handoff read back","handoff exists"],
    "wrong-output":["original applied","focus COMPARE AN","accepted folder different","different transfer held",
                    "previous answer retained","previous identity retained"],
    "out-of-scope":["original applied","limited focus","focus CHOOSE CATA","accepted open scope.sqlite3",
                    "limited catalog listed","focus REVISION 1","out of scope held","previous identity retained","no note exposed"],
    "import":["original applied","focus SELECT FOLD","accepted folder invalid","bad input surfaced",
              "old selection explained","retained identity","blocked save","focus KEEP THIS",
              "retained view restored","focus SELECT FOLD","accepted folder inputs",
              "operator evidence applied","import identity"],
}


def exercise():
    original=interactive.candidate()
    inputs=q.build_inputs()
    q.warm(inputs,"ordinary")
    pair,parts=q.package(q.xtask("build","build"),"ordinary")
    q.verify_marker(parts,inputs)
    files=desktop.inspect_tree(pair)
    tested=json.loads((q.control/"ci"/"dialog-pins.json").read_bytes())[q.stage]
    q.require(tested["base"]==original["head"] and tested["head"]==q.spec["head"]
              and pair.name==tested["pair"] and parts["NetworkTwin.exe"]==tested["desktop"],
              "File exercises must run against the pinned UI binary")
    q.report("FILE_TARGET",**tested)
    q.binary=pair/"twin.exe"
    copy=ui.software_copy(pair)
    sealed=q.inventory(copy)
    work=q.fresh(q.trial/"software")
    if q.stage!="S1":
        import stage_reviews
        stage_reviews.roundtrip(pair,parts)
        q.require(q.inventory(copy)==sealed and desktop.inspect_tree(pair)==files,"App changed")
        q.verify_sources("after")
        q.report("FILE_SUMMARY",stage=q.stage,commit=q.spec["head"],pair=pair.name,failures=[])
        return
    sources=work/"inputs"
    shutil.copytree(pair/"examples"/"orders",sources)
    expected_sources=q.inventory(sources)
    q.require(set(expected_sources)=={f"{s}1.csv" for s in "dfilow"},"Expected the six known CSVs")
    invalid=q.fresh(work/"invalid")
    (invalid/"l1.csv").write_bytes(b"Unrecognized capture\nonly synthetic inputs\n")
    invalid_before=q.inventory(invalid)
    oracle=q.json_run("read-operator-inputs","inspect",sources)
    demo=q.json_run("read-example","demo","--case","1")
    limited=q.json_run("read-limited-example","demo","--case","10")
    q.require(oracle["identity"]!=demo["identity"] and demo["identity"].startswith("ca5a25a1a604fd47")
              and oracle["scope"]=="full","Wrong simulation fixture")
    issues=[]

    def require_task(name,run):
        try:
            run()
        except Exception as exc:
            issues.append(name)
            q.report("ISSUE",gate=name,message=str(exc)[:205])
        else:q.report("PASS",gate=name)

    def interact(suite):
        rows=ui.observe(copy,"software",dialog=suite,expected=oracle["identity"][:16])
        windows=[s for s in rows if s["status"]=="window"]
        q.require(len(windows)==1 and windows[0]["active"] and windows[0]["winTitle"]=="Network Twin"
                  and windows[0]["session"]>0,"Application window not certified")
        modules={m["name"].lower():m["sha"]for m in windows[0]["renderer"] if m["location"]}
        q.require(modules=={name:q.sha(copy/name) for name in ("opengl32.dll","libgallium_wgl.dll")},
                  "Wrong test renderer")
        results=[(row["name"],row["ok"])for row in rows if row["status"]=="file-check"]
        q.report("FILES",exercise=suite,actual=len(results),expected=len(EXPECTED[suite]),
                 complete=rows[-1]["status"]=="file-complete")
        q.require(results==[(name,True)for name in EXPECTED[suite]],"Missing file task or failed step")
        q.require(rows[-1]["status"]=="file-complete" and rows[-1]["foreground"] and
                  len(rows[-1]["frame"].split("/"))==4,"No live final frame")

    delivery=q.fresh(q.trial/"recipient")
    q.require(not list(delivery.iterdir()),"Recipient was not empty")
    portable=delivery/"application"
    shutil.copytree(pair,portable)
    q.require(desktop.inspect_tree(portable)==files,"Recipient application changed")
    received_cli=portable/"twin.exe"

    def reject(label,words,*args):
        r=subprocess.run([received_cli,*map(str,args),"--json"],env=q.environment,cwd=delivery,
              stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=110)
        expected=next((msg for msg in words if msg.encode() in r.stderr),None)
        q.report("FILE_REFUSAL",case=label,exit=r.returncode,stdout=len(r.stdout),
                 expected=expected,diagnostic=q.digest(r.stderr))
        if label=="other-audience-export":
            q.require(r.stderr.strip()==b"Inspection held: restricted operation unavailable","Unexpected public error")
        q.require(r.returncode==1 and not r.stdout and expected and b"Inspection held:"in r.stderr,
                  "Clean recipient did not reject "+label)

    def limited_fault():
        sample=work/"scope.sqlite3"
        result=q.json_run("make-limited-catalog","demo","--case","10","--save",sample)
        q.require(result==limited,"Unexpected limited catalog")
        with sqlite3.connect(sample.as_uri()+"?mode=rw",uri=True)as db:
            mark=dict(root=limited["identity"],ledger=True,field="members",role="l1",ordinal=1,filter="",member=None,
                      notes={"actor":"UNAUTHORIZED-NOTE-TEST"})
            db.execute("INSERT INTO bookmarks(revision,selection) values(1,?)",(json.dumps(mark),))
        db.close()
        reject("out-of-scope-note",["notes outside audience"],"reopen",sample,"--limited","--selection","--revision","1")

    def wrong_output():
        wrong=work/"different"
        other=q.json_run("make-full-handoff","demo","--case","1","--export",wrong)
        q.require(other==demo and wrong.is_dir(),"Wrong fixture preparation")
        reject("other-audience-export",["Inspection held: restricted operation unavailable"],"compare",wrong,"--case","10")

    def read_catalog():
        path=work/"review.sqlite3"
        q.require(path.is_file() and not path.is_symlink(),"Missing saved catalog")
        with sqlite3.connect(path.as_uri()+"?mode=ro",uri=True)as db:
            q.require(db.execute("PRAGMA integrity_check").fetchall()==[("ok",)]
                      and db.execute("PRAGMA foreign_key_check").fetchall()==[],"Catalog failed integrity")
            records=db.execute("select revision,selection from bookmarks").fetchall()
            q.require(len(records)==1 and records[0][0]==1,"Catalog row count changed")
            stored=json.loads(records[0][1])
        db.close()
        reopened=json.loads(q.command("reopen-review",received_cli,"reopen",path,"--selection","--revision","1","--json",cwd=delivery))
        mark=reopened["selection"]
        q.require(reopened["view"]==demo and mark["root"]==demo["identity"],"Recomputed answer changed")
        q.require(mark["notes"]["actor"]==NOTE==stored["notes"]["actor"],"Note changed")
        q.require(mark["ledger"] and mark["filter"]=="b1" and mark["ordinal"]==2
                  and str(mark["role"]).lower()=="l1" and stored["ordinal"]==2,
                  "Wrong selection, filter or role")
        q.report("READBACK",artifact="catalog",identity=demo["identity"],revision=1,
                 evidence=q.sha(path),exact_note=True,source_row="l1-2",integrity="ok")

    def read_handoff():
        folder=work/"limited"
        q.require(folder.is_dir() and not folder.is_symlink(),"No transfer to verify")
        payload=q.inventory(folder)
        q.require(payload and all(NOTE.encode()not in (folder/p).read_bytes() for p in payload),"Unexpected full note")
        received=json.loads(q.command("compare-export",received_cli,"compare",folder,"--case","10","--json",cwd=delivery))
        scope=received.pop("comparison")
        q.require(received==limited and scope["signed"] is False and scope["recipient_authorized"] is False
                  and scope["public_example_only"] is True and set(received["sources"])=={"i1","l1"},
                  "Transfer is not exactly the limited example")
        q.require(q.inventory(folder)==payload,"Comparison mutated the output")
        q.report("READBACK",artifact="handoff",identity=limited["identity"],files=len(payload),
                 scope="limited",source_keys=sorted(received["sources"]),signed=False,
                 manifest=q.digest(json.dumps(payload,sort_keys=True).encode()))

    require_task("save",lambda:interact("save"))
    require_task("independent-catalog",read_catalog)
    require_task("reopen",lambda:interact("reopen"))
    require_task("handoff",lambda:interact("handoff"))
    require_task("independent-export",read_handoff)
    require_task("import",lambda:interact("import"))
    require_task("limited-negative",limited_fault)
    require_task("out-of-scope",lambda:interact("out-of-scope"))
    require_task("transfer-negative",wrong_output)
    require_task("wrong-output",lambda:interact("wrong-output"))
    q.require(desktop.inspect_tree(portable)==files,"Recipient application mutated")
    q.require(q.inventory(sources)==expected_sources and q.inventory(invalid)==invalid_before and
              q.inventory(copy)==sealed and desktop.inspect_tree(pair)==files, "Unexpected file mutation")
    q.verify_sources("after")
    q.report("FILE_SUMMARY",stage=q.stage,commit=q.spec["head"],pair=pair.name,
             original=demo["identity"],operator=oracle["identity"],failures=issues)
    q.require(not issues,"File interaction gaps: "+", ".join(issues))


if __name__=="__main__":
    exercise()
