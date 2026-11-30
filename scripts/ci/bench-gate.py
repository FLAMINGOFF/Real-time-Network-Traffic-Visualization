"""Compare Criterion mean run times of the reference benchmarks."""
import json
from pathlib import Path

root = Path("target/criterion")
regressions = []
for name in ("tick_100k", "ingest_pps", "frame_build_caps"):
    samples = list((root / name).rglob("new/estimates.json"))
    if not samples:
        raise SystemExit(f"Missing Criterion measurements for {name}")
    for sample in samples:
        delta = sample.parent.parent / "change" / "estimates.json"
        if not delta.exists():
            print(f"{name} established a baseline")
            continue
        change = json.loads(delta.read_text())["mean"]["point_estimate"]
        print(f"{name} mean change {change:+.1%}")
        if change > 0.20:
            regressions.append(name)
if regressions:
    raise SystemExit("Benchmark regression over 20%: " + ", ".join(regressions))
