"""Two-runner experiment. No executable is exported, edited, or used as a release."""
from pathlib import Path
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
import qualify as q
from worker_image import fingerprint


def main():
    lane = q.initialize()
    q.require(q.stage == "S4", "Use the pinned S4 control")
    q.require("SOURCE_DATE_EPOCH" not in q.environment, "Unexpected source-date override")
    epoch = int(q.command("epoch", "git", "show", "-s", "--format=%ct", "HEAD"))
    q.require(0 < epoch < 4294967175, "Invalid Git time")
    worker = q.target/"debug"/"twin-worker.exe"
    results = {}
    for label, value in [("default1", None), ("default2", None),
                         ("fixed1", epoch), ("shifted", epoch+120), ("fixed2", epoch)]:
        if results:
            q.require(q.target.resolve() == q.root/"t", "Not the disposable target")
            q.command("refresh-"+label, "cargo", "clean", "--locked", "--offline",
                      "--target-dir", q.target, "-p", "twin-worker")
            q.require(not worker.exists(), "The last worker was not retired")
            time.sleep(1.2)
        env = {} if value is None else {"SOURCE_DATE_EPOCH": str(value)}
        started = int(time.time())
        q.command("build-"+label, "cargo", "build", "--locked", "--offline", "--jobs", "2",
                  "-p", "twin-worker", extra=env)
        ended = int(time.time())
        record = fingerprint(worker, q.root)
        q.require(record["raw_sha256"] == q.sha(worker), "Image changed during measurement")
        q.report("OBSERVATION", label=label, requested=value, started=started, ended=ended,
                 lane=lane, **record)
        results[label] = record
    q.verify_sources("after")
    first, second, fixed, shift, repeat = results.values()
    q.report("EXPERIMENT", different=first["raw_sha256"] != second["raw_sha256"],
             same_outside_headers=all(row["diagnostic_ranges"] == first["diagnostic_ranges"]
                                      for row in results.values()),
             epochs=[r["coff_time"] for r in results.values()],
             controlled=(fixed["raw_sha256"] == repeat["raw_sha256"] != shift["raw_sha256"]),
             commit=q.spec["head"], epoch=epoch, lane=lane)


if __name__ == "__main__":
    main()
