#!/usr/bin/env bash
# Collect short symbolized stacks from the test build for postmortems of launch hangs.
set -u
cd "$(dirname "$0")/../.."
out=build/launch-samples
mkdir -p "$out"
(
  while sleep 25; do
    for pid in $(pgrep -x NetGlobe || true); do
      case "$(ps -p "$pid" -o comm=)" in
        */NetGlobe.app/Contents/MacOS/NetGlobe)
          path="$out/netglobe-$pid.txt"
          if [[ ! -s "$path" ]]; then
            /usr/bin/sample "$pid" 1 2 -file "$path" >/dev/null 2>&1 || true
          fi
          ;;
      esac
    done
  done
) &
sampler=$!
trap 'kill "$sampler" 2>/dev/null || true' EXIT
"$@"
result=$?
if (( result != 0 )); then
  for trace in "$out"/*.txt; do
    [[ -s "$trace" ]] || continue
    echo "::group::Native application stack ($(basename "$trace"))"
    awk '/^Call graph:/ { capture = 1 } capture { print; if (++lines == 45) exit }' "$trace"
    echo "::endgroup::"
  done
fi
exit "$result"
