#!/usr/bin/env bash
set -euo pipefail
umask 077
chain="$RUNNER_TEMP/netglobe-signing.keychain-db"
password=$(openssl rand -hex 32)
p12="$RUNNER_TEMP/netglobe-signing.p12"
intermediate="$RUNNER_TEMP/netglobe-developer-id-g2.cer"
trap 'rm -f "$p12" "$intermediate"' EXIT
printf '%s' "${DEVELOPER_ID_P12:?}" | /usr/bin/base64 -D > "$p12"
security create-keychain -p "$password" "$chain"
security set-keychain-settings -lut 7200 "$chain"
security unlock-keychain -p "$password" "$chain"
security import "$p12" -k "$chain" -P "${DEVELOPER_ID_P12_PASSWORD:?}" -T /usr/bin/codesign
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$chain" >/dev/null
chains=()
while IFS= read -r value; do
  value="${value#*\"}"; chains+=("${value%\"*}")
done < <(security list-keychains -d user)
security list-keychains -d user -s "$chain" "${chains[@]}"
g2_sha=f16cd3c54c7f83cea4bf1a3e6a0819c8aaa8e4a1528fd144715f350643d2df3a
if ! security find-certificate -a -Z -c 'Developer ID Certification Authority' | grep -iF "$g2_sha" >/dev/null; then
  curl --proto '=https' --proto-redir '=https' --fail --show-error --silent --location \
    https://www.apple.com/certificateauthority/DeveloperIDG2CA.cer -o "$intermediate"
  printf '%s  %s\n' "$g2_sha" "$intermediate" | shasum -a 256 -c -
  security import "$intermediate" -k "$chain" -t cert
fi
identity=$(security find-identity -v -p codesigning "$chain" | awk '/Developer ID Application:/ {print $2; exit}')
[[ "$identity" =~ ^[[:xdigit:]]{40}$ ]]
printf 'SIGN_IDENTITY=%s\n' "$identity" >> "$GITHUB_ENV"
printf '%s' "${ASC_API_KEY_P8:?}" > "$RUNNER_TEMP/netglobe-notary.p8"
printf 'ASC_KEY_PATH=%s/netglobe-notary.p8\n' "$RUNNER_TEMP" >> "$GITHUB_ENV"
