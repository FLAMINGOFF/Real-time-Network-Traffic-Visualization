#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
export CONFIGURATION=Release MACOSX_DEPLOYMENT_TARGET=14.0
unset NG_TEAM_ID
export NG_BUILD_NUMBER=${NG_BUILD_NUMBER:-0}
export CARGO_PROFILE_RELEASE_DEBUG=0 CARGO_PROFILE_FFI_DEBUG=0
version=$(cargo metadata --locked --no-deps --format-version=1 |
  python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="ng-ffi"))')
[[ "$version" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]
[[ "${VERSION:-$version}" == "$version" && "$NG_BUILD_NUMBER" =~ ^[0-9]+$ ]]
grep -Eq "^[[:space:]]*MARKETING_VERSION: ['\"]?${version//./\\.}['\"]?$" apps/macos/project.yml

# Use the same source paths and Cargo products for Xcode's Rust build phase and CLI.
export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }--remap-path-prefix=$HOME=/build --remap-path-prefix=$PWD=/src/netglobe"
export CFLAGS="${CFLAGS:+$CFLAGS }-ffile-prefix-map=$PWD=/src/netglobe"
export CXXFLAGS="${CXXFLAGS:+$CXXFLAGS }-ffile-prefix-map=$PWD=/src/netglobe"
mkdir -p build/dist
stage=$(mktemp -d "$PWD/build/release.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
cargo_dir=$(cargo metadata --locked --no-deps --format-version=1 |
  python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
make dbip project
# Xcode does not automatically forward every custom Cargo environment setting.
toolchain_settings=()
if [[ -n "${RUSTUP_HOME:-}" ]]; then toolchain_settings+=("RUSTUP_HOME=$RUSTUP_HOME"); fi
if [[ -n "${CARGO_HOME:-}" ]]; then toolchain_settings+=("CARGO_HOME=$CARGO_HOME"); fi
xcodebuild -project apps/macos/NetGlobe.xcodeproj -scheme NetGlobe -configuration Release \
  -destination 'generic/platform=macOS' -derivedDataPath build/ReleaseDerivedData \
  -archivePath "$stage/NetGlobe.xcarchive" CURRENT_PROJECT_VERSION="$NG_BUILD_NUMBER" \
  CARGO_PROFILE_RELEASE_DEBUG=0 CARGO_PROFILE_FFI_DEBUG=0 ${toolchain_settings[@]+"${toolchain_settings[@]}"} \
  NG_BUILD_NUMBER="$NG_BUILD_NUMBER" CARGO_TARGET_DIR="$cargo_dir" "PATH=$PATH" \
  "RUSTFLAGS=$RUSTFLAGS" "CFLAGS=$CFLAGS" "CXXFLAGS=$CXXFLAGS" CODE_SIGNING_ALLOWED=NO \
  MTL_ENABLE_DEBUG_INFO=NO "OTHER_SWIFT_FLAGS=\$(inherited) -file-prefix-map $PWD=/src/netglobe -debug-prefix-map $PWD=/src/netglobe" archive
for target in aarch64-apple-darwin x86_64-apple-darwin; do
  cargo build --locked --release --target "$target" -p ng-cli
done
xcrun lipo -create "$cargo_dir"/{aarch64,x86_64}-apple-darwin/release/netglobe -output "$stage/netglobe"
python3 scripts/release-licenses.py "$stage/licenses"
python3 scripts/package-release.py "$version" "$stage/NetGlobe.xcarchive/Products/Applications/NetGlobe.app" \
  "$stage/netglobe" "$stage/licenses" "$stage/dist"
python3 scripts/ci/release-notes.py "$version" "$stage/dist/notes.md"
mv -f "$stage/dist/"* build/dist/
