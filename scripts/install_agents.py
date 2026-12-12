"""Install the pinned ACP adapters under the user's local data directory."""

import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def data_home() -> Path:
    if sys.platform == "win32":
        return Path(os.environ["LOCALAPPDATA"])
    if sys.platform == "darwin":
        return Path.home() / "Library" / "Application Support"
    xdg = Path(os.environ.get("XDG_DATA_HOME", ""))
    return xdg if xdg.is_absolute() else Path.home() / ".local" / "share"


def main() -> None:
    npm = shutil.which("npm.cmd" if os.name == "nt" else "npm")
    if not npm:
        sys.exit("Install Node.js with npm first.")
    source = Path(__file__).resolve().parent / "agents"
    dest = data_home() / "BetterCode" / "agents" / "v1"
    if dest.exists():
        lock = dest / "package-lock.json"
        if not lock.is_file() or lock.read_bytes() != (source / lock.name).read_bytes():
            sys.exit(f"Different installation at {dest}. Move it aside to continue.")
        print(f"Already installed in {dest}")
        return
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest.parent) as temp:
        staging = Path(temp) / "v1"
        staging.mkdir()
        for name in ("package.json", "package-lock.json"):
            shutil.copyfile(source / name, staging / name)
        subprocess.run(
            [npm, "ci", "--ignore-scripts", "--no-audit", "--no-fund"],
            cwd=staging,
            check=True,
        )
        staging.rename(dest)
    print(f"Installed ACP adapters in {dest}")


if __name__ == "__main__":
    main()
