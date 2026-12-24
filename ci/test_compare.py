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
        self.right = dict(self.left, lane="package", runner="7"*64)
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

    def test_stages_with_one_reader(self):
        for st in ("S1", "S2", "S3"):
            left = dict(self.left, stage=st)
            right = dict(self.right, stage=st)
            del left["extension"], right["extension"]
            common = compare.compare(left, right, st, *self.args[1:])
            compare.check_reference(common, self.ref)
            compare.check_inputs(common, self.inputs, self.ref["run"])


if __name__ == "__main__":
    unittest.main()
