#!/usr/bin/env python3
"""Exercise a private SQLite store and the production diagnostics exporter on a Metal-free macOS host."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import shlex
import shutil
import subprocess
import tempfile
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[2]
SCRIPTS = Path(__file__).resolve().parent
MARKERS = ("203.0.113.9", "2001:db8::cafe", "fixture.example", "canary-interface",
           "FAKE-NETGLOBE-CREDENTIAL-7BC924")
SETTINGS = {"retentionDays", "recordHostnames", "showLan", "loopbackCapture", "mergeProxyTraffic", "sensitivity"}


def digest(data):
    return hashlib.sha256(data).hexdigest()


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def capture(*cmd):
    return subprocess.check_output(cmd, cwd=ROOT, text=True).strip()


def build_store(work):
    package = work / "driver"
    (package / "src").mkdir(parents=True)
    dependencies = (ROOT / "Cargo.toml").read_text().split("[workspace.dependencies]", 1)[1].split("\n[", 1)[0]
    lines = [line for line in dependencies.splitlines() if line.startswith(("serde_json =", "rusqlite ="))]
    require(len(lines) == 2, "Missing project dependency settings")
    (package / "Cargo.toml").write_text(
        '[package]\nname="netglobe-privacy-acceptance"\nversion="0.0.0"\nedition="2024"\n[workspace]\n'
        '[dependencies]\nng-engine = { path = ' + json.dumps(str(ROOT / "crates/ng-engine"), ensure_ascii=False)
        + ' }\n' + "\n".join(lines) + "\n")
    shutil.copyfile(ROOT / "Cargo.lock", package / "Cargo.lock")
    shutil.copyfile(SCRIPTS / "privacy-store.rs", package / "src/main.rs")
    fixture = ROOT / "fixtures/pcap/synthetic-terminal-http.pcap"
    subprocess.run(["cargo", "run", "--quiet", "--offline", "--manifest-path", package / "Cargo.toml",
                    "--", work, fixture], cwd=ROOT, check=True)
    return digest(fixture.read_bytes())


def build_archive(work, framework, link_config):
    app = ROOT / "apps/macos/NetGlobe"
    diagnostics = app / "Views/Diagnostics.swift"
    # Build the production exporter without starting Workspace, which opens the user's app store.
    source = diagnostics.read_text()
    marker = "struct DiagnosticsView: View {"
    require(source.count(marker) == 1, "Cannot isolate the production exporter")
    exporter = work / "DiagnosticArchive.swift"
    exporter.write_text(source.split(marker)[0])
    host = platform.machine()
    libraries = plistlib.loads((framework / "Info.plist").read_bytes())["AvailableLibraries"]
    entry = next(i for i in libraries if host in i["SupportedArchitectures"] and i["SupportedPlatform"] == "macos")
    slice_dir = framework / entry["LibraryIdentifier"]
    static = slice_dir / entry["LibraryPath"]
    prefix = f"OTHER_LDFLAGS[arch={host}] = $(inherited)"
    flags = next(line[len(prefix):] for line in link_config.read_text().splitlines() if line.startswith(prefix))
    engine_sources = [app / "Engine" / name for name in ("TrafficModels.swift", "EngineClient.swift",
                                                        "EngineLogging.swift", "TerminalCapture.swift")]
    probe = work / "archive-probe"
    subprocess.run(["xcrun", "swiftc", "-O", "-swift-version", "6", "-module-cache-path", work / "modules",
                    "-I", slice_dir / entry["HeadersPath"], *engine_sources, exporter,
                    SCRIPTS / "PrivacyArchiveProbe.swift", static, *shlex.split(flags), "-o", probe], check=True)
    subprocess.run([probe, work], check=True)
    return {"swiftExporterSourceSHA256": digest(diagnostics.read_bytes()), "staticEngineSHA256": digest(static.read_bytes())}


def inspect_archive(work):
    archive = work / "diagnostics.zip"
    with ZipFile(archive) as stream:
        require(sorted(stream.namelist()) == ["engine.log", "settings.json", "stats.json", "versions.json"],
                "Unexpected diagnostic ZIP member list")
        require(stream.testzip() is None, "ZIP CRC mismatch")
        entries = {name: stream.read(name) for name in stream.namelist()}
        names_and_contents = b"\n".join([*entries.values(), *(name.encode() for name in entries)])
    for marker in MARKERS:
        require(marker.encode().lower() not in names_and_contents.lower(), "A planted canary escaped into the archive")
    settings = json.loads(entries["settings.json"])
    require(set(settings) == SETTINGS, "The safe settings allowlist changed")
    source = json.loads((work / "stats.json").read_bytes())
    stats = json.loads(entries["stats.json"])
    require(stats["packets"] == source["packets"] > 0, "Missing source-packet positive control")
    versions = json.loads(entries["versions.json"])
    require(set(versions) == {"app", "abi", "os"}, "Unexpected version metadata")
    events = entries["engine.log"].decode().splitlines()
    require(bool(events) and all(re.fullmatch(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ engine\.open", event)
                                  for event in events), "The allowed event did not survive, or unexpected log data escaped")
    return {"sourcePositiveControls": json.loads((work / "source-log.json").read_bytes()),
            "exportedSettingsKeys": sorted(settings), "analyzedMarkers": list(MARKERS),
            "exportedCanaryMatches": 0, "exportedAllowedEventCount": len(events),
            "members": {name: {"bytes": len(data), "sha256": digest(data)} for name, data in entries.items()},
            "sha256": digest(archive.read_bytes())}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new directory for verified aggregate results and the synthetic ZIP")
    parser.add_argument("--framework", type=Path, default=ROOT / "apps/macos/Vendor/NetGlobeCore.xcframework")
    parser.add_argument("--link-config", type=Path, default=ROOT / "apps/macos/Config/RustLink.xcconfig")
    args = parser.parse_args()
    if args.output.exists():
        parser.error("Output already exists")
    if not args.framework.is_dir() or not args.link_config.is_file():
        parser.error("Run make xcframework first, or supply its framework and generated linker configuration")
    if platform.system() != "Darwin" or os.getuid() == 0:
        parser.error("Run on macOS as an ordinary user")
    with tempfile.TemporaryDirectory(prefix="netglobe-private-acceptance-") as temp:
        work = Path(temp)
        fixture_digest = build_store(work)
        source = build_archive(work, args.framework.resolve(), args.link_config.resolve())
        report = {"sourceCommit": capture("git", "rev-parse", "HEAD"),
                  "hardware": capture("sysctl", "-n", "machdep.cpu.brand_string"),
                  "macOS": platform.mac_ver()[0], "architecture": platform.machine(),
                  "xcode": capture("xcodebuild", "-version").splitlines(), "fixtureSHA256": fixture_digest,
                  **source, "store": json.loads((work / "store-evidence.json").read_bytes()),
                  "archive": inspect_archive(work)}
        args.output.mkdir(parents=True, exist_ok=False)
        (args.output / "results.json").write_text(json.dumps(report, sort_keys=True, indent=2) + "\n")
        shutil.copyfile(work / "diagnostics.zip", args.output / "synthetic-diagnostics.zip")


if __name__ == "__main__":
    main()
