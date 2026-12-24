"""Build the complete set of worker inputs on a fresh, separate Windows host."""
from pathlib import Path
import os
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import qualify as q
import compare


def main():
    q.initialize(("replay",))
    q.set_build_time()
    inputs = q.build_inputs()
    worker = inputs["TWIN_WORKER_PIN"]
    exe = q.target/"debug"/"twin-worker.exe"
    stamp = int(q.environment["SOURCE_DATE_EPOCH"])
    reference = compare.strict_json(Path(__file__).with_name("worker-pins.json").read_text("utf8"))
    common = dict(stage=q.stage, run=os.environ["GITHUB_RUN_ID"], commit=q.spec["head"],
                  compiler=q.compiler_sha, epoch=stamp, worker=worker, length=exe.stat().st_size)
    compare.check_reference(common, reference)
    q.require(q.sha(exe) == worker, "Worker changed")
    anchors = compare.strict_json(Path(__file__).with_name("reader-pins.json").read_text("utf8"))
    common["reader"] = inputs["TWIN_MODULE_PIN"]
    if q.stage == "S4":
        common["extension"] = inputs["TWIN_EXTEND_PIN"]
    compare.check_inputs(common, anchors, reference["run"])
    q.verify_sources("after")
    q.report("REPLAY", stage=q.stage, commit=q.spec["head"], control=os.environ["GITHUB_SHA"],
             run=os.environ["GITHUB_RUN_ID"], worker=worker, compiler=q.compiler_sha,
             epoch=stamp, inputs=inputs,
             runner=q.digest(os.environ["RUNNER_NAME"].encode()))


if __name__ == "__main__":
    main()
