#!/usr/bin/env bash
set -euo pipefail
mode=${1:?use --sign or --verify}; app=${2:?app path required}
team=${NG_TEAM_ID:?Developer ID team required}
[[ "$team" =~ ^[A-Z0-9]{10}$ ]] || { echo "Invalid Apple team identifier" >&2; exit 1; }
helper="$app/Contents/MacOS/netglobe-helper"
label=io.github.flamingoff.netglobe
plist="$app/Contents/Library/LaunchDaemons/$label.helper.plist"
[[ -f "$helper" && -f "$plist" && -f "$app/Contents/MacOS/NetGlobe" ]]
if [[ "$mode" == --sign ]]; then
  id=${SIGN_IDENTITY:?Developer ID Application identity required}
  codesign --force --timestamp --options runtime --identifier "$label.helper" --sign "$id" "$helper"
  codesign --force --timestamp --options runtime --entitlements apps/macos/Config/NetGlobe.entitlements --sign "$id" "$app"
elif [[ "$mode" != --verify ]]; then exit 1; fi
codesign --verify --strict --deep --verbose=2 "$app"
for item in "$helper" "$app"; do
  identifier=$label
  [[ "$item" != "$helper" ]] || identifier=$label.helper
  codesign --verify --strict -R="anchor apple generic and identifier \"$identifier\" and certificate leaf[subject.OU] = \"$team\"" "$item"
  codesign -dvv "$item" 2>&1 | grep 'flags=.*runtime' >/dev/null
  # An unsigned entitlements blob is absent. A signed one must be an empty dictionary.
  codesign -d --entitlements - "$item" 2>/dev/null | python3 -c 'import plistlib,sys; b=sys.stdin.buffer.read(); sys.exit(1 if b and plistlib.loads(b) != {} else 0)'
done
xcrun lipo "$helper" -verify_arch arm64 x86_64
xcrun lipo "$app/Contents/MacOS/NetGlobe" -verify_arch arm64 x86_64
plutil -lint "$plist"
cmp "$plist" "apps/macos/LaunchDaemons/$label.helper.plist"
