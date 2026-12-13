"""Build, test and package the native Cargo workspace using only Python's stdlib."""

import argparse
import json
import os
import plistlib
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

if sys.version_info < (3, 11):
    sys.exit("release.py needs Python 3.11+ (found %d.%d)" % sys.version_info[:2])

import macos_release


ROOT = Path(__file__).resolve().parents[1]


def output(*args):
    return subprocess.check_output(args, cwd=ROOT, encoding="utf-8")


def select_package(tag):
    metadata = json.loads(output("cargo", "metadata", "--locked", "--no-deps", "--format-version=1"))
    members = {pkg["name"]: pkg for pkg in metadata["packages"]}
    if "bc-app" not in members:
        if tag is not None:
            raise SystemExit("Cannot release an application yet: workspace has no bc-app package.")
        if "bc-core" not in members:
            raise SystemExit("Expected bc-app or bc-core in the workspace.")
        print("No bc-app yet. Building a development archive of bc-core only.", flush=True)
        return members["bc-core"], None

    app = members["bc-app"]
    expected = "v" + app["version"]
    if tag is not None and tag != expected:
        raise SystemExit(f"Tag {tag!r} does not match the bc-app version ({expected}).")
    binaries = [t["name"] for t in app["targets"] if "bin" in t["kind"]]
    binary = app.get("default_run") or (binaries[0] if len(binaries) == 1 else None)
    if binary not in binaries:
        raise SystemExit("bc-app must define one binary or set package.default-run.")
    return app, binary


def build(package, binary, host):
    flags = ["--workspace", "--locked", "--release", "--target", host]
    subprocess.run(["cargo", "test", *flags], cwd=ROOT, check=True)
    # Use Cargo's actual output paths, including a custom CARGO_TARGET_DIR.
    messages = output("cargo", "build", *flags, "--message-format=json-render-diagnostics")
    for line in messages.splitlines():
        event = json.loads(line)
        if event["reason"] != "compiler-artifact" or event["package_id"] != package["id"]:
            continue
        if binary is not None:
            if event["target"]["name"] == binary and event["executable"]:
                return Path(event["executable"])
        elif "lib" in event["target"]["kind"]:
            for filename in event["filenames"]:
                if filename.endswith(".rlib"):
                    return Path(filename)
    raise SystemExit(f"Cargo did not produce the expected artifact for {package['name']}.")


def stage(folder, artifact, version, is_app):
    if not is_app:
        shutil.copy2(artifact, folder / artifact.name)
        (folder / "rustc.txt").write_text(output("rustc", "-vV"), encoding="utf-8")
    elif sys.platform == "darwin":
        contents = folder / "Better Code.app" / "Contents"
        (contents / "MacOS").mkdir(parents=True)
        shutil.copy2(artifact, contents / "MacOS" / "better-code")
        resources = contents / "Resources"
        resources.mkdir()
        icon = ROOT / "crates" / "bc-app" / "assets" / "better-code.icns"
        shutil.copy2(icon, resources / icon.name)
        info = {
            "CFBundlePackageType": "APPL",
            "CFBundleName": "Better Code",
            "CFBundleExecutable": "better-code",
            "CFBundleIconFile": icon.name,
            "CFBundleIdentifier": "io.github.whoyoux.better-code",
            "CFBundleVersion": version.split("-")[0].split("+")[0],
            "CFBundleShortVersionString": version.split("-")[0].split("+")[0],
        }
        (contents / "Info.plist").write_bytes(plistlib.dumps(info))
    else:
        shutil.copy2(artifact, folder / ("better-code.exe" if os.name == "nt" else "better-code"))
    if is_app:
        add_agent_installer(folder, version)


INSTRUCTIONS = """Better Code {version}

1. Zainstaluj Node.js 22+ (z npm).
2. Uruchom {app} i otwórz Ustawienia -> Dostawcy (Ctrl+, albo Cmd+,).
   Zainstaluj tam adaptery wybranych agentów i zaloguj się narzędziami dostawców.

Python nie jest potrzebny. install_agents.py instaluje te same adaptery bez okna
(dla deweloperów, wymaga Pythona 3): python3 install_agents.py [claude] [codex] [kilo]

Better Code nie jest powiązany z Anthropic, OpenAI ani Kilo Code. Prompty trafiają
bezpośrednio do wybranego dostawcy na jego warunkach.

Na macOS status podpisu i notaryzacji znajdziesz w MACOS.txt.
Wersja dla Windows nie ma jeszcze podpisu wydawcy.
"""


def add_agent_installer(folder, version):
    """Ship the pinned agent installer, so a downloaded release can set agents up."""
    scripts = ROOT / "scripts"
    installer = scripts / "install_agents.py"
    if not installer.is_file():
        return
    shutil.copy2(installer, folder / installer.name)
    for provider in sorted((scripts / "agents").iterdir()):
        if not (provider / "package-lock.json").is_file():
            continue
        (folder / "agents" / provider.name).mkdir(parents=True)
        for name in ("package.json", "package-lock.json"):
            shutil.copy2(provider / name, folder / "agents" / provider.name / name)
    app = {
        "darwin": "Better Code.app",
        "win32": "better-code.exe",
    }.get(sys.platform, "./better-code")
    (folder / "README.txt").write_text(
        INSTRUCTIONS.format(version=version, app=app), encoding="utf-8", newline="\n"
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag", help="Require bc-app and an exact v<package version> tag")
    parser.add_argument("--macos-sign", action="store_true", help="Use Developer ID Application from the login keychain")
    parser.add_argument("--notary-profile", help="Sign and notarize with this notarytool keychain profile")
    parser.add_argument("--stage-macos", type=Path, help="CI only: prepare the app for a separate signing step")
    args = parser.parse_args()
    package, binary = select_package(args.tag)
    mac_app = sys.platform == "darwin" and binary is not None
    if (args.stage_macos or args.macos_sign or args.notary_profile) and not mac_app:
        parser.error("macOS packaging requires bc-app on a Mac")
    if args.stage_macos and (args.macos_sign or args.notary_profile):
        parser.error("staging and signing are separate steps")
    if mac_app and args.tag and not (args.stage_macos or args.notary_profile):
        parser.error("macOS tag builds require --notary-profile")
    host = next(line[6:] for line in output("rustc", "-vV").splitlines() if line.startswith("host: "))
    artifact = build(package, binary, host)

    version = package["version"]
    name = "better-code" if binary else "bc-core"
    stem = f"{name}-{version}-{host}"
    if args.stage_macos:
        folder = args.stage_macos.resolve() / stem
        folder.mkdir(parents=True)
        stage(folder, artifact, version, True)
        return
    dist = ROOT / "dist"
    dist.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dist) as temp:
        folder = Path(temp) / stem
        folder.mkdir()
        stage(folder, artifact, version, binary is not None)
        if mac_app:
            mode = "notarized" if args.notary_profile else "developer-id" if args.macos_sign else "adhoc"
            macos_release.package(folder, dist, mode, profile=args.notary_profile)
            return
        fmt = "zip" if os.name == "nt" else "gztar"
        archive = Path(shutil.make_archive(str(folder), fmt, root_dir=temp, base_dir=stem))
        with archive.open("rb") as stream:
            digest = macos_release.sha256(stream)
        checksum = Path(f"{archive}.sha256")
        checksum.write_text(f"{digest}  {archive.name}\n", encoding="utf-8", newline="\n")
        for path in (archive, checksum):
            print(path.replace(dist / path.name))


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        sys.exit(error.returncode)
