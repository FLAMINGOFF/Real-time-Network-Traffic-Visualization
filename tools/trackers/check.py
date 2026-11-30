"""Validate the format and provenance of the project-maintained offline rules."""
import re
from pathlib import Path
from urllib.parse import urlsplit

source = Path(__file__).resolve().parents[2] / "crates/ng-intel/data/trackers-builtin.txt"
categories = {"advertising", "analytics", "social", "fingerprinting", "telemetry"}
domains = []
for line_number, line in enumerate(source.read_text(encoding="utf-8").splitlines(), 1):
    if line.startswith("#") or not line:
        continue
    entry = re.fullmatch(r"([a-z0-9.-]+) # ([a-z]+) \| (https://\S+)", line)
    if entry is None:
        raise SystemExit(f"Invalid syntax at line {line_number}")
    domain, category, url = entry.groups()
    parts = urlsplit(url)
    if category not in categories or not parts.hostname or parts.username or parts.password:
        raise SystemExit(f"Invalid category or evidence URL at line {line_number}")
    domains.append(domain)
if domains != sorted(set(domains)):
    raise SystemExit("Expected sorted unique domains")
print(f"{len(domains)} project-maintained tracker rules")
