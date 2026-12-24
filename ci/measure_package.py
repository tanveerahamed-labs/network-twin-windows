"""Independent Windows measurement of the official package and its distribution profile."""
from pathlib import Path
import json
import os
import re
import shutil
import struct
import sys
import time
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compare
import stable_imports
import qualify as q
from worker_image import fingerprint


def examine(name, kind, path):
    info = fingerprint(path, q.root)
    data = path.read_bytes()
    pe = struct.unpack_from("<I", data, 60)[0]
    offset, symbols = struct.unpack_from("<II", data, pe+12)
    size = struct.unpack_from("<I", data, offset+18*symbols)[0] if symbols else 0
    end = max(block[1]+block[2] for block in info["sections"])
    q.require(info["coff_time"] == int(q.environment["SOURCE_DATE_EPOCH"]) and info["checksum_valid"],
              "Bad image header")
    # These two diagnostics cover every header and section byte except the checksum field.
    # Acceptance across machines always compares the entire untouched executable.
    info.update(header_prefix=q.digest(data[:pe+88]), loaded_tail=q.digest(data[pe+92:end]),
                coff_offset=offset, coff_count=symbols, string_table_bytes=size, section_end=end,
                entry=struct.unpack_from("<I", data, pe+40)[0],
                subsystem=struct.unpack_from("<H", data, pe+92)[0],
                protections=struct.unpack_from("<H", data, pe+94)[0])
    info["temporary_tokens"] = len(re.findall(rb"(?i)rustc[A-Za-z0-9]{6}[\\/_]",data[end:]))
    q.report("FRONTEND", role=name, sample=kind, **info)
    q.require(symbols > 0 and end == offset and offset+18*symbols+size == len(data),
              "Unrecognized COFF symbol data")
    return info


def build(label, inputs, instrumented=False):
    selector = ["-p", "twin-cli", "-p", "twin-desktop"]
    if instrumented:
        selector += ["--features", "twin-desktop/capture"]
    q.command(label+"-warm", "cargo", "build", "--locked", "--offline", "-j", "2",
              *selector, extra=inputs)
    root, parts = q.package(q.xtask(label, "capture" if instrumented else "build"), label)
    q.verify_marker(parts, inputs)
    return root, parts


def independent_zip(folder):
    files = sorted((p.relative_to(folder).as_posix(), p) for p in folder.rglob("*") if p.is_file())
    records = [[name, path.stat().st_size, q.sha(path)] for name,path in files]
    payload = sum(item[1] for item in records)
    manifest = q.digest("".join(h+"  "+n+"\n" for n, size, h in records).encode("ascii"))
    detailed = q.digest(json.dumps(records, separators=(",", ":")).encode("ascii"))
    archive = q.root/"reference.zip"
    with zipfile.ZipFile(archive, mode="x", allowZip64=False) as z:
        for name, path in files:
            entry = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            entry.create_system = 0
            entry.external_attr = 32
            with path.open("rb") as src, z.open(entry, "w") as dst:
                shutil.copyfileobj(src, dst)
    with zipfile.ZipFile(archive, "r") as z:
        q.require(z.namelist() == [n for n,p in files], "Wrong archive order")
        for n, size, h in records:
            q.require(z.getinfo(n).file_size == size and q.digest(z.read(n)) == h, "ZIP member changed")
    return dict(files=len(files), file_bytes=payload, archive_bytes=archive.stat().st_size,
                archive=q.sha(archive), manifest=manifest, sized_manifest=detailed)


def main():
    q.initialize(("reference",))
    q.set_build_time()
    inputs = q.build_inputs()
    pins = json.loads((q.control/"ci"/"worker-pins.json").read_bytes())
    readers = json.loads((q.control/"ci"/"reader-pins.json").read_bytes())
    common = dict(stage=q.stage, run=os.environ["GITHUB_RUN_ID"], commit=q.spec["head"],
                  epoch=int(q.environment["SOURCE_DATE_EPOCH"]), compiler=q.compiler_sha,
                  worker=inputs["TWIN_WORKER_PIN"], length=(q.target/"debug"/"twin-worker.exe").stat().st_size,
                  reader=inputs["TWIN_MODULE_PIN"])
    if q.stage == "S4":
        common["extension"] = inputs["TWIN_EXTEND_PIN"]
    compare.check_reference(common, pins)
    compare.check_inputs(common, readers, pins["run"])
    baseline, _ = build("baseline", inputs)
    instrument, _ = build("baseline-capture", inputs, True)
    roles = [("cli","twin.exe"), ("desktop","NetworkTwin.exe"), ("capture","NetworkTwin.exe")]
    old = {key: examine(key,"baseline",(instrument if key=="capture" else baseline)/filename)
           for key, filename in roles}
    # Save the job's own first output tree and rebuild from an empty target at exactly the same path.
    kept = q.root/"baseline-output"
    q.require(q.root==Path("C:/ntw-"+q.stage+"-verified") and q.root.resolve()==q.root
              and q.target.resolve()==q.target==q.root/"t" and kept.resolve()==kept
              and not kept.exists() and baseline.parent.parent==q.target, "Wrong scratch root")
    for attempt in range(4):
        try:
            q.target.rename(kept)
            break
        except PermissionError:
            if attempt == 3:
                raise
            time.sleep(1)
    q.fresh(q.target)
    stable_imports.apply(q)
    packages = ["-p","twin-reader"]
    if q.stage=="S4":
        packages.extend(["-p","twin-extend"])
    q.command("verify-readers","cargo","build","--locked","--offline","--jobs","2",
              "--profile","reader","--target",q.WASM,*packages)
    q.command("verify-worker","cargo","build","--locked","--offline","--jobs","2","-p","twin-worker")
    q.require(q.sha(q.target/"debug"/"twin-worker.exe")==inputs["TWIN_WORKER_PIN"]
              and q.sha(q.target/q.WASM/"reader"/"twin_reader.wasm")==inputs["TWIN_MODULE_PIN"],
              "Independent worker/reader mismatch")
    if q.stage=="S4":
        q.require(q.sha(q.target/q.WASM/"reader"/"twin_extend.wasm")==inputs["TWIN_EXTEND_PIN"],"Extension drift")
    profile = q.sha(q.control/"ci"/"import_paths.rs")
    staged, parts = build("ordinary", inputs)
    capture, cap = build("capture", inputs, True)
    q.require([n for n in parts if cap[n] != parts[n]] == ["NetworkTwin.exe"], "Capture separation")
    current = {key: examine(key,"distribution",(capture if key=="capture" else staged)/filename)
               for key,filename in roles}
    for key in old:
        for field in ("sections", "entry", "subsystem", "protections", "coff_time", "coff_count",
                      "coff_offset", "section_end", "header_prefix", "loaded_tail"):
            q.require(old[key][field] == current[key][field], "Changed "+key+" "+field)
    q.require(q.package(q.xtask("repeat","build"), "repeat") == (staged,parts), "Rebuild mismatch")
    calls = (q.root/"import-count").stat().st_size
    q.require(calls>0, "No import library measurement")
    q.report("IMPORT_CALLS", count=calls)
    checks = independent_zip(staged)
    q.verify_sources("after")
    q.report("REFERENCE", stage=q.stage, commit=q.spec["head"], control=os.environ["GITHUB_SHA"],
             run=os.environ["GITHUB_RUN_ID"], cli=parts["twin.exe"], desktop=parts["NetworkTwin.exe"],
             pair=staged.name, capture_pair=capture.name, capture_desktop=cap["NetworkTwin.exe"],
             profile=profile, **checks)


if __name__ == "__main__":
    main()
