#!/bin/sh
# Everything that must pass before a change to the program is done.
set -eu
cd "$(dirname "$0")"

cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked

long=$(find . -path ./target -prune -o -type f ! -name Cargo.lock -exec awk 'END { if (NR > 300) print FILENAME ": " NR " lines" }' {} \;)
if [ -n "$long" ]; then
    echo "files over 300 lines:" >&2
    echo "$long" >&2
    exit 1
fi

tree=$(cargo tree --locked --target all --depth 1 --edges normal,build,dev --prefix none)
count=$(echo "$tree" | sed 1d | grep -v '^\[' | grep . | sort -u | wc -l)
if [ "$count" -gt 5 ]; then
    echo "$count direct dependencies, the limit is 5" >&2
    exit 1
fi
echo "ok: line limit, $count direct dependencies"
