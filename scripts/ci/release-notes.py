"""Write the release notes from the reviewed changelog entry and built artifacts."""
import re
import sys
from pathlib import Path

version = sys.argv[1]
changelog = Path("CHANGELOG.md").read_text(encoding="utf-8")
match = re.search(rf"(?ms)^## \[{re.escape(version)}\][^\n]*\n(.*?)(?=^## |\Z)", changelog)
if not match or not match[1].strip():
    raise SystemExit("Missing versioned changelog entry")
dist = Path("build/dist")
hashes = [f.read_text().strip() for f in sorted(dist.glob("*.sha256"))]
hashes.append(Path("build/dbip.sha256").read_text().strip())
notes = f"NetGlobe {version} requires macOS 14 or newer on Apple Silicon or Intel.\n\n{match[1].strip()}\n"
notes += "\n```sh\nbrew install --cask flamingoff/tap/netglobe\nbrew install flamingoff/tap/netglobe-cli\n```\n"
notes += "\nSHA-256\n\n```text\n" + "\n".join(hashes) + "\n```\n"
(dist / "notes.md").write_text(notes, encoding="utf-8")
