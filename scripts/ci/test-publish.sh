#!/usr/bin/env bash
# Exercise publish.sh against local release state. No GitHub credentials are used.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$root/build"
stage=$(mktemp -d "$root/build/publish-test.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
export VERSION=1.2.3 GITHUB_REF=refs/tags/1.2.3 GH_TOKEN=test GITHUB_REPOSITORY=example/project
export TEST_RELEASE_STATE="$stage/state" TEST_SOURCE
TEST_SOURCE=$(git -C "$root" rev-parse HEAD)
mkdir -p "$stage/build/dist" "$stage/bin"
printf '[]\n' > "$TEST_RELEASE_STATE"
cat > "$stage/bin/gh" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
state=$TEST_RELEASE_STATE
case "$1 $2" in
  'api --paginate') jq -s '.' "$state" ;;
  'api repos/example/project/commits/1.2.3') echo "$TEST_SOURCE" ;;
  'release create')
    [[ "$(cat "$state")" == '[]' ]]
    jq -n --arg t "$3" --arg notes "$(cat notes.md)" '[{tag_name:$t,name:("NetGlobe " + $t),body:$notes,draft:true,prerelease:false,assets:[]}]' > "$state" ;;
  'release upload')
    [[ "$4" != "${TEST_STOP_ON:-}" ]] || exit 3
    jq -e --arg file "$4" '.[0].draft and all(.[0].assets[]; .name != $file)' "$state" >/dev/null
    hash=$(shasum -a 256 "$4" | cut -d' ' -f1)
    jq --arg name "$4" --arg hash "sha256:$hash" '.[0].assets += [{name:$name,digest:$hash,state:"uploaded"}]' "$state" > "$state.tmp"
    mv "$state.tmp" "$state" ;;
  'release edit')
    jq -e '.[0].draft and (.[0].assets | length == 3)' "$state" >/dev/null
    jq '.[0].draft = false' "$state" > "$state.tmp"
    mv "$state.tmp" "$state" ;;
  *) echo "Unexpected CLI operation: $*" >&2; exit 2 ;;
esac
MOCK
chmod +x "$stage/bin/gh"
export PATH="$stage/bin:$PATH"
cd "$stage/build/dist"
app=NetGlobe-1.2.3-macOS-universal.zip
cli=netglobe-cli-1.2.3-macos-universal.tar.gz
echo app > "$app"; echo cli > "$cli"; echo notes > notes.md
shasum -a 256 "$app" "$cli" > SHA256SUMS.txt
cd "$stage"
if TEST_STOP_ON="$cli" bash "$root/scripts/ci/publish.sh"; then
  echo "The simulated interruption did not stop publishing" >&2; exit 1
fi
jq -e '.[0].draft and (.[0].assets | length == 1)' "$TEST_RELEASE_STATE" >/dev/null
bash "$root/scripts/ci/publish.sh"
jq -e '(.[0].draft | not) and (.[0].assets | length == 3)' "$TEST_RELEASE_STATE" >/dev/null
cp "$TEST_RELEASE_STATE" "$stage/published"
bash "$root/scripts/ci/publish.sh"
cmp "$TEST_RELEASE_STATE" "$stage/published"
echo different > "build/dist/$app"
(cd build/dist && shasum -a 256 "$app" "$cli" > SHA256SUMS.txt)
if bash "$root/scripts/ci/publish.sh"; then
  echo "Different bytes passed the immutable-release check" >&2; exit 1
fi
cmp "$TEST_RELEASE_STATE" "$stage/published"
echo "Release retry, checksum and immutability checks passed"
