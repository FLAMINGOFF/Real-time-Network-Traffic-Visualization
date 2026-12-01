"""Render reviewed changes and bilingual installation notes for a GitHub Release."""
import os
from pathlib import Path
import re
import sys

version, destination = sys.argv[1:]
changelog = Path("CHANGELOG.md").read_text()
section = re.search(rf"(?ms)^## \[{re.escape(version)}\][^\n]*\n(.*?)(?=^## |\Z)", changelog)
if not section and os.environ.get("GITHUB_REF_TYPE") != "tag":
    section = re.search(r"(?ms)^## \[Unreleased\][^\n]*\n(.*?)(?=^## |\Z)", changelog)
if not section or not section[1].strip():
    sys.exit(f"Provide a changelog entry for {version} before publishing.")
template = Path("packaging/release-notes.md").read_text()
Path(destination).write_text(template.replace("{version}", version) + "\n## Changes\n\n" + section[1].strip() + "\n")
