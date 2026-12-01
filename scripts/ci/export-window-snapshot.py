"""Export the named window screenshot from the synthetic-session UI test."""
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile

bundle, output = map(Path, sys.argv[1:])
test_id = "LaunchTests/testSyntheticSessionOpensGlobeConnectionsAndAlerts()"
with tempfile.TemporaryDirectory() as directory:
    exported = Path(directory)
    subprocess.run([
        "xcrun", "xcresulttool", "export", "attachments",
        "--path", str(bundle), "--test-id", test_id, "--output-path", directory,
    ], check=True)
    manifest = json.loads((exported / "manifest.json").read_text())
    # Xcode can append a repetition number and UUID to the explicit attachment name.
    names = [
        attachment["exportedFileName"]
        for test in manifest if test["testIdentifier"] == test_id
        for attachment in test["attachments"]
        if re.fullmatch(r"netglobe-reference-window(?:_\d+_[0-9a-fA-F-]{36})?\.png",
                        attachment["suggestedHumanReadableName"])
    ]
    if len(names) != 1 or Path(names[0]).name != names[0]:
        raise SystemExit(f"Expected exactly one named window screenshot from {test_id}, got {names}")
    png = (exported / names[0]).read_bytes()
    if not png.startswith(b"\x89PNG\r\n\x1a\n") or png[12:16] != b"IHDR":
        raise SystemExit("Window screenshot is not a PNG image")
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_bytes(png)
