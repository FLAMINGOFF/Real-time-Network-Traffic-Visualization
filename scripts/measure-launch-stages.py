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


def measure(app, purge):
    if purge:
        subprocess.run(["/usr/bin/osascript", "-e",
                        'do shell script "/usr/sbin/purge" with administrator privileges'],
                       check=True, timeout=65)
    with tempfile.TemporaryFile(mode="w+b") as log:
        env = dict(os.environ, NETGLOBE_MEASURE_LAUNCH="1")
        start = time.time()
        proc = subprocess.Popen([app / "Contents/MacOS/NetGlobe", "-capture.preferLocal", "NO",
                                 "-onboarding.completed", "YES", "-NGSource", "synthetic:demo"],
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
    return dict(spawnUnix=start, firstDrawableUnix=shown, launchMs=round((shown-start)*1000, 3),
                events=events)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", type=Path)
    parser.add_argument("--purge-cache", action="store_true")
    parser.add_argument("--samples", type=int, choices=range(1, 21), default=3)
    args = parser.parse_args()
    app = args.app.resolve()
    if args.purge_cache and app.parent != Path("/Applications"):
        parser.error("install the measured bundle in /Applications for a cache-purged trial")
    binary = app / "Contents/MacOS/NetGlobe"
    digest = hashlib.sha256(binary.read_bytes()).hexdigest()
    print(json.dumps(dict(macOS=platform.mac_ver()[0], architecture=platform.machine(),
                          bundle=app.name, executableSHA256=digest, diskCachePurged=args.purge_cache,
                          samples=[measure(app, args.purge_cache) for _ in range(args.samples)]), indent=2))


if __name__ == "__main__":
    main()
