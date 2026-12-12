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
        (self.root / "scripts" / "agents").mkdir()
        (self.root / "scripts" / "install_agents.py").write_text("# installer\n", encoding="utf-8")
        for name in ("package.json", "package-lock.json"):
            (self.root / "scripts" / "agents" / name).write_text("{}\n", encoding="utf-8")
        refused = self.release("--tag", "v1.2.3")
        self.assertNotEqual(refused.returncode, 0)
        self.assertIn("does not match", refused.stderr)
        self.assertFalse(self.dist.exists())
        result = self.release("--tag", "v1.2.3-beta.1")
        self.assertEqual(result.returncode, 0, result.stderr)
        folder = self.unpack("better-code")
        if sys.platform == "darwin":
            contents = folder / "Better Code.app" / "Contents"
            info = plistlib.loads((contents / "Info.plist").read_bytes())
            self.assertEqual(info["CFBundleShortVersionString"], "1.2.3")
            icon = contents / "Resources" / info["CFBundleIconFile"]
            self.assertEqual(icon.read_bytes(), b"test icon")
            executable = contents / "MacOS" / info["CFBundleExecutable"]
        else:
            executable = folder / ("better-code.exe" if os.name == "nt" else "better-code")
        self.assertEqual(subprocess.check_output([executable], text=True).strip(), "ok")
        self.assertTrue((folder / "install_agents.py").is_file())
        self.assertTrue((folder / "agents" / "package-lock.json").is_file())
        self.assertIn("1.2.3-beta.1", (folder / "README.txt").read_text(encoding="utf-8"))

    def test_failed_tests_block_packaging(self):
        self.project("bc-app", "main.rs", 'fn main() {} #[test] fn fail() { panic!("failed"); }')
        self.assertNotEqual(self.release().returncode, 0)
        self.assertFalse(self.dist.exists())


if __name__ == "__main__":
    unittest.main()
