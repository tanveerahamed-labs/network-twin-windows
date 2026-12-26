"""Functional checks for the release-profile order protocol using synthetic data.

Use only fresh directories of the disposable hosted Windows job. The two
processes exercise different roles but share a test host and OS principal.
They do not certify independent operational custody.
"""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import re
import subprocess
import time
import threading

import qualify as q
from qualify import command, digest, fresh, report, require, sha

BASE = Path("C:/NetworkTwin/Private/S5/Q/sandbox")
HEAD = {"kind":"head","id":"H1"}
ROLES = ("observer","primary")
RULE = "reserved-fifo"


def cell(config,role):
    require(config.parent==BASE and config.resolve(strict=True)==config and role in ROLES,"Unexpected cell path")
    work=fresh(config/"work")
    inputs=fresh(work/"inputs")
    fresh(work/"data")
    files={work/"allow.txt":b"Q5-ALLOW\n", inputs/"probe.txt":b"Q5-INPUT\n",
           inputs/"order-role.txt":role.encode()+b"\n"}
    for path,body in files.items():
        with path.open("xb") as f:
            f.write(body)
    for leaf in ("sealed/deny.txt","package/notice.txt"):
        f=config/leaf
        fresh(f.parent)
        with f.open("xb") as dest:
            dest.write(b"Reserved synthetic fixture\n")

    # Set only non-inheritable restrictions on this job's new fixture entries.
    # The product's own controls must independently confirm the required access.
    tool=Path(os.environ["SystemRoot"])/"System32/icacls.exe"
    for target,right in [(work,"WD,AD"),(inputs,"WD,AD"),*((f,"WD,AD") for f in files),
                         (config/"sealed/deny.txt","RD"),(config/"package/notice.txt","RD")]:
        require(target.resolve(strict=True)==target and target.is_relative_to(config),"Unexpected fixture entry")
        p=subprocess.run([tool,target,"/deny",f"*S-1-1-0:({right})"],env=q.environment,cwd=q.trial,
                         stdin=subprocess.DEVNULL,capture_output=True,timeout=15)
        require(p.returncode==0,"Could not set fixture access")
    for path,data in files.items():
        require(path.read_bytes()==data,"Role input changed")
    return work


def certify(exe,work):
    probe=subprocess.run([exe,"--cell"],input=b"probe\n",cwd=work,env=q.environment,
                         capture_output=True,timeout=20)
    require(probe.returncode==0 and not probe.stderr and probe.stdout.strip()==b"Q5-PROBE RW",
            "Product rejected the prepared role cell")


class Machine:
    def __init__(self,exe,work):
        self.proc=subprocess.Popen([exe,"--cell"],cwd=work,env=q.environment,stdin=subprocess.PIPE,
                                   stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        self.clock=threading.Timer(420,self.proc.kill)
        self.clock.daemon=True
        self.clock.start()
        self.proc.stdin.write(b"order\n")
        self.proc.stdin.flush()

    def query(self,request,expected,ok=True):
        payload=json.dumps(request,separators=(",",":")).encode()+b"\n"
        require(len(payload)<=65536,"Input frame too large")
        self.proc.stdin.write(payload)
        self.proc.stdin.flush()
        line=self.proc.stdout.readline(65537)
        require(0<len(line)<=65536 and line.endswith(b"\n"),"Incomplete response to "+request["op"])
        result=json.loads(line)
        actual=result.get("code","")
        require(result.get("ok") is ok and actual==expected,
                request["op"]+" expected "+expected+", received "+
                (actual if isinstance(actual,str) and re.fullmatch("[A-Z0-9_]{1,64}",actual) else "invalid response"))
        return result

    def interrupt_after_response_ready(self,request):
        # Stop the owned primary after it has signaled a response, without
        # decoding or using that response. The only evidence allowed on
        # restart is the retained ticket and the records read from disk.
        p=self.proc
        payload=json.dumps(request,separators=(",",":")).encode()+b"\n"
        require(len(payload)<=65536,"Commit frame limit")
        p.stdin.write(payload)
        p.stdin.flush()
        require(p.stdout.peek(1) and p.poll() is None,"No response boundary")
        self.clock.cancel()
        p.terminate()
        p.wait(timeout=15)
        p.stdin.close()
        p.stdout.close()
        p.stderr.close()
        require(p.returncode!=0,"Expected an interrupted primary")

    def stop(self):
        self.clock.cancel()
        if self.proc.poll() is None:
            self.proc.stdin.close()
            try:
                self.proc.wait(timeout=20)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait(timeout=10)
                raise
        require(self.proc.returncode==0 and not self.proc.stdout.read() and not self.proc.stderr.read(),
                "Unclean controller shutdown")


def reservation(key,lane):
    return dict(kind="reserve",id=key,job="job-"+key,direction=lane,source="src-"+key,
                arrival="arr-"+key,child="child-"+key,credit="credit-"+key)


def operation(kind,key):
    return dict(kind=kind,id=key)


def wait_for(key,lane):
    return dict(kind="queue",id=key,direction=lane)


def capacity(n):
    return dict(kind="capacity",a=n,b=n)


class Session:
    def __init__(self,label,exe,legacy):
        self.label=label
        self.exe=exe
        self.legacy=legacy
        self.paths={role:cell(fresh(BASE/(label+"-"+role)),role)for role in ROLES}
        self.live={}
        self.events=0
        self.committed=[]
        self.restarts=0
        self.started=time.monotonic()

    def start(self,initial=False):
        require(not self.live,"Prior roles still active")
        for role in ROLES:
            certify(self.exe,self.paths[role])
            self.live[role]=Machine(self.exe,self.paths[role])
        self.primary=self.live["primary"]
        self.observer=self.live["observer"]
        if initial:
            setup=dict(op="init",profile="transfer",world=self.label)
            self.proof=self.observer.query(setup,"CHECKPOINT")["proof"]
            initial=self.primary.query(dict(setup,proof=self.proof),"INITIALIZED")
            require(initial["tip"]==self.proof["tip"]==self.proof["covered"]==1000 and
                    initial["tip_hash"]==self.proof["tip_hash"] and self.proof["epoch"]==7,"Wrong genesis")
        else:
            self.restarts+=1
            saved=self.observer.query(dict(op="status"),"CHECKPOINT")["proof"]
            require(saved==self.proof,"Observer changed on restart")

    def stop(self):
        failed=[]
        for role,machine in self.live.items():
            try:
                machine.stop()
            except Exception:
                failed.append(role)
        self.live.clear()
        require(not failed,"Unclean role exits "+str(failed))

    def restart(self,upgrade=None):
        self.stop()
        if upgrade:
            self.exe=upgrade
            self.legacy=False
        self.start()

    def primary_call(self,op,expected,ok=True,**rest):
        return self.primary.query(dict(op=op,proof=self.proof,epoch=self.proof["epoch"],**rest),expected,ok)

    def deny(self,cmd,code):
        before=self.primary_call("status","STATUS")["state"]
        self.primary_call("stage",code,False,cmd=cmd)
        require(self.observer.query(dict(op="status"),"CHECKPOINT")["proof"]==self.proof and
                self.primary_call("status","STATUS")["state"]==before,"Unexpected change after denial")

    def ticket(self,cmd,**timing):
        intent=self.primary_call("stage","STAGED",cmd=cmd,**timing)["intent"]
        require(intent["cmd"]==cmd and intent.get("queue_policy")== (None if self.legacy else RULE),
                "Intent or policy mismatch")
        grant=self.observer.query(dict(op="reserve",intent=intent),"RESERVED")
        self.proof=grant["proof"]
        require(self.proof["pending"]==grant["ticket"]["stamp"],"Reservation mismatch")
        return grant["ticket"]

    def commit(self,ticket):
        row=self.primary_call("commit","COMMITTED",ticket=ticket)
        require(row["covered"] is False and row["record"]["begin"]==self.proof["tip"] and
                row["record"]["cmd"]==ticket["intent"]["cmd"] and
                row["record"].get("queue_policy")==ticket["intent"].get("queue_policy"),"Invalid append")
        self.events+=1
        self.committed.append((ticket["intent"]["cmd"],not self.legacy))
        return row["record"]

    def observe(self,row):
        self.proof=self.observer.query(dict(op="observe",record=row),"OBSERVED")["proof"]
        require(self.proof["pending"] is None and self.proof["observed_uncovered"]==1 and
                self.proof["tip"]==row["end"] and self.proof["covered"]==row["begin"],"Observation advanced coverage")

    def cover(self,row):
        self.proof=self.observer.query(dict(op="cover",record=row,epoch=self.proof["epoch"]),"COVERED")["proof"]
        require(self.proof["covered"]==self.proof["tip"]==row["end"] and
                self.proof["covered_hash"]==self.proof["tip_hash"]==row["marker"] and
                self.proof["observed_uncovered"]==0,"Lost coverage")

    def change(self,cmd):
        row=self.commit(self.ticket(cmd))
        self.observe(row)
        self.cover(row)
        return row

    def recover(self,row):
        replay=self.primary.query(dict(op="export",begin=self.proof["tip"]),"RECOVERY_RECORD")["record"]
        require(replay==row,"Reopen resolved to a different transaction")
        self.observe(replay)
        self.cover(replay)

    def lost_accept(self,key):
        token=self.ticket(operation("accept",key))
        self.primary.interrupt_after_response_ready(dict(op="commit",epoch=self.proof["epoch"],
                                                         ticket=token,proof=self.proof))
        del self.live["primary"]
        self.restart()
        row=self.primary.query(dict(op="export",begin=self.proof["tip"]),"RECOVERY_RECORD")["record"]
        require(row["ticket_stamp"]==token["stamp"] and row["cmd"]==token["intent"]["cmd"]
                and row["prev"]==self.proof["tip_hash"] and row["begin"]==self.proof["tip"],
                "Recovered the wrong acceptance")
        self.events+=1
        self.committed.append((token["intent"]["cmd"],not self.legacy))
        self.observe(row)
        self.deny(operation("finish",key),"CHILD_INELIGIBLE")
        self.deny(HEAD,"UNSETTLED_WORK")
        self.cover(row)
        report("LOST_ACCEPT",name=self.label,begin=row["begin"],end=row["end"],marker=row["marker"])
        return row

    def reject(self,ticket,code,**timing):
        receipt=self.primary_call("commit",code,False,ticket=ticket,**timing)["rejection"]
        require(receipt["ticket_stamp"]==ticket["stamp"] and receipt["reason"]==code,"Incorrect rejection")
        if code=="QUEUE_POLICY":
            require(receipt["type"]=="queue-upgrade-rejection" and receipt["legacy_ticket"]==ticket,
                    "Unbound before-append result")
        tip=self.proof["tip"]
        self.proof=self.observer.query(dict(op="reject",rejection=receipt),"REJECTED_BEFORE_COMMIT")["proof"]
        require(self.proof["pending"] is None and self.proof["tip"]==tip,"Refusal changed primary history")

    def balance(self,drained):
        state=self.primary_call("drain","DRAIN")
        require(state["drained"] is drained,"Wrong drain status")
        account=state["accounting"]
        if drained:
            require(not any(account[k]for k in ("sources","arrivals","children","queued","pending")) and
                    account["ordinary"]=={"A":0,"B":0},"Outstanding work after drain")
        return account

    def item(self,key):
        left=self.primary_call("transfer","TRANSFER",id=key)["transfer"]
        right=self.observer.query(dict(op="transfer",id=key),"TRANSFER")["transfer"]
        require(left==right and left["id"]==key,"Transfer views disagree")
        return left

    def ledger(self,expected):
        start=0
        rows=[]
        while True:
            answer=self.primary_call("ledger","LEDGER",start=start)
            require(answer==self.observer.query(dict(op="ledger",start=start),"LEDGER"),"Ledger disagreement")
            require(answer["total"]==len(expected) and len(answer["rows"])==min(16,len(expected)-start),
                    "Bad ledger page")
            rows+=answer["rows"]
            if answer["next"] is None:
                break
            require(answer["next"]==start+16 and len(rows)<len(expected),"Bad ledger continuation")
            start=answer["next"]
        require(len(rows)==len(expected) and {r["id"]:r["outcome"]for r in rows}==expected,"Unknown or missing transfer")
        require(all(r["covered"] and r["source_retired"] and r["arrival_released"]for r in rows),
                "Uncovered or live transfer")
        require(all(r["executions"]==0 for r in rows if r["outcome"]=="aborted"),
                "An aborted transfer executed")
        return rows

    def publish(self):
        self.balance(True)
        event=self.commit(self.ticket(HEAD))
        self.observe(event)
        require(self.balance(False)["pending"]==1,"Missing pending coverage")
        require(self.primary_call("read","READ",id="H1")["root"]=="H0","Exposed before coverage")
        self.cover(event)
        self.restart()
        require(self.primary_call("read","READ",id="H1")["root"]=="H1","Publication not visible after restart")
        return event["marker"]


def read_journal(work,name,role,scope):
    """Walk frames independently after closing both writers."""
    path=work/"data"/name
    require(path.resolve(strict=True)==path and 1000<path.stat().st_size<=32*1024**2,"Journal length")
    raw=path.read_bytes()
    def encoded(value):
        return json.dumps(value,sort_keys=True,separators=(",",":"),ensure_ascii=False).encode()
    header=json.loads(raw[:1000])
    stamp=header.pop("stamp")
    genesis=digest(encoded(dict(version=1,scope=scope,base=1000,head="H0",effect="E0",epoch=7)))
    require(stamp==digest(encoded(header)) and header==dict(type="order-v1",scope=scope,role=role,epoch=7,
            genesis=genesis,base=1000),"Journal header")
    last=genesis
    cursor=1000
    events=[]
    for frame in raw[cursor:].splitlines(keepends=True):
        require(len(frame)<=12288 and frame.endswith(b"\n"),"Truncated or oversize record")
        value=json.loads(frame)
        require(encoded(value)+b"\n"==frame,"Record encoding")
        marker=value["marker"]
        if role=="primary":
            require(value["scope"]==scope and value["type"]=="transaction","Wrong primary scope")
        else:
            require(value["type"]=="checkpoint-event" and value["authority_epoch"]==7,
                    "Unexpected checkpoint envelope")
        require(marker==digest(encoded({k:v for k,v in value.items()if k!="marker"})) and
                value["prev"]==last and value["begin"]==cursor
                and value["end"]==cursor+len(frame),"Discontinuous transfer record")
        events.append(value)
        cursor+=len(frame)
        last=marker
    require(cursor==len(raw) and len(events)<=8192,"Journal not fully accounted for")
    return events,digest(raw)


def compare_journals(x):
    scope=x.proof["scope"]
    primary,ph=read_journal(x.paths["primary"],"catalog.log","primary",scope)
    witness,wh=read_journal(x.paths["observer"],"checkpoint.log","observer",scope)
    expected={"edge-ab":(261,3),"edge-ba":(261,3),"opposite":(17,2),
              "upgrade-written":(4,3),"upgrade-staged":(4,3),"legacy-full":(261,3),"legacy-stop":(6,2)}
    require((x.events,x.restarts)==expected[x.label] and len(x.committed)==len(primary)==x.events,
            "Transfer scenario totals")
    check=witness
    if x.label=="upgrade-staged":
        require([s["action"] for s in witness[:2]]==["reserve","reject"],"Missing old-ticket resolution")
        check=witness[2:]
    require(len(check)==3*len(primary),"Observer event count")
    for i,(event,(cmd,versioned)) in enumerate(zip(primary,x.committed,strict=True)):
        pending,seen,covered=check[3*i:3*i+3]
        require([s["action"]for s in (pending,seen,covered)]==["reserve","observe","cover"] and
                pending["payload"]["ticket_stamp"]==event["ticket_stamp"] and
                all(seen["payload"][k]==event[k] for k in ("begin","end","marker","prev","epoch","ticket_stamp"))
                and covered["payload"]==event,
                "Missing or incorrect acknowledgement")
        require(event["type"]=="transaction" and event["cmd"]==cmd and
                event.get("queue_policy")== (RULE if versioned else None),"Historical command or policy changed")
    require(primary[-1]["end"]==x.proof["covered"] and witness[-1]["end"]==x.proof["journal_end"] and
            witness[-1]["marker"]==x.proof["journal_hash"],"Mismatched final readback")
    return dict(primary=ph,observer=wh),len(witness)


@contextmanager
def run(label,exe,legacy=False):
    require(re.fullmatch("[a-z][a-z0-9-]{0,24}",label),"Invalid scenario name")
    x=Session(label,exe,legacy)
    try:
        x.start(initial=True)
        yield x
    except Exception:
        try:
            x.stop()
        except Exception as close_error:
            report("ROLE_CLEANUP",name=label,reason=type(close_error).__name__)
        raise
    else:
        x.stop()
    receipts,observer_events=compare_journals(x)
    report("ROLE_RESULT",name=label,events=x.events,observer_events=observer_events,restarts=x.restarts,covered=x.proof["covered"],
           executable=sha(x.exe),journals=receipts,elapsed=round(time.monotonic()-x.started,3))


def fill(session,n):
    expected={}
    for i in range(n):
        key="retired-"+str(i)
        session.change(reservation(key,"AB" if i%2==0 else "BA"))
        session.change(operation("abort",key))
        expected[key]="aborted"
    return expected


def edge(exe,lane):
    with run("edge-"+lane.lower(),exe) as x:
        expected=fill(x,126)
        x.change(capacity(1))
        x.change(reservation("busy",lane))
        x.change(wait_for("prior",lane))
        x.deny(HEAD,"UNSETTLED_WORK")
        x.change(operation("abort","busy"))
        expected["busy"]="aborted"
        x.restart()
        require(x.balance(False)["queued"]=={"prior":1},"Lost claim after reopen")
        x.deny(reservation("late",lane),"RESERVATION_LIMIT")
        x.deny(reservation("cross","AB" if lane=="BA" else "BA"),"RESERVATION_LIMIT")
        x.change(reservation("prior",lane))
        answer=x.lost_accept("prior")
        x.change(operation("finish","prior"))
        expected["prior"]="accepted"
        row=x.item("prior")
        require(row["executions"]==1 and row["covered"] and row["terminal_marker"]==answer["marker"],
                "Accepted child not applied once")
        for kind in ("finish","abort"):
            again=x.primary_call("stage","EXISTING",cmd=operation(kind,"prior"))
            require(again["transfer"]==row,"Lost response changed the original result")
        x.change(capacity(0))
        x.deny(wait_for("overflow",lane),"RESERVATION_LIMIT")
        x.balance(True)
        snapshot=x.ledger(expected)
        x.publish()
        require(x.ledger(expected)==snapshot,"Ledger changed on publication")
        report("ROW_LIMIT",lane=lane,rows=len(snapshot),reopen=True,executions=sum(v["executions"]for v in snapshot))


def opposite(exe):
    with run("opposite",exe) as x:
        x.change(capacity(0))
        for lane in ("AB","BA"):
            for symbol in ("z","a"):
                x.change(wait_for(symbol+lane,lane))
        x.change(capacity(1))
        for lane in ("BA","AB"):
            x.deny(reservation("a"+lane,lane),"QUEUE_ORDER")
            x.deny(reservation("new"+lane,lane),"QUEUE_ORDER")
            x.change(reservation("z"+lane,lane))
        x.restart()
        state=x.balance(False)
        require(len(state["sources"])==len(state["arrivals"])==2 and
                state["queued"]=={"aBA":1,"aAB":1},"Opposite-lane accounting")
        for lane in ("AB","BA"):
            x.change(operation("abort","z"+lane))
            x.change(reservation("a"+lane,lane))
        x.change(operation("accept","aBA"))
        x.change(wait_for("stop","AB"))
        cancel=x.change(dict(kind="cancel"))
        x.deny(reservation("subsequent","AB"),"CANCELED")
        x.change(operation("abort","aAB"))
        x.change(operation("finish","aBA"))
        x.restart()
        closed=x.item("stop")
        require(closed["outcome"]=="withdrawn" and closed["executions"]==0 and closed["covered"]
                and closed["terminal_marker"]==cancel["marker"] and closed["terminal_end"]==cancel["end"]
                and x.balance(True)["withdrawn"]==["stop"],"Unconfirmed cancellation")
        x.deny(HEAD,"CANCELED")
        rows=x.ledger({"zAB":"aborted","zBA":"aborted","aAB":"aborted","aBA":"accepted"})
        require(not any(v["executions"] for v in rows) and x.item("aBA")["child_state"]=="canceled",
                "Cancellation allowed execution")


def move_old_ticket(old,current,appended):
    with run("upgrade-written" if appended else "upgrade-staged",old,True) as x:
        token=x.ticket(capacity(0))
        if appended:
            record=x.commit(token)
        x.restart(current)
        if appended:
            attempt=x.primary_call("commit","RESTORE_REQUIRED",False,ticket=token)
            require("rejection" not in attempt,"An appended ticket was released")
            x.recover(record)
        else:
            x.reject(token,"QUEUE_POLICY")
            require(x.proof["tip"]==1000,"An uncommitted ticket advanced the ledger")
            x.change(capacity(0))
        x.change(wait_for("carry","BA"))
        x.deny(HEAD,"UNSETTLED_WORK")
        x.change(operation("abort","carry"))
        x.restart()
        item=x.item("carry")
        require(item["outcome"]=="withdrawn" and item["executions"]==0 and item["covered"]
                and item["terminal_end"]>item["queued_end"],"Inconsistent withdrawal")
        x.publish()


def legacy(old,current):
    with run("legacy-full",old,True) as x:
        original=fill(x,128)
        x.change(capacity(0))
        wait=x.change(wait_for("historical","AB"))
        require(x.balance(False)["queued"]=={"historical":1},"No legacy overflow")
        before=x.ledger(original)
        x.restart(current)
        x.deny(HEAD,"UNSETTLED_WORK")
        require(x.item("historical")["outcome"]=="waiting","Lost pre-upgrade wait")
        x.change(capacity(1))
        x.deny(reservation("historical","AB"),"RESERVATION_LIMIT")
        closed=x.change(operation("abort","historical"))
        x.restart()
        receipt=x.item("historical")
        require(receipt["outcome"]=="withdrawn" and receipt["executions"]==0 and
                receipt["queued_end"]==wait["end"]<receipt["terminal_end"]==closed["end"] and
                receipt["terminal_marker"]==closed["marker"] and receipt["covered"],"Legacy wait erased")
        require(x.primary_call("stage","EXISTING",cmd=operation("abort","historical"))["transfer"]==receipt,
                "Second withdrawal changed the receipt")
        require(x.balance(True)["withdrawn"]==["historical"] and x.ledger(original)==before,
                "Old ledger changed")
        x.publish()


def old_cancellation(old,current):
    with run("legacy-stop",old,True) as x:
        x.change(capacity(0))
        x.change(wait_for("west","BA"))
        x.change(wait_for("east","AB"))
        former=x.change(dict(kind="cancel"))
        x.restart(current)
        for key in ("east","west"):
            require(x.item(key)["outcome"]=="waiting","Backdated terminal status")
            x.change(operation("abort",key))
            require(x.item(key)["terminal_end"]>former["end"],"Retroactive withdrawal")
        x.restart()
        require(x.balance(True)["withdrawn"]==["east","west"],"Lost withdrawals")
        x.deny(HEAD,"CANCELED")


def reference(commit,tree,inventory,lock,replay_lock):
    # Rebuild the published predecessor separately for the transition tests.
    source=q.root/"previous"
    command("prior-tree","git","-c","core.autocrlf=false","-c","core.longpaths=true","worktree","add",
            "--detach",source,commit,cwd=q.control)
    require(command("prior-hash","git","log","-1","--format=%H %T",cwd=source)==commit+" "+tree,
            "Different predecessor")
    def verify(when):
        names=command("previous-index-"+when,"git","ls-files","-z",cwd=source).rstrip("\0").split("\0")
        require(len(set(names))==len(names)==876 and all((source/n).resolve(strict=True)==source/n
                for n in names),"Unexpected predecessor paths")
        body="".join(sha(source/n)+"  "+n+"\n" for n in sorted(names)).encode()
        require(digest(body)==inventory and sha(source/"Cargo.lock")==lock and
                sha(source/"qualification/Cargo.lock")==replay_lock and
                not command("prior-clean-"+when,"git","status","--porcelain","--untracked-files=all",cwd=source),
                "Predecessor verification")
    verify("before")
    target=fresh(q.root/"previous-target")
    epoch=command("prior-epoch","git","show","-s","--format=%ct",commit,cwd=source)
    command("prior-release","cargo","build","--locked","--offline","--release","--manifest-path",
            "qualification/Cargo.toml",extra=dict(CARGO_TARGET_DIR=str(target),SOURCE_DATE_EPOCH=epoch),
            cwd=source,timeout=1200)
    verify("after")
    return target/"release/TwinReplay.exe"


def exercise_roles(exe,commit,tree,inventory,lock,replay_lock,gate):
    require(os.name=="nt" and os.environ.get("GITHUB_REPOSITORY_ID")=="1509603043"
            and os.environ.get("GITHUB_JOB")=="windows" and os.environ.get("RUNNER_ENVIRONMENT")=="github-hosted"
            and os.environ.get("NTW_PUBLIC_DISPATCH")=="verified" and q.root==Path("C:/ntw-S5-verified")
            and exe==q.target/"release/TwinReplay.exe" and exe.resolve(strict=True)==exe,"Hosted release only")
    fresh(BASE.parent)
    fresh(BASE)
    now=sha(exe)
    for lane in ("AB","BA"):
        gate("release-last-"+lane,lambda:edge(exe,lane))
    gate("release-opposite",lambda:opposite(exe))
    old=gate("prior-build",lambda:reference(commit,tree,inventory,lock,replay_lock))
    require(old and old.is_file() and old.resolve(strict=True)==old and sha(old)!=now,"No independent predecessor")
    prior=sha(old)
    report("UPGRADE_PAIR",before=commit,previous=prior,current=now)
    gate("release-pending",lambda:move_old_ticket(old,exe,False))
    gate("release-appended",lambda:move_old_ticket(old,exe,True))
    gate("release-legacy",lambda:legacy(old,exe))
    gate("release-canceled",lambda:old_cancellation(old,exe))
    require(sha(old)==prior and sha(exe)==now,"Release executable drift")
