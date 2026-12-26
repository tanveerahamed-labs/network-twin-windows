"""Synthetic CLI journeys for the pinned public application only."""
import json
import os
import subprocess

import qualify as q
from qualify import digest, fresh, report, require, sha
from integrated_views import windows_views
from integrated_readback import ledger, pointers
from decision_check import run_group

DEMO = (1,2,3,4,5,6,7,8,10,12,13,18,19,20,201,21,212,22,23,24,241,25,26,261,27)
EXPLAIN = "flow history service capacity incident order compare worlds cohort direct restore".split()
SCALE = "team procedure transfer retention capacity ingest interactive bulk successor".split()


def call(directory, args, code=0, reader=None):
    binary=reader or q.binary
    proc=subprocess.run([binary,*args,"--json"],cwd=directory,env=q.environment,
                        stdin=subprocess.DEVNULL,capture_output=True,timeout=180)
    if proc.returncode!=code or (code and (proc.stdout or not proc.stderr)):
        report("UNEXPECTED",command=args[:3],expected=code,actual=proc.returncode,
               out=digest(proc.stdout),err=digest(proc.stderr))
        raise RuntimeError("Unexpected CLI result or output on a refused operation")
    if code:
        if args[:2]==["review","receive"]:
            require(q.decode(proc.stderr).strip()==
                    "Inspection held: recipient operation unavailable under this scope or reference",
                    "Recipient refusal exposed extra information")
        return None
    data=json.loads(proc.stdout)
    require(data is not None,"Unexpected null response")
    return data,proc.stdout


def names(items):
    require(isinstance(items,list) and items and len(items)==len(set(items))
            and all(isinstance(n,str) and n and not n.startswith("-") for n in items),
            "Missing or repeated example")
    return items


def catalog(directory,stage):
    def get(*args):
        return call(directory,list(args))[0]
    if stage==1:
        for case in DEMO:
            yield "demo",str(case),["demo","--case",str(case)]
    elif stage in (2,3):
        command="explain" if stage==2 else "review"
        kinds=EXPLAIN if stage==2 else names(get(command,"--list"))
        require(len(kinds)==(11 if stage==2 else 13),"Unexpected study inventory")
        for kind in kinds:
            for case in names(get(command,kind,"--list")):
                yield kind,case,[command,kind,"--case",case]
    else:
        data=get("extend","--list") if stage==4 else get("scale","list")
        kinds=names([entry["kind"] for entry in data])
        require(len(kinds)==11 if stage==4 else set(kinds)==set(SCALE),"Wrong study roster")
        for entry in data:
            prefix=["extend"] if stage==4 else ["scale","study"]
            kind=entry["kind"]
            for case in names([item[0] for item in entry["examples"]]):
                yield kind,case,[*prefix,kind,"--case",case]


def scale_copy(where,index,args,value,body):
    payload=[value[k] for k in ("format","version","scope","source","bytes","study","anchors")]
    require(value["digest"]==digest(json.dumps(payload,ensure_ascii=False,separators=(",",":")).encode()),
            "Review digest is inconsistent")
    source=f"input-{index}.json"
    output=f"answer-{index}.json"
    emitted=call(where,[*args,"--emit",source])
    require(emitted==(value,body),"Built-in and emitted reviews disagree")
    path=where/source
    require(path.is_file() and 0<path.stat().st_size<=2**20,"Missing or oversized profile")
    local=[*args[:3],"--input",source]
    withheld=args[2]=="procedure" and args[-1] in ("revoked","changed-step","expired")
    require((value["source"] is None)==withheld,"Unexpected evidence visibility")
    if withheld:
        study=value["study"]
        require(value["bytes"] is None and not value["anchors"] and study["grade"]=="block" and
                not study["metrics"] and not study["points"] and
                [(f["id"],f["witnesses"]) for f in study["findings"]]==[("access-withheld",["/access"])],
                "Incorrect withheld answer")
        call(where,[*local,"--export",output],1)
        require(not (where/output).exists(),"Withheld report written")
        with (where/output).open("xb") as f:
            f.write(body)
        call(where,[*local,"--verify",output],1)
        require((where/output).read_bytes()==body,"Refused verification changed the file")
        require(call(where,local)==emitted,"Withheld review changed")
        return "withheld"
    require(value["source"]==sha(path) and value["bytes"]==path.stat().st_size,"Source mismatch")
    pointers(path,value)
    exported=call(where,[*local,"--export",output])
    require(exported==emitted and (where/output).read_bytes()==body and len(body)<=2**21,
            "Recomputed report or exported bytes disagree")
    require(call(where,[*local,"--verify",output])==emitted,"Fresh process verification drift")
    return "verified"


def sweep(stage):
    directory=fresh(q.trial/("study-"+str(stage)))
    trials=list(catalog(directory,stage))
    require(len(trials)==(25,226,207,96,95)[stage-1],"Wrong catalog size "+str(len(trials)))
    errors=[]
    rows=[]
    denied=[]
    extension=sha(q.binary.parent/"extend-reader.wasm")
    for index,(kind,case,args) in enumerate(trials):
        try:
            value,body=call(directory,args)
            require(isinstance(value,dict) and value,"No structured answer")
            if stage==1:
                require(value["public_case"]==int(case) and value["identity"] and
                        value["scope"]==("limited" if case=="10" else "full"),"Different exercise")
            if stage==2:
                require(value["complete"] and value["result_digest"] and value["synthetic_only"]
                        and value["change_authorized"] is False and value["installation_observed"] is False
                        and value["analysis"]["study"]==kind,"Incomplete or misbound explanation")
            if stage==3:
                require(value["study"]==kind and value["revision"] and value["synthetic_only"]
                        and value["external_actions"] is False and value["approval_to_execute"] is False
                        and value["revision"]==value["focus"]["revision"] and value["investigation"],
                        "Unbound selection or missing investigation")
            if stage==4:
                require(value["kind"]==kind and value["digest"] and value["reader"]==extension
                        and value["assessment"]["decision"] in ("clear","hold","block"),"Reader binding")
                reading={k:value[k] for k in ("kind","source","bytes","assessment","anchors")}
                typed=[value["format"],value["version"],value["scope"],extension,reading]
                def compact(v):
                    return json.dumps(v,ensure_ascii=False,separators=(",",":")).encode()
                require(value["digest"]==digest(compact(typed)) and compact(value)+b"\n"==body,
                        "Changed binding or serialization")
                report("EXTEND",study=kind,case=case,decision=value["assessment"]["decision"],
                       reader=extension,input=value["source"],reading=digest(compact(reading)),
                       binding=value["digest"],output=digest(body))
            state="rendered"
            if stage==5:
                require(value["study"]["kind"]==kind and value["digest"],"Study binding")
                state=scale_copy(directory,index,args,value,body)
                if state=="withheld":
                    denied.append(digest(body))
            rows.append([kind,case,len(body),digest(body),state])
        except Exception as exc:
            errors.append(index)
            report("CASE_ISSUE",stage=stage,kind=kind,case=case,reason=str(exc)[:160])
        if (index+1)%10==0 or index+1==len(trials):
            report("EXAMPLES",stage=stage,through=index+1,records=rows)
            rows.clear()
    require(not errors,"Example failures: "+str(len(errors)))
    if stage==5:
        require(len(denied)==3 and len(set(denied))==1,"Inconsistent withheld projection")
    report("CATALOG",stage=stage,total=len(trials),kinds=len({r[0] for r in trials}))
    return [[stage,kind,case]for kind,case,_ in trials]


def receive(restored):
    require(restored is not None and q.inventory(restored)==q.inventory(q.binary.parent),
            "Restored package unavailable or changed")
    reader=restored/"twin.exe"
    folder=fresh(q.trial/"exchange")
    def run(*args,code=0,recipient=False):
        answer=call(folder,list(args),code,reader if recipient else None)
        return answer[0] if answer else None
    require(run("demo","--case","201")==run("demo","--case","201",recipient=True),
            "Recipient worker result changed")
    result=run("explain","service","--case","dispatch-window","--save","event")
    require(result==run("explain","reopen","--forecast","event",recipient=True),"Forecast changed")
    saved=run("review","physical","--case","baseline","--element","port-050","--focus",
              "ph-after-move-2","--phase","after","--reverse","--save","moves")
    require([saved["focus"][k] for k in ("element","finding","phase","direction")]==
            ["port-050","ph-after-move-2","after","reverse"],"Selection absent from review")
    require(saved==run("review","reopen","--review","moves",recipient=True),"Selection changed")
    preview=run("review","preview","--review","moves","--limited","--at","100")
    receipt=run("review","handover","--review","moves","--limited","--save","field","--at","100")
    require(receipt["limited"] and receipt["verified"] and receipt["can_execute"] is False,
            "Incorrect issued scope")
    args=["review","receive","--handover","field","--receipt",receipt["receipt"],
          "--audience",receipt["audience"],"--version",str(receipt["version"]),"--at","100"]
    actual=run(*args,recipient=True)
    permit=actual["report"]["permit"]
    require([permit[k] for k in ("audience","version","from","until","at")]==
            ["customer-demo",1,1,1000,100] and receipt["receipt"]==sha(folder/"field"/"receipt.json"),
            "Grant or receipt mismatch")
    require(all(actual["report"][k] is None for k in ("decision","focus","ticket")) and
            not actual["report"]["rows"] and actual["workbook"]["sockets"]["rows"],"Limited field scope")
    require(preview==actual and permit["scope"]=="limited" and actual["report"]["report_only"]
            and actual["report"]["can_execute"] is False,"Different recipient projection")
    checked=run("review","verify","--review","moves","--handover","field","--expect-scope","limited")
    require(checked["verified"] and checked["receipt"]==receipt["receipt"],"Reconciliation mismatch")
    snapshot=q.inventory(folder/"field")
    run("review","verify","--review","moves","--handover","field","--expect-scope","operator",code=1)
    for field,bad in (("--at","99"),("--at","1000"),("--version","2"),("--audience","other")):
        changed=args.copy()
        changed[args.index(field)+1]=bad
        run(*changed,recipient=True,code=1)
    require(run(*args,recipient=True)==actual and q.inventory(folder/"field")==snapshot,
            "Failed check changed the saved report")
    review=run("extend","recovery","--case","missing-nine","--save","clock")
    for threads in ("1","4","16"):
        flag="--export" if threads=="1" else "--verify"
        replay=run("extend","--review","clock","--workers",threads,flag,"clock.json",recipient=True)
        require(replay==review,"Saved review changed across worker counts")
    sample=run("scale","study","team","--case","lost-ack","--emit","source.json")
    generated=run("scale","study","team","--input","source.json","--export","review.json")
    opened=run("scale","study","team","--input","source.json","--verify","review.json",recipient=True)
    require(sample==generated==opened,"Restored reader changed the report")
    require(q.inventory(restored)==q.inventory(q.binary.parent),"Package changed after replay")
    report("RECIPIENT",pair=q.binary.parent.name,stages=[1,2,3,4,5],scope=permit["scope"],
           receipt=receipt["receipt"],report=sha(folder/"review.json"))


def refusals():
    folder=fresh(q.trial/"scale-files")
    args=["scale","study","team"]
    first=call(folder,[*args,"--case","lost-ack","--emit","copy.json"])
    replay=[*args,"--input","copy.json"]
    good=call(folder,[*replay,"--export","report.json"])
    require(first==good,"Unexpected transfer difference")
    source=(folder/"copy.json").read_bytes()
    (folder/"different.json").write_bytes(good[1]+b" ")
    (folder/"big.json").write_bytes(source.ljust(2**20+1,b" "))
    (folder/"exact.json").write_bytes(source.ljust(2**20,b" "))
    (folder/"twice.json").write_bytes(source.replace(b"{",b'{"kind":"team",',1))
    exact=call(folder,[*args,"--input","exact.json"])[0]
    require(exact["bytes"]==2**20 and exact["source"]==sha(folder/"exact.json") and exact["study"]==first[0]["study"]
            and exact["source"]!=first[0]["source"],"Boundary or exact byte identity lost")
    before=q.inventory(folder)
    checks=[
        (1,[*replay,"--verify","different.json"]),(1,[*replay,"--export","report.json"]),
        (1,[*args,"--case","pending","--verify","report.json"]),
        (3,["scale","study","bulk","--input","copy.json"]),(1,[*args,"--input","absent.json"]),
        (2,[*replay,"--case","pending"]),(1,[*args,"--input","big.json"]),
        (3,[*args,"--input","twice.json"])]
    for code,command in checks:
        call(folder,command,code)
        require(q.inventory(folder)==before,"Rejected operation changed the files")
    require(call(folder,[*replay,"--verify","report.json"])==first,"Original no longer verifies")
    report("FILE_BOUNDARIES",codes=[x[0] for x in checks],bytes=2**20,verified=True)


def session():
    where=fresh(q.trial/"tutorial")
    name="ack-"+os.environ["GITHUB_RUN_ID"]
    def room(op,*args,code=0):
        r=call(where,["scale","room",op,name,*args],code)
        return r[0] if r else None
    start=room("create","--flow","lost-ack")
    require(start["cursor"]==0 and start["total"]==19 and start["name"]==name,"Initial state")
    require(room("status")==start,"Reopen mismatch")
    seen={start["revision"]}
    now=start
    for step in range(1,start["total"]+1):
        old=now["revision"]
        now=room("next","--if-revision",old)
        require(now["revision"] not in seen and now["cursor"]==step and now["total"]==start["total"],
                "Expected one advance at the current revision")
        seen.add(now["revision"])
        require(now["starts"]==int(step>=12) and now["publications"]==int(step>=8)
                and now["epoch"]==(2 if step>=14 else 1),"Unexpected acknowledgement timeline")
        if step in (1,8,9,12):
            room("next","--if-revision",old,code=1)
        if step==8:
            require(now["publications"]==1 and now["visible"].startswith("Previous"),"Early visibility")
            room("inspect","--if-revision",now["revision"],"--root","new",code=1)
            prior=room("inspect","--if-revision",now["revision"],"--root","old","--focus","changed",
                       "--probe","evidence")
        if step==9:
            require(now["visible"].startswith("Successor"),"No coverage transition")
            room("inspect","--if-revision",old,"--root","old",code=1)
            args=["--root","new","--focus","changed","--probe","history"]
            page=room("inspect","--if-revision",now["revision"],*args)
            require(page["root_id"]!=prior["root_id"] and [x["subject"]for x in page["results"]]==[14],
                    "Unexpected subject history")
            require(page==call(where,["scale","query",*args])[0],"Tutorial and direct query disagree")
            witness=page["results"][0]
            require(witness["previous"]["root_id"]==prior["root_id"],"Prior revision mismatch")
            for side,policy,claim in (("previous",1,"rule_allows"),("current",2,"rule_denies")):
                row=witness[side]["row"]
                require(row["subject"]==14 and row["claim"]==claim and row["proof"]["route"]==104
                        and row["proof"]["policy"]==policy,"Wrong policy history")
        if step>=16:
            require(now["steps"][-1]["code"]==["acknowledged","covered","prior-receipt","visible"][step-16],
                    "A later receipt changed delivery")
        if step>=17:
            require(now["position"]==now["covered"]==17,"Repeated receipt changed the ledger")
        require(room("status")==now,"Status drift at step "+str(step))
        report("ROOM",step=step,revision=now["revision"],starts=now["starts"],
               visible=now["visible"],publications=now["publications"],delivery=now["delivery"])
    require(now["publications"]==1 and now["delivery"]=="Receipt confirmed","Missing receipt")
    room("next","--if-revision",now["revision"],code=1)
    require(room("status")==now,"Completed session changed")


def interrupt(where,barrier):
    # Only a child created for this synthetic exercise can be interrupted.
    name=barrier+"-"+os.environ["GITHUB_RUN_ID"]
    def run(op,*args,code=0):
        data=call(where,["scale","room",op,name,*args],code)
        return data and data[0]
    state=run("create","--flow","lost-ack")
    for cursor in range(1,8):
        state=run("next","--if-revision",state["revision"])
        require(state["cursor"]==cursor and not state["publications"],"Unexpected precondition")
    command=[q.binary,"scale","room","next",name,"--if-revision",state["revision"],
             "--pause-at",barrier,"--json"]
    with subprocess.Popen(command,cwd=where,env=q.environment,stdin=subprocess.DEVNULL,
                          stdout=subprocess.PIPE,stderr=subprocess.PIPE) as child:
        try:
            marker=json.loads(child.stdout.readline())
            require(marker=={"barrier":barrier,"complete":False} and child.poll() is None,
                    "The writer did not pause at the requested step")
        finally:
            if child.poll() is None:
                child.terminate()
            child.wait(timeout=15)
        require(child.returncode!=0,"Interrupted worker reported completion")
    if barrier=="reserved":
        run("status",code=1)
        run("recover",code=1)
        run("status",code=1)
        report("INTERRUPT",barrier=barrier,held=True)
        return
    if barrier=="committed":
        run("status",code=1)
        settled=run("recover")
    else:
        settled=run("status")
    require(settled["publications"]==1 and settled["cursor"]==8 and
            settled["epoch"]==(2 if barrier=="committed" else 1) and
            settled["visible"].startswith("Previous"),"Wrong decision after interruption")
    run("next","--if-revision",state["revision"],code=1)
    require(run("status")==settled,"Stale writer changed the recovered state")
    readable=run("next","--if-revision",settled["revision"])
    require(readable["visible"].startswith("Successor") and readable["publications"]==1
            and run("status")==readable,"Incorrect coverage after recovery")
    report("INTERRUPT",barrier=barrier,held=False,epoch=settled["epoch"],published=1,readable=True)


def service_matrix():
    where=fresh(q.trial/"service-pages")
    count=0
    rows={}
    roots={}
    for root in ("old","new"):
        for part in ("orders","billing"):
            keys={"added":[11],"withdrawn":[12],"unchanged":[13],"changed":[14],"gap":[15],
                  "heavy":[12 if root=="old" else 11,21,22]+([23,24] if part=="orders" else [])}
            for focus,subjects in keys.items():
                for probe in ("membership","evidence","history"):
                    args=["scale","query","--root",root,"--partition",part,"--focus",focus,"--probe",probe]
                    suffix=[]
                    for start in range(0,len(subjects),2):
                        page=call(where,args+suffix)[0]
                        count+=1
                        require([page[k]for k in ("root","partition","focus","probe")]==[root,part,focus,probe]
                                and page["total"]==len(subjects) and
                                [v["subject"] for v in page["results"]]==subjects[start:start+2],
                                "Readback page scope, sequence or count differs")
                        require(roots.setdefault(root,page["root_id"])==page["root_id"],"Mixed service revision")
                        for result in page["results"]:
                            sid=result["subject"]
                            current=result["current"]
                            prior=result["previous"]
                            key=(root,part,sid)
                            present=not ((root=="old" and sid==11) or (root=="new" and sid==12))
                            require(current["root"]==root and current["root_id"]==roots[root] and
                                    current["present"]==present and (current["row"] is not None)==present and
                                    (current["evidence"] is not None)==(probe=="evidence" and present),
                                    "Membership or proof mismatch")
                            if present:
                                row=current["row"]
                                policy=3 if sid==15 else 2 if sid in (11,22,24) or (sid==14 and root=="new") else 1
                                claim="unknown" if policy==3 else (
                                    "rule_allows" if (policy==1)==(part=="orders") else "rule_denies")
                                require(row["claim"]==claim and row["subject"]==sid and
                                        row["heavy"]==(sid in keys["heavy"]) and row["proof"]==
                                        dict(root=root,partition=part,route=sid+90 if sid<20 else sid+100,policy=policy),
                                        "Service answer differs from the independent comparison card")
                            require(rows.setdefault(key,current["row"])==current["row"],"A probe changed the row")
                            if probe=="history" and root=="new":
                                require(prior["root_id"]==roots["old"] and prior["row"]==rows["old",part,sid],
                                        "History does not describe the previous root")
                            else:
                                require(prior is None,"Unexpected prior row")
                        more=page["continuation"]
                        require(bool(more)==(start+2<len(subjects)),"Continuation boundary")
                        suffix=["--after",more] if more else []
    represented=sum(x is not None for x in rows.values())
    require(represented==28 and count==90 and len(set(roots.values()))==2,"Incomplete page matrix")
    report("SERVICE_MATRIX",pages=count,records=represented,roots=roots)


def pages():
    where=fresh(q.trial/"continuation")
    def read(*args,code=0):
        data=call(where,["scale","query",*args],code)
        return data[0] if data else None
    for root in ("old","new"):
        for partition in ("orders","billing"):
            scope=["--root",root,"--partition",partition,"--focus","heavy","--probe","membership"]
            first=read(*scope)
            page=first
            expected=[12 if root=="old" else 11,21,22]+([23,24] if partition=="orders" else [])
            seen=set()
            subjects=[]
            while True:
                require(page["root_id"]==first["root_id"] and page["total"]==first["total"]
                        and 0<len(page["results"])<=2,"Invalid page")
                require([page[k] for k in ("root","partition","focus","probe")]==
                        [root,partition,"heavy","membership"],"Crossed continuation scope")
                for item in page["results"]:
                    current=item["current"]
                    require(current["present"] and current["root_id"]==first["root_id"]
                            and current["row"]["subject"]==item["subject"] and current["row"]["heavy"],
                            "Missing heavy subject")
                    subjects.append(item["subject"])
                token=page["continuation"]
                if not token:
                    break
                require(token not in seen and len(seen)<512,"Repeated or unbounded cursor")
                if not seen:
                    other="old" if root=="new" else "new"
                    read("--root",other,*scope[2:],"--after",token,code=1)
                    read(*scope[:2],"--partition","billing" if partition=="orders" else "orders",
                         *scope[4:],"--after",token,code=1)
                    read(*scope[:4],"--focus","changed",*scope[6:],"--after",token,code=1)
                    read(*scope[:6],"--probe","history","--after",token,code=1)
                seen.add(token)
                page=read(*scope,"--after",token)
            require(len(seen)==len(expected)//2 and subjects==expected and len(subjects)==first["total"],
                    "Incomplete membership")
            require(read(*scope)==first,"Unstable starting page")
            report("PAGES",root=root,partition=partition,subjects=len(subjects),pages=1+len(seen))


def pilot():
    where=fresh(q.trial/"compact")
    def step(op,code=0):
        data=call(where,["scale","pilot","ci-"+os.environ["GITHUB_RUN_ID"],op,"--tier","fast",
                         "--batch","6","--active"],code)
        if data:
            item=data[0]
            require(item["scheduled"]==5000 and item["active"] and item["batch_limit"]==6,
                    "Unexpected drill population")
            report("DRILL",action=op,**item)
            if op not in ("publish","verify"):
                require(not item["visible"] and item["root"] is None,"Premature publication")
            return item
    step("prepare")
    cut=step("inspect")
    require((cut["accepted"],cut["covered"],cut["staged"],cut["unresolved"])==(3758,3758,8,8),
            "Unexpected active cut")
    require((cut["logical_batches"],cut["acceptance_commits"],cut["claimed_rows"],cut["claimed_bytes"])
            ==(627,2,75160,168895946),"Unexpected cut totals")
    for op,result in (("no_authority","suspended_no_authority"),("wrong_checkpoint","rejected_checkpoint")):
        held=step(op)
        require(held["outcome"]==result and held["acceptance_digest"]==cut["acceptance_digest"]
                and not held["visible"] and not held["verified_ids"],"Unconfirmed resume")
    step("publish",1)
    require(step("inspect")==cut,"Changed after refusal")
    live=step("takeover")
    require((live["epoch"],live["resolved"],live["unresolved"],live["verified_ids"])==(2,8,0,3758)
            and live["acceptance_digest"]==cut["acceptance_digest"],"Incorrect recovery")
    require(live["staged"]==8 and step("resolve")==step("resolve")==dict(live,outcome="already_resolved"),
            "Resolution changed on repeat")
    done=step("finish")
    require(done["verified_ids"]==5000 and done["logical_batches"]==834
            and done["acceptance_commits"]==3 and not done["visible"],"Unexpected final ledger")
    require(done["accepted"]==done["covered"]==5000 and done["staged"]==0 and done["resolved"]==8
            and (done["heavy_items"],done["claimed_rows"],done["claimed_bytes"])==(100,2098000,524415200),
            "Unexpected completed totals")
    step("verify",1)
    published=step("publish")
    step("publish",1)
    final=step("verify")
    require(final==dict(published,outcome="verified") and final["root"] and final["verified_ids"]==5000
            and final["visible"] and final["acceptance_digest"]==done["acceptance_digest"],
            "Compact ledger did not verify")
    ledger(final)


def exercise(pair,restored,gate):
    gate("recipient",lambda: receive(restored))
    gate("scale-files",refusals)
    gate("room",session)
    for barrier in ("reserved","committed","witnessed"):
        gate("recovery-"+barrier,lambda: interrupt(fresh(q.trial/barrier),barrier))
    gate("service-matrix",service_matrix)
    gate("continuations",pages)
    gate("compact-receipts",pilot)
    public=[]
    for stage in range(1,6):
        public.extend(gate("catalog-"+str(stage),lambda: sweep(stage)) or [])
    def validate_index():
        fingerprint=digest(json.dumps(sorted(public),separators=(",",":")).encode())
        fixed=json.loads((q.control/"ci/repair-pins.json").read_bytes())
        require(len(public)==649 and fingerprint==fixed["catalog"],"Public example set changed")
        report("CATALOG_BOUND",count=len(public),names=fingerprint)
    gate("all-public-cases",validate_index)
    cases={}
    for name in ("warehouse","population","policy"):
        cases[name]=gate("decision-"+name,lambda:run_group(name,restored,call))
    gate("population-floor",lambda:run_group("population",restored,call,additional=True))
    gate("policy-same-field",lambda:run_group("policy",restored,call,additional=True))
    gate("desktop-inspection",lambda: windows_views(pair,gate,cases))
