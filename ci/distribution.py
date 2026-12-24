"""Install the package profile only in the disposable Windows job's private Cargo home."""
import hashlib
import os
from pathlib import Path


def apply(root, env):
    home = root/"cargo"
    profile = Path(__file__).with_name("desktop-profile.toml")
    if (os.environ.get("GITHUB_REPOSITORY_ID") != "1509603043"
            or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted"
            or os.environ.get("RUNNER_OS") != "Windows" or root.drive != "C:"
            or Path(env["CARGO_HOME"]) != home or home.resolve(strict=True) != home
            or (home/"config").exists()):
        raise RuntimeError("A fresh job-local Cargo home is required")
    data = profile.read_bytes()
    config = home/"config.toml"
    with config.open("xb") as out:
        out.write(data)
    if config.read_bytes() != data:
        raise RuntimeError("Package profile changed")
    return hashlib.sha256(data).hexdigest()
