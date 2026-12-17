#!/usr/bin/env python3
"""Summarise bench.cjs output, without trials disturbed by a compiler."""
import json
import math
import statistics as st
import sys

rows = [json.loads(line) for line in open(sys.argv[1])]
rows = [r for r in rows if "failed" not in r and not r["compiled"]]
for mode in ("idle", "native", "expo"):
    runs = [r for r in rows if r["mode"] == mode]
    print(f"{mode}: {len(runs)} trials, load {min(r['load'] for r in runs):.1f}-{max(r['load'] for r in runs):.1f}")
    if mode != "idle":
        for r in runs:
            r["pipeline"] = r["probe"] + r["node"] + r["encoder"] + r["decoder"]
        # The first touch after connecting is reported on its own.
        later = sorted(v for r in runs for v in r["latency"][1:])
        p95 = later[math.ceil(0.95 * len(later)) - 1]
        print(f"  latency ms: n={len(later)} median={st.median(later):.1f} mean={st.mean(later):.1f} "
              f"p95={p95:.1f} min={later[0]:.1f} max={later[-1]:.1f}")
        print("  first touch ms:", [round(r["latency"][0]) for r in runs])
        print("  lost touches:", sum(r["sent"] - len(r["latency"]) for r in runs))
    for key in ("fps", "pipeline", "probe", "node", "encoder", "decoder", "windowserver", "simulator", "system", "gpu"):
        values = [r[key] for r in runs if key in r]
        if values:
            print(f"  {key}: median={st.median(values):.1f} range={min(values):.1f}-{max(values):.1f}")
