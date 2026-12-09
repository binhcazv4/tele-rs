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
  window="$(xdotool search --onlyvisible --name '^TELEGRAM / RS$' 2>/dev/null | awk 'NR == 1 {print}' || true)"
  if [[ -n "$window" && -f "$test_dir/data/state.db" ]]; then
    break
  fi
  if ! kill -0 "$pid" 2>/dev/null; then break; fi
  sleep 0.2
done
if [[ -n "$window" && -f "$test_dir/data/state.db" ]]; then
  # Clicking the empty canvas must leave the event loop able to handle F (fit all).
  xdotool windowfocus "$window" mousemove --window "$window" 400 560 click 1 key f
  for _ in {1..30}; do
    if [[ -s "$test_dir/data/layout.json" ]]; then
      echo "TELEGRAM / RS mapped and handled input after a canvas click"
      exit 0
    fi
    if ! kill -0 "$pid" 2>/dev/null; then break; fi
    sleep 0.1
  done
  echo "The GUI did not save a fitted layout after clicking the canvas and pressing F" >&2
fi
cat "$test_dir/app.log"
exit 1
