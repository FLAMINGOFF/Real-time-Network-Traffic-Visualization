#!/usr/bin/env python3
"""Build or compare release resident-tick and changing-frame benchmarks."""
import argparse
from datetime import datetime, timezone
import hashlib
import json
from pathlib import Path
import platform
import re
import shutil
import subprocess
import tempfile
import os

WORKLOADS = ("frame_publish_changing_5k_of_100k", "frame_publish_history_5k_of_100k")


def output(command, **kwargs):
    return subprocess.check_output(command, text=True, **kwargs).strip()


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def build(checkout, dest):
    dest.mkdir(parents=True, exist_ok=True)
    args = ["cargo", "bench", "--locked", "-p", "ng-engine", "--bench", "tick_latency",
            "-p", "ng-ffi", "--bench", "frame", "--no-run", "--message-format=json"]
    for line in output(args, cwd=checkout).splitlines():
        record = json.loads(line)
        executable = record.get("executable")
        if executable and record["target"]["name"] in ("tick_latency", "frame"):
            shutil.copy2(executable, dest / record["target"]["name"])
    metadata = {
        "commit": output(["git", "rev-parse", "HEAD"], cwd=checkout),
        "rust": output(["rustc", "--version"], cwd=checkout),
        "lockedDependencies": digest(checkout / "Cargo.lock"),
        "source": {str(p.relative_to(checkout)): digest(p)
                   for crate in ("ng-engine", "ng-ffi")
                   for p in sorted((checkout / "crates" / crate).rglob("*.rs"))},
    }
    (dest / "build.json").write_text(json.dumps(metadata, indent=2) + "\n")


def machine():
    host = {"machine": platform.machine(), "os": platform.platform()}
    if platform.system() == "Darwin":
        lines = output(["pmset", "-g", "batt"]).splitlines()
        host.update(cpu=output(["sysctl", "-n", "machdep.cpu.brand_string"]),
                    model=output(["sysctl", "-n", "hw.model"]),
                    memoryBytes=int(output(["sysctl", "-n", "hw.memsize"])),
                    powerSource=lines[0] if lines else None,
                    osBuild=output(["sw_vers", "-buildVersion"]))
    return host


def swapins():
    if platform.system() != "Darwin":
        return None
    stats = output(["vm_stat"])
    size = re.search(r"page size of (\d+) bytes", stats)
    count = re.search(r"^Swapins:\s*(\d+)", stats, re.M)
    return int(count[1]) * int(size[1]) if size and count else None


def compare(baseline, candidate, dest):
    bins = {"baseline": baseline.resolve(), "candidate": candidate.resolve()}
    report = {"startedUtc": datetime.now(timezone.utc).isoformat(), "host": machine(),
              "order": ["baseline", "candidate", "candidate", "baseline"], "binaries": {}, "runs": []}
    for side, directory in bins.items():
        metadata = directory / "build.json"
        report["binaries"][side] = {
            "sha256": {name: digest(directory / name) for name in ("tick_latency", "frame")},
            "build": json.loads(metadata.read_text()) if metadata.exists() else None}
    dest.parent.mkdir(parents=True, exist_ok=True)
    for index, side in enumerate(report["order"]):
        directory = bins[side]
        before = swapins()
        tick = json.loads(output([directory / "tick_latency"]))
        after_tick = swapins()
        with tempfile.TemporaryDirectory() as tmp:
            subprocess.run([directory / "frame", "--bench", "|".join(WORKLOADS),
                            "--warm-up-time", "1", "--measurement-time", "2", "--sample-size", "10",
                            "--noplot"], env={**os.environ, "CRITERION_HOME": tmp},
                           stdout=subprocess.DEVNULL, check=True)
            frames = {}
            for name in WORKLOADS:
                frames[name] = json.loads((Path(tmp) / name / "new/sample.json").read_text())
        report["runs"].append({"index": index, "side": side, "tick": tick, "frames": frames,
                               "systemSwapinBytes": [before, after_tick, swapins()]})
        with tempfile.NamedTemporaryFile(mode="w", dir=dest.parent, delete=False) as file:
            json.dump(report, file, separators=(",", ":"))
            file.write("\n")
        Path(file.name).replace(dest)
        print(f"{index + 1}/4 {side} resident p99 {tick['p99Ms']:.3f} ms", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="operation", required=True)
    prepare = sub.add_parser("build")
    prepare.add_argument("checkout", type=Path)
    prepare.add_argument("binaries", type=Path)
    run = sub.add_parser("compare")
    run.add_argument("baseline", type=Path)
    run.add_argument("candidate", type=Path)
    run.add_argument("output", type=Path)
    args = parser.parse_args()
    if args.operation == "build":
        build(args.checkout.resolve(), args.binaries.resolve())
    else:
        compare(args.baseline, args.candidate, args.output)
