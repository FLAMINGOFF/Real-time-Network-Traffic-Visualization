"""Report host measurements from Criterion's recorded iteration samples."""
import json
import math
import os
from pathlib import Path

root = Path("target/criterion")
result = {}
for name in (
    "ingest_pps", "tick_100k", "frame_build_caps", "starmap_600", "geo_lookup",
    "tracker_match", "clienthello", "quic_initial", "dns", "flows_list_fresh_500_of_100k",
    "frame_publish_changing_5k_of_100k", "frame_publish_history_5k_of_100k",
):
    samples = json.loads((root / name / "new/sample.json").read_text())
    times = sorted(t / n for t, n in zip(samples["times"], samples["iters"], strict=True))
    result[name] = {"samples": len(times)}
    for percentile in (50, 95, 99):
        value = times[math.ceil(percentile * len(times) / 100) - 1]
        result[name][f"p{percentile}MsPerIteration"] = value / 1e6
    if name == "ingest_pps":
        result[name]["recordsPerSecondAtMedian"] = 1024e3 / result[name]["p50MsPerIteration"]

report = json.dumps(result, indent=2) + "\n"
Path("build/measurements/criterion.json").write_text(report, encoding="utf-8")
print(report, end="")
if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
    with open(summary, "a", encoding="utf-8") as output:
        output.write("Criterion samples on this hosted runner. Each sample measures mean time per iteration.\n\n")
        output.write("```json\n" + report + "```\n")
