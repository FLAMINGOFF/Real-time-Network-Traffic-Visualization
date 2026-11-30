#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
config=${CONFIGURATION:-Debug}
export MACOSX_DEPLOYMENT_TARGET=14.0
export NG_BUILD_NUMBER=${NG_BUILD_NUMBER:-${CURRENT_PROJECT_VERSION:-0}}
case "$config" in
  Debug) triples=("$(uname -m)"); profile=debug ;;
  Release) triples=(arm64 x86_64); profile=release ;;
  *) echo "Unsupported configuration: $config" >&2; exit 1 ;;
esac
target_dir=$(cargo metadata --no-deps --locked --format-version=1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
destination="build/helper/$config"
mkdir -p "$destination"
bins=()
for arch in "${triples[@]}"; do
  case "$arch" in arm64) triple=aarch64-apple-darwin ;; x86_64) triple=x86_64-apple-darwin ;; *) exit 1 ;; esac
  if [[ "$profile" == release ]]; then
    cargo build --locked -p ng-helper --target "$triple" --release
  else
    cargo build --locked -p ng-helper --target "$triple"
  fi
  bins+=("$target_dir/$triple/$profile/netglobe-helper")
done
temp=$(mktemp "$destination/helper.XXXXXXXX")
trap 'rm -f "$temp"' EXIT
if [[ ${#bins[@]} -eq 1 ]]; then cp "${bins[0]}" "$temp"; else xcrun lipo -create "${bins[@]}" -output "$temp"; fi
chmod 755 "$temp"
if ! cmp -s "$temp" "$destination/netglobe-helper"; then mv -f "$temp" "$destination/netglobe-helper"; fi
