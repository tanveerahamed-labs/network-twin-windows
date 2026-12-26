"""Cross-check synthetic decisions independently through the staged and restored readers."""
from collections import Counter
from copy import deepcopy
from itertools import product
import json
import re
import subprocess

import qualify as q
from qualify import digest, fresh, report, require, sha

BITS = (False,True)


def seed(folder,name,args):
    path=folder/(name+".json")
    result=subprocess.run([q.binary,*args,"--emit",path.name],cwd=folder,env=q.environment,
                          stdin=subprocess.DEVNULL,capture_output=True,timeout=140)
    require(result.returncode==0 and path.is_file() and path.resolve()==path,"Missing public example "+name)
    data=json.loads(path.read_bytes())
    require(isinstance(data,dict),"Invalid public example")
    return data


def variations(family,where,additional=False):
    if family=="warehouse":
        original=seed(where,"compare",["explain","compare","--case","narrow"])
        for shared,a,b,reverse in product(BITS,repeat=4):
            doc=deepcopy(original)
            pair=doc["evidence"]["input"]
            inp=pair["candidate"]
            pair["baseline"]=deepcopy(inp)
            inp["support"].update(path_a="unknown",path_b="unknown")
            choices=[
                dict(stage="path_a",variable="spring",available_when=a,source="morning"),
                dict(stage="path_b",variable="spring" if shared else "evening",available_when=b,source="afternoon")]
            inp["card"]["support_choices"]=choices[::-1] if reverse else choices
            worlds=[(x,x) for x in BITS] if shared else list(product(BITS,repeat=2))
            wins=sum(x==a and y==b for x,y in worlds)
            yield doc,dict(shared=shared,a=a,b=b,reverse=reverse),("hold" if wins else "block")
    elif family=="population":
        original=seed(where,"cohorts",["review","cohorts","--case","baseline"])
        sizes,thresholds=(range(1,4),(1,)) if additional else (range(1,5),range(2,5))
        for count,minimum,reverse in product(sizes,thresholds,BITS):
            doc=deepcopy(original)
            inp=doc["evidence"]["input"]
            inp["question"]["minimum"]=minimum
            for key in ("a","b"):
                page=inp[key]["inventory"]["pages"][0]
                prototype=page["rows"][0]
                sample=[]
                for i in range(count):
                    item=deepcopy(prototype)
                    item["key"]["id"]="member-"+str(i)
                    item["witness"]="reading-"+str(i)
                    sample.append(item)
                page.update(last=True,rows=sample[::-1] if reverse else sample)
            yield doc,dict(clients=count,minimum=minimum,reverse=reverse),("block" if count<minimum else "clear")
    elif family=="policy":
        original=seed(where,"platform",["extend","platform","--case","separate-paths"])
        for field in ("route_policy","interface_security"):
            for a,b,fallback,reverse in product(BITS,repeat=4):
                if additional and (field!="route_policy" or fallback):
                    continue
                doc=deepcopy(original)
                entries=doc["input"]["study"]["cloud"]["observations"]
                require(len(entries)==2,"Unexpected path example")
                other=deepcopy(entries[0])
                other.update(id="corroborating-device")
                entries[0][field]=a
                other[field]=b
                entries[1]["route_policy" if additional else "interface_security"]=fallback
                entries.append(other)
                if reverse:
                    entries.reverse()
                outcomes={x and fallback for x in (a,b)}
                grade="hold" if len(outcomes)>1 else ("clear" if True in outcomes else "block")
                options=dict(field=field,a=a,b=b,fallback=fallback,reverse=reverse)
                if additional:
                    options["fallback_field"]="route_policy"
                yield doc,options,grade
    else:
        raise ValueError("Unknown exercise family")


def inspect(family,fields,value):
    if family=="warehouse":
        result=value["analysis"]["result"]
        worlds=result["candidate"]["worlds"]
        require(value["complete"] and len(worlds)==(2 if fields["shared"] else 4),"World count or completion")
        successes=0
        for world in worlds:
            traces={v["subject"]:v["result"] for v in world["traces"]}
            require(len(world["assumptions"])==2,"World assumptions missing")
            successes+=int(traces["a"]==traces["b"]=="clear")
        require(successes==int(not fields["shared"] or fields["a"]==fields["b"]),"Joint world count")
        changes={v["subject"]:v for v in result["changes"]}
        for key in ("a","b"):
            row=changes[key]
            require(row["after"]=="hold" and row["same_question"] and row["selected_pair"],
                    "Individual path or witness lost")
        require(result["isolation"]=="clear" and result["mandatory"]==result["warehouse"],
                "Inconsistent obligation in this isolation-clear fixture")
        return result["warehouse"],dict(alternatives=len(worlds),passing=successes)
    if family=="population":
        cells=value["analysis"]["result"]["cells"]
        count=fields["clients"]
        for x in (cells[1],cells[3]):
            require(x["count_lower"]==x["count_upper"]==count,"Reported bounds do not match member set")
        findings={x["id"]:x for x in value["findings"]}
        main=findings["cohort.population"]
        require(main["witnesses"]==["A","B"] and
                main["verdict"]==value["decision"]==findings["cohort.joint"]["verdict"],
                "Count evidence or joint mismatch")
        return value["decision"],dict(lower=count,upper=count)
    assessment=value["assessment"]
    found={v["id"]:v for v in assessment["findings"]}
    conflict=fields["a"]!=fields["b"]
    require(("cloud-conflict" in found)==conflict,"Unexpected conflict classification")
    lane="hold" if conflict else ("clear" if fields["a"] else "block")
    require(found["cloud-primary"]["decision"]==lane,"Incorrect primary evidence")
    require(found["cloud-fallback"]["decision"]==("clear" if fields["fallback"] else "block"),
            "Independent fallback lost")
    if conflict:
        pointers={"/input/study/cloud/observations/"+str(n) for n in (0,2)}
        require(found["cloud-conflict"]["decision"]=="hold" and
                pointers<=set(found["cloud-conflict"]["witnesses"]) and
                pointers<={v["pointer"]for v in value["anchors"]},"Contradiction witnesses missing")
    return assessment["decision"],dict(lane=lane,disputed=conflict)


def run_group(family,restored,invoke,additional=False):
    require(restored and sha(restored/"twin.exe")==sha(q.binary),"No restored application")
    folder=fresh(q.trial/(("boundary-" if additional else "examples-")+family))
    reader=restored/"twin.exe"
    cases=list(variations(family,folder,additional))
    planned={"population":6,"policy":8} if additional else {"warehouse":16,"population":24,"policy":32}
    require(len(cases)==planned[family],"Unexpected population")
    marker="BOUNDARY" if additional else "DECISION"
    errors=[]
    verified=Counter()
    ui=None
    for index,(document,fields,expected) in enumerate(cases):
        here=fresh(folder/str(index))
        try:
            file=here/"case.json"
            body=json.dumps(document,ensure_ascii=False,separators=(",",":")).encode()
            with file.open("xb") as f:
                f.write(body)
            issue,receiver={
                "warehouse":(["explain","compare"],["explain","reopen","--forecast","saved","--workers","16"]),
                "population":(["review","cohorts"],["review","reopen","--review","saved"]),
                "policy":(["extend"],["extend","--review","saved","--workers","4","--export","report.json"]),
            }[family]
            initial,out=invoke(here,issue+["--input",file.name,"--save","saved"])
            snapshot=q.inventory(here/"saved")
            opened,again=invoke(here,receiver,reader=reader)
            require(initial==opened and out==again and file.read_bytes()==body and
                    q.inventory(here/"saved")==snapshot,"Saved result or input changed")
            if family=="policy":
                other=invoke(here,["extend","--workers","16","--input",file.name,"--verify","report.json"],reader=reader)
                require(other==(opened,again) and opened["reader"]==sha(restored/"extend-reader.wasm")
                        and opened["source"]==digest(body),"Independent report verification")
            actual,details=inspect(family,fields,opened)
            identity=(snapshot["question.json"] if family=="warehouse" else
                      opened["revision"] if family=="population" else opened["source"])
            require(re.fullmatch("[a-f0-9]{64}",identity),"Missing review identity")
            report(marker,family=family,index=index,fields=fields,expected=expected,observed=actual,
                   input=digest(body),output=digest(out),reopened=digest(again),identity=identity,details=details)
            require(expected==actual,"Unexpected "+family+" verdict")
            verified[actual]+=1
            choose=(family=="warehouse" and actual=="block" or
                    family=="population" and fields["clients"]==2 and fields["minimum"]==3 or
                    family=="policy" and actual=="hold" and fields["field"]=="route_policy")
            if choose and ui is None:
                ui=dict(folder=here/"saved",identity=identity,decision=actual,digest=digest(out),
                        input=digest(body),index=index)
        except Exception as exc:
            errors.append(index)
            report(marker+"_ERROR",family=family,index=index,reason=str(exc)[:180])
    report(marker+"_TOTAL",family=family,completed=sum(verified.values()),counts=dict(verified),failures=errors)
    require(not errors and sum(verified.values())==planned[family],"Incomplete regression family "+family)
    if additional:
        require(verified==({"clear":6} if family=="population" else {"block":8}),"Boundary outcomes changed")
    else:
        require(ui is not None,"Missing desktop case "+family)
    return ui
