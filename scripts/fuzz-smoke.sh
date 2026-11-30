#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../fuzz"
seconds=${FUZZ_SECONDS:-60}
[[ "$seconds" =~ ^[1-9][0-9]*$ ]] || { echo "FUZZ_SECONDS must be positive" >&2; exit 64; }
if [[ $# -gt 0 ]]; then
    targets=("$@")
else
    targets=()
    while IFS= read -r target; do targets+=("$target"); done < <(cargo fuzz list)
fi
[[ ${#targets[@]} -gt 0 ]] || { echo "no fuzz targets found" >&2; exit 1; }
for target in "${targets[@]}"; do
    cargo fuzz run "$target" -- -max_total_time="$seconds" -timeout=1 -rss_limit_mb=2048
done
