#!/usr/bin/env bash
# Starts the bridge with the hello example and runs tests/e2e.js against it.
#
#   tests/e2e.sh                        # Python driver (default)
#   tests/e2e.sh rust                   # Rust driver
#   W2C_BIN=bridge/target/release/w2c tests/e2e.sh
#
# Uses bridge/target/debug/w2c unless W2C_BIN is set.
# Needs Node.js 22+, plus Python 3.8+ or a Rust toolchain for the driver.
set -euo pipefail

cd "$(dirname "$0")/.."
bin="${W2C_BIN:-bridge/target/debug/w2c}"
driver="${1:-python}"

case "$driver" in
  python)
    command=(python3 examples/hello/main.py)
    ;;
  rust)
    cargo build -q --manifest-path drivers/rust/Cargo.toml --example hello
    command=(drivers/rust/target/debug/examples/hello)
    ;;
  *)
    echo "usage: tests/e2e.sh [python|rust]" >&2
    exit 2
    ;;
esac

log="$(mktemp)"

"$bin" run --no-open --web examples/hello/web -- "${command[@]}" 2>"$log" &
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
