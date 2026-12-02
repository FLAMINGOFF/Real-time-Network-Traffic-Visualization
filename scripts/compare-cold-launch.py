#!/usr/bin/env python3
"""Compare physically presented frames of installed Universal macOS apps, using a fresh purge per cold trial."""
import argparse
import gzip
import hashlib
import importlib.util
import json
import math
import os
import platform
import plistlib
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

spec = importlib.util.spec_from_file_location("launch_stages", Path(__file__).with_name("measure-launch-stages.py"))
launch_stages = importlib.util.module_from_spec(spec)
spec.loader.exec_module(launch_stages)

# Only purge runs with administrator rights. The ordinary-user script signals completion
# to the resident timing process. Every launch finishes before the next purge begins.
PURGE_SERIES = """
on run argv
    set folderName to item 1 of argv
    repeat with idx from 1 to ((item 2 of argv) as integer)
        do shell script "/usr/sbin/purge" with administrator privileges
        set outFile to POSIX file (folderName & "/ready-" & idx)
        set output to open for access outFile with write permission
        write "ready" to output
        close access output
        set deadline to (current date) + 90
        repeat
            try
                get info for (POSIX file (folderName & "/done-" & idx))
                exit repeat
            end try
            if (current date) > deadline then error "The timing process did not finish"
            delay 0.05
        end repeat
    end repeat
end run
"""


def identify(app):
    if app.resolve().parent != Path("/Applications"):
        raise ValueError(f"install {app.name} in /Applications before testing")
    with (app / "Contents/Info.plist").open("rb") as stream:
        info = plistlib.load(stream)
    exe = app / "Contents/MacOS" / info["CFBundleExecutable"]
    arches = subprocess.check_output(["/usr/bin/lipo", "-archs", exe], text=True).split()
    if set(arches) != {"arm64", "x86_64"}:
        raise ValueError(f"expected a Universal executable, got {arches}")
    subprocess.run(["/usr/bin/codesign", "--verify", "--strict", "--deep", "--all-architectures", app], check=True)
    for arch in arches:
        details = subprocess.check_output(["/usr/bin/codesign", "-d", "--architecture", arch, "--verbose=4", app],
                                          stderr=subprocess.STDOUT, text=True)
        if "Signature=adhoc" not in details.splitlines():
            raise ValueError(f"missing ad-hoc signature for {arch}")
    return exe, dict(bundle=app.name, bundleId=info["CFBundleIdentifier"], architectures=arches,
                     executableBytes=exe.stat().st_size, sha256=hashlib.sha256(exe.read_bytes()).hexdigest())


def save(path, report):
    packed = gzip.compress((json.dumps(report, indent=2) + "\n").encode(), mtime=0)
    with tempfile.NamedTemporaryFile("wb", dir=path.parent, delete=False) as f:
        f.write(packed)
    os.replace(f.name, path)


def distribution(samples):
    values = sorted(row["launchMs"] for row in samples)
    return dict(n=len(values), medianMs=statistics.median(values), p90Ms=values[math.ceil(0.9 * len(values)) - 1],
                maxMs=values[-1])


def cold_runs(order, run):
    with tempfile.TemporaryDirectory(prefix="netglobe-launch-") as folder:
        root = Path(folder)
        worker = subprocess.Popen(["/usr/bin/osascript", "-e", PURGE_SERIES, folder, str(len(order))],
                                  stdout=subprocess.DEVNULL)
        try:
            for i, label in enumerate(order, 1):
                deadline = time.monotonic() + 300
                while not (root / f"ready-{i}").exists():
                    if worker.poll() is not None:
                        raise RuntimeError(f"purge coordinator exited with {worker.returncode}")
                    if time.monotonic() >= deadline:
                        raise TimeoutError("macOS has not confirmed the cache purge")
                    time.sleep(.01)
                run(label, "cold")
                (root / f"done-{i}").touch()
            if worker.wait(timeout=10):
                raise RuntimeError("purge coordinator did not exit cleanly")
        finally:
            if worker.poll() is None:
                worker.terminate()
                worker.wait(timeout=10)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", type=Path)
    parser.add_argument("output", type=Path, help="new .json.gz checkpoint and final report")
    parser.add_argument("--control", type=Path, help="alternate with a structurally matched control")
    parser.add_argument("--samples", type=int, choices=range(1, 31), default=10)
    args = parser.parse_args()
    if os.geteuid() == 0 or args.output.suffixes[-2:] != [".json", ".gz"]:
        parser.error("use an ordinary account and a .json.gz path")
    apps = {"netglobe": args.app.resolve()}
    if args.control:
        apps["control"] = args.control.resolve()
    executables, builds = {}, {}
    for label, app in apps.items():
        executables[label], builds[label] = identify(app)
    if args.control and builds["netglobe"]["bundleId"] == builds["control"]["bundleId"]:
        parser.error("use a separate application bundle identifier for the control")
    order = []
    for i in range(args.samples):
        order.extend((["control", "netglobe"] if i % 2 == 0 else ["netglobe", "control"])
                     if args.control else ["netglobe"])
    report = dict(hardware=subprocess.check_output(["sysctl", "-n", "machdep.cpu.brand_string"], text=True).strip(),
                  macOS=platform.mac_ver()[0], architecture=platform.machine(), builds=builds,
                  requestedSamples=args.samples, order=order, trials=[], summaries={},
                  coldProcedure="/usr/sbin/purge completed before each spawn",
                  endpoint="first visible CAMetalDrawable.presentedTime",
                  percentileMethod="arithmetic median, nearest-rank p90",
                  arguments=["-capture.preferLocal", "NO", "-onboarding.completed", "YES",
                             "-NGSource", "synthetic:demo", "-ui.menuBar", "YES"])
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with args.output.open("xb"):
        pass
    save(args.output, report)

    def sample(label):
        return launch_stages.measure(apps[label], False, executable=executables[label],
                                     first_frame="first_clear_presented" if label == "control" else "first_globe_presented",
                                     extra_args=("-ui.menuBar", "YES"))

    def record(label, cache):
        result = sample(label)
        report["trials"].append(dict(app=label, cache=cache, **result))
        save(args.output, report)
        print(cache, label, result["launchMs"], flush=True)

    cold_runs(order, record)
    # Prime the app once after the last cold pair. Warm trials are separate ordinary launches.
    report["warmPrimingMs"] = sample("netglobe")["launchMs"]
    for _ in range(args.samples):
        record("netglobe", "warm")
    for cache, label in [("cold", key) for key in apps] + [("warm", "netglobe")]:
        rows = [r for r in report["trials"] if r["cache"] == cache and r["app"] == label]
        report["summaries"][f"{cache}_{label}"] = distribution(rows)
    save(args.output, report)
    print(json.dumps(report["summaries"], indent=2))


if __name__ == "__main__":
    main()
