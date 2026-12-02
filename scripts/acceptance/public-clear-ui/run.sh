#!/usr/bin/env bash
# Run the public-release clear dialog against a disposable, in-memory demo.
set -euo pipefail
if [[ $# -ne 3 ]]; then
  echo "Usage: $0 public-release.zip expected-sha256 new-output-directory" >&2
  exit 2
fi
archive=$1
expected_digest=$2
out=$3
source_dir=$(cd "$(dirname "$0")" && pwd)
digest=$(shasum -a 256 "$archive" | awk '{print $1}')
[[ "$digest" == "$expected_digest" ]] || { echo "Archive digest mismatch" >&2; exit 1; }
mkdir "$out"
mkdir "$out/tests" "$out/isolated"
ditto -x -k "$archive" "$out/isolated"
app="$out/isolated/NetGlobe.app"
codesign --verify --deep --strict "$app"
identifier="io.github.flamingoff.netglobe.acceptance.clear-demo.$(uuidgen | tr '[:upper:]' '[:lower:]')"
/usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier $identifier" "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
cp "$source_dir/project.yml" "$out/"
cp "$source_dir/ReleasePrivacyUITests.swift" "$out/tests/"
cd "$out"
xcodegen generate --spec project.yml
xcodebuild test -project ReleasePrivacy.xcodeproj -scheme ReleasePrivacyUITests \
  -destination "platform=macOS,arch=$(uname -m)" -derivedDataPath DerivedData \
  -resultBundlePath clear.xcresult -parallel-testing-enabled NO | tee test.log
xcrun xcresulttool get test-results summary --path clear.xcresult --compact | \
  python3 -c 'import json,sys
s=json.load(sys.stdin)
counts={key:s[key] for key in ("passedTests","failedTests","skippedTests","totalTestCount")}
print(json.dumps(counts))
sys.exit(counts != dict(passedTests=1,failedTests=0,skippedTests=0,totalTestCount=1))'
