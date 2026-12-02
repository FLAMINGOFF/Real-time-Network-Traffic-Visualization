#!/usr/bin/env python3
"""Trace a native release candidate through its first presented globe and initial engine work."""
import argparse
import hashlib
import json
import os
import platform
import subprocess
import tempfile
import time
from pathlib import Path


def measure(app, purge, *, executable=None, first_frame="first_globe_presented", extra_args=()):
    if purge:
        subprocess.run(["/usr/bin/osascript", "-e",
                        'do shell script "/usr/sbin/purge" with administrator privileges'],
                       check=True, timeout=180, stdout=subprocess.DEVNULL)
    binary = executable or app / "Contents/MacOS/NetGlobe"
    with tempfile.TemporaryFile(mode="w+b") as log:
        env = dict(os.environ, NETGLOBE_MEASURE_LAUNCH="1")
        start = time.time()
        proc = subprocess.Popen([binary, "-capture.preferLocal", "NO",
                                 "-onboarding.completed", "YES", "-NGSource", "synthetic:demo", *extra_args],
                                stdout=log, stderr=subprocess.DEVNULL, env=env)
        try:
            deadline = time.monotonic() + 30
            size = 0
            while time.monotonic() < deadline:
                if proc.poll() is not None:
                    raise RuntimeError(f"app exited with code {proc.returncode}")
                size = os.fstat(log.fileno()).st_size
                if b"NETGLOBE_FIRST_PRESENTED " in os.pread(log.fileno(), size, 0):
                    break
                time.sleep(.02)
            else:
                raise RuntimeError("timed out waiting for a physically presented globe")
            # Include deferred resource loads without changing the first drawable timestamp.
            time.sleep(1.5)
            rows = os.pread(log.fileno(), os.fstat(log.fileno()).st_size, 0).decode().splitlines()
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
    events = []
    for row in rows:
        if row.startswith("NETGLOBE_LAUNCH_STAGE "):
            _, stage, edge, unix, span = row.split()
            events.append(dict(stage=stage, edge=edge, unix=float(unix), id=span,
                               elapsedMs=round((float(unix) - start) * 1000, 3)))
    shown = min(float(line.split()[1]) for line in rows if line.startswith("NETGLOBE_FIRST_PRESENTED "))
    points = {event["stage"]: event["unix"] for event in events if event["edge"] == "point"}
    required = {"swift_main", "first_window_attached", "first_window_visible", first_frame}
    missing = required.difference(points)
    if missing:
        raise RuntimeError(f"missing instrumented launch phases: {sorted(missing)}")
    if not start <= points["swift_main"] <= points["first_window_visible"] <= shown:
        raise RuntimeError("the drawable timestamp precedes process entry or window visibility")
    if points[first_frame] > shown + 0.001:
        raise RuntimeError("launch marker precedes the first rendered frame")
    return dict(spawnUnix=start, firstDrawableUnix=shown, launchMs=round((shown-start)*1000, 3),
                events=events)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", type=Path)
    parser.add_argument("--purge-cache", action="store_true")
    parser.add_argument("--output", type=Path, help="save each completed sample to a new report")
    parser.add_argument("--samples", type=int, choices=range(1, 21), default=3)
    args = parser.parse_args()
    app = args.app.resolve()
    if args.purge_cache and app.parent != Path("/Applications"):
        parser.error("install the measured bundle in /Applications for a cache-purged trial")
    binary = app / "Contents/MacOS/NetGlobe"
    digest = hashlib.sha256(binary.read_bytes()).hexdigest()
    report = dict(macOS=platform.mac_ver()[0], architecture=platform.machine(),
                  bundle=app.name, executableSHA256=digest, diskCachePurged=args.purge_cache,
                  requestedSamples=args.samples, samples=[])
    if args.output:
        with args.output.open("x") as dest:
            json.dump(report, dest, indent=2)
    for _ in range(args.samples):
        report["samples"].append(measure(app, args.purge_cache))
        if args.output:
            with tempfile.NamedTemporaryFile("w", dir=args.output.parent, delete=False) as dest:
                json.dump(report, dest, indent=2)
                dest.write("\n")
            os.replace(dest.name, args.output)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
