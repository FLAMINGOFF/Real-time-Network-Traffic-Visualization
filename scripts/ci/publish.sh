#!/usr/bin/env bash
set -euo pipefail
: "${VERSION:?}" "${GITHUB_REPOSITORY:?}" "${GH_TOKEN:?}"
[[ "$VERSION" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ && "${GITHUB_REF:-}" == "refs/tags/$VERSION" ]]
cd build/dist
app=NetGlobe-$VERSION-macOS-universal.zip
cli=netglobe-cli-$VERSION-macos-universal.tar.gz
files=("$app" "$cli" SHA256SUMS.txt)
diff -u SHA256SUMS.txt <(shasum -a 256 "$app" "$cli")
# Limit writes to this repository, even if the CLI has a different default.
export GH_REPO="$GITHUB_REPOSITORY"
read_release() {
  gh api --paginate --slurp "repos/$GH_REPO/releases?per_page=100" |
    jq -c --arg tag "$VERSION" '[.[][] | select(.tag_name == $tag)] | if length > 1 then error("duplicate releases for tag") else .[0] end'
}
verify_tag() {
  [[ "$(gh api "repos/$GH_REPO/commits/$VERSION" --jq .sha)" == "$(git rev-parse HEAD)" ]] ||
    { echo "Remote tag does not identify the checked-out source" >&2; return 1; }
}
verify_tag
info=$(read_release)
if [[ "$info" == null ]]; then
  gh release create "$VERSION" --verify-tag --draft --title "NetGlobe $VERSION" --notes-file notes.md
  info=$(read_release)
fi
jq -e '.prerelease == false' <<< "$info" >/dev/null
verify_files() {
  local doc=$1 require_all=$2 file hash state
  jq -e --arg a "$app" --arg c "$cli" '[.assets[].name] - [$a,$c,"SHA256SUMS.txt"] == []' <<< "$doc" >/dev/null
  for file in "${files[@]}"; do
    hash="sha256:$(shasum -a 256 "$file" | cut -d' ' -f1)"
    state=$(jq -r --arg f "$file" '[.assets[] | select(.name == $f)] | if length == 0 then "missing" elif length == 1 then (.[0] | if .state == "uploaded" then .digest // "no digest" else "incomplete" end) else error("duplicate asset") end' <<< "$doc")
    if [[ "$state" == missing && "$require_all" == false ]]; then
      continue
    fi
    [[ "$state" == "$hash" ]] || { echo "$file differs from the verified artifact or is missing" >&2; return 1; }
  done
}
if jq -e '.draft == false' <<< "$info" >/dev/null; then
  verify_files "$info" true
  echo "Published assets already match $VERSION"
  exit 0
fi
[[ "$(jq -r .name <<< "$info")" == "NetGlobe $VERSION" && "$(jq -r .body <<< "$info")" == "$(cat notes.md)" ]] ||
  { echo "The existing draft belongs to a different candidate" >&2; exit 1; }
verify_files "$info" false
for file in "${files[@]}"; do
  if ! jq -e --arg f "$file" '.assets | any(.name == $f)' <<< "$info" >/dev/null; then
    jq -e '.draft == true' <<< "$(read_release)" >/dev/null
    gh release upload "$VERSION" "$file"
  fi
done
verify_files "$(read_release)" true
verify_tag
gh release edit "$VERSION" --draft=false
