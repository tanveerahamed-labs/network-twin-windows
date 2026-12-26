"""Owner-dispatched diagnostic for the pinned tests-only tree. Never product acceptance."""
import difflib
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess


PINS = json.loads(Path(__file__).with_name("r4-baseline.json").read_bytes())
BASE = PINS["base"]
TESTS = PINS["profile"]
CASES = PINS["cases"]
ROSTERS = PINS["rosters"]


class InvalidEvidence(RuntimeError):
    """Only fixed diagnostic categories may be written to the public summary."""


def require(condition, reason):
    if not condition:
        raise InvalidEvidence(reason)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def profile(git, original, control):
    """Keep the older producer and its reproduction branch independent."""
    require(original["profile"] == BASE and TESTS["parent"] == BASE["head"], "wrong original")
    prior = [row for row in original["targets"]["workspace"] if row[0] in ROSTERS]
    require(sorted(prior) == sorted([unit, pin["count"], pin["sha256"]]
                                    for unit, pin in ROSTERS.items()), "old roster drift")
    for key in ("files", "lock_sha256", "replay_lock_sha256"):
        require(TESTS[key] == BASE[key], "population or lock changed")
    require(git("r4-control", "rev-parse", "refs/remotes/origin/main") == control, "control tip moved")
    require(git("r4-original", "log", "-1", "--format=%H %T %P", BASE["head"]) ==
            f'{BASE["head"]} {BASE["tree"]} {BASE["parent"]}', "original history")
    pair = (BASE["head"], TESTS["head"])
    require(git("r4-child", "log", "-1", "--format=%H %T %P", TESTS["head"]) ==
            f'{TESTS["head"]} {TESTS["tree"]} {BASE["head"]}', "test history")
    changes = git("r4-delta", "diff", "--no-renames", "--name-status", *pair, "--")
    require(changes.splitlines() == sorted("M\t" + c["path"] for c in CASES), "unexpected test paths")
    require(not git("r4-modes", "diff", "--summary", *pair, "--"), "metadata change")
    return TESTS


def verify_insertions(source):
    """Removing each reviewed block must recover every original byte."""
    names = [c[role] for c in CASES for role in ("red", "green")]
    require(len(CASES) == len({c["path"] for c in CASES}) == 4, "test file count")
    require(len(set(names)) == 8 and len({c["marker"] for c in CASES}) == 4, "test identity")
    require(set(ROSTERS) == {c["package"].replace("-", "_") for c in CASES}, "target identity")
    for c in CASES:
        raw = (source / c["path"]).read_bytes()
        start = c["offset"]
        end = start + c["inserted"]
        block = raw[start:end]
        require(0 < start < end <= len(raw) and digest(raw) == c["updated"], "test file bytes")
        require(digest(block) == c["addition"] and digest(raw[:start] + raw[end:]) == c["original"],
                "non-test delta")
        tests = re.findall(r"#\[test\]\s+fn (\w+)\(", block.decode("utf-8"))
        require(tests == [c["red"].split("::")[-1], c["green"].split("::")[-1]], "test declarations")
        marker = c["marker"].encode()
        require(block.count(marker) == raw.count(marker) == 1, "ambiguous marker")
        line = raw.splitlines()[c["line"] - 1]
        require(marker in line and len(line) - len(line.lstrip()) + 1 == c["column"], "assertion site")


def local_path(value):
    """Accept only absolute paths. Normalize a verbatim local drive before comparison."""
    require(isinstance(value, str) and value and value.isascii() and "\0" not in value, "invalid path")
    if value.startswith("\\\\?\\"):
        require(re.match(r"[A-Za-z]:\\", value[4:]) and "/" not in value, "non-local verbatim path")
        value = value[4:]
    parts = value.replace("\\", "/").split("/")
    require(all(part and part not in (".", "..") and not part.endswith((" ", "."))
                and ":" not in part for part in parts[1:]), "ambiguous path")
    path = Path(value)
    require(path.is_absolute() and (not path.drive or re.fullmatch(r"[A-Za-z]:", path.drive)),
            "non-local or relative path")
    return path


def harness(item, unit, target):
    # Native 'cargo test --lib', no --target. Cargo must nominate the same
    # single executable in both fields of this exact library artifact.
    exe = local_path(item["executable"])
    if exe.parent != target / "debug" / "deps":
        if exe.parent == target / "x86_64-pc-windows-gnu" / "debug" / "deps":
            raise InvalidEvidence(f"{unit}: unexpected explicit GNU target")
        reason = "wrong profile or directory" if exe.is_relative_to(target) else "outside target"
        raise InvalidEvidence(f"{unit}: {reason}")
    require(exe.suffix.lower() == ".exe", f"{unit}: executable extension")
    files = item.get("filenames")
    require(isinstance(files, list) and all(isinstance(f, str) for f in files), f"{unit}: output list")
    binaries = [local_path(f) for f in files if f.lower().endswith(".exe")]
    require(binaries == [exe], f"{unit}: executable and output list disagree")
    # Compare the Cargo package and Rust library spellings under Windows case rules.
    stem, separator, token = exe.stem.lower().rpartition("-")
    if not separator or stem not in (unit, unit.replace("_", "-")):
        prefix = exe.stem.lower().replace("-", "_").startswith(unit)
        raise InvalidEvidence(f"{unit}: executable stem, prefix={prefix}, length={len(exe.stem)}")
    require(re.fullmatch(r"[0-9a-f]+", token), f"{unit}: executable hash, length={len(token)}")
    try:
        present = exe.is_file()
        resolved = exe.resolve(strict=True) if present else None
    except (OSError, ValueError, RuntimeError):
        raise InvalidEvidence(f"{unit}: executable resolution") from None
    require(present, f"{unit}: missing executable")
    require(resolved == exe, f"{unit}: noncanonical executable")
    return exe


def artifacts(text, source, target):
    """Bind Cargo's executable records to the three actual library manifests."""
    def unique_fields(pairs):
        require(len(dict(pairs)) == len(pairs), "duplicate build field")
        return dict(pairs)

    messages = [json.loads(line, object_pairs_hook=unique_fields) for line in text.splitlines()]
    require(messages and messages[-1].get("reason") == "build-finished"
            and messages[-1].get("success") is True, "incomplete build")
    result = {}
    for item in messages[:-1]:
        kind = item["reason"]
        require(kind in ("compiler-artifact", "compiler-message", "build-script-executed"),
                "unexpected build record")
        if kind == "compiler-message":
            require(item["message"]["level"] not in ("error", "failure-note"), "compiler failure")
        if kind != "compiler-artifact" or item["executable"] is None:
            continue
        require(item["profile"]["test"] is True, "unexpected executable")
        unit = item["target"]["name"].replace("-", "_")
        require(unit in ROSTERS and unit not in result and item["target"]["kind"] == ["lib"],
                "unexpected or repeated test harness")
        package = unit.replace("_", "-")
        crate = source / "crates" / package
        # These workspace packages have distinct path identities in Cargo's JSON.
        origin, _, version = item.get("package_id", "").partition("#")
        locked = "0.5.0-local.2" if unit == "twin_compare" else "0.6.0-local.1"
        require(origin.lower() == ("path+" + crate.as_uri()).lower()
                and version in (locked, package + "@" + locked), f"{unit}: wrong package")
        require(local_path(item["manifest_path"]) == crate / "Cargo.toml"
                and local_path(item["target"]["src_path"]) == crate / "src/lib.rs",
                f"{unit}: wrong library source")
        for path in (crate / "Cargo.toml", crate / "src/lib.rs"):
            require(path.resolve(strict=True) == path, f"{unit}: noncanonical library source")
        exe = harness(item, unit, target)
        require(exe not in result.values(), f"{unit}: reused executable")
        result[unit] = exe
    require(result.keys() == ROSTERS.keys(), "missing harness")
    return result


def verify_roster(unit, listing):
    """Bind the retained parent names as well as the eight new names."""
    lines = [s for s in listing.splitlines() if s]
    require(unit in ROSTERS, "unknown roster")
    if lines and re.fullmatch(r"\d+ tests?, 0 benchmarks?", lines[-1]):
        require(int(lines.pop().split()[0]) == len(lines), "listing count")
    require(all(re.fullmatch(r"\S+: test", s) for s in lines), "unexpected listing row")
    names = [line.removesuffix(": test") for line in lines]
    extra = {c[role] for c in CASES if c["package"].replace("-", "_") == unit
             for role in ("red", "green")}
    require(len(names) == len(set(names)) and extra.issubset(names), "missing or duplicate regression")
    previous = sorted(set(names) - extra)
    expected = ROSTERS[unit]
    fingerprint = digest(json.dumps(previous, separators=(",", ":")).encode())
    require(len(previous) == expected["count"] and fingerprint == expected["sha256"], "parent name drift")
    return len(names), digest(json.dumps(sorted(names), separators=(",", ":")).encode())


def classify(case, role, total, source, result):
    """Accept only one complete parent libtest report, including its exact panic site."""
    require(role in ("red", "green") and total > 1, "unbound case")
    name = case[role]
    negative = role == "red"
    require(not result.stderr, "unexpected stderr")
    require(len(result.stdout) <= 16384, "oversized result")
    text = result.stdout.decode("utf-8").replace("\r\n", "\n")
    require("\r" not in text and "\x00" not in text, "invalid transcript")
    lines = [s for s in text.split("\n") if s]
    require(len(lines) >= 3 and lines[0] == "running 1 test", "missing single observation")
    status = "FAILED" if negative else "ok"
    require(result.returncode == (101 if negative else 0), "unexpected exit")
    require(lines[1] == f"test {name} ... {status}", "wrong name or outcome")
    summary = (f"test result: {status}. {int(not negative)} passed; {int(negative)} failed; "
               f"0 ignored; 0 measured; {total - 1} filtered out; finished in ")
    require(re.fullmatch(re.escape(summary) + r"\d+(?:\.\d+)?s", lines[-1]), "wrong outer summary")
    if not negative:
        require(len(lines) == 3, "unbound positive output")
        return "control_passed"

    body = lines[2:-1]
    require(len(body) in (6, 7) and body[:2] == ["failures:", f"---- {name} stdout ----"]
            and body[-2:] == ["failures:", "    " + name], "unbound failure report")
    panic = re.fullmatch(r"thread '" + re.escape(name) + r"'(?: \(\d+\))? panicked at (.+):", body[2])
    require(panic, "wrong panic origin")
    where = panic.group(1)
    coordinates = f':{case["line"]}:{case["column"]}'
    require(where.endswith(coordinates), "wrong assertion coordinates")
    filename = where[:-len(coordinates)]
    if filename.replace("\\", "/") != case["path"]:
        require(local_path(filename) == source / case["path"], "wrong assertion site")
    require(body[3] == case["marker"] and text.count(case["marker"]) == 1, "wrong assertion marker")
    if len(body) == 7:
        require(body[4] == "note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace",
                "additional failure output")
    return "assertion_reproduced"


def format_diagnostics(q):
    """Report locations and digests only. No writes, workspace format pass or raw tool text."""
    tool = shutil.which("rustfmt", path=q.environment["PATH"])
    require(tool, "missing rustfmt")
    differences = 0
    for case in CASES:
        raw = (q.source / case["path"]).read_bytes()
        require(digest(raw) == case["updated"], "format input drift")
        result = subprocess.run([tool, "--edition", "2024", "--emit", "stdout"], input=raw,
                                cwd=q.source, env=q.environment, capture_output=True, timeout=60)
        formatted = result.stdout.replace(b"\r\n", b"\n")
        require(result.returncode == 0 and not result.stderr and formatted.strip(), "rustfmt error")
        before, after = raw.splitlines(keepends=True), formatted.splitlines(keepends=True)
        changes = [[i + 1, j - i, k + 1, end - k] for op, i, j, k, end in
                   difflib.SequenceMatcher(None, before, after, autojunk=False).get_opcodes()
                   if op != "equal"]
        differences += bool(changes)
        q.report("R4_FORMAT_DIAGNOSTIC", path=case["path"], source=digest(raw),
                 formatted=digest(formatted), changed=bool(changes), hunks=len(changes),
                 old_start_count_new_start_count=changes[:16])
    return differences


def invoke(q, exe, *arguments, timeout):
    return subprocess.run([str(exe), *arguments], cwd=q.trial, env=q.environment,
                          stdin=subprocess.DEVNULL, capture_output=True, timeout=timeout)


def observe(q, case, role, exe, fingerprint, total):
    name = case[role]
    unit = case["package"].replace("-", "_")
    fields = dict(unit=unit, name=name, executable_sha256=fingerprint, role=role)
    if role == "red":
        fields.update(expected_marker=case["marker"],
                      expected_site=f'{case["path"]}:{case["line"]}:{case["column"]}')
    require(q.sha(exe) == fingerprint, "harness changed before test")
    try:
        result = invoke(q, exe, "--exact", name, "--test-threads=1", "--format", "pretty",
                        "--color", "never", timeout=240)
        fields.update(exit=result.returncode, stdout=digest(result.stdout), stderr=digest(result.stderr))
        outcome = classify(case, role, total, q.source, result)
        if role == "red":
            fields.update(observed_marker=case["marker"], observed_site=fields["expected_site"])
    except InvalidEvidence as error:
        outcome = str(error)
    except UnicodeError:
        outcome = "invalid encoding"
    except subprocess.TimeoutExpired:
        outcome = "timeout"
    except OSError:
        outcome = "launch error"
    require(q.sha(exe) == fingerprint, "harness changed during test")
    q.report("R4_CASE", observed=outcome, **fields)
    return outcome


def diagnose(q, offline):
    """Only the exact four intended failures and four controls complete this diagnostic."""
    require(offline == ["--locked", "--offline"] and q.environment.get("CARGO_NET_OFFLINE") == "true",
            "offline build required")
    require(all(q.spec[k] == v for k, v in TESTS.items()), "wrong diagnostic profile")
    q.report("R4_BEGIN", diagnostic_only=True, product_pass=False, source=TESTS["head"],
             tree=TESTS["tree"], original=BASE["head"])
    stage = "format"
    try:
        differences = format_diagnostics(q)
        stage = "compile"
        packages = sorted({case["package"] for case in CASES})
        args = [arg for package in packages for arg in ("-p", package)]
        output = q.execute("r4-compile", ["cargo", "test", *offline, "--lib", *args, "--no-run",
                                          "--message-format=json"], timeout=2700)
        stage = "artifacts"
        targets = artifacts(output, q.source, q.target)
        stage = "compiled inputs"
        q.verify_sources("compiled")
        binaries = {unit: q.sha(exe) for unit, exe in targets.items()}
        stage = "rosters"
        bound = {}
        for unit, exe in sorted(targets.items()):
            fingerprint = binaries[unit]
            require(q.sha(exe) == fingerprint, "harness changed before listing")
            listing = invoke(q, exe, "--list", "--format", "terse", timeout=90)
            require(listing.returncode == 0 and not listing.stderr and q.sha(exe) == fingerprint,
                    "listing failure or harness drift")
            total, names = verify_roster(unit, listing.stdout.decode("utf-8"))
            bound[unit] = (exe, fingerprint, total)
            q.report("R4_ROSTER", unit=unit, executable_sha256=fingerprint, tests=total,
                     names_sha256=names, parent_names_sha256=ROSTERS[unit]["sha256"])
        stage = "observations"
        results = {}
        expected = {}
        for case in CASES:
            unit = case["package"].replace("-", "_")
            for role, outcome in (("green", "control_passed"), ("red", "assertion_reproduced")):
                name = case[role]
                require(name not in results, "duplicate observation")
                expected[name] = outcome
                results[name] = observe(q, case, role, *bound[unit])
        require(len(results) == 8 and results == expected, "R4 expectations not met")
        require(all(q.sha(exe) == fingerprint for exe, fingerprint, _ in bound.values()),
                "final harness drift")
    except Exception as error:
        reason = str(error) if isinstance(error, InvalidEvidence) else "execution error"
        q.report("R4_INCOMPLETE", stage=stage, product_pass=False, reason=reason[:96])
        raise
    finally:
        try:
            q.verify_sources("after")
        except Exception:
            q.report("R4_INCOMPLETE", stage="final inputs", product_pass=False)
            raise
    q.report("R4_DIAGNOSTIC_ONLY", diagnostic_only=True, product_pass=False,
             source=TESTS["head"], tree=TESTS["tree"], reproduced=4, controls=4,
             files_with_format_differences=differences)
