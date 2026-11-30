"""Summarize measured production-source line coverage for the nightly run."""
import os
import sys
from pathlib import Path, PurePosixPath

TARGETS = {"ng-proto": 85, "ng-decode": 85, "ng-parse": 85, "ng-geo": 85,
           "ng-intel": 85, "ng-engine": 75}
lines = {name: {} for name in TARGETS}
source = None
for entry in Path(sys.argv[1]).read_text(encoding="utf-8").splitlines():
    if entry.startswith("SF:"):
        path = PurePosixPath(entry[3:].replace("\\", "/"))
        source = None
        for crate in TARGETS:
            if f"/crates/{crate}/src/" in "/" + str(path):
                source = crate
                break
    elif source and entry.startswith("DA:"):
        number, count, *_ = entry[3:].split(",")
        key = (path, int(number))
        lines[source][key] = lines[source].get(key, False) or int(count) > 0
    elif entry == "end_of_record":
        source = None

report = ["| Crate | Covered lines | Target |", "| --- | ---: | ---: |"]
for crate, target in TARGETS.items():
    total = len(lines[crate])
    coverage = 100 * sum(lines[crate].values()) / total if total else 0
    display = f"{coverage:.1f}%" if total else "No data"
    report.append(f"| {crate} | {display} | {target}% |")
    if not total or coverage < target:
        print(f"::warning::{crate} coverage {display} (target {target}%)")
text = "\n".join(report) + "\n"
print(text, end="")
if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
    with open(summary, "a", encoding="utf-8") as file:
        file.write(text)
