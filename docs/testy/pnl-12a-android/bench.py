"""Run paired trials after manually opening the fixture on the dedicated AVD."""
import json
from pathlib import Path
import statistics
import subprocess
import sys


def summary(rows):
    for mode in ("native", "expo"):
        group = [row for row in rows if row["mode"] == mode]
        if not group:
            continue
        print(mode, len(group))
        for field in ("fps", "cpu", "emulator_cpu", "repeats"):
            values = [row[field] for row in group if row[field] is not None]
            if values:
                print(field, "median / min / max", *(round(f(values), 2)
                      for f in (statistics.median, min, max)))
        touches = sorted(t for row in group for t in row["touch_ms"])
        print("touches", len(touches), "median / p95 (ms)",
              round(statistics.median(touches), 2), round(touches[(95*len(touches)-1)//100], 2))


if len(sys.argv) == 2:
    summary([json.loads(line) for line in Path(sys.argv[1]).read_text().splitlines()])
elif len(sys.argv) == 4:
    serial, ini, pairs = sys.argv[1:]
    for pair in range(int(pairs)):
        for mode in (("native", "expo") if pair % 2 == 0 else ("expo", "native")):
            subprocess.run(["target/debug/pnl-12a-android", mode, serial, ini], check=True)
else:
    sys.exit("bench.py emulator-N path/to/pid_N.ini PAIRS | bench.py results.jsonl")
