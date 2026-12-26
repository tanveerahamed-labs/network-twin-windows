"""Independent readbacks of the public S5 training fixtures on a hosted Windows VM."""
from contextlib import closing
from hashlib import sha256
import json
import os
from pathlib import Path
import sqlite3
import struct

from qualify import digest, report, require, sha


def pointers(source, review):
    # Reconstruct the keys in the input document, independent of preview text.
    fields=json.loads(source.read_bytes())["input"]
    expected=sorted({p for finding in review["study"]["findings"] for p in finding["witnesses"]})
    require(expected==[r["pointer"] for r in review["anchors"]],"Witness inventory")
    for entry in review["anchors"]:
        item=fields
        pointer=entry["pointer"]
        require(not pointer or pointer.startswith("/"),"Pointer origin")
        for part in pointer.split("/")[1:]:
            part=part.replace("~1","/").replace("~0","~")
            item=item[int(part)] if isinstance(item,list) else item[part]
        text=json.dumps(item,sort_keys=True,ensure_ascii=False,separators=(",",":"))
        require(digest(text.encode())==entry["sha256"] and text[:210]==entry["preview"] and
                entry["truncated"]==(len(text)>210),"Wrong field or truncation")


def ledger(result):
    # The CLI has exited. Read its disposable fast-tier database without a writer.
    require(os.environ["RUNNER_ENVIRONMENT"]=="github-hosted" and os.environ["GITHUB_JOB"]=="windows",
            "Hosted Windows job required")
    db=Path("C:/NetworkTwin/Private/S5/pilots")/("trial-ci-"+os.environ["GITHUB_RUN_ID"])/"pilot.sqlite3"
    require(db.resolve(strict=True)==db and db.is_file() and db.stat().st_nlink==1 and
            all(not Path(str(db)+suffix).exists() or not Path(str(db)+suffix).stat().st_size
                for suffix in ("-wal","-journal")),"Unsettled drill database")
    before=sha(db)
    with closing(sqlite3.connect(db.as_uri()+"?mode=ro&immutable=1",uri=True)) as conn:
        conn.execute("PRAGMA query_only=ON")
        conn.execute("PRAGMA trusted_schema=OFF")
        def rows(query):
            return list(conn.execute(query))
        def word(*items):
            return struct.pack("<"+"I"*len(items),*items)
        require(rows("PRAGMA integrity_check")==[("ok",)] and not rows("PRAGMA foreign_key_check"),
                "Receipt database consistency")
        require(rows("PRAGMA application_id")==[(0x54503031,)] and rows("PRAGMA user_version")==[(1,)],
                "Unexpected ledger identity")
        days=[]
        checkpoint=bytes(32)
        for day in range(1,31):
            checkpoint=sha256(b"pilot-day-v1"+word(day,5000)+checkpoint).digest()
            days.append((day,5000,checkpoint))
        require(rows("SELECT day,receipts,digest FROM history ORDER BY day")==days,"History mismatch")
        expected=[]
        markers=[]
        covered=[]
        chain=checkpoint
        for block,(a,b,epoch) in enumerate(((0,3750,1),(3750,3758,1),(3758,5000,2)),1):
            for first in range(a,b,6):
                ids=range(first,min(first+6,b))
                batch=len(markers)+1
                meta=(batch,first,len(ids),epoch,block)
                hashes=[]
                for i in ids:
                    device,slot=divmod(i,50)
                    count=20 if device<98 else 20000
                    size=count*150+41943+int(slot<2)
                    record=(i,device,slot,count,size)
                    identity=sha256(b"pilot-item-v1"+word(5000,*record)).digest()
                    expected.append((*record,identity,batch,epoch))
                    hashes.append(identity)
                token=sha256(b"pilot-batch-v1"+word(*meta)+b"".join(hashes)).digest()
                markers.append((*meta,token))
                chain=sha256(b"pilot-link-v1"+chain+token).digest()
            covered.append((b,chain))
        root=sha256(b"pilot-root-v1"+word(5000,6,1)+checkpoint+chain).digest()
        require(rows("SELECT id,device,slot,rows,raw_bytes,hash,batch_id,epoch FROM receipt ORDER BY id")==expected,
                "A receipt differed from the schedule")
        require(rows("SELECT batch_id,first_id,n,epoch,commit_id,digest FROM batch ORDER BY batch_id")==markers
                and rows("SELECT position,digest FROM cover ORDER BY position")==covered,"Batch/coverage mismatch")
        require(rows("SELECT id,hash,resolved_epoch FROM lost_ack ORDER BY id")==
                [(n,expected[n][5],2) for n in range(3750,3758)] and
                not rows("SELECT id FROM stage") and not rows("SELECT id FROM probe"),"Leftover or incorrect work")
        require(rows("SELECT singleton,scheduled,batch_limit,active,epoch,phase,checkpoint,accepted,"
                     "claimed_rows,claimed_bytes,root FROM control")==
                [(1,5000,6,1,2,"published",checkpoint,5000,2098000,524415200,root)],"Ledger metadata")
        require(root.hex()==result["root"] and chain.hex()==result["acceptance_digest"] and
                checkpoint.hex()==result["history_checkpoint"],"Receipt summary mismatch")
    require(sha(db)==before,"Readback changed the receipt file")
    report("LEDGER",days=len(days),receipts=len(expected),batches=len(markers),commits=len(covered),
           resolved=8,root=root.hex(),sqlite=sqlite3.sqlite_version,file=before)
