"""Measure exact package hashes before and after setting the distribution profile."""
from pathlib import Path
import struct
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
import qualify as q
import distribution
from worker_image import fingerprint


def measure(path, role, sample):
    data = path.read_bytes()
    pe = struct.unpack_from("<I",data,60)[0]
    offset, count = struct.unpack_from("<II",data,pe+12)
    strings = struct.unpack_from("<I",data,offset+18*count)[0] if count else 0
    image = fingerprint(path,q.root)
    section_end = max(s[1]+s[2] for s in image["sections"])
    q.report("FRONTEND", role=role,sample=sample,coff_offset=offset,coff_count=count,
             string_table_bytes=strings,section_end=section_end,
             entry=struct.unpack_from("<I",data,pe+40)[0],
             subsystem=struct.unpack_from("<H",data,pe+92)[0],
             protections=struct.unpack_from("<H",data,pe+94)[0],**image)
    q.require(image["checksum_valid"] and image["coff_time"]==int(q.environment["SOURCE_DATE_EPOCH"]),
              "Unstable build timestamp or PE checksum")
    if count:
        q.require(section_end==offset and offset+18*count+strings==len(data), "Unknown trailer")
    return image


def main():
    q.initialize(("probe",))
    q.require(q.stage == "S1", "Use the S1 control")
    q.set_build_time()
    first_inputs=q.build_inputs()
    q.warm(first_inputs,"ordinary")
    original, before=q.package(q.xtask("build","build"),"baseline")
    q.verify_marker(before,first_inputs)
    names=("twin.exe","NetworkTwin.exe")
    initial={role:measure(original/role,role,"baseline")for role in names}
    profile=distribution.apply(q.root,q.environment)
    q.report("PROFILE",profile=profile)
    q.command("candidate","cargo","build","--locked","--offline","-j","2",
              "-p","twin-cli","-p","twin-desktop",extra=first_inputs)
    first_dir, first_parts=q.package(q.xtask("candidate-build","build"),"first")
    q.verify_marker(first_parts,first_inputs)
    first={role:measure(first_dir/role,role,"first")for role in names}
    # Preserve only this job's newly built target. No files from the checkout move.
    kept=q.root/"first-output"
    q.require(q.root==Path("C:/ntw-S1-verified") and q.root.resolve()==q.root
              and q.target.resolve()==q.target==q.root/"t" and kept.resolve()==kept
              and not kept.exists() and first_dir.parent.parent==q.target, "Wrong scratch root")
    for attempt in range(4):
        try:
            q.target.rename(kept)
            break
        except PermissionError:
            if attempt == 3:
                raise
            time.sleep(1)
    q.fresh(q.target)
    q.command("second-readers","cargo","build","--locked","--offline","--jobs","2",
              "--profile","reader","--target",q.WASM,"-p","twin-reader")
    q.command("second-worker","cargo","build","--locked","--offline","--jobs","2","-p","twin-worker")
    q.require(q.sha(q.target/"debug"/"twin-worker.exe")==first_inputs["TWIN_WORKER_PIN"]
              and q.sha(q.target/q.WASM/"reader"/"twin_reader.wasm")==first_inputs["TWIN_MODULE_PIN"],
              "Independent worker/reader mismatch")
    q.command("second-ordinary","cargo","build","--locked","--offline","-j","2",
              "-p","twin-cli","-p","twin-desktop",extra=first_inputs)
    second_dir, second_parts=q.package(q.xtask("second-build","build"),"second")
    q.verify_marker(second_parts,first_inputs)
    second={role:measure(second_dir/role,role,"second")for role in names}
    q.verify_sources("after")
    changes={role:[x[0]for x,y in zip(initial[role]["sections"],first[role]["sections"],strict=True)
                   if x!=y]for role in names}
    q.report("EXPERIMENT", original=original.name,first=first_dir.name, second=second_dir.name,
             identical=first_parts==second_parts, changed_sections=changes,commit=q.spec["head"])
    q.require(first_parts==second_parts and first==second and not any(changes.values()),
              "Changed image sections or inconsistent distribution files")


if __name__=="__main__":
    main()
