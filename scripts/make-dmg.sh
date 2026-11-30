#!/usr/bin/env bash
set -euo pipefail
app=${1:?stapled app required}
dmg=${2:?output path required}
xcrun stapler validate "$app"
stage=$(mktemp -d "${TMPDIR:-/tmp}/netglobe-dmg.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
ditto "$app" "$stage/NetGlobe.app"
ln -s /Applications "$stage/Applications"
hdiutil create -volname NetGlobe -srcfolder "$stage" -format ULFO -ov "$dmg"
codesign --timestamp --sign "${SIGN_IDENTITY:?}" "$dmg"
