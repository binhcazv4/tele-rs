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
LIBGL_ALWAYS_SOFTWARE=1 "$binary" --data-dir "$test_dir/data" >"$test_dir/app.log" 2>&1 &
pid="$!"
for _ in {1..50}; do
  window="$(xdotool search --onlyvisible --name '^BG_PR3A$' 2>/dev/null | awk 'NR == 1 {print}' || true)"
  if [[ -n "$window" && -f "$test_dir/data/state.db" ]]; then
    break
  fi
  if ! kill -0 "$pid" 2>/dev/null; then break; fi
  sleep 0.2
done
if [[ -n "$window" && -f "$test_dir/data/state.db" ]]; then
  # Switch from the default Groups Inspector to Accounts, even after resize.
  xdotool windowfocus "$window" windowsize "$window" 1080 690
  sleep 0.4
  xdotool mousemove --window "$window" 100 160 click 1

  for _ in {1..30}; do
    if grep -q '"module":0,"inspector":true' "$test_dir/data/ui-state.json" 2>/dev/null; then
      echo "BG_PR3A opened the Accounts Inspector from its Bento card"
      exit 0
    fi
    if ! kill -0 "$pid" 2>/dev/null; then break; fi
    sleep 0.1
  done
  echo "The GUI did not persist the selected Bento module" >&2
fi
cat "$test_dir/app.log"
exit 1
