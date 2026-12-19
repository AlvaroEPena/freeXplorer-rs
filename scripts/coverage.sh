#!/bin/sh
# Shows how much of the code the tests run.
#
#   scripts/coverage.sh          a line per file, in the terminal
#   scripts/coverage.sh --html   a report to open in a browser (target/llvm-cov/html/index.html)
#
# It needs cargo-llvm-cov (cargo install cargo-llvm-cov) and the LLVM tools that match the
# compiler (rustup component add llvm-tools-preview). Where rustup isn't used, point the
# LLVM_COV and LLVM_PROFDATA variables at llvm-cov and llvm-profdata of the same LLVM version.
# The tests that mount a volume through FUSE only count where FUSE can be used.
set -eu
cd "$(dirname "$0")/.."

if ! cargo llvm-cov --version >/dev/null 2>&1; then
    echo "cargo-llvm-cov isn't installed. Install it with: cargo install cargo-llvm-cov" >&2
    exit 1
fi

case "${1:-}" in
    "") exec cargo llvm-cov --workspace --summary-only ;;
    --html) exec cargo llvm-cov --workspace --html ;;
    *)
        echo "usage: scripts/coverage.sh [--html]" >&2
        exit 2
        ;;
esac
