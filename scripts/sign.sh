#!/usr/bin/env bash
set -euo pipefail
mode=${1:?use --sign or --verify}
app=${2:?app path required}
label=io.github.flamingoff.netglobe
helper="$app/Contents/MacOS/netglobe-helper"
plist="$app/Contents/Library/LaunchDaemons/$label.helper.plist"
[[ -x "$helper" && -x "$app/Contents/MacOS/NetGlobe" && -f "$plist" ]]
case "$mode" in
  --sign)
    codesign --force --timestamp=none --options runtime --identifier "$label.helper" --sign - "$helper"
    codesign --force --timestamp=none --options runtime --identifier "$label" \
      --entitlements apps/macos/Config/NetGlobe.entitlements --sign - "$app"
    ;;
  --verify) ;;
  *) echo "Expected --sign or --verify" >&2; exit 2 ;;
esac
codesign --verify --strict --deep --all-architectures "$app"
plutil -lint "$plist"
cmp "$plist" "apps/macos/LaunchDaemons/$label.helper.plist"
for item in "$helper" "$app"; do
  identifier=$label
  executable="$app/Contents/MacOS/NetGlobe"
  if [[ "$item" == "$helper" ]]; then identifier="$label.helper"; executable="$helper"; fi
  xcrun lipo "$executable" -verify_arch arm64 x86_64
  for arch in arm64 x86_64; do
    details=$(codesign -d --architecture "$arch" --verbose=4 "$item" 2>&1)
    grep -Fx "Identifier=$identifier" <<< "$details" >/dev/null
    grep -Fx 'Signature=adhoc' <<< "$details" >/dev/null
    grep -E 'flags=.*runtime' <<< "$details" >/dev/null
    codesign -d --architecture "$arch" --entitlements - --xml "$item" 2>/dev/null |
      python3 -c 'import plistlib,sys; data=sys.stdin.buffer.read(); sys.exit(bool(data and plistlib.loads(data) != {}))'
  done
done
