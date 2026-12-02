#!/usr/bin/env python3
"""Measure the actual drawable of the synthetic macOS test window or time a process launch."""
import argparse
from collections import Counter
import json
import gzip
import math
import os
from pathlib import Path
import selectors
import signal
import subprocess
import time
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def percentiles(values):
    values = sorted(values)
    return {"n": len(values), **{f"p{p}Ms": values[math.ceil(p * len(values) / 100) - 1]
                                for p in (50, 95, 99) if values}}


# The segment value names the configured globe curve resolution. Modes can draw a
# different subset of the installed routes and links over the transition.
HIGH_WORKLOAD = {
    "sceneSamples": 4, "bloomLayers": 2, "configuredArcSegments": 64, "labelsEnabled": True,
    "installedGlobeRoutes": 5_000, "installedStarLinks": 3_000,
}


def summarize(data):
    if "samples" not in data and {"modes", "submittedDraws", "presentedDrawables", "completedGpuSamples"} <= data.keys():
        return data  # A saved summary, including versions predating per-draw workload evidence.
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
    groups = Counter(
        tuple(row["workload"].get(field) for field in HIGH_WORKLOAD)
        for row in data["samples"] if row.get("gpuMs", 0) > 0 and row.get("workload") is not None)
    observed = [{"draws": count, **dict(zip(HIGH_WORKLOAD, values))} for values, count in groups.items()]
    return {**{k:v for k,v in data.items() if k not in ("samples", "sceneUpdateMs")}, **update,
            "completedWorkloads": observed,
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
    matching = sum(group["draws"] for group in summary.get("completedWorkloads", [])
                   if all(type(group.get(key)) is type(value) and group[key] == value
                          for key, value in HIGH_WORKLOAD.items()))
    if matching != counts[0] or not matching:
        problems.append(f"expected effective High workload on every draw: {matching}/{counts[0]} verified")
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


def foreground(app, output, quality="high"):
    """Launch the actual benchmark-enabled .app with LaunchServices in its own foreground window."""
    output.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(prefix="netglobe-presentation.", dir="/private/tmp") as work:
        scratch = Path(work)
        staged_app = scratch / app.name
        subprocess.run(["ditto", str(app.resolve()), str(staged_app)], check=True)
        subprocess.run(["codesign", "--verify", "--strict", str(staged_app)], check=True)
        results = scratch / "results"
        results.mkdir()
        stderr = scratch / "app.log"
        stderr.touch()
        opened = subprocess.run(
            ["open", "-n", "-W", "--stderr", str(stderr), "--env",
             f"NETGLOBE_BENCH_OUTPUT={results}", "--env", f"NETGLOBE_BENCH_QUALITY={quality}",
             str(staged_app), "--args", "--measure-presentation"])
        (output / "app.log").write_bytes(stderr.read_bytes())
        for name in ("samples.json", "failure.txt"):
            if (results / name).exists():
                (output / name).write_bytes((results / name).read_bytes())
    failure = output / "failure.txt"
    samples = output / "samples.json"
    if failure.exists():
        raise RuntimeError(failure.read_text())
    if opened.returncode or not samples.exists():
        message = (output / "app.log").read_text()
        raise RuntimeError(message or "Application exited before producing foreground samples")
    raw = json.loads(samples.read_text())
    if not raw["foregroundVerified"] or not raw["allFrames100kFlows5kRoutes"]:
        raise RuntimeError("Foreground/workload verification failed; raw samples preserved")
    summary = summarize(raw)
    (output / "summary.json").write_text(json.dumps(summary, indent=2))
    print(json.dumps(summary, indent=2))
    if raw.get("quality", "high") != quality:
        raise RuntimeError("The measured binary did not select the requested quality")
    if quality == "high":
        check_display_budgets(summary)
    elif any(summary[key] != len(raw["samples"])
             for key in ("completedGpuSamples", "presentedDrawables")):
        raise RuntimeError("Incomplete GPU or presentation samples for the selected quality")


def launch(app, samples, purge_cache=False):
    exe = app.resolve() / "Contents/MacOS/NetGlobe"
    if purge_cache and app.resolve().parent != Path("/Applications"):
        raise ValueError("Install the verified public app in /Applications before purging the disk cache")
    results = []
    for attempt in range(samples):
        if purge_cache:
            subprocess.run(["/usr/bin/osascript", "-e",
                            'do shell script "/usr/sbin/purge" with administrator privileges'],
                           check=True, stdout=subprocess.DEVNULL)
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
            "filesystemCache": "/usr/sbin/purge before each launch" if purge_cache else "uncontrolled",
            "samplesMs": results, **percentiles(results)}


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
    fg = sub.add_parser("foreground", help="Run the benchmark-enabled native app without XCTest")
    fg.add_argument("app", type=Path)
    fg.add_argument("--quality", choices=("auto", "high", "medium", "low", "low30"), default="high",
                    help="low30 exercises the production low-power cap without changing system settings")
    fg.add_argument("output", type=Path, help="New results directory")
    cold = sub.add_parser("launch")
    cold.add_argument("app", type=Path)
    cold.add_argument("--purge-cache", action="store_true",
                      help="request macOS disk-cache purge before each launch of the installed app")
    cold.add_argument("--samples", type=int, choices=range(1, 21), default=3)
    args = parser.parse_args()
    if args.command == "display":
        display(args.xctestrun, args.configuration)
    elif args.command == "foreground":
        foreground(args.app, args.output, args.quality)
    elif args.command == "summarize":
        opener = gzip.open if args.raw.suffix == ".gz" else open
        with opener(args.raw, "rt", encoding="utf-8") as stream:
            summary = summarize(json.load(stream))
        print(json.dumps(summary, indent=2))
        if args.check_budgets:
            check_display_budgets(summary)
    else:
        print(json.dumps(launch(args.app, args.samples, args.purge_cache), indent=2))
