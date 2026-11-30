"""Compare this run's Criterion means to the last passing nightly."""
import json
import math
from pathlib import Path

root = Path("target/criterion")
baseline = Path("build/bench-baseline/means.json")
previous = json.loads(baseline.read_text()) if baseline.exists() else {}
current = {}
regressions = []
for name in (
    "tick_100k",
    "ingest_pps",
    "frame_build_caps",
    "frame_publish_changing_5k_of_100k",
    "frame_publish_history_5k_of_100k",
    "flows_list_fresh_500_of_100k",
    "starmap_600",
):
    sample = root / name / "new/estimates.json"
    if not sample.is_file():
        raise SystemExit(f"Missing Criterion measurements for {name}")
    mean = json.loads(sample.read_text())["mean"]["point_estimate"]
    if not math.isfinite(mean) or mean <= 0:
        raise SystemExit(f"Invalid Criterion mean for {name}: {mean}")
    current[name] = mean
    if name not in previous:
        print(f"{name} established a baseline")
        continue
    prior = previous[name]
    if not math.isfinite(prior) or prior <= 0:
        raise SystemExit(f"Invalid baseline mean for {name}: {prior}")
    change = (mean - prior) / prior
    print(f"{name} mean change {change:+.1%}")
    if change > 0.20:
        regressions.append(name)

if regressions:
    raise SystemExit("Benchmark regression over 20%: " + ", ".join(regressions))
baseline.parent.mkdir(parents=True, exist_ok=True)
baseline.write_text(json.dumps(current, indent=2) + "\n", encoding="utf-8")
