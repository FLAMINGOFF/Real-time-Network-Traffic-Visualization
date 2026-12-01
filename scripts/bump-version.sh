#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
exec "${PYTHON:-python3}" - "$@" <<'PY'
from datetime import date
from pathlib import Path
import re
import subprocess
import sys

part = r"(?:0|[1-9][0-9]*)"
if len(sys.argv) != 2 or not re.fullmatch(rf"{part}\.{part}\.{part}", sys.argv[1]):
    sys.exit("Usage: scripts/bump-version.sh X.Y.Z")
version = sys.argv[1]
manifest = Path("Cargo.toml")
project = Path("apps/macos/project.yml")
changelog = Path("CHANGELOG.md")
lock = Path("Cargo.lock")
fuzz_lock = Path("fuzz/Cargo.lock")
original = {p: p.read_bytes() for p in (manifest, project, changelog, lock, fuzz_lock)}

def read(path):
    return original[path].decode("utf-8")

cargo = read(manifest)
section = re.search(r"(?ms)^\[workspace\.package\][^\n]*\n(?P<body>.*?)(?=^\[|\Z)", cargo)
if not section:
    sys.exit("Cargo.toml is missing [workspace.package]")
versions = list(re.finditer(r'(?m)^version\s*=\s*"([^"]+)"', section["body"]))
if len(versions) != 1:
    sys.exit("Expected one workspace version")
old = versions[0][1]
fields = list(re.finditer(r'(?m)^\s*MARKETING_VERSION:\s*["\']?([0-9.]+)["\']?\s*$', read(project)))
if len(fields) != 1 or fields[0][1] != old:
    sys.exit("Xcode and workspace versions do not agree")
if tuple(map(int, version.split("."))) <= tuple(map(int, old.split("."))):
    sys.exit(f"Version must be newer than {old}")
notes = read(changelog)
if notes.splitlines().count("## [Unreleased]") != 1 or re.search(rf"(?m)^## \[{re.escape(version)}\]", notes):
    sys.exit("Expected one Unreleased section and a new release version")

def replace_span(text, start, end):
    return text[:start] + version + text[end:]

start, end = versions[0].span(1)
updated = {
    manifest: replace_span(cargo, section.start("body") + start, section.start("body") + end),
    project: replace_span(read(project), *fields[0].span(1)),
    changelog: notes.replace("## [Unreleased]", f"## [Unreleased]\n\n## [{version}] - {date.today().isoformat()}", 1),
}
try:
    for path, content in updated.items():
        path.write_bytes(content.encode("utf-8"))
    # Refresh only the changed path packages, preserving all pinned registry versions.
    for workspace in (manifest, Path("fuzz/Cargo.toml")):
        subprocess.run(["cargo", "metadata", "--offline", "--format-version=1", "--manifest-path", workspace],
                       stdout=subprocess.DEVNULL, check=True)
except BaseException:
    for path, content in original.items():
        path.write_bytes(content)
    raise
print(f"Updated NetGlobe from {old} to {version}")
PY
