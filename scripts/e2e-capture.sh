#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked -p ng-cli --features direct-capture
target_dir=$(cargo metadata --no-deps --locked --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
stage=$(mktemp -d)
watch_pid=""
cleanup() {
    if [[ -n "$watch_pid" ]]; then
        wait "$watch_pid" || true
    fi
    rm -rf "$stage"
}
trap cleanup EXIT
sudo -v
sudo "$target_dir/debug/netglobe" watch --json --seconds 10 >"$stage/events" &
watch_pid=$!
for _ in {1..80}; do
    if grep -q '"type":"capture.started"' "$stage/events"; then break; fi
    if ! kill -0 "$watch_pid" 2>/dev/null; then echo "capture exited before readiness" >&2; exit 1; fi
    sleep 0.1
done
grep -q '"type":"capture.started"' "$stage/events" || { echo "capture readiness timed out" >&2; exit 1; }
curl -q --noproxy '*' --http1.1 --tlsv1.2 --tls-max 1.2 --fail --silent --show-error \
    --max-time 6 --output /dev/null https://example.com &
curl_pid=$!
wait "$curl_pid"
wait "$watch_pid"
watch_pid=""
python3 - "$stage/events" "$curl_pid" <<'PYTHON'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as stream:
    events = [json.loads(line) for line in stream if line.strip()]
mode = next(row["data"]["mode"] for row in events if row["type"] == "capture.started")
if mode not in {"Pktap", "PerInterface"}:
    sys.exit("unknown capture mode")
flows = [row["data"] for row in events if row["type"] == "flow"]
matches = [f for f in flows if f.get("host") == "example.com"
           and f.get("nameSource") == "sni" and f.get("bytesUp", 0) > 0 and f.get("bytesDown", 0) > 0]
if not matches or (mode == "Pktap" and not any(f.get("pid") == int(sys.argv[2]) for f in matches)):
    sys.exit("missing expected TLS flow or PKTAP attribution")
print(f"Verified live TCP flow and TLS SNI using {mode}.")
PYTHON
