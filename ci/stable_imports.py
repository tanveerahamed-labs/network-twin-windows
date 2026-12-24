"""Use the pinned Rust compiler and the installed GNU import-library tool on the job VM."""
import os
from pathlib import Path
import shutil


def apply(q):
    if (os.getenv("GITHUB_REPOSITORY_ID") != "1509603043" or os.getenv("RUNNER_ENVIRONMENT") != "github-hosted"
            or os.getenv("RUNNER_OS") != "Windows" or q.root != Path("C:/ntw-"+q.stage+"-verified")
            or q.root.resolve(strict=True) != q.root or q.environment.get("RUSTC_WRAPPER")):
        raise RuntimeError("Fresh hosted job required")
    src = Path(__file__).with_name("import_paths.rs")
    adapter = q.root/"ci-imports.exe"
    q.require(not adapter.exists(), "Expected an empty tool location")
    tool = Path(shutil.which("dlltool.exe", path=q.environment["PATH"])).resolve(strict=True)
    q.require(tool.is_file() and tool.name.lower() == "dlltool.exe", "Missing GNU import tool")
    q.command("adapter-build", "rustc", "--edition=2024", "-Dwarnings", src, "-o", adapter)
    q.environment["NTW_GNU_DLLTOOL"] = str(tool)
    q.environment["RUSTC_WRAPPER"] = str(adapter)
    q.report("PROFILE", driver=q.sha(src), adapter=q.sha(adapter), dlltool=q.sha(tool))
