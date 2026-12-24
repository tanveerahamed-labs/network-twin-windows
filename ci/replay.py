"""Measure a standalone Windows worker on a separate fresh host."""
from pathlib import Path
import os
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import qualify as q


def main():
    q.initialize(("replay",))
    q.set_build_time()
    worker = q.build_worker()
    q.verify_sources("after")
    q.report("REPLAY", stage=q.stage, commit=q.spec["head"], control=os.environ["GITHUB_SHA"],
             run=os.environ["GITHUB_RUN_ID"], worker=worker, compiler=q.compiler_sha,
             epoch=int(q.environment["SOURCE_DATE_EPOCH"]),
             runner=q.digest(os.environ["RUNNER_NAME"].encode()))


if __name__ == "__main__":
    main()
