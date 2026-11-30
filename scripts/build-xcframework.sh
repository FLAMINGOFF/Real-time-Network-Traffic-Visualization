#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
root=$(pwd)
macos="$root/apps/macos"
framework="$macos/Vendor/NetGlobeCore.xcframework"
export MACOSX_DEPLOYMENT_TARGET=14.0
export NG_BUILD_NUMBER="${NG_BUILD_NUMBER:-${CURRENT_PROJECT_VERSION:-0}}"

case "${CONFIGURATION:-Debug}" in
  Debug)
    arches=("$(uname -m)")
    profile=dev
    profile_dir=debug
    ;;
  Release)
    arches=(arm64 x86_64)
    profile=ffi
    profile_dir=ffi
    ;;
  *)
    echo "Unsupported Xcode configuration: $CONFIGURATION" >&2
    exit 1
    ;;
esac

stage=$(mktemp -d "${TMPDIR:-/tmp}/netglobe-xcf.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/Headers" "$macos/Config" "$macos/Vendor"
target_dir=$(cargo metadata --locked --no-deps --format-version 1 |
  python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')

libraries=()
for arch in "${arches[@]}"; do
  case "$arch" in
    arm64) triple=aarch64-apple-darwin ;;
    x86_64) triple=x86_64-apple-darwin ;;
    *) echo "Unsupported macOS architecture: $arch" >&2; exit 1 ;;
  esac

  products="$target_dir/$triple/$profile_dir"
  flags="$products/netglobe-native-libs.txt"
  mkdir -p "$products"
  # Keep the link flags with Cargo's artifacts so an up-to-date build can reuse them.
  cargo rustc -p ng-ffi --lib --locked --profile "$profile" --target "$triple" -- \
    --print "native-static-libs=$flags"
  libraries+=("$products/libnetglobe_core.a")
  link_flags=$(cat "$flags")
  printf 'OTHER_LDFLAGS[arch=%s] = $(inherited) %s\n' "$arch" "$link_flags" \
    >> "$stage/RustLink.xcconfig"
done

archive="$stage/libnetglobe_core.a"
if [[ ${#libraries[@]} -eq 1 ]]; then
  archive="${libraries[0]}"
else
  xcrun lipo -create "${libraries[@]}" -output "$archive"
fi

cbindgen --config crates/ng-ffi/cbindgen.toml --crate ng-ffi \
  --output "$stage/Headers/NetGlobeCore.h"
diff -u crates/ng-ffi/include/NetGlobeCore.h "$stage/Headers/NetGlobeCore.h"
cat > "$stage/Headers/module.modulemap" <<'MODULE'
module NetGlobeCore {
    header "NetGlobeCore.h"
    export *
}
MODULE

slice=$(IFS=_; echo "macos-${arches[*]}")
if [[ ! -f "$framework/Info.plist" ]] || \
   ! cmp -s "$archive" "$framework/$slice/libnetglobe_core.a" || \
   ! diff -qr "$stage/Headers" "$framework/$slice/Headers" >/dev/null; then
  xcodebuild -create-xcframework -library "$archive" -headers "$stage/Headers" \
    -output "$stage/NetGlobeCore.xcframework"
  mkdir -p "$framework"
  rsync -rt --checksum --delete --delay-updates "$stage/NetGlobeCore.xcframework/" "$framework/"
fi

if ! cmp -s "$stage/RustLink.xcconfig" "$macos/Config/RustLink.xcconfig"; then
  cp "$stage/RustLink.xcconfig" "$macos/Config/RustLink.xcconfig"
fi
