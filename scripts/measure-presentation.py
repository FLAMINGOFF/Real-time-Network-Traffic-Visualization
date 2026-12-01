#!/usr/bin/env python3
"""Measure the actual drawable of the synthetic macOS test window or time a process launch."""
import argparse
import json
import math
import os
from pathlib import Path
import selectors
import signal
import subprocess
import time

ROOT = Path(__file__).resolve().parents[1]


def percentiles(values):
    values = sorted(values)
    return {"n": len(values), **{f"p{p}Ms": values[math.ceil(p * len(values) / 100) - 1]
                                for p in (50, 95, 99) if values}}


def summarize(data):
    modes = {}
    shown = sorted((r for r in data["samples"] if "presented" in r), key=lambda r: r["presented"])
    def mode(row):
        return {0: "globe", 1: "stars"}.get(row["blend"], "transition")

    for row in data["samples"]:
        metrics = modes.setdefault(mode(row), {"draw": [], "gpu": [], "interval": [], "engineToDisplay": []})
        metrics["draw"].append(row["drawMs"])
        if "acquisitionMs" in row:
            metrics.setdefault("acquisition", []).append(row["acquisitionMs"])
        if "gpuMs" in row:
            metrics["gpu"].append(row["gpuMs"])

    first = {}
    previous = None
    for row in shown:
        metrics = modes[mode(row)]
        if previous is not None:
            metrics["interval"].append((row["presented"] - previous) * 1000)
        previous = row["presented"]
        if row["sequence"] not in first and row.get("syntheticAgeMs", -1) >= 0:
            metrics["engineToDisplay"].append(row["syntheticAgeMs"])
            first[row["sequence"]] = row["syntheticAgeMs"]
    update = {"sceneUpdate": percentiles(data["sceneUpdateMs"])} if "sceneUpdateMs" in data else {}
    return {**{k:v for k,v in data.items() if k not in ("samples", "sceneUpdateMs")}, **update,
            "submittedDraws": len(data["samples"]), "presentedDrawables": len(shown),
            "completedGpuSamples": sum("gpuMs" in row for row in data["samples"]),
            "engineToDisplay": percentiles(first.values()),
            "modes": {m:{k:percentiles(v) for k,v in metrics.items()} for m,metrics in modes.items()}}


def check_display_budgets(summary):
    """Apply the reference display budgets to unrounded on-screen measurements."""
    problems = []
    counts = (summary["submittedDraws"], summary["presentedDrawables"], summary["completedGpuSamples"])
    if len(set(counts)) != 1 or not counts[0]:
        problems.append(f"incomplete draw/presentation/GPU samples: {counts}")
    if (summary["drawableWidth"], summary["drawableHeight"]) != (1600, 1000):
        problems.append("expected a 1600×1000 drawable")
    if summary["lowPowerMode"] or summary["thermalState"] >= 2:
        problems.append("the renderer may have reduced the High quality setting")
    for mode in ("globe", "stars", "transition"):
        metrics = summary["modes"].get(mode, {})
        for metric, percentile, budget in (("draw", "p95Ms", 2), ("gpu", "p95Ms", 8),
                                           ("interval", "p99Ms", 16.7)):
            samples = metrics.get(metric, {})
            value = samples.get(percentile)
            if samples.get("n", 0) < 30 or value is None or not 0 < value <= budget:
                problems.append(f"{mode} {metric} {percentile}: {value} (budget {budget} ms)")
    if problems:
        raise SystemExit("\n".join(problems))


def display(xctestrun, configuration):
    build = ROOT / "build"
    build.mkdir(exist_ok=True)
    marker = build / "measure-drawables"
    raw = build / "presented-stress.json"
    previous = raw.stat().st_mtime_ns if raw.exists() else None
    if xctestrun:
        command = ["xcodebuild", "test-without-building", "-xctestrun", str(xctestrun.resolve())]
    else:
        subprocess.run(["make", f"CONFIGURATION={configuration}", "project"], cwd=ROOT, check=True)
        command = ["xcodebuild", "test", "-project", "apps/macos/NetGlobe.xcodeproj",
                   "-scheme", "NetGlobe", "-configuration", configuration]
        if configuration == "Release":
            # Existing snapshot tests import the testable module and its DEBUG-only helpers.
            # Both the app's Swift optimization level and Rust configuration remain Release.
            command.extend(["-derivedDataPath", "build/PerformanceDerivedData",
                            "ENABLE_TESTABILITY=YES", "SWIFT_ACTIVE_COMPILATION_CONDITIONS=DEBUG",
                            "CODE_SIGN_STYLE=Manual", "CODE_SIGN_IDENTITY=-", "DEVELOPMENT_TEAM=",
                            "ENABLE_HARDENED_RUNTIME=NO",
                            "ARCHS=" + os.uname().machine, "ONLY_ACTIVE_ARCH=YES"])
        else:
            command.extend(["-derivedDataPath", "build/DerivedData"])
    # Exclusive creation keeps simultaneous GUI tests from claiming the same samples.
    with marker.open("x"):
        pass
    try:
        command.extend(["-destination", "platform=macOS,arch=" + os.uname().machine,
                        "-parallel-testing-enabled", "NO",
                        "-only-testing:NetGlobeTests/PerfTests/testPresentedStressFrames"])
        subprocess.run(command, cwd=ROOT, check=True)
        if not raw.exists() or raw.stat().st_mtime_ns == previous:
            raise RuntimeError("The test produced no new visible-drawable samples")
        print(json.dumps(summarize(json.loads(raw.read_text())), indent=2))
    finally:
        marker.unlink()


def launch(app, samples):
    exe = app.resolve() / "Contents/MacOS/NetGlobe"
    results = []
    for attempt in range(samples):
        wall = time.time()
        proc = subprocess.Popen([exe, "-capture.preferLocal", "NO", "-onboarding.completed", "YES",
                                 "-NGSource", "synthetic:demo"],
                                env={**os.environ, "NETGLOBE_MEASURE_LAUNCH": "1"},
                                stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        try:
            deadline = time.monotonic() + 25
            with selectors.DefaultSelector() as selector:
                selector.register(proc.stdout, selectors.EVENT_READ)
                while time.monotonic() < deadline:
                    if not selector.select(deadline - time.monotonic()):
                        break
                    line = proc.stdout.readline()
                    if not line:
                        raise RuntimeError(f"App exited before first presentation ({proc.poll()})")
                    if line.startswith(b"NETGLOBE_FIRST_PRESENTED "):
                        results.append((float(line.split()[1]) - wall) * 1000)
                        break
                else:
                    raise RuntimeError("Timed out waiting for the first presented scene")
        finally:
            if proc.poll() is None:
                proc.send_signal(signal.SIGTERM)
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
        if len(results) <= attempt:
            raise RuntimeError("No first drawable timestamp was reported")
    return {"workload": "normal synthetic demo, process spawn to first presented scene",
            "filesystemCache": "uncontrolled", "samplesMs": results, **percentiles(results)}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    draw = sub.add_parser("display")
    draw.add_argument("--configuration", choices=("Release", "Debug"), default="Release")
    draw.add_argument("--xctestrun", type=Path, help="Use an already built native test product")
    summ = sub.add_parser("summarize")
    summ.add_argument("raw", type=Path)
    summ.add_argument("--check-budgets", action="store_true",
                      help="Return failure if any High-quality display budget or sample check fails")
    cold = sub.add_parser("launch")
    cold.add_argument("app", type=Path)
    cold.add_argument("--samples", type=int, choices=range(1, 21), default=3)
    args = parser.parse_args()
    if args.command == "display":
        display(args.xctestrun, args.configuration)
    elif args.command == "summarize":
        summary = summarize(json.loads(args.raw.read_text()))
        print(json.dumps(summary, indent=2))
        if args.check_budgets:
            check_display_budgets(summary)
    else:
        print(json.dumps(launch(args.app, args.samples), indent=2))
