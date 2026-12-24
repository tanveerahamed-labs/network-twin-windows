"""Check the actual Windows pair and round-trip a deterministic verification ZIP."""
import hashlib
import json
from pathlib import Path
import re
import stat
import zipfile


def demand(ok, message):
    if not ok:
        raise ValueError(message)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def file_hash(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def validate_names(names):
    demand(names and names == sorted(names), "Member order")
    seen = set()
    for name in names:
        for part in name.split("/"):
            demand(re.fullmatch(r"[A-Za-z0-9_.-]+", part) and not part.endswith("."),
                   "Invalid file name")
        demand(name.casefold() not in seen, "Duplicate or case alias")
        seen.add(name.casefold())


def inspect_tree(folder):
    """List every file and reject an alias, an extra directory or a special entry."""
    root = folder.resolve(strict=True)
    demand(root == folder and folder.is_dir(), "Unexpected root")
    files = {}
    dirs = set()
    pending = [folder]
    while pending:
        here = pending.pop()
        for path in here.iterdir():
            info = path.lstat()
            demand(not getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
                   and not path.is_symlink() and path.resolve(strict=True) == path, "Linked member")
            name = path.relative_to(folder).as_posix()
            if stat.S_ISDIR(info.st_mode):
                dirs.add(name)
                pending.append(path)
            else:
                demand(stat.S_ISREG(info.st_mode) and info.st_nlink == 1, "Special or shared file")
                files[name] = (info.st_size, file_hash(path))
    names = sorted(files)
    validate_names(names)
    expected = {parent.as_posix() for n in files for parent in Path(n).parents if parent != Path(".")}
    demand(dirs == expected, "Unexpected directory")
    return {n: files[n] for n in names}


def describe(files):
    names = list(files)
    validate_names(names)
    records = [[n, *files[n]] for n in names]
    raw = "".join(files[n][1] + "  " + n + "\n" for n in names).encode("ascii")
    wire = json.dumps(records, separators=(",", ":"), ensure_ascii=True).encode("ascii")
    return dict(files=len(names), file_bytes=sum(files[n][0] for n in names),
                manifest=digest(raw), sized_manifest=digest(wire))


def write_zip(folder, files, output):
    validate_names(list(files))
    # No host timestamps, variable permissions, comments or compressor dependency.
    with zipfile.ZipFile(output, "x", compression=zipfile.ZIP_STORED, allowZip64=False) as archive:
        for name, (size, identity) in files.items():
            data = (folder/name).read_bytes()
            demand(len(data) == size and digest(data) == identity, "Member changed during packing")
            entry = zipfile.ZipInfo(name, date_time=(1980, 1, 1, 0, 0, 0))
            entry.create_system = 0
            entry.external_attr = 0x20
            archive.writestr(entry, data, compress_type=zipfile.ZIP_STORED)


def restore_zip(archive, files, out):
    names = list(files)
    validate_names(names)
    demand(out.is_dir() and not any(out.iterdir()) and out.resolve(strict=True) == out,
           "Fresh recipient directory required")
    with zipfile.ZipFile(archive, "r") as src:
        demand(src.namelist() == names and not src.comment, "Wrong ZIP inventory")
        for entry in src.infolist():
            name = entry.filename
            size, identity = files[name]
            demand(entry.file_size == entry.compress_size == size and entry.compress_type == 0
                   and entry.date_time == (1980, 1, 1, 0, 0, 0) and entry.create_system == 0
                   and entry.external_attr == 0x20 and not entry.extra and not entry.comment
                   and not entry.flag_bits, "Unexpected ZIP fields")
            data = src.read(entry)
            demand(len(data) == size and digest(data) == identity, "ZIP content changed")
            path = out/name
            path.parent.mkdir(parents=True, exist_ok=True)
            demand(path.parent.resolve(strict=True) == path.parent, "Unexpected parent")
            with path.open("xb") as stream:
                stream.write(data)
    demand(inspect_tree(out) == files, "Extracted package differs")


def check_archive(folder, files, archive, out):
    write_zip(folder, files, archive)
    payload = describe(files)
    expected = payload["file_bytes"] + 22 + sum(76 + 2*len(name) for name in files)
    demand(archive.stat().st_size == expected, "ZIP record length")
    original = file_hash(archive)
    restore_zip(archive, files, out)
    demand(original == file_hash(archive), "ZIP changed")
    return dict(payload, archive=original, archive_bytes=expected)


def compare_earlier(earlier, files, parts, capture):
    """Verify that the original and new package differ only at the two front ends."""
    demand(earlier["files"] == len(files), "Earlier file population changed")
    old = {name: value[1] for name, value in files.items()}
    demand(old["twin.exe"] != earlier["cli"] and old["NetworkTwin.exe"] != earlier["desktop"],
           "Expected the earlier compiler's distinct front ends")
    old["twin.exe"] = earlier["cli"]
    old["NetworkTwin.exe"] = earlier["desktop"]
    inventory = "".join(old[n] + "  " + n + "\n" for n in sorted(old))
    demand(digest(inventory.encode("ascii")) == earlier["manifest"], "Non-front-end content drift")
    order = list(parts) + sorted(name for name in old if name.startswith("examples/"))
    demand(len(order) == len(set(order)) == len(old), "Unexpected reference components")
    for field, image in [("pair", "desktop"), ("capture_pair", "capture_desktop")]:
        old["NetworkTwin.exe"] = earlier[image]
        identity = digest("".join(n + old[n] for n in order).encode("ascii"))
        demand(identity == earlier[field], "Prior package could not be reconciled")
    demand(earlier["capture_desktop"] != capture["NetworkTwin.exe"], "Capture unexpectedly reused")
    return len(files) - 2
