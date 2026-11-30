#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
exec "${PYTHON:-python3}" - <<'PY'
from pathlib import Path
import re
import sys

allowed = {
    Path("apps/macos/NetGlobe/Geo/GeoDownloader.swift"),
    Path("apps/macos/NetGlobe/Trackers/TrackerSubscriptionUpdater.swift"),
}
failed = False
for path in Path("apps/macos").rglob("*.swift"):
    if path in allowed:
        continue
    for line_number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if re.search(r"\b(?:NS)?URLSession\b", line):
            print(f"{path}:{line_number}: unexpected network client", file=sys.stderr)
            failed = True
sys.exit(failed)
PY
