#!/bin/sh
# Builds alx and alxa in release mode and writes alx-VERSION-linux-x86_64.tar.gz and its .sha256
# into the current directory (or into $2). The release workflow runs this same script.
#   scripts/package.sh 0.0.1 [OUT_DIR]
set -eu
[ $# -ge 1 ] || { echo "usage: $0 VERSION [OUT_DIR]" >&2; exit 1; }
version="$1"
root="$(cd "$(dirname "$0")/.." && pwd)"
out="$(mkdir -p "${2:-.}" && cd "${2:-.}" && pwd)"
"$root/scripts/check-version.sh" "$version"

(cd "$root/agent" && cargo build --release --locked -j "${ALX_JOBS:-4}")
(cd "$root/agent-harness" && cargo build --release --locked -j "${ALX_JOBS:-4}" -p pi-coding-agent --bin alxa)
target="${CARGO_TARGET_DIR:-}"
alx="${target:-$root/agent/target}/release/alx"
alxa="${target:-$root/agent-harness/target}/release/alxa"

name="alx-$version-linux-x86_64.tar.gz"
stage="$(mktemp -d)"; trap 'rm -rf "$stage"' EXIT
cp "$alx" "$alxa" "$stage/"
tar czf "$out/$name" -C "$stage" alx alxa
(cd "$out" && sha256sum "$name" > "$name.sha256")
ls -l "$out/$name" "$out/$name.sha256"
