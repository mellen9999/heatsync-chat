#!/usr/bin/env bash
# the full rust check, stopping at the first thing that fails. on a failure it writes the one command that shows it
# (the failing test by name, when there is one) to <file>, for scripts/ci/trace.sh to rerun and bisect.
# usage: suite.sh <fail-cmd-file>
set -uo pipefail
out=$1

cargo fmt --check || { echo 'cargo fmt --check' > "$out"; exit 1; }
cargo clippy --locked --all-targets -- -D warnings || { echo 'cargo clippy --locked --all-targets -- -D warnings' > "$out"; exit 1; }

log=$(mktemp)
cargo test --locked 2>&1 | tee "$log"
rc=${PIPESTATUS[0]}
if [ "$rc" -ne 0 ]; then
  # the first failing test's path (a-z, digits, _ and :: only: it goes into a command line)
  name=$(sed -n 's/^test \([A-Za-z0-9_:]*\) \.\.\. FAILED.*$/\1/p' "$log" | head -1)
  echo "cargo test --locked $name" > "$out"
fi
exit "$rc"
