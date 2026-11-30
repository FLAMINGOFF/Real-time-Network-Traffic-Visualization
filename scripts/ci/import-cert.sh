#!/usr/bin/env bash
set -euo pipefail
umask 077
chain="$RUNNER_TEMP/netglobe-signing.keychain-db"
password=$(openssl rand -hex 32)
p12="$RUNNER_TEMP/netglobe-signing.p12"
trap 'rm -f "$p12"' EXIT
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
identity=$(security find-identity -v -p codesigning "$chain" | awk '/Developer ID Application:/ {print $2; exit}')
[[ "$identity" =~ ^[[:xdigit:]]{40}$ ]]
printf 'SIGN_IDENTITY=%s\n' "$identity" >> "$GITHUB_ENV"
printf '%s' "${ASC_API_KEY_P8:?}" > "$RUNNER_TEMP/netglobe-notary.p8"
printf 'ASC_KEY_PATH=%s/netglobe-notary.p8\n' "$RUNNER_TEMP" >> "$GITHUB_ENV"
