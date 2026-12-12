"""Install the pinned ACP adapters, each in its own folder, under the user's local data directory.

Usage: install_agents.py [claude] [codex] [kilo]   (no argument: all of them)

Better Code installs the same pinned versions itself (`npm ci --ignore-scripts`
into agents/v2/<provider>). Set BETTER_CODE_AGENTS_DIR to install elsewhere.
"""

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


def agents_dir() -> Path:
    override = os.environ.get("BETTER_CODE_AGENTS_DIR")
    return Path(override) if override else data_home() / "BetterCode" / "agents"


def install(npm: str, source: Path, dest: Path) -> None:
    if dest.exists():
        lock = dest / "package-lock.json"
        if not lock.is_file() or lock.read_bytes() != (source / lock.name).read_bytes():
            sys.exit(f"Different installation at {dest}. Move it aside to continue.")
        print(f"Already installed in {dest}")
        return
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest.parent) as temp:
        staging = Path(temp) / dest.name
        staging.mkdir()
        for name in ("package.json", "package-lock.json"):
            shutil.copyfile(source / name, staging / name)
        subprocess.run(
            [npm, "ci", "--ignore-scripts", "--no-audit", "--no-fund"],
            cwd=staging,
            check=True,
        )
        staging.rename(dest)
    print(f"Installed in {dest}")


def main() -> None:
    npm = shutil.which("npm.cmd" if os.name == "nt" else "npm")
    if not npm:
        sys.exit("Install Node.js 22+ with npm first (nodejs.org).")
    source = Path(__file__).resolve().parent / "agents"
    known = sorted(p.name for p in source.iterdir() if (p / "package-lock.json").is_file())
    chosen = sys.argv[1:] or known
    unknown = [name for name in chosen if name not in known]
    if unknown:
        sys.exit(f"Unknown provider {', '.join(unknown)}. Choose from: {', '.join(known)}.")
    for name in chosen:
        install(npm, source / name, agents_dir() / "v2" / name)


if __name__ == "__main__":
    main()
