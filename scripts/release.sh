#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
version=${VERSION:?release version required}
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || exit 1
: "${SIGN_IDENTITY:?}" "${ASC_KEY_PATH:?}" "${ASC_API_KEY_ID:?}" "${ASC_API_ISSUER_ID:?}" "${NG_TEAM_ID:?}"
[[ -z "$(git status --porcelain)" ]] || { echo "Release requires a clean checkout" >&2; exit 1; }
cargo metadata --locked --no-deps --format-version 1 | python3 -c 'import sys,json; v=sys.argv[1]; p=next(x for x in json.load(sys.stdin)["packages"] if x["name"]=="ng-ffi"); sys.exit(v!=p["version"])' "$version"
grep -Eq "^[[:space:]]*MARKETING_VERSION: ['\"]?${version//./\\.}['\"]?$" apps/macos/project.yml
export CONFIGURATION=Release NG_BUILD_NUMBER=${NG_BUILD_NUMBER:-0}
make dbip project
cargo about generate --locked -o build/third-party-licenses.html packaging/licenses.hbs
xcodebuild -project apps/macos/NetGlobe.xcodeproj -scheme NetGlobe -configuration Release \
  -derivedDataPath build/DerivedData -archivePath build/NetGlobe.xcarchive -destination 'generic/platform=macOS' \
  CURRENT_PROJECT_VERSION="$NG_BUILD_NUMBER" CODE_SIGNING_ALLOWED=NO archive
app=build/NetGlobe.xcarchive/Products/Applications/NetGlobe.app
install -m 644 NOTICE build/third-party-licenses.html "$app/Contents/Resources/"
bash scripts/sign.sh --sign "$app"
bash scripts/notarize.sh "$app"
mkdir -p build/dist
dmg="build/dist/NetGlobe-$version.dmg"
bash scripts/make-dmg.sh "$app" "$dmg"
bash scripts/notarize.sh "$dmg"
spctl --assess --type execute -vv "$app"
spctl --assess --type open --context context:primary-signature -vv "$dmg"
src="netglobe-$version.tar.gz"
git archive --format=tar.gz --prefix="netglobe-$version/" --output="build/dist/$src" HEAD
(
  cd build/dist
  shasum -a 256 "NetGlobe-$version.dmg" > "NetGlobe-$version.dmg.sha256"
  shasum -a 256 "$src" > "$src.sha256"
)
python3 scripts/ci/release-notes.py "$version"
