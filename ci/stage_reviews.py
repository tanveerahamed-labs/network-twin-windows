"""Reopen a saved stage review with a fresh process and an independent CLI copy."""
import json
from pathlib import Path
import shutil
import sys

sys.path.insert(0,str(Path(__file__).resolve().parent))
import desktop
import desktop_check as ui
import qualify as q

FILES={
    "S2":["answer.json","question.json","receipt.json"],
    "S3":["investigation.json","question.json","result.json","review.json"],
    "S4":["input.json","record.json","report.json"],
}


def roundtrip(pair,parts):
    stage=q.stage
    app=q.root/"software"/pair.name
    work=q.trial/"software"
    output=work/"study-review"
    q.require(work.resolve(strict=True)==work and not output.exists(),"Existing exercise state")
    sealed=q.inventory(app)
    q.require(sealed["NetworkTwin.exe"]==parts["NetworkTwin.exe"],"Application identity changed")
    pristine=desktop.inspect_tree(pair)

    def visit(name):
        rows=ui.observe(app,"software",dialog=name)
        windows=[r for r in rows if r["status"]=="window"]
        q.require(len(windows)==1 and windows[0]["active"] and windows[0]["session"]>0 and
                  {m["name"].lower():m["sha"]for m in windows[0]["renderer"]if m["location"]}==
                  {n:sealed[n]for n in ["opengl32.dll","libgallium_wgl.dll"]},"Unexpected file test renderer")
        actions=[r for r in rows if r["status"]=="file-check"]
        expected=["current study"]
        if name=="stage-save":
            expected+=["focus SAVE CASE"if stage=="S4"else"focus SAVE REVIEW","accepted save study-review","verified output"]
        else:
            expected+=["focus REOPEN CASE"if stage=="S4"else"focus REOPEN","accepted folder study-review","verified saved origin"]
        expected+=["review folder present","same study active"]
        q.require([a["name"]for a in actions]==expected and all(a["ok"]for a in actions)
                  and rows[-1]["status"]=="file-complete"and rows[-1]["foreground"]
                  and len(rows[-1]["frame"].split("/"))==4,"Study file workflow failed: "+name)
        identity=[r for r in rows if r["status"]=="applied-view"]
        q.require(len(identity)==1 and identity[0]["stage"]==stage and identity[0]["phase"]==name,"No presentation record")
        return identity[0]["keys"]

    visible=visit("stage-save")
    stored=q.inventory(output)
    q.require(sorted(stored)==FILES[stage] and all((output/p).is_file()for p in stored),"Unexpected saved members")
    recipient=q.fresh(q.trial/"study-recipient")
    twin=recipient/"package"
    shutil.copytree(pair,twin)
    target=recipient/"saved"
    shutil.copytree(output,target)
    q.require(desktop.inspect_tree(twin)==pristine and q.inventory(target)==stored,"Recipient copy changed")
    args={"S2":["explain","reopen","--forecast",target],
          "S3":["review","reopen","--review",target,"--at","100"],
          "S4":["extend","--review",target]}[stage]
    actual=json.loads(q.command("separate-review",twin/"twin.exe",*args,"--json",cwd=recipient,timeout=175))
    name={"S2":"answer.json","S3":"result.json","S4":"report.json"}[stage]
    saved=json.loads((output/name).read_bytes())
    output_view=actual
    if stage=="S3":
        output_view={name:value for name,value in actual.items()if name not in ("focus","investigation")}
    q.require(output_view==saved,"Recomputed answer changed")
    if stage=="S3":
        q.require(actual["investigation"]==json.loads((target/"investigation.json").read_bytes())and
                  actual["focus"]==json.loads((target/"review.json").read_bytes())["selection"],"Focus or investigation drift")
    ident=stored["question.json"] if stage=="S2" else saved["revision"if stage=="S3"else"source"]
    prefix=ident[:12 if stage=="S4" else 16]
    reopened=visit("stage-open")
    q.require(prefix in visible and prefix in reopened,"Visible identity differs from persisted result")
    q.require(stored==q.inventory(output)==q.inventory(target)and desktop.inspect_tree(twin)==pristine
              and desktop.inspect_tree(pair)==pristine and q.inventory(app)==sealed,"Review workflow changed files")
    q.report("STAGE_FILES",stage=stage,application=parts["NetworkTwin.exe"],files=stored,source=ident,
             visible=visible,reopened=reopened,checks=12,independent=True)
