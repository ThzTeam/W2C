#!/usr/bin/env bash
# Starts the bridge with the hello example and runs tests/e2e.js against it.
#
#   tests/e2e.sh                        # uses bridge/target/debug/w2c
#   W2C_BIN=bridge/target/release/w2c tests/e2e.sh
#
# Needs Python 3.8+ and Node.js 22+.
set -euo pipefail

cd "$(dirname "$0")/.."
bin="${W2C_BIN:-bridge/target/debug/w2c}"
log="$(mktemp)"

"$bin" run --no-open --web examples/hello/web -- python3 examples/hello/main.py 2>"$log" &
bridge_pid=$!

cleanup() {
  kill -INT "$bridge_pid" 2>/dev/null || true
  wait "$bridge_pid" 2>/dev/null || true
  rm -f "$log"
}
trap cleanup EXIT

for _ in $(seq 1 100); do
  grep -q 'w2c_token=' "$log" && break
  kill -0 "$bridge_pid" 2>/dev/null || { cat "$log" >&2; echo "e2e: the bridge exited early" >&2; exit 1; }
  sleep 0.1
done

node tests/e2e.js "$log"
