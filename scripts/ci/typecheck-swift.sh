#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
stage=$(mktemp -d "${TMPDIR:-/tmp}/netglobe-swift-check.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
cp crates/ng-ffi/include/NetGlobeCore.h "$stage"
printf '%s\n' 'module NetGlobeCore { header "NetGlobeCore.h" export * }' > "$stage/module.modulemap"
sources=()
while IFS= read -r -d '' source; do sources+=("$source"); done < <(find apps/macos/NetGlobe -name '*.swift' -print0)
xcrun --sdk macosx swiftc -typecheck -parse-as-library -module-name NetGlobe \
  -swift-version 6 -strict-concurrency=complete -D DEBUG -I "$stage" \
  -target "$(uname -m)-apple-macos14.0" "${sources[@]}"
