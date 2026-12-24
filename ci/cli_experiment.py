"""Reproduce the two archived S1 CLI hashes with only Cargo selection varied."""
from pathlib import Path
import json
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import qualify as q
from worker_image import fingerprint

ALONE = "18784ce656115737ec7d076f73ac1e512bacd867e4e19211f7f2782ff382322d"
PACKAGED = "d80d1987eff941649ed4e11e9a07b1676385cdbd88f7c34b66ecc4f8549b3740"


def measure(name, args, markers):
    text = q.execute(name, ["cargo", "build", "--locked", "--offline", "-j", "2",
                            "--message-format=json", *args], extra=markers)
    artifacts = [json.loads(line) for line in text.splitlines() if line.strip()]
    q.require(artifacts[-1].get("reason") == "build-finished" and artifacts[-1].get("success") is True, "Incomplete build")
    features = {}
    cli = q.target/"debug"/"twin.exe"
    selected = []
    for msg in artifacts:
        if msg.get("reason") != "compiler-artifact":
            continue
        target = msg["target"]
        if msg.get("executable") and Path(msg["executable"]) == cli:
            selected.append(msg)
        if "lib" in target["kind"] or "proc-macro" in target["kind"]:
            key = (msg["package_id"], target["name"])
            features.setdefault(key, set()).add(tuple(sorted(msg["features"])))
    q.require(len(selected) == 1 and features, "Missing CLI or dependency records")
    image = fingerprint(cli, q.root)
    q.report("CLI_SAMPLE", label=name, args=args, fresh=selected[0]["fresh"],
             target_features=selected[0]["features"], deps=len(features), **image)
    q.require(image["coff_time"] == int(q.environment["SOURCE_DATE_EPOCH"])
              and image["checksum_valid"] and image["raw_sha256"] == q.sha(cli), "Invalid CLI")
    return image["raw_sha256"], features


def main():
    q.initialize(("probe",))
    q.require(q.stage == "S1", "Use the pinned S1 experiment")
    q.set_build_time()
    markers = q.build_inputs()
    single = ["-p", "twin-cli"]
    both = [*single, "-p", "twin-desktop"]
    a, features_a = measure("alone-before", single, markers)
    b, features_b = measure("paired-before", both, markers)
    changes = []
    for key in sorted(features_a.keys() & features_b.keys()):
        if features_a[key] == features_b[key]:
            continue
        added = sorted(set().union(*features_b[key]) - set().union(*features_a[key]))
        lost = sorted(set().union(*features_a[key]) - set().union(*features_b[key]))
        if added or lost:
            changes.append(key[1])
            q.report("FEATURE", dependency=key[1], added=added, removed=lost)
    # Target only the CLI while retaining the same two package selections.
    c, _ = measure("both-cli-only", [*both, "--bin", "twin"], markers)
    again_a, _ = measure("alone-after", single, markers)
    again_b, _ = measure("paired-after", both, markers)
    folder, parts = q.package(q.xtask("ordinary", "build"), "ordinary")
    q.verify_marker(parts, markers)
    q.verify_sources("after")
    q.report("EXPERIMENT", alone=a, together=b, only_binary=c, repeated_alone=again_a,
             repeated_together=again_b, verified_cli=parts["twin.exe"], pair=folder.name,
             changed_features=sorted(set(changes)), commit=q.spec["head"])
    q.require(a == again_a == ALONE and b == again_b == parts["twin.exe"] == PACKAGED,
              "The historical split was not reproduced")


if __name__ == "__main__":
    main()
