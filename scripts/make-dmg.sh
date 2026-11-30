#!/usr/bin/env bash
set -euo pipefail
app=${1:?stapled app required}
dmg=${2:?output path required}
xcrun stapler validate "$app"
stage=$(mktemp -d "${TMPDIR:-/tmp}/netglobe-dmg.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
ditto "$app" "$stage/NetGlobe.app"
ln -s /Applications "$stage/Applications"
assets=$(cd "$(dirname "$0")/../packaging/dmg" && pwd)
ditto "$assets/.background" "$stage/.background"
install -m 0644 "$assets/DS_Store" "$stage/.DS_Store"
hdiutil create -fs HFS+ -volname NetGlobe -srcfolder "$stage" -format ULFO -ov "$dmg"
codesign --timestamp --sign "${SIGN_IDENTITY:?}" "$dmg"
