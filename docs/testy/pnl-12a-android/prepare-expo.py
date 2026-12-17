"""Prepare the comparison in an empty private directory, leaving T3 untouched."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import sys
import urllib.request

source = Path(sys.argv[1])
dest = Path(os.environ["HUB"])
if json.loads((source / "package.json").read_text())["version"] != "0.26.1":
    sys.exit("Expected expo-device-hub 0.26.1")
url = "https://github.com/Genymobile/scrcpy/releases/download/v4.0/scrcpy-server-v4.0"
with urllib.request.urlopen(url, timeout=60) as response:
    data = response.read()
if hashlib.sha256(data).hexdigest() != "84924bd564a1eb6089c872c7521f968058977f91f5ff02514a8c74aff3210f3a":
    sys.exit("Unexpected scrcpy-server digest")

dest.mkdir(mode=0o700, parents=True)
for file in ("package.json", "LICENSE"):
    shutil.copyfile(source / file, dest / file)
vendor = Path("vendor/serve-emu")
shutil.copytree(source / vendor, dest / vendor, ignore=shutil.ignore_patterns("vendor"))
(dest / vendor / "vendor").mkdir()
(dest / vendor / "vendor/scrcpy-server-v4.0").write_bytes(data)
