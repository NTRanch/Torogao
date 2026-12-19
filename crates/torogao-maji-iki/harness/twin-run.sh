#!/usr/bin/env bash
# twin-run.sh - D-1397 determinism check for the S0 shell:
# build maji-iki-smoke once, run it twice, compare the SHA-256
# of stdout. Exit 0 only when the two runs are byte-identical.
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
CRATE_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$CRATE_ROOT"
cargo build --quiet --bin maji-iki-smoke
BIN="$CRATE_ROOT/../../target/debug/maji-iki-smoke"
OUT1="$("$BIN")"
OUT2="$("$BIN")"
H1="$(printf '%s\n' "$OUT1" | sha256sum | cut -d' ' -f1)"
H2="$(printf '%s\n' "$OUT2" | sha256sum | cut -d' ' -f1)"
echo "run1 sha256=$H1"
echo "run2 sha256=$H2"
echo "line: $OUT1"
if [ "$H1" != "$H2" ]; then
  echo "twin-run: FAIL (stdout differs between runs)" >&2
  exit 1
fi
echo "twin-run: PASS (byte-identical)"
