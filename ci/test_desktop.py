"""Small synthetic tests of the desktop packaging logic. No application is executed."""
import os
from pathlib import Path
import shutil
import sys
import tempfile
import unittest
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
import desktop


class ArchiveTests(unittest.TestCase):
    def setUp(self):
        if os.environ.get("GITHUB_ACTIONS") == "true":
            parent = Path("C:/")
        else:
            parent = Path(__file__).resolve().parents[2]
        self.assertEqual(parent.drive.upper(), "C:")
        temp = tempfile.TemporaryDirectory(prefix="nt-package-", dir=parent)
        self.base = Path(temp.name).resolve(strict=True)
        self.assertEqual(self.base.parent, parent)
        self.addCleanup(temp.cleanup)
        self.source = self.base/"source"
        self.recipient = self.base/"recipient"
        self.recipient.mkdir()
        (self.source/"examples").mkdir(parents=True)
        (self.source/"examples"/"empty.txt").write_bytes(b"")
        (self.source/"examples"/"case.txt").write_bytes(b"sample\n")
        (self.source/"synthetic.bin").write_bytes(bytes(range(256)))
        self.files = desktop.inspect_tree(self.source)
        self.zip = self.base/"one.zip"

    def test_stable_across_time_and_directory(self):
        first = desktop.check_archive(self.source, self.files, self.zip, self.recipient)
        other = self.base/"two.zip"
        for file in self.files:
            os.utime(self.recipient/file, (123456, 123456))
        target = self.base/"target"
        target.mkdir()
        second = desktop.check_archive(self.recipient, self.files, other, target)
        self.assertEqual(first, second)
        self.assertEqual(self.zip.read_bytes(), other.read_bytes())

    def test_no_silent_overwrite(self):
        desktop.write_zip(self.source, self.files, self.zip)
        with self.assertRaises(FileExistsError):
            desktop.write_zip(self.source, self.files, self.zip)
        (self.recipient/"reserved.txt").write_bytes(b"saved")
        with self.assertRaises(ValueError):
            desktop.restore_zip(self.zip, self.files, self.recipient)
        self.assertEqual((self.recipient/"reserved.txt").read_bytes(), b"saved")

    def test_names(self):
        for names in (["a", "a"], ["A", "a"], ["../x"], ["a//b"], ["b", "a"],
                      ["a."], ["a:b"], ["a\\b"], ["/absolute"], ["."], []):
            with self.subTest(names=names), self.assertRaises(ValueError):
                desktop.validate_names(names)

    def test_changed_file(self):
        (self.source/"examples"/"case.txt").write_bytes(b"change\n")
        with self.assertRaises(ValueError):
            desktop.write_zip(self.source, self.files, self.zip)

    def test_extra_directory(self):
        (self.source/"unexpected").mkdir()
        with self.assertRaises(ValueError):
            desktop.inspect_tree(self.source)

    def test_added_entry(self):
        desktop.write_zip(self.source, self.files, self.zip)
        with zipfile.ZipFile(self.zip, "a") as current:
            current.writestr("new.txt", b"x")
        with self.assertRaises(ValueError):
            desktop.restore_zip(self.zip, self.files, self.recipient)

    def test_changed_member_same_size(self):
        changed = self.base/"changed"
        shutil.copytree(self.source, changed)
        (changed/"examples"/"case.txt").write_bytes(b"change\n")
        desktop.write_zip(changed, desktop.inspect_tree(changed), self.zip)
        with self.assertRaises(ValueError):
            desktop.restore_zip(self.zip, self.files, self.recipient)

    def test_truncation(self):
        desktop.write_zip(self.source, self.files, self.zip)
        damaged = self.base/"truncated.zip"
        damaged.write_bytes(self.zip.read_bytes()[:-16])
        with self.assertRaises(zipfile.BadZipFile):
            desktop.restore_zip(damaged, self.files, self.recipient)


if __name__ == "__main__":
    unittest.main()
