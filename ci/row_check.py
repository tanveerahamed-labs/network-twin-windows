"""S1 presentation fault exercise. Build only in a disposable GitHub-hosted Windows VM."""
import csv
import json
from pathlib import Path
import shutil
import sys
sys.path.insert(0,str(Path(__file__).resolve().parent))
import desktop
import desktop_check as ui
import interactive
import qualify as q
from ui_criteria import assess


def stale_copy(inputs,copy):
    # Never edit the checkout, the approved development tree or its build.
    variant=q.fresh(q.root/"row-fixture")
    names=q.command("row-fixture-files","git","ls-files","-z").rstrip("\0").split("\0")
    q.require(len(names)==q.spec["files"] and len(names)==len(set(names)),"Unexpected inputs")
    for name in names:
        original=q.source/name
        target=variant/name
        q.require(original.resolve(strict=True)==original and q.source in original.parents and
                  not original.is_symlink() and target.resolve()==target and variant in target.parents,
                  "Unsafe fixture path")
        target.parent.mkdir(parents=True,exist_ok=True)
        shutil.copyfile(original,target)
    inventory=q.inventory(variant)
    before=q.digest("".join(inventory[path]+"  "+path+"\n"for path in sorted(inventory)).encode())
    q.require(before==q.spec["source_sha256"],"Fixture input mismatch")
    name="crates/twin-desktop/src/main.rs"
    file=variant/name
    source=file.read_bytes()
    match=b"let row = record_at(sheet, n);"
    # Bind the second row to the first row's displayed description only.
    # Selection, source bytes, inspector, model, worker and row ID remain intact.
    old=b"let row = record_at(sheet, if self.role==Role::L1 && n==2 {1}else{n});"
    q.require(source.count(match)==1 and source.index(b"fn ledger(")<source.index(match)<source.index(b"fn record("),
              "Unrecognized ledger implementation")
    file.write_bytes(source.replace(match,old))
    original_file=inventory[name]
    inventory[name]=q.sha(file)
    q.require(inventory[name]!=original_file and q.inventory(variant)==inventory,"Unexpected source delta")
    target=q.fresh(q.root/"test-only-objects")
    # Keep the faulty executable isolated from all published and normal build directories.
    q.command("build-row-fixture","cargo","build","--locked","--offline","-j","2",
              "-p","twin-desktop",cwd=variant,extra={**inputs,"CARGO_TARGET_DIR":str(target)},timeout=650)
    binary=target/"debug"/"NetworkTwin.exe"
    q.require(q.inventory(variant)==inventory and binary.is_file(),"Changed experiment inputs")
    altered=q.fresh(q.root/"software"/"stale-row-test")
    for file in copy.rglob("*"):
        if not file.is_file():continue
        rel=file.relative_to(copy)
        dest=altered/rel
        dest.parent.mkdir(exist_ok=True,parents=True)
        shutil.copyfile(binary if rel.as_posix()=="NetworkTwin.exe" else file,dest)
    changed=q.inventory(altered)
    ref=q.inventory(copy)
    q.require(set(changed)==set(ref) and {k for k in ref if changed[k]!=ref[k]}=={"NetworkTwin.exe"},
              "Fixture must differ in exactly one component")
    q.report("ROW_VARIANT",original=before,path=name,initial=original_file,changed=inventory[name],
             good=ref["NetworkTwin.exe"],stale=changed["NetworkTwin.exe"],paths=len(ref),unpublished=True)
    return altered


def check_view(app,name,expected,output):
    before=q.inventory(app)
    entries=ui.observe(app,"software",keyboard=True,repeat_view=name!="original")
    q.require(q.inventory(app)==before,"Desktop mutated its test inputs")
    checks=assess(entries,q.stage,before["NetworkTwin.exe"])
    issues=sorted(k for k,v in checks.items()if not v)
    scenes=[item for item in entries if item["status"]=="tree"]
    search=next(row for row in scenes if row["sent"]=="filter")
    labels=search["elements"]
    button=next(i for i,o in enumerate(labels)if o["name"]=="l1-2"and o["role"]=="Button")
    displayed=labels[button+1]
    clicked=scenes[search["iteration"]+1]
    q.require(clicked["sent"]=="{F3}"and any(item["name"]=="Bytes [75, 102)"for item in clicked["elements"]),
              "Wrong physical source selection")
    same=displayed["name"]==expected
    q.report("ROW_OBSERVATION",variant=name,desktop=before["NetworkTwin.exe"],answer=output,
             expected=expected,observed=displayed["name"],button=labels[button]["rect"],label=displayed["rect"],
             row="l1-2",span=[75,102],frame=search["frame"],checks=len(checks),failed=issues)
    q.require(displayed["name"]==("A / A1"if name=="stale"else"B / B1")and same==(name!="stale"),
              "Wrong experimental state")
    q.require(issues==(["filtered-row-content"]if name=="stale"else[]),"The observer missed a defect or failed another gate")


def run():
    original=interactive.candidate()
    q.require(q.stage=="S1","Wrong fixture stage")
    inputs=q.build_inputs()
    q.warm(inputs,"ordinary")
    pair,parts=q.package(q.xtask("build","build"),"ordinary")
    q.verify_marker(parts,inputs)
    pin=json.loads((q.control/"ci"/"dialog-pins.json").read_bytes())[q.stage]
    q.require(pin["base"]==original["head"] and pin["head"]==q.spec["head"] and pin["pair"]==pair.name and
              pin["desktop"]==parts["NetworkTwin.exe"],"Different application")
    sealed=desktop.inspect_tree(pair)
    live=ui.software_copy(pair)
    altered=stale_copy(inputs,live)
    raw=(pair/"examples"/"orders"/"l1.csv").read_bytes()
    rows=list(csv.DictReader(raw.decode("utf8").splitlines()))
    q.require(len(rows)==2 and raw[75:102].decode().split(",")[4:6]==["B","B1"],"Different CSV input")
    expected=rows[1]["member"]+" / "+rows[1]["instance"]
    q.binary=pair/"twin.exe"
    answer=q.json_run("row-original","demo","--case","1")
    for name,folder in [("original",live),("stale",altered),("restored",live)]:
        q.binary=folder/"twin.exe"
        actual=q.json_run("row-"+name+"-cli","demo","--case","1")
        q.require(actual==answer and actual["identity"].startswith("ca5a25a1a604fd47"),"Different model")
        check_view(folder,name,expected,actual["identity"])
    q.require(desktop.inspect_tree(pair)==sealed,"Sealed distribution changed")
    q.verify_sources("after")
    q.report("ROW_RESULT",tests=3,rejected=["stale"],source=q.spec["head"],head=pin["run"])


if __name__=="__main__":
    run()
