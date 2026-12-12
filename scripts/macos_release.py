"""Sign the final macOS bundle and check the archive users actually download."""

import argparse
import base64
import hashlib
import json
import os
import re
from pathlib import Path
import secrets
import shlex
import subprocess
import sys
import tempfile
from contextlib import contextmanager


STATUS = {
    "adhoc": "Podpis ad hoc do testów lokalnych. Brak weryfikacji wydawcy przez Apple.",
    "developer-id": "Podpis Developer ID Application. Paczka bez notaryzacji Apple.",
    "notarized": "Podpis Developer ID Application i potwierdzona notaryzacja Apple.",
}
APP = "Better Code.app"


def sha256(stream):
    digest = hashlib.sha256()
    for block in iter(lambda: stream.read(1024 * 1024), b""):
        digest.update(block)
    return digest.hexdigest()


def run(*args, capture=False):
    # Never include arguments in an exception. security import takes a password.
    result = subprocess.run(args, stdout=subprocess.PIPE if capture else None, text=True)
    if result.returncode:
        raise SystemExit(f"{args[0]} {args[1]} failed ({result.returncode})")
    return result.stdout


def verify(app, mode):
    cmd = ["codesign", "--verify", "--strict", "--verbose=2"]
    if mode != "adhoc":
        # Developer ID intermediate CA and Developer ID Application leaf.
        cmd += ["-R", "=anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] exists "
                "and certificate leaf[field.1.2.840.113635.100.6.1.13] exists"]
    run(*cmd, app)


def zip_folder(folder, dest):
    run("ditto", "-c", "-k", "--sequesterRsrc", "--keepParent", folder, dest)


def notarize(app, credentials, temp):
    upload = temp / "submit.zip"
    zip_folder(app, upload)
    response = json.loads(run(
        "xcrun", "notarytool", "submit", upload, *credentials,
        "--wait", "--timeout", "25m", "--output-format", "json", capture=True,
    ))
    if response.get("status") != "Accepted":
        raise SystemExit(f"Apple did not accept submission {response.get('id')}: {response.get('status')}")
    run("xcrun", "stapler", "staple", app)


def package(folder, dist, mode, *, profile=None, api_args=(), identity=None):
    if mode not in STATUS:
        raise SystemExit("Unknown macOS signing mode")
    credentials = ["--keychain-profile", profile] if profile else api_args
    if mode == "notarized" and not credentials:
        raise SystemExit("Missing Apple notarization credentials")
    app = folder / APP
    if mode == "adhoc":
        run("codesign", "--force", "--sign", "-", app)
    else:
        identity = identity or os.environ.get("MACOS_SIGN_IDENTITY", "Developer ID Application")
        run("codesign", "--force", "--options", "runtime", "--timestamp", "--sign", identity, app)
    verify(app, mode)
    dist.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dist) as scratch:
        temp = Path(scratch)
        if mode == "notarized":
            notarize(app, credentials, temp)
        (folder / "MACOS.txt").write_text(STATUS[mode] + "\n", encoding="utf-8")
        archive = temp / f"{folder.name}.zip"
        zip_folder(folder, archive)
        extracted = temp / "verify"
        run("ditto", "-x", "-k", archive, extracted)
        unpacked = extracted / folder.name / APP
        verify(unpacked, mode)
        if mode == "notarized":
            run("xcrun", "stapler", "validate", unpacked)
            run("spctl", "--assess", "--type", "execute", "--verbose=4", unpacked)
        with archive.open("rb") as stream:
            digest = sha256(stream)
        checksum = Path(f"{archive}.sha256")
        checksum.write_bytes(f"{digest}  {archive.name}\n".encode())
        for path in (archive, checksum):
            print(path.replace(dist / path.name))


# PKCS#8 version and EC P-256 algorithm identifier, as in App Store Connect keys.
# Public bytes; they say nothing about the private key.
P256_ALGORITHM = bytes.fromhex("020100301306072a8648ce3d020106082a8648ce3d030107")


def api_key_pem(text):
    """The App Store Connect key as PEM, or a reason it is unusable (never the key)."""
    body = "".join(re.sub(r"-----(BEGIN|END) [A-Z ]*-----", " ", text).split())
    try:
        der = base64.b64decode(body, validate=True)
    except ValueError:
        raise SystemExit("APPLE_API_KEY_P8 is not base64 PEM")
    # SEQUENCE with a one-byte long-form length, then version and algorithm.
    complete = len(der) > 3 and der[:2] == b"\x30\x81" and len(der) == 3 + der[2]
    if not complete or der[3:3 + len(P256_ALGORITHM)] != P256_ALGORITHM:
        raise SystemExit(
            f"APPLE_API_KEY_P8 is not a complete App Store Connect P-256 key ({len(der)} bytes)"
        )
    wrapped = "\n".join(body[i:i + 64] for i in range(0, len(body), 64))
    return f"-----BEGIN PRIVATE KEY-----\n{wrapped}\n-----END PRIVATE KEY-----\n"


@contextmanager
def ci_credentials(mode):
    # This entry point runs after Cargo and only on a disposable macOS runner.
    names = ["CSC_LINK", "CSC_KEY_PASSWORD"]
    if mode == "notarized":
        names += ["APPLE_API_KEY_P8", "APPLE_API_KEY_ID", "APPLE_API_ISSUER"]
    values = {name: os.environ.pop(name, "") for name in names}
    missing = [key for key, value in values.items() if not value]
    if missing:
        raise SystemExit("Missing Actions secrets: " + ", ".join(missing))
    with tempfile.TemporaryDirectory() as scratch:
        temp = Path(scratch)
        cert = temp / "developer.p12"
        cert.write_bytes(base64.b64decode("".join(values["CSC_LINK"].split()), validate=True))
        api = []
        if mode == "notarized":
            key = temp / "notary.p8"
            key.write_text(api_key_pem(values["APPLE_API_KEY_P8"]), encoding="utf-8")
            api = ["--key", key, "--key-id", values["APPLE_API_KEY_ID"],
                   "--issuer", values["APPLE_API_ISSUER"]]
        keychain = temp / "release.keychain-db"
        password = secrets.token_hex(32)
        old = shlex.split(run("security", "list-keychains", "-d", "user", capture=True))
        run("security", "create-keychain", "-p", password, keychain)
        try:
            run("security", "unlock-keychain", "-p", password, keychain)
            run("security", "import", cert, "-P", values["CSC_KEY_PASSWORD"], "-f", "pkcs12",
                "-T", "/usr/bin/codesign", "-k", keychain)
            run("security", "set-key-partition-list", "-S", "apple-tool:,apple:,codesign:",
                "-s", "-k", password, keychain, capture=True)
            run("security", "list-keychains", "-d", "user", "-s", keychain, *old)
            yield api
        finally:
            try:
                run("security", "list-keychains", "-d", "user", "-s", *old)
            finally:
                run("security", "delete-keychain", keychain)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stage", type=Path)
    parser.add_argument("--mode", choices=["developer-id", "notarized"], required=True)
    args = parser.parse_args()
    if sys.platform != "darwin" or os.getenv("GITHUB_ACTIONS") != "true":
        parser.error("Use release.py on a local Mac")
    if os.getenv("GITHUB_REF_TYPE") == "tag" and args.mode != "notarized":
        parser.error("Tag releases require notarization")
    folder, = args.stage.glob("better-code-*-apple-darwin")
    with ci_credentials(args.mode) as api:
        package(folder, Path("dist"), args.mode, api_args=api, identity="Developer ID Application")


if __name__ == "__main__":
    main()
