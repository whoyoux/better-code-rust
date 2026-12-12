"""Exercise the release script on tiny, isolated Cargo projects."""

import hashlib
import os
import plistlib
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import macos_release


class SigningTest(unittest.TestCase):
    def test_api_key_is_normalized_and_checked_without_showing_it(self):
        import base64
        inner = (macos_release.P256_ALGORITHM + bytes.fromhex("047930770201010420") + bytes(32)
                 + bytes.fromhex("a00a06082a8648ce3d030107a14403420004") + bytes(64))
        der = bytes([0x30, 0x81, len(inner)]) + inner
        body = base64.b64encode(der).decode()
        # A form field can join the PEM lines with spaces.
        pem = macos_release.api_key_pem(f"-----BEGIN PRIVATE KEY----- {body} -----END PRIVATE KEY-----")
        self.assertEqual(base64.b64decode("".join(pem.splitlines()[1:-1])), der)
        self.assertTrue(all(len(line) <= 64 for line in pem.splitlines()))
        for broken in (body[:-8], base64.b64encode(bytes(150)).decode(), "not base64!"):
            with self.assertRaises(SystemExit) as error:
                macos_release.api_key_pem(broken)
            self.assertNotIn(broken[8:40], str(error.exception))

    def test_notary_rejection_prevents_packaging_and_stapling(self):
        with tempfile.TemporaryDirectory() as work, patch.object(macos_release, "run") as run:
            root = Path(work)
            stage, dist = root / "stage", root / "dist"
            stage.mkdir()
            run.return_value = '{"status":"Invalid","id":"example"}'
            with self.assertRaisesRegex(SystemExit, "Invalid"):
                macos_release.package(stage, dist, "notarized", profile="example")
            commands = [call.args[:2] for call in run.call_args_list]
            self.assertIn(("xcrun", "notarytool"), commands)
            self.assertNotIn(("xcrun", "stapler"), commands)
            self.assertFalse(list(dist.iterdir()))

    def test_signing_is_required_before_notarization(self):
        with tempfile.TemporaryDirectory() as work, patch.object(macos_release, "run") as run:
            root = Path(work)
            with self.assertRaisesRegex(SystemExit, "credentials"):
                macos_release.package(root, root / "dist", "notarized")
            run.assert_not_called()
            run.side_effect = SystemExit("codesign failed")
            with self.assertRaisesRegex(SystemExit, "codesign failed"):
                macos_release.package(root, root / "dist", "notarized", profile="test")
            self.assertEqual(run.call_count, 1)
            self.assertIn("--timestamp", run.call_args.args)
            self.assertIn("runtime", run.call_args.args)

    def test_ci_requires_both_credentials_before_import(self):
        with patch.dict(os.environ, {"CSC_LINK": "fake", "CSC_KEY_PASSWORD": "fake"}, clear=True):
            with self.assertRaisesRegex(SystemExit, "APPLE_API_KEY_P8"):
                with macos_release.ci_credentials("notarized"):
                    self.fail("missing notary credentials")

    def test_ci_restores_keychain_even_on_signing_failure(self):
        env = {"CSC_LINK": "YQ==", "CSC_KEY_PASSWORD": "mock"}
        with patch.dict(os.environ, env, clear=True), patch.object(macos_release, "run") as run:
            run.return_value = '"/user/login keychain"'
            with self.assertRaisesRegex(SystemExit, "failed"):
                with macos_release.ci_credentials("developer-id"):
                    self.assertNotIn("CSC_LINK", os.environ)
                    raise SystemExit("failed")
            self.assertEqual(run.call_args_list[-2].args[-1], "/user/login keychain")
            self.assertEqual(run.call_args.args[:2], ("security", "delete-keychain"))


class ReleaseTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="better code ")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.dist = self.root / "dist"
        (self.root / "src").mkdir()
        (self.root / "scripts").mkdir()
        self.script = self.root / "scripts" / "release.py"
        shutil.copyfile(Path(__file__).with_name("release.py"), self.script)
        shutil.copyfile(Path(__file__).with_name("macos_release.py"), self.script.with_name("macos_release.py"))

    def project(self, name, source, code):
        (self.root / "Cargo.toml").write_text(
            f'[package]\nname = "{name}"\nversion = "1.2.3-beta.1"\nedition = "2024"\n',
            encoding="utf-8",
        )
        (self.root / "src" / source).write_text(code, encoding="utf-8")
        subprocess.run(["cargo", "generate-lockfile", "--offline"], cwd=self.root, check=True)

    def release(self, *args):
        return subprocess.run(
            [sys.executable, self.script, *args],
            cwd=self.root / "scripts",
            env={**os.environ, "CARGO_TARGET_DIR": str(self.root / "custom target")},
            capture_output=True,
            text=True,
        )

    def unpack(self, prefix):
        (checksum,) = self.dist.glob("*.sha256")
        archive = checksum.with_suffix("")
        self.assertTrue(archive.name.startswith(f"{prefix}-1.2.3-beta.1-"))
        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        self.assertEqual(checksum.read_text(), f"{digest}  {archive.name}\n")
        dest = self.root / "unpacked"
        if sys.platform == "darwin" and archive.suffix == ".zip":
            subprocess.run(["ditto", "-x", "-k", archive, dest], check=True)
        else:
            shutil.unpack_archive(archive, dest)
        (folder,) = dest.iterdir()
        return folder

    def test_core_archive_is_never_an_app_release(self):
        self.project("bc-core", "lib.rs", "pub const VALUE: u8 = 5;")
        refused = self.release("--tag", "v1.2.3-beta.1")
        self.assertNotEqual(refused.returncode, 0)
        self.assertIn("no bc-app", refused.stderr)
        self.assertFalse(self.dist.exists())
        result = self.release()
        self.assertEqual(result.returncode, 0, result.stderr)
        folder = self.unpack("bc-core")
        self.assertTrue((folder / "libbc_core.rlib").is_file())
        self.assertIn("host:", (folder / "rustc.txt").read_text())

    def test_app_version_and_executable(self):
        self.project("bc-app", "main.rs", 'fn main() { println!("ok"); }')
        assets = self.root / "crates" / "bc-app" / "assets"
        assets.mkdir(parents=True)
        (assets / "better-code.icns").write_bytes(b"test icon")
        (self.root / "scripts" / "install_agents.py").write_text("# installer\n", encoding="utf-8")
        for provider in ("claude", "kilo"):
            (self.root / "scripts" / "agents" / provider).mkdir(parents=True)
            for name in ("package.json", "package-lock.json"):
                (self.root / "scripts" / "agents" / provider / name).write_text("{}\n", encoding="utf-8")
        refused = self.release("--tag", "v1.2.3")
        self.assertNotEqual(refused.returncode, 0)
        self.assertIn("does not match", refused.stderr)
        self.assertFalse(self.dist.exists())
        if sys.platform == "darwin":
            blocked = self.release("--tag", "v1.2.3-beta.1")
            self.assertNotEqual(blocked.returncode, 0)
            self.assertIn("--notary-profile", blocked.stderr)
            result = self.release()
        else:
            result = self.release("--tag", "v1.2.3-beta.1")
        self.assertEqual(result.returncode, 0, result.stderr)
        folder = self.unpack("better-code")
        if sys.platform == "darwin":
            contents = folder / "Better Code.app" / "Contents"
            info = plistlib.loads((contents / "Info.plist").read_bytes())
            self.assertEqual(info["CFBundleShortVersionString"], "1.2.3")
            icon = contents / "Resources" / info["CFBundleIconFile"]
            self.assertEqual(icon.read_bytes(), b"test icon")
            subprocess.run(["codesign", "--verify", "--strict", contents.parent], check=True)
            self.assertIn("ad hoc", (folder / "MACOS.txt").read_text(encoding="utf-8"))
            executable = contents / "MacOS" / info["CFBundleExecutable"]
        else:
            executable = folder / ("better-code.exe" if os.name == "nt" else "better-code")
        self.assertEqual(subprocess.check_output([executable], text=True).strip(), "ok")
        self.assertTrue((folder / "install_agents.py").is_file())
        for provider in ("claude", "kilo"):
            self.assertTrue((folder / "agents" / provider / "package-lock.json").is_file())
        self.assertIn("1.2.3-beta.1", (folder / "README.txt").read_text(encoding="utf-8"))

    def test_failed_tests_block_packaging(self):
        self.project("bc-app", "main.rs", 'fn main() {} #[test] fn fail() { panic!("failed"); }')
        self.assertNotEqual(self.release().returncode, 0)
        self.assertFalse(self.dist.exists())


if __name__ == "__main__":
    unittest.main()
