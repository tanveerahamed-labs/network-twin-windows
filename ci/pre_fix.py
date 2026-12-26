"""Manual, negative regression run on the last unchanged application code.

The test tree adds public synthetic tests only. Every original mismatch remains
a failure. This dispatch is separate from the full application verification.
"""
import json
from pathlib import Path
import re
import subprocess

import qualify as q
from qualify import require, report, sha, digest, command, execute

BASE = "59b64057a1d47b08aeb9d021fb978ef8490e872d"
BASE_TREE = "b65500cda289e45c55fb1010cdd1238d115d0f4e"
BASE_PAIR = "58f741822896325650b55a85afc998260814ec6b9dcea27f3aac6b1a42bde957"
TESTS_ONLY = dict(head="f447e8709696ad40ed8911b222cc522ceb9bffd2",
                  tree="3516fc27aa063acb669745cafbcb7cd25462a78a",
                  source_sha256="572f6021fda9c617db9b46f1a8fc542827fec8910f68f41e58c35221af992777",
                  files=878)
CLI = "decisions::"
ORDER = "order::transfer_tests::"
# Expected assertions against the unmodified implementation. Every case must
# subsequently pass under its original identity on the repair.
RED = {
    CLI+"warehouse_requires_one_common_assignment_on_reopen": "warehouse",
    CLI+"a_closed_nonempty_shortfall_is_a_failure_on_either_side": "minimum",
    CLI+"opposed_device_evidence_is_retained_in_both_orders": "device",
    CLI+"a_disputed_field_does_not_clear_a_separate_failure": "device",
    ORDER+"full_table_refuses_an_unserviceable_wait_before_acknowledgment": "transfer",
    ORDER+"an_acknowledged_wait_owns_the_last_row_across_lanes": "transfer",
    ORDER+"opposed_lanes_make_progress_in_admission_order": "transfer",
    ORDER+"admission_never_steals_a_transfer_identity": "transfer",
    ORDER+"cancellation_settles_waiters_without_executing_children": "transfer",
    ORDER+"reopened_journals_preserve_queue_order_and_coverage": "transfer",
}
GREEN = {
    CLI+"aligned_and_independent_warehouse_paths_keep_conditional_success",
    CLI+"exact_population_and_open_inventory_are_different",
}


def check_parent(git):
    ref="refs/remotes/origin/repair/S1-S5"
    candidate=TESTS_ONLY["head"]
    require(git("red-history","log","-1","--format=%H %T %P",candidate)==
            f'{candidate} {TESTS_ONLY["tree"]} {BASE}',"Unexpected test history")
    git("red-ancestor","merge-base","--is-ancestor",candidate,ref)
    require(git("red-files","diff","--name-only",BASE,candidate).splitlines()==[
        "crates/twin-cli/tests/paired.rs","crates/twin-cli/tests/paired/decisions.rs",
        "qualification/src/order.rs","qualification/src/order/transfer_tests.rs"],
        "Unexpected tests-only patch")
    report("TEST_PARENT",source=BASE,tree=BASE_TREE,tests=candidate)


def collect(prefix,text):
    results={}
    # libtest can embed a second harness's complete transcript in a failure
    # description. Only the parent status section owns result identities.
    parent,_,_=text.partition("\nfailures:")
    for name,status in re.findall(r"^test (\S+) \.\.\. (ok|FAILED|ignored)(?:,.*)?$",parent,re.M):
        require(name not in results,"Repeated test identity")
        results[name]=status
    expected={name:("FAILED" if name in RED else "ok")
              for name in set(RED)|GREEN if name.startswith(prefix)}
    for name in sorted(expected):
        report("REPRO_CASE",name=name,category=RED.get(name,"control"),
               expected=expected[name],observed=results.get(name,"missing"))
    require(results==expected,"Unexpected regression or control results")
    target=len(results)
    count=list(results.values()).count("FAILED")
    summary=f"test result: FAILED. {target-count} passed; {count} failed; 0 ignored; 0 measured;"
    require(count and text.rstrip().splitlines()[-1].startswith(summary),"Missing outer failing test summary")
    return results


def subset(label,prefix,args,extra):
    output=execute(label+"-compile",["cargo","test",*args,"--no-run","--message-format=json"],
                   extra=extra,timeout=2700)
    target="paired" if prefix==CLI else "TwinReplay"
    binaries=[Path(j["executable"]) for j in map(json.loads,output.splitlines()) if
              j.get("reason")=="compiler-artifact" and j.get("executable") and
              j["profile"]["test"] and j["target"]["name"]==target]
    require(len(binaries)==1 and binaries[0].resolve(strict=True).is_relative_to(q.target),
            "Unbound regression harness")
    exe=binaries[0]
    listed=command(label+"-list",exe,prefix,"--list","--format","terse",cwd=q.trial,extra=extra,timeout=120)
    names=re.findall(r"^(\S+): test$",listed,re.M)
    require(sorted(names)==sorted(n for n in set(RED)|GREEN if n.startswith(prefix)),"Regression roster")
    before=sha(exe)
    result=subprocess.run([exe,prefix,"--test-threads=1"],stdin=subprocess.DEVNULL,
                          cwd=q.trial,env={**q.environment,**extra},capture_output=True,timeout=600)
    report("REPRO_RUN",group=label,exe=exe.name,sha256=before,exit=result.returncode,
           stdout=digest(result.stdout),stderr=digest(result.stderr))
    out=q.decode(result.stdout)
    for line in (out+"\n"+q.decode(result.stderr)).splitlines():
        if line.strip().startswith(("thread ","left:","right:","assertion ","called ","Error:","test result:","test ")):
            report("REPRO_DETAIL",group=label,detail=line[:300])
    require(result.returncode==101 and sha(exe)==before,"Expected failing Rust assertions")
    return collect(prefix,out)


def reproduce(package,offline,replay):
    require(q.stage=="S5" and q.spec["head"]==TESTS_ONLY["head"],"Test tree required")
    issues=[]
    cases={}
    try:
        command("red-fmt","cargo","fmt",*replay,"--all","--","--check")
        cases.update(subset("standalone",ORDER,[*replay,*offline,"--release","--bin","TwinReplay"],{}))
    except Exception as e:
        issues.append("standalone")
        report("REPRO_ISSUE",group="standalone",reason=str(e)[:300])
    try:
        pair,parts,files=package(execute("red-stage",["cargo","run",*offline,"-p","xtask","--","build"],
                                        timeout=3600))
        report("REPRO_PACKAGE",pair=pair.name,prior=BASE_PAIR,same=pair.name==BASE_PAIR)
        pins=dict(TWIN_PAIR=str(pair),TWIN_WORKER_PIN=parts["twin-worker.exe"],
                  TWIN_MODULE_PIN=parts["orders-reader.wasm"],TWIN_EXTEND_PIN=parts["extend-reader.wasm"])
        cases.update(subset("paired-decisions",CLI,[*offline,"-p","twin-cli","--features","paired-tests",
                                                  "--test","paired"],pins))
        require(all(sha(pair/name)==info[1] for name,info in files.items()),"Staged fixture changed")
    except Exception as e:
        issues.append("paired-decisions")
        report("REPRO_ISSUE",group="paired-decisions",reason=str(e)[:300])
    q.verify_sources("after")
    report("REPRO_FINISH",tests=TESTS_ONLY["head"],issues=issues,app=BASE,
           failed=sorted(k for k,v in cases.items() if v=="FAILED"),
           passed=sorted(k for k,v in cases.items() if v=="ok"))
    require(not issues and len(cases)==len(RED)+len(GREEN),"Incomplete defect evidence")
    # This diagnostic never turns an application test failure into a passing build.
    if any(status=="FAILED" for status in cases.values()):
        raise SystemExit("Regression assertions failed on the pre-fix tree. See REPRO_FINISH for the actual results.")
