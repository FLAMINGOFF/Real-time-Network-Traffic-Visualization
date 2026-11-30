#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
stage=$(mktemp -d "${TMPDIR:-/tmp}/netglobe-dbip.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
months=$(python3 -c 'import datetime as d; now=d.datetime.now(d.timezone.utc).date(); print(now.strftime("%Y-%m"), (now.replace(day=1)-d.timedelta(days=1)).strftime("%Y-%m"))')
for month in $months; do
  name="dbip-country-lite-$month.mmdb.gz"
  status=$(curl --proto '=https' --proto-redir '=https' --location --show-error --silent --max-filesize 67108864 --output "$stage/db.gz" --write-out '%{http_code}' "https://download.db-ip.com/free/$name")
  [[ "$status" == 404 ]] && continue
  [[ "$status" == 200 ]] || { echo "DB-IP download returned HTTP $status" >&2; exit 1; }
  python3 - "$stage/db.gz" "$stage/db.mmdb" <<'PY'
import gzip, sys
with gzip.open(sys.argv[1], "rb") as source, open(sys.argv[2], "wb") as target:
    total = 0
    while chunk := source.read(1024 * 1024):
        total += len(chunk)
        if total > 256 * 1024 * 1024:
            raise ValueError("DB-IP database exceeds the size limit")
        target.write(chunk)
PY
  cargo run -q --locked -p ng-geo --example verify_dbip -- "$stage/db.mmdb"
  dest=apps/macos/NetGlobe/Resources/GeoFallback
  mkdir -p "$dest" build
  install -m 0644 "$stage/db.mmdb" "$dest/dbip-country-lite.mmdb.new"
  mv -f "$dest/dbip-country-lite.mmdb.new" "$dest/dbip-country-lite.mmdb"
  digest=$(shasum -a 256 "$stage/db.gz" | cut -d' ' -f1)
  printf '%s  %s\n' "$digest" "$name" > build/dbip.sha256
  bundled_digest=$(shasum -a 256 "$dest/dbip-country-lite.mmdb" | cut -d' ' -f1)
  printf '%s  %s\n' "$bundled_digest" "dbip-country-lite.mmdb" >> build/dbip.sha256
  exit 0
done
echo "DB-IP did not publish either candidate month" >&2
exit 1
