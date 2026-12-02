#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../fuzz"
seconds=${FUZZ_SECONDS:-60}
[[ "$seconds" =~ ^[1-9][0-9]*$ ]] || { echo "FUZZ_SECONDS must be positive" >&2; exit 64; }
# Per-input hang limit. Long shards on shared Intel runners use a wider limit so that a runner
# stall under AddressSanitizer is not reported as a parser hang.
per_input=${FUZZ_TIMEOUT:-1}
[[ "$per_input" =~ ^[1-9][0-9]*$ ]] || { echo "FUZZ_TIMEOUT must be positive" >&2; exit 64; }
if [[ $# -gt 0 ]]; then
    targets=("$@")
else
    targets=()
    while IFS= read -r target; do targets+=("$target"); done < <(cargo fuzz list)
fi
[[ ${#targets[@]} -gt 0 ]] || { echo "no fuzz targets found" >&2; exit 1; }
for target in "${targets[@]}"; do
    cargo fuzz run "$target" -- -max_total_time="$seconds" -timeout="$per_input" -rss_limit_mb=2048
done
