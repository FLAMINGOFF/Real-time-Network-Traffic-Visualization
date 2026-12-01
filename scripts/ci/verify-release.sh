#!/usr/bin/env bash
# Launch only the extracted archive, run the matching CLI slice, and clean up the isolated settings.
set -euo pipefail
cd "$(dirname "$0")/../.."
version=${1:?version}
dist=${2:?downloaded distribution directory}
arch=${3:-$(uname -m)}
case "$arch" in arm64|x86_64) ;; *) exit 2 ;; esac
(cd "$dist" && shasum -a 256 -c SHA256SUMS.txt)
stage=$(mktemp -d "${TMPDIR:-/tmp}/netglobe-release-smoke.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
ditto -x -k "$dist/NetGlobe-$version-macOS-universal.zip" "$stage"
tar -xzf "$dist/netglobe-cli-$version-macos-universal.tar.gz" -C "$stage"
cli="$stage/netglobe-cli-$version/netglobe"
[[ "$(/usr/bin/arch "-$arch" "$cli" --version)" == "netglobe $version" ]]
/usr/bin/arch "-$arch" "$cli" replay --json fixtures/pcap/synthetic-terminal-http.pcap |
  python3 -c 'import json,sys; flow=json.load(sys.stdin); sys.exit((flow["host"], flow["app"]) != ("fixture.example", "curl"))'
mkdir -p "$stage/home"
xcrun swiftc -parse-as-library -swift-version 6 -module-cache-path "$stage/modules" \
  scripts/ci/release-window.swift -o "$stage/smoke"
"$stage/smoke" "$stage/NetGlobe.app" "$stage/home" "$arch"
