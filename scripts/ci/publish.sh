#!/usr/bin/env bash
set -euo pipefail
: "${VERSION:?}" "${GH_TOKEN:?}" "${RUNNER_TEMP:?}"
[[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
[[ "$(gh api user --jq .login)" == FLAMINGOFF ]]
repo=FLAMINGOFF/Real-time-Network-Traffic-Visualization
tap=FLAMINGOFF/homebrew-tap
dist=$PWD/build/dist
dmg=NetGlobe-$VERSION.dmg
source=netglobe-$VERSION.tar.gz
(cd "$dist" && sha256sum -c "$dmg.sha256" "$source.sha256")
gh auth setup-git
checkout=$(mktemp -d "$RUNNER_TEMP/netglobe-tap.XXXXXXXX")
git clone --branch main --depth 1 "https://github.com/$tap.git" "$checkout"
mkdir -p "$checkout/Casks" "$checkout/Formula"
sed -e "s/{{VERSION}}/$VERSION/g" -e "s/{{DMG_SHA256}}/$(cut -d' ' -f1 "$dist/$dmg.sha256")/g" \
  packaging/homebrew/netglobe.rb.tmpl > "$checkout/Casks/netglobe.rb"
sed -e "s/{{VERSION}}/$VERSION/g" -e "s/{{SRC_SHA256}}/$(cut -d' ' -f1 "$dist/$source.sha256")/g" \
  packaging/homebrew/netglobe-cli.rb.tmpl > "$checkout/Formula/netglobe-cli.rb"
ruby -c "$checkout/Casks/netglobe.rb"
ruby -c "$checkout/Formula/netglobe-cli.rb"
if gh release view "v$VERSION" --repo "$repo" >/dev/null 2>&1; then
  # A retry after a failed tap push must verify the original immutable assets.
  existing=$(mktemp -d "$RUNNER_TEMP/netglobe-assets.XXXXXXXX")
  gh release download "v$VERSION" --repo "$repo" --dir "$existing"
  for asset in "$dmg" "$dmg.sha256" "$source" "$source.sha256"; do
    cmp "$dist/$asset" "$existing/$asset"
  done
else
  gh release create "v$VERSION" --repo "$repo" --verify-tag --title "NetGlobe $VERSION" \
    --notes-file "$dist/notes.md" "$dist/$dmg" "$dist/$dmg.sha256" "$dist/$source" "$dist/$source.sha256"
fi
git -C "$checkout" add Casks/netglobe.rb Formula/netglobe-cli.rb
if ! git -C "$checkout" diff --cached --quiet; then
  git -C "$checkout" -c user.name=FLAMINGOFF -c user.email=117170753+FLAMINGOFF@users.noreply.github.com \
    commit -m "netglobe $VERSION" -m "Update cask and formula to $VERSION."
  git -C "$checkout" push origin HEAD:main
fi
