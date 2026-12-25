"""Require matching complete desktop packages from both hosted jobs."""
import json
import os
from pathlib import Path
import re


def expect(ok, message):
    if not ok:
        raise ValueError(message)


def strict_json(text):
    def unique(pairs):
        value = dict(pairs)
        expect(len(value) == len(pairs), "Duplicate receipt field")
        return value
    return json.loads(text, object_pairs_hook=unique)


def sha256(value):
    return isinstance(value, str) and re.fullmatch("[0-9a-f]{64}", value) is not None


def encode(record):
    return json.dumps(record, sort_keys=True, separators=(",", ":"), allow_nan=False)


def validate(item, lane, stage, run, control, spec, epoch):
    expected = dict(lane=lane, run=run, control=control, stage=stage, commit=spec["head"],
                    tree=spec["tree"], lock=spec["lock_sha256"], inventory=spec["source_sha256"],
                    epoch=epoch, time=epoch, raw=True)
    numbers = {"length", "files", "file_bytes", "archive_bytes"}
    values = {"worker", "reader", "compiler", "runner", "cli", "desktop", "pair", "capture_pair",
              "capture_desktop", "manifest", "sized_manifest", "archive", "profile", "dlltool"} | numbers
    if stage == "S4":
        values.add("extension")
    expect(isinstance(item, dict) and set(item) == set(expected) | values, "Receipt schema")
    for key, value in expected.items():
        expect(type(item[key]) is type(value) and item[key] == value, "Unexpected field " + key)
    for key in numbers:
        expect(type(item[key]) is int and item[key] > 0, "Invalid size " + key)
    expect(item["files"] == (210 if stage == "S4" else 209), "Unexpected package size")
    expect(item["archive_bytes"] > item["file_bytes"] > item["length"], "Inconsistent sizes")
    expect(item["capture_pair"] != item["pair"] and item["capture_desktop"] != item["desktop"],
           "Capture must be separate")
    for key in values - numbers:
        expect(sha256(item[key]), "Invalid digest " + key)


def compare(left, right, stage, run, control, spec, epoch):
    validate(left, "native", stage, run, control, spec, epoch)
    validate(right, "package", stage, run, control, spec, epoch)
    expect(left["runner"] != right["runner"], "Distinct runner identities required")
    for key in sorted(set(left) - {"lane", "runner"}):
        expect(left[key] == right[key], "Independent jobs disagree on " + key)
    return {key: left[key] for key in left if key not in ("lane", "runner")}


def check_reference(common, reference):
    stage = common["stage"]
    expect(set(reference) == {"control", "run", "stages"}
           and set(reference["stages"]) == {"S1", "S2", "S3", "S4"}, "Reference schema")
    expect(re.fullmatch("[1-9][0-9]+", reference["run"]) and reference["run"] != common["run"]
           and re.fullmatch("[0-9a-f]{40}", reference["control"]), "Separate reference required")
    fields = ("commit", "epoch", "compiler", "worker", "length")
    expected = reference["stages"][stage]
    expect(set(expected) == set(fields), "Reference fields")
    for key in fields:
        expect(type(expected[key]) is type(common[key]) and expected[key] == common[key],
               "Standalone build disagrees on " + key)


def check_inputs(common, inputs, worker_run):
    expect(set(inputs) == {"control", "run", "stages"}
           and set(inputs["stages"]) == {"S1", "S2", "S3", "S4"}, "Input reference schema")
    expect(re.fullmatch("[1-9][0-9]+", inputs["run"])
           and inputs["run"] not in (worker_run, common["run"])
           and re.fullmatch("[0-9a-f]{40}", inputs["control"]), "Independent input build required")
    fields = {"commit", "worker", "reader"}
    if common["stage"] == "S4":
        fields.add("extension")
    expected = inputs["stages"][common["stage"]]
    expect(set(expected) == fields, "Input reference fields")
    for key in sorted(fields):
        expect(common[key] == expected[key], "Input build disagrees on " + key)


def check_desktop(common, data, prior_runs):
    expect(set(data) == {"control", "stages"} and set(data["stages"]) == {"S1", "S2", "S3", "S4"},
           "Package reference schema")
    expect(re.fullmatch("[0-9a-f]{40}", data["control"]) and data["control"] != common["control"],
           "Prior package build required")
    ref = data["stages"][common["stage"]]
    fields = {"commit", "files", "cli", "desktop", "pair", "capture_pair", "capture_desktop",
              "manifest", "sized_manifest", "archive", "file_bytes", "archive_bytes", "profile", "dlltool"}
    expect(set(ref) == fields | {"run"}, "Package reference fields")
    expect(re.fullmatch("[1-9][0-9]+", ref["run"]) and ref["run"] not in (*prior_runs, common["run"]),
           "Separate package run required")
    for key in sorted(fields):
        expect(type(common[key]) is type(ref[key]) and common[key] == ref[key],
               "Previous package disagrees on " + key)
    return ref["run"]


def main():
    env = os.environ
    expect(env.get("GITHUB_REPOSITORY_ID") == "1509603043"
           and env.get("RUNNER_ENVIRONMENT") == "github-hosted"
           and env.get("GITHUB_REF") == "refs/heads/main"
           and env.get("GITHUB_EVENT_NAME") == "workflow_dispatch"
           and env.get("GITHUB_REPOSITORY") == "tanveerahamed-labs/network-twin-windows"
           and env.get("GITHUB_ACTOR_ID") == "150244631"
           and env.get("NTW_PUBLIC_DISPATCH") == "verified"
           and env.get("GITHUB_RUN_ATTEMPT") == "1"
           and env.get("BUILD_RESULT") == "success", "Hosted build jobs must both pass")
    stage = env["QUALIFY_STAGE"]
    spec = strict_json(Path(__file__).with_name("candidates.json").read_text("utf8"))[stage]
    epoch = int(env["EXPECTED_EPOCH"])
    expect(0 < epoch < 2**32, "Invalid commit time")
    common = compare(strict_json(env["NATIVE_RECEIPT"]), strict_json(env["PACKAGE_RECEIPT"]),
                     stage, env["GITHUB_RUN_ID"], env["GITHUB_SHA"], spec, epoch)
    reference = strict_json(Path(__file__).with_name("worker-pins.json").read_text("utf8"))
    check_reference(common, reference)
    inputs = strict_json(Path(__file__).with_name("reader-pins.json").read_text("utf8"))
    check_inputs(common, inputs, reference["run"])
    desktop = strict_json(Path(__file__).with_name("distribution-pins.json").read_text("utf8"))
    previous = check_desktop(common, desktop, (reference["run"], inputs["run"]))
    print("NT MATCH", encode({**common, "reference_run": reference["run"],
                              "input_run": inputs["run"], "package_run": previous}))


if __name__ == "__main__":
    main()
