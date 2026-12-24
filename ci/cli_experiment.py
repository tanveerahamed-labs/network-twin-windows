"""Compare independent ordinary desktop builds, retaining both products on a disposable VM."""
from pathlib import Path
import re
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
import qualify as q
from worker_image import fingerprint


def sections(data):
    return {s[0]: s[3] for s in data["sections"]}


def compare_bytes(key, left, right):
    a = left.read_bytes()
    b = right.read_bytes()
    x, y = [fingerprint(p, q.root) for p in (left, right)]
    for n, value in enumerate([x, y], 1):
        q.report("FRONTEND", role=key, sample=n, **value)
    diffs = [k for k in sections(x) if sections(x)[k] != sections(y).get(k)]
    groups = []
    total = 0
    end = -2
    for offset, (old, new) in enumerate(zip(a,b)):
        if old == new:
            continue
        total += 1
        if offset != end + 1:
            if len(groups) < 30:
                groups.append([offset, 1])
        elif groups and groups[-1][0]+groups[-1][1]==offset:
            groups[-1][1]+=1
        end=offset
    temp_re = rb"(?i)rustc[A-Za-z0-9]{6}[\\/_]"
    def markers(data):
        return [len(re.findall(temp_re,data)),len(re.findall(rb"(?i)__head_[A-Za-z0-9_]*?rustc[A-Za-z0-9]{6}",data))]
    q.report("TEMP",role=key,first=markers(a),second=markers(b))
    hints=[]
    for start, width in groups[:10]:
        neighborhood = a[max(start-70,0):start+70]
        roles = [s[0] for s in x["sections"] if s[1]<=start<s[1]+s[2]]
        hints.append([start,width,roles or ["outside sections"],
                      bool(re.search(rb"(?i)rustc[a-zA-Z0-9]{4,}",neighborhood)),
                      b"__head" in neighborhood, b".dll" in neighborhood,
                      bool(re.search(rb"(?i)ntw-s1-verified",neighborhood))])
    q.report("DIFFERENCE", role=key, common_length_differences=total, length_delta=len(b)-len(a),
             changed_sections=diffs, groups=groups, hints=hints, identical=a==b)


def objects(path):
    return {p.relative_to(path).as_posix():q.sha(p) for p in path.rglob("*")
            if p.suffix in (".rlib",".rmeta",".dll",".exe") and p.is_file()
            and p.resolve()==p and "pairs" not in p.relative_to(path).parts}


def main():
    q.initialize(("probe",))
    q.require(q.stage == "S1", "Use S1")
    q.set_build_time()
    q.environment["CARGO_BUILD_BUILD_DIR"]=str(q.target)
    first_inputs=q.build_inputs()
    q.warm(first_inputs, "ordinary")
    first_dir, first_parts=q.package(q.xtask("build","build"),"first")
    q.verify_marker(first_parts,first_inputs)
    for role in ("twin.exe","NetworkTwin.exe"):
        q.report("INITIAL", role=role, **fingerprint(first_dir/role,q.root))
    old=objects(q.target)
    q.report("INTERMEDIATE",files=len(old),libraries=sum(f.endswith(".rlib")for f in old))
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
    new=objects(q.target)
    changed=sorted(name for name in old.keys() & new.keys() if old[name]!=new[name])
    q.report("OBJECTS", first_count=len(old), second_count=len(new),
             missing=sorted(old.keys()-new.keys())[:20], new=sorted(new.keys()-old.keys())[:20],
             changed=changed[:55], count=len(changed))
    for name in ("twin.exe","NetworkTwin.exe"):
        compare_bytes(name, kept/"pairs"/first_dir.name/name,second_dir/name)
    q.verify_sources("after")
    q.report("EXPERIMENT", first=first_dir.name, second=second_dir.name,
             identical=first_parts==second_parts, commit=q.spec["head"])


if __name__=="__main__":
    main()
