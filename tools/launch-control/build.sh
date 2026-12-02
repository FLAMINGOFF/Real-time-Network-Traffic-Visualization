#!/usr/bin/env bash
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
out="$root/build/launch-control"
app="$out/NetGlobeLaunchControl.app"
binary="$app/Contents/MacOS/NetGlobeLaunchControl"
sdk=$(xcrun --sdk macosx --show-sdk-path)
deployment=$(/usr/libexec/PlistBuddy -c 'Print :LSMinimumSystemVersion' "$here/Info.plist")

mkdir -p "$out/objects" "$app/Contents/MacOS"
cp "$here/Info.plist" "$app/Contents/Info.plist"
for arch in arm64 x86_64; do
  xcrun swiftc -parse-as-library -O -whole-module-optimization -swift-version 6 \
    -strict-concurrency=complete -sdk "$sdk" -target "$arch-apple-macos$deployment" \
    "$root/apps/macos/NetGlobe/Render/LaunchStage.swift" "$here/LaunchControl.swift" \
    -o "$out/objects/$arch"
done
xcrun lipo -create "$out/objects/arm64" "$out/objects/x86_64" -output "$binary"
/usr/bin/strip -D "$binary"
codesign --force --timestamp=none --options runtime --sign - \
  --entitlements "$root/apps/macos/Config/NetGlobe.entitlements" "$app"
codesign --verify --strict --all-architectures "$app"
xcrun lipo "$binary" -verify_arch arm64 x86_64
echo "$app"
