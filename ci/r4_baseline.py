"""Owner-dispatched diagnostic for the pinned tests-only tree. Never product acceptance."""
import difflib
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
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
                and not re.search(r'[\x00-\x1f<>:"|?*~]', part)
                and not re.match(r"(?i)^(con|prn|aux|nul|com[0-9]|lpt[0-9])(?:\.|$)", part)
                for part in parts[1:]), "ambiguous path")
    path = Path(value)
    require(path.is_absolute() and (not path.drive or re.fullmatch(r"[A-Za-z]:", path.drive)),
            "non-local or relative path")
    return path


HOST = "x86_64-pc-windows-gnu"
# Locked versions and the dev package overrides inherited by profile.test.
LIBRARIES = {"twin_compare": ("0.5.0-local.2", "0"), "twin_runtime": ("0.6.0-local.1", "2"),
             "twin_scale": ("0.6.0-local.1", "1")}


def compile_inputs(q):
    """A single native build, using prepare_inputs' verified compiler and import adapter."""
    env = q.environment
    require(q.HOST == HOST and env.get("RUSTUP_TOOLCHAIN") == "1.100.1-" + HOST
            and env.get("RUSTUP_HOME") == str(q.root / "rust")
            and env.get("RUSTC_WRAPPER") == str(q.root / "ci-imports.exe")
            and env.get("CARGO_HOME") == str(q.root / "cargo")
            and env.get("CARGO_TARGET_DIR") == str(q.target), "native toolchain or target drift")
    allowed = {"CARGO_TERM_COLOR", "CARGO_HOME", "CARGO_TARGET_DIR", "CARGO_NET_RETRY",
               "CARGO_BUILD_JOBS", "CARGO_NET_OFFLINE", "RUSTUP_TOOLCHAIN", "RUSTUP_HOME",
               "RUSTC_WRAPPER", "RUST_TEST_THREADS", "RUST_BACKTRACE"}
    require(all(k in allowed for k in env if k.upper().startswith(("CARGO", "RUST"))),
            "unexpected Cargo or Rust override")
    # qualify.prepare_inputs recorded Cargo -V and prepended this sysroot.
    cargo = (q.root / "progress/cargo-version.out").read_bytes().split()
    require(cargo[:2] == [b"cargo", b"1.100.1"], "unexpected Cargo version")
    tools = local_path(env["PATH"].split(os.pathsep, 1)[0])
    require(tools.is_relative_to(q.root / "rust") and q.sha(tools / "rustc.exe") == q.compiler_sha,
            "native compiler changed")
    # Cargo consults the working directory, its ancestors and CARGO_HOME.
    configs = [p / ".cargo" for p in (q.source, *q.source.parents)] + [q.root / "cargo"]
    require(not any(os.path.lexists(p / n) for p in configs for n in ("config", "config.toml")),
            "unexpected Cargo configuration")
    require(q.target == q.root / "t" and q.target.is_absolute()
            and q.target.resolve(strict=True) == q.target, "invalid target root")
    # prepare_inputs creates t exclusively on the fresh job VM. Never reuse a child.
    out = q.target / "r4"
    try:
        out.mkdir()
        require(out.resolve(strict=True) == out and not any(out.iterdir()), "unclean output")
    except OSError:
        raise InvalidEvidence("cannot create exclusive output") from None
    q.report("R4_BUILD", host=HOST, cargo="1.100.1", profile="test", native=True, isolated=True,
             compiler_sha256=q.compiler_sha)
    return out


def canonical(path, root):
    """Inspect each component before following it, including Windows junctions."""
    require(path.is_relative_to(root) and path != root, "outside target")
    current = root
    for name in ("", *path.relative_to(root).parts):
        current = current / name
        meta = current.lstat()
        require(not stat.S_ISLNK(meta.st_mode) and
                not getattr(meta, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT,
                "link or reparse point")
        if current != path:
            require(stat.S_ISDIR(meta.st_mode), "non-directory ancestor")
    require(stat.S_ISREG(meta.st_mode) and path.resolve(strict=True) == path, "noncanonical file")
    return meta


def identity(exe, root):
    meta = canonical(exe, root)
    require(meta.st_ino and meta.st_nlink == 1, "aliased executable")
    return meta.st_dev, meta.st_ino, meta.st_size


def inspect_binary(exe, root, unit):
    # Cross-check the nominated file before allowing even --list. Windows x64
    # PE32+ console harnesses contain libtest's static test names. The complete
    # live roster is still required independently below.
    key = identity(exe, root)
    raw = exe.read_bytes()
    require(identity(exe, root) == key and len(raw) == key[2], "executable changed while binding")
    offset = int.from_bytes(raw[60:64], "little")
    pe = raw[offset:offset + 94]
    require(raw[:2] == b"MZ" and offset >= 64 and len(pe) == 94
            and pe[:6] == b"PE\0\0\x64\x86" and pe[24:26] == b"\x0b\x02"
            and int.from_bytes(pe[22:24], "little") & 0x2002 == 2
            and pe[92:94] == b"\x03\0", "not an x64 Windows console executable")
    for case in CASES:
        belongs = case["package"].replace("-", "_") == unit
        for role in ("red", "green"):
            require((case[role].encode() in raw) == belongs, "wrong embedded test identities")
    return key, digest(raw)


def describe(exe, root, unit):
    """Report layout without disclosing arbitrary paths, identifiers or host prefixes."""
    if not exe.is_relative_to(root):
        return "outside"
    parts = exe.relative_to(root).parts

    def label(part):
        word = part.lower()
        if word in ("debug", "deps", "release", "test", "build", "bin", HOST):
            return word
        stem = "unit" if unit in word.replace("-", "_") else "component"
        return stem + str(len(part)) + (".exe" if word.endswith(".exe") else "")

    return "/".join(label(p) for p in parts[:8]) + ("/..." if len(parts) > 8 else "")


def harness(item, unit, source, root, report):
    exe = local_path(item["executable"])
    profile = item["profile"]
    opt = profile.get("opt_level")
    debug = profile.get("debuginfo")
    report("R4_ARTIFACT", unit=unit, layout=describe(exe, root, unit),
           opt=opt if opt in ("0", "1", "2", "3", "s", "z") else "other",
           debug=debug if type(debug) is int and debug in (0, 1, 2) else "other",
           test=profile.get("test") is True, assertions=profile.get("debug_assertions") is True,
           checked=profile.get("overflow_checks") is True, rebuilt=item.get("fresh") is False)
    locked, level = LIBRARIES[unit]
    require(item.get("fresh") is False, "cached or missing freshness")
    require(profile.get("test") is True and profile.get("debug_assertions") is True
            and profile.get("overflow_checks") is True and opt == level
            and type(debug) is int and debug == 0,
            "wrong test profile")
    target = item["target"]
    require(target["kind"] == ["lib"] and target.get("crate_types") == ["lib"]
            and target.get("test") is True and target.get("edition") == "2024",
            "wrong library target")
    require(item.get("features") == [], "unexpected package features")
    package = unit.replace("_", "-")
    crate = source / "crates" / package
    origin, _, version = item["package_id"].partition("#")
    require(origin.lower() == ("path+" + crate.as_uri()).lower()
            and version in (locked, package + "@" + locked), "wrong package")
    for value, expected in ((item["manifest_path"], crate / "Cargo.toml"),
                            (target["src_path"], crate / "src/lib.rs")):
        require(local_path(value) == expected, "wrong library source")
        canonical(expected, source)

    # Cargo 1.100 owns the intermediate layout. Never infer an executable
    # from a directory name, filename template or search of the filesystem.
    require(exe.is_relative_to(root), "outside target")
    require(exe.suffix.lower() == ".exe", "executable extension")
    files = item["filenames"]
    require(isinstance(files, list), "output list")
    outputs = [local_path(f) for f in files]
    require(len(outputs) == len(set(outputs)) and all(p.is_relative_to(root) for p in outputs)
            and [p for p in outputs if p.suffix.lower() == ".exe"] == [exe],
            "executable and output list disagree")
    key, fingerprint = inspect_binary(exe, root, unit)
    return exe, key, fingerprint


def artifacts(text, source, root, report):
    """Bind all three new test executables from this Cargo process only."""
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
        if kind != "compiler-artifact":
            continue
        if item["executable"] is None:
            require(item.get("profile", {}).get("test") is not True, "missing test executable")
            continue
        unit = item["target"]["name"].replace("-", "_")
        require(unit in LIBRARIES and unit not in result, "unexpected or repeated test harness")
        try:
            exe, key, fingerprint = harness(item, unit, source, root, report)
            require(all(exe != path and key[:2] != ident[:2] and fingerprint != sha
                        for path, ident, sha in result.values()), "reused executable")
        except InvalidEvidence as error:
            raise InvalidEvidence(f"{unit}: {error}") from None
        except FileNotFoundError:
            raise InvalidEvidence(f"{unit}: missing artifact or source") from None
        except (OSError, RuntimeError):
            raise InvalidEvidence(f"{unit}: artifact filesystem error") from None
        except (ValueError, KeyError, AttributeError, TypeError):
            raise InvalidEvidence(f"{unit}: malformed Cargo record") from None
        result[unit] = exe, key, fingerprint
    require(result.keys() == ROSTERS.keys() == LIBRARIES.keys(), "missing harness")
    return result


def unchanged(q, exe, key, fingerprint):
    root = q.target / "r4"
    try:
        return (identity(exe, root) == key and q.sha(exe) == fingerprint
                and identity(exe, root) == key)
    except OSError:
        raise InvalidEvidence("cannot recheck harness identity") from None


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


def observe(q, case, role, exe, key, fingerprint, total):
    name = case[role]
    unit = case["package"].replace("-", "_")
    fields = dict(unit=unit, name=name, executable_sha256=fingerprint, role=role)
    if role == "red":
        fields.update(expected_marker=case["marker"],
                      expected_site=f'{case["path"]}:{case["line"]}:{case["column"]}')
    require(unchanged(q, exe, key, fingerprint), "harness changed before test")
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
    require(unchanged(q, exe, key, fingerprint), "harness changed during test")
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
        out = compile_inputs(q)
        # No --target: use the verified GNU host and the existing native dlltool wrapper.
        output = q.execute("r4-compile", ["cargo", "test", *offline, "--lib", *args,
                                           "--profile", "test", "--target-dir", str(out),
                                           "--no-run", "--message-format=json"],
                           extra={"CARGO_TARGET_DIR": str(out), "CARGO_BUILD_BUILD_DIR": str(out)},
                           timeout=2700)
        stage = "artifacts"
        targets = artifacts(output, q.source, out, q.report)
        stage = "compiled inputs"
        q.verify_sources("compiled")
        stage = "rosters"
        bound = {}
        for unit, (exe, key, fingerprint) in sorted(targets.items()):
            require(unchanged(q, exe, key, fingerprint), "harness changed before listing")
            listing = invoke(q, exe, "--list", "--format", "terse", timeout=90)
            require(unchanged(q, exe, key, fingerprint) and listing.returncode == 0 and not listing.stderr,
                    "listing failure or harness drift")
            total, names = verify_roster(unit, listing.stdout.decode("utf-8"))
            bound[unit] = (exe, key, fingerprint, total)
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
        require(all(unchanged(q, exe, key, sha) for exe, key, sha, _ in bound.values()),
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
