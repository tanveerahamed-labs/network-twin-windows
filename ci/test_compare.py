"""Exercise the comparison with in-memory receipts, never with the tested binaries."""
from copy import deepcopy
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compare


class ReceiptTests(unittest.TestCase):
    def setUp(self):
        self.spec = dict(head="a"*40, tree="b"*40, lock_sha256="c"*64, source_sha256="d"*64)
        self.args = ("S4", "654", "e"*40, self.spec, 1700000000)
        self.left = dict(stage="S4", run="654", control="e"*40, commit="a"*40,
                         tree="b"*40, lock="c"*64, inventory="d"*64,
                         epoch=1700000000, time=1700000000, raw=True,
                         length=5400000, reader="2"*64, extension="3"*64,
                         worker="4"*64, compiler="5"*64, lane="native", runner="6"*64)
        self.left.update(cli="8"*64, desktop="9"*64, pair="a"*64, capture_pair="b"*64,
                         capture_desktop="c"*64, manifest="d"*64, sized_manifest="e"*64,
                         archive="f"*64, profile="0"*64, dlltool="6"*64,
                         files=210, file_bytes=30000000, archive_bytes=30024000)
        self.right = dict(self.left, lane="package", runner="7"*64)
        fields = ("commit", "files", "cli", "desktop", "pair", "capture_pair", "capture_desktop", "manifest",
                  "sized_manifest", "archive", "file_bytes", "archive_bytes", "profile", "dlltool")
        self.packages = dict(control="1"*40, stages={
            st: dict({k: self.left[k] for k in fields}, run="456") for st in ("S1", "S2", "S3", "S4")})
        relevant = ("commit", "epoch", "compiler", "worker", "length")
        self.ref = dict(control="c"*40, run="123", stages={
            stage: {k: self.left[k] for k in relevant} for stage in ("S1", "S2", "S3", "S4")})

        self.inputs = dict(control="b"*40, run="321", stages={
            st: {k: self.left[k] for k in ("commit", "worker", "reader")}
            for st in ("S1", "S2", "S3", "S4")})
        self.inputs["stages"]["S4"]["extension"] = self.left["extension"]

    def paired(self):
        return compare.compare(self.left, self.right, *self.args)

    def test_valid_pair_and_reference(self):
        self.assertEqual(self.paired()["worker"], self.left["worker"])
        compare.check_reference(self.paired(), self.ref)

    def test_two_different_builds(self):
        for key in ("worker", "reader", "extension", "compiler", "length"):
            with self.subTest(key=key):
                changed = dict(self.right, **{key: 5400001 if key == "length" else "0"*64})
                with self.assertRaises(ValueError):
                    compare.compare(self.left, changed, *self.args)

    def test_missing_fields(self):
        for key in self.right:
            with self.subTest(key=key):
                narrowed = dict(self.right)
                del narrowed[key]
                with self.assertRaises(ValueError):
                    compare.compare(self.left, narrowed, *self.args)

    def test_stale_or_invalid_claims(self):
        edits = [("raw", False), ("raw", 1), ("lane", "native"), ("run", "123"),
                 ("runner", self.left["runner"]), ("length", True), ("time", 1700000001),
                 ("epoch", 1700000001), ("stage", "S3"), ("worker", "x"*64),
                 ("control", "8"*40), ("tree", "8"*40), ("commit", "8"*40),
                 ("inventory", "8"*64), ("lock", "8"*64), ("extra", "unexpected")]
        for key, value in edits:
            with self.subTest(key=key):
                with self.assertRaises(ValueError):
                    compare.compare(self.left, dict(self.right, **{key: value}), *self.args)

    def test_two_matching_wrong_hashes(self):
        self.left["worker"] = self.right["worker"] = "0"*64
        with self.assertRaises(ValueError):
            compare.check_reference(self.paired(), self.ref)

    def test_same_run_cannot_supply_reference(self):
        self.ref["run"] = self.left["run"]
        with self.assertRaises(ValueError):
            compare.check_reference(self.paired(), self.ref)

    def test_partial_reference(self):
        for key in self.ref["stages"]["S4"]:
            damaged = deepcopy(self.ref)
            del damaged["stages"]["S4"][key]
            with self.assertRaises(ValueError):
                compare.check_reference(self.paired(), damaged)

    def test_duplicate_json_member(self):
        with self.assertRaises(ValueError):
            compare.strict_json('{"worker": "first", "worker": "second"}')

    def test_missing_inputs(self):
        for text in ("", "{", "[]", "null", "{}"):
            with self.subTest(text=text):
                with self.assertRaises(ValueError):
                    compare.compare(self.left, compare.strict_json(text), *self.args)

    def test_matching_wrong_readers(self):
        for name in ("reader", "extension"):
            wrong = dict(self.paired(), **{name: "0"*64})
            with self.assertRaises(ValueError):
                compare.check_inputs(wrong, self.inputs, self.ref["run"])

    def test_inputs_must_be_a_separate_run(self):
        for run in (self.ref["run"], self.left["run"]):
            with self.assertRaises(ValueError):
                compare.check_inputs(self.paired(), dict(self.inputs, run=run), self.ref["run"])

    def test_same_worker_for_reader_and_reference(self):
        compare.check_inputs(self.paired(), self.inputs, self.ref["run"])
        self.inputs["stages"]["S4"]["worker"] = "a"*64
        with self.assertRaises(ValueError):
            compare.check_inputs(self.paired(), self.inputs, self.ref["run"])

    def test_package_disagreement(self):
        for key in ("cli", "desktop", "pair", "capture_pair", "capture_desktop", "manifest",
                    "sized_manifest", "archive", "files", "file_bytes", "archive_bytes"):
            wrong = self.right[key]+1 if type(self.right[key]) is int else "0"*64
            with self.subTest(key=key), self.assertRaises(ValueError):
                compare.compare(self.left, dict(self.right, **{key: wrong}), *self.args)

    def test_same_wrong_reference(self):
        for key in ("cli", "desktop", "pair", "capture_pair", "capture_desktop", "manifest",
                    "sized_manifest", "archive", "file_bytes", "archive_bytes", "profile", "dlltool"):
            for_ref = dict(self.paired(), **{key: "a"*63+"1"})
            with self.subTest(key=key), self.assertRaises(ValueError):
                compare.check_desktop(for_ref, self.packages, ("123", "321"))

    def test_synthetic_capture_cannot_replace_ordinary(self):
        for key, value in (("capture_pair", self.left["pair"]), ("capture_desktop", self.left["desktop"])):
            with self.subTest(key=key), self.assertRaises(ValueError):
                compare.compare(dict(self.left, **{key:value}), dict(self.right, **{key:value}), *self.args)

    def test_distinct_prior_run(self):
        self.assertEqual(compare.check_desktop(self.paired(), self.packages, ("123", "321")), "456")
        for run in ("123", "321", "654"):
            self.packages["stages"]["S4"]["run"] = run
            with self.subTest(run=run), self.assertRaises(ValueError):
                compare.check_desktop(self.paired(), self.packages, ("123", "321"))

    def test_invalid_size_fields(self):
        for key in ("files", "file_bytes", "archive_bytes", "length"):
            for value in (False, -1, 0, "1"):
                with self.subTest(key=key, value=value), self.assertRaises(ValueError):
                    compare.compare(dict(self.left, **{key:value}), dict(self.right, **{key:value}), *self.args)

    def test_stages_with_one_reader(self):
        for st in ("S1", "S2", "S3"):
            left = dict(self.left, stage=st)
            right = dict(self.right, stage=st)
            left["files"] = right["files"] = self.packages["stages"][st]["files"] = 209
            del left["extension"], right["extension"]
            common = compare.compare(left, right, st, *self.args[1:])
            compare.check_reference(common, self.ref)
            compare.check_desktop(common, self.packages, ("123", "321"))
            compare.check_inputs(common, self.inputs, self.ref["run"])


if __name__ == "__main__":
    unittest.main()
