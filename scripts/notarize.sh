#!/usr/bin/env bash
set -euo pipefail
product=${1:?app or DMG required}
stage=$(mktemp -d "${TMPDIR:-/tmp}/netglobe-notary.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
submission=$product
if [[ "$product" == *.app ]]; then
  submission="$stage/NetGlobe.zip"
  ditto -c -k --sequesterRsrc --keepParent "$product" "$submission"
fi
credentials=(--key "${ASC_KEY_PATH:?}" --key-id "${ASC_API_KEY_ID:?}" --issuer "${ASC_API_ISSUER_ID:?}")
xcrun notarytool submit "$submission" "${credentials[@]}" --wait --timeout 30m --output-format json > "$stage/result.json"
if ! python3 -c 'import json,sys; sys.exit(json.load(open(sys.argv[1]))["status"] != "Accepted")' "$stage/result.json"; then
  request=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["id"])' "$stage/result.json")
  mkdir -p build
  xcrun notarytool log "$request" "${credentials[@]}" build/notarization-log.json
  exit 1
fi
xcrun stapler staple "$product"
xcrun stapler validate "$product"
