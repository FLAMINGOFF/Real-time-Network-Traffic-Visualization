#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -s)" == Darwin ]] || { echo "macOS required" >&2; exit 64; }
command -v iperf3 >/dev/null || { echo "Install iperf3 to run the loopback benchmark" >&2; exit 64; }
duration=${PERF_SECONDS:-60}
[[ "$duration" =~ ^[1-9][0-9]*$ ]] && ((duration<=600)) || { echo "PERF_SECONDS must be in 1..600" >&2; exit 64; }
if python3 -c 'import socket,sys; s=socket.socket(socket.AF_UNIX);sys.exit(s.connect_ex("/var/run/io.github.flamingoff.netglobe.helper.dev.sock")!=0)'; then
    echo "A dev helper is already running. Stop it before measuring an isolated session." >&2
    exit 1
fi
export CARGO_PROFILE_DEV_OPT_LEVEL=3
cargo build --locked -p ng-helper --bin netglobe-helper
cargo build --locked -p ng-procinfo --example helper_stats
target_dir=$(cargo metadata --locked --no-deps --format-version 1 | python3 -c 'import json,sys;print(json.load(sys.stdin)["target_directory"])')
workdir=$(mktemp -d)
helper_pid="" stats_pid="" server_pid=""
cleanup() {
    [[ -z "$server_pid" ]] || kill "$server_pid" 2>/dev/null || true
    [[ -z "$stats_pid" ]] || kill "$stats_pid" 2>/dev/null || true
    [[ -z "$helper_pid" ]] || sudo kill -TERM "$helper_pid" 2>/dev/null || true
    rm -rf "$workdir"
}
trap cleanup EXIT
sudo -v
# The root-owned subprocess publishes its own PID before exec. This also
# works on macOS versions where sudo runs a separate monitor process.
sudo /bin/sh -c 'echo $$; exec "$1" run --dev' sh "$target_dir/debug/netglobe-helper" >"$workdir/helper.pid" &
launch_pid=$!
for _ in {1..80}; do
    if [[ -s "$workdir/helper.pid" ]] && python3 -c 'import socket,sys;s=socket.socket(socket.AF_UNIX);sys.exit(s.connect_ex("/var/run/io.github.flamingoff.netglobe.helper.dev.sock")!=0)'; then break; fi
    kill -0 "$launch_pid" 2>/dev/null || { echo "dev helper startup failed" >&2; exit 1; }
    sleep 0.1
done
read -r helper_pid <"$workdir/helper.pid"
[[ "$helper_pid" =~ ^[1-9][0-9]*$ ]] || exit 1
"$target_dir/debug/examples/helper_stats" "$((duration*2+18))" >"$workdir/stats.csv" &
stats_pid=$!
for _ in {1..100}; do
    if grep -Eq '^[0-9]+,' "$workdir/stats.csv"; then break; fi
    kill -0 "$stats_pid" 2>/dev/null || { echo "could not read authenticated helper stats" >&2; exit 1; }
    sleep 0.1
done
grep -Eq '^[0-9]+,' "$workdir/stats.csv" || { echo "helper stats timed out" >&2; exit 1; }
for rate in 1G 5G; do
    port=$(python3 -c 'import socket;s=socket.socket();s.bind(("127.0.0.1",0));print(s.getsockname()[1])')
    iperf3 -s -1 -B 127.0.0.1 -p "$port" >"$workdir/server" &
    server_pid=$!
    sleep 0.3
    start=$(tail -1 "$workdir/stats.csv")
    iperf3 -c 127.0.0.1 -p "$port" -b "$rate" -t "$duration" -J >"$workdir/load.json"
    wait "$server_pid"
    server_pid=""
    sleep 1.2
    end=$(tail -1 "$workdir/stats.csv")
    python3 - "$rate" "$duration" "$start" "$end" "$workdir/load.json" <<'PY'
import json, sys
rate, seconds, start, end, path = sys.argv[1:]
a, b = (list(map(int, row.split(","))) for row in (start, end))
elapsed = b[0] - a[0]
if elapsed <= 0 or b[1] <= a[1]:
    sys.exit("invalid measurement: helper did not report captured packets")
with open(path, encoding="utf-8") as source:
    bits = json.load(source)["end"]["sum_received"]["bits_per_second"]
print(json.dumps(dict(target=rate, seconds=int(seconds), receivedBitsPerSecond=bits,
    psRecv=b[1]-a[1], psDrop=b[2]-a[2], psIfDrop=b[3]-a[3], clientDrops=b[4]-a[4],
    recordsDropped=b[5]-a[5], helperCpuPercent=100*(b[6]-a[6])/elapsed, rssBytes=b[7])))
PY
done
wait "$stats_pid"
stats_pid=""
wait "$launch_pid"
helper_pid=""
