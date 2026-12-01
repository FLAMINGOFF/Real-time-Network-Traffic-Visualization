#!/usr/bin/env bash
set -euo pipefail
: "${VERSION:?}" "${GITHUB_REPOSITORY:?}" "${GH_TOKEN:?}"
[[ "$VERSION" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ && "${GITHUB_REF:-}" == "refs/tags/$VERSION" ]]
source_sha=$(git rev-parse HEAD)
cd build/dist
app=NetGlobe-$VERSION-macOS-universal.zip
cli=netglobe-cli-$VERSION-macos-universal.tar.gz
files=("$app" "$cli" SHA256SUMS.txt)
diff -u SHA256SUMS.txt <(shasum -a 256 "$app" "$cli")
expected=$(shasum -a 256 "${files[@]}" | jq -Rn '
  [inputs | capture("^(?<hash>[a-f0-9]{64})  (?<name>.+)$") | {key:.name, value:("sha256:" + .hash)}] | from_entries')

export GH_REPO="$GITHUB_REPOSITORY"
releases="repos/$GH_REPO/releases"
title="NetGlobe $VERSION"
notes=$(cat notes.md)
fail() { echo "$*" >&2; exit 1; }
verify_tag() {
  [[ "$(gh api "repos/$GH_REPO/commits/refs%2Ftags%2F$VERSION" --jq .sha)" == "$source_sha" ]] ||
    fail "The remote tag $VERSION no longer identifies $source_sha"
}
verify_tag
find_release() {
  gh api --paginate --slurp "$releases?per_page=100" |
    jq -c --arg tag "$VERSION" '[.[][] | select(.tag_name == $tag)] | if length > 1 then error("duplicate releases for tag") else .[0] end'
}
info=$(find_release)
if [[ "$info" == null ]]; then
  # The create response identifies the draft even while the release list is stale.
  # A draft's html_url may have a temporary untagged slug.
  if ! info=$(gh api --method POST "$releases" -f tag_name="$VERSION" -f target_commitish="$source_sha" \
      -f name="$title" -F body=@notes.md -F draft=true); then
    # A failed HTTP response can follow a successful create. Never create twice.
    for delay in 1 2 3 4 5; do
      sleep "$delay"
      info=$(find_release)
      if [[ "$info" != null ]]; then break; fi
    done
  fi
fi
id=$(jq -er '.id | select(type == "number" and . > 0 and . == floor)' <<< "$info") ||
  fail "No release ID returned for $VERSION"
release="$releases/$id"

public=false
check_candidate() {
  jq -e --argjson id "$id" --arg tag "$VERSION" --arg title "$title" --arg notes "$notes" '
    .id == $id and .tag_name == $tag and .prerelease == false and (.draft | type == "boolean")
    and (.assets | type == "array")
    and (.draft == false or (.name == $title and (.body | sub("\n+$"; "")) == $notes))
  ' <<< "$info" >/dev/null || fail "Release $id does not match the $VERSION candidate"
  assets=$(jq -ce --argjson expected "$expected" '
    reduce .assets[] as $a ({};
      if ($expected | has($a.name) | not) then error("unexpected asset: " + $a.name)
      elif has($a.name) then error("duplicate asset: " + $a.name)
      elif $a.digest != null and $a.digest != $expected[$a.name] then error("digest mismatch: " + $a.name)
      else .[$a.name] = ($a.state == "uploaded" and $a.digest != null) end)
  ' <<< "$info") || fail "Release $id has an incompatible asset"
  if jq -e '.draft == false' <<< "$info" >/dev/null; then public=true; fi
}
check_candidate
known=$(jq -c 'keys' <<< "$assets")

# Refresh by ID. Only reads are retried. A digest that is present must match
# immediately; assets already accepted by an upload must become visible by name.
refresh() {
  local required attempt
  required=$(printf '%s\n' "$@" | jq -Rn --argjson known "$known" '$known + [inputs | select(length > 0)] | unique')
  for attempt in 1 2 3 4 5 6; do
    if info=$(gh api "$release"); then
      check_candidate
      if jq -en --argjson assets "$assets" --argjson required "$required" --argjson expected "$expected" \
          --argjson public "$public" --argjson draft "$(jq .draft <<< "$info")" '
        ($assets | all(.[]; . == true)) and
        (if $public then ($draft == false and ($expected | keys | all(.[]; $assets[.] == true)))
         else ($required | all(.[]; $assets[.] == true)) end)
      ' >/dev/null; then
        known=$(jq -c 'keys' <<< "$assets")
        return
      fi
    fi
    echo "Waiting for GitHub to expose release $id and its asset digests (read $attempt/6)" >&2
    if [[ "$attempt" != 6 ]]; then sleep "$attempt"; fi
  done
  fail "Unable to verify release $id or its required assets after six reads"
}

refresh
for file in "${files[@]}"; do
  if jq -en --argjson assets "$assets" --arg name "$file" '$assets[$name] == true' >/dev/null; then
    continue
  fi
  [[ "$(jq .draft <<< "$info")" == true ]] || fail "Refusing to upload to a published release"
  case "$file" in
    *.zip) mime=application/zip ;;
    *.gz) mime=application/gzip ;;
    *) mime=text/plain ;;
  esac
  size=$(wc -c < "$file" | tr -d '[:space:]')
  # GitHub rejects duplicate filenames. A lost response can still mean the
  # server stored the complete file, so reconcile by digest without reposting.
  if ! gh api --method POST "https://uploads.github.com/$release/assets?name=$file" \
      -H "Content-Type: $mime" -H "Content-Length: $size" --input "$file" >/dev/null; then
    echo "Upload of $file returned an error; checking whether GitHub stored it" >&2
  fi
  refresh "$file"
done
refresh "${files[@]}"
verify_tag
if [[ "$(jq .draft <<< "$info")" == true ]]; then
  info=$(gh api --method PATCH "$release" -F draft=false)
  check_candidate
  jq -e '.draft == false' <<< "$info" >/dev/null || fail "GitHub did not publish release $id"
  refresh "${files[@]}"
fi
echo "Published assets match $VERSION at release $id"
