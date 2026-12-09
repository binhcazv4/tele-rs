#!/usr/bin/env bash
set -euo pipefail
binary="$1"
test_dir="$(mktemp -d)"
pid=''
cleanup() {
  if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
  rm -rf -- "$test_dir"
}
trap cleanup EXIT
"$binary" --data-dir "$test_dir/data" >"$test_dir/app.log" 2>&1 &
pid="$!"
for _ in {1..50}; do
  if xwininfo -root -tree | awk '/TELEGRAM \/ RS/ {found=1} END {exit !found}'; then
    test -f "$test_dir/data/state.db"
    echo "TELEGRAM / RS native X11 window mapped"
    exit 0
  fi
  if ! kill -0 "$pid" 2>/dev/null; then break; fi
  sleep 0.2
done
cat "$test_dir/app.log"
exit 1
