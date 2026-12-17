#!/bin/sh
# One version for alx, alxa and the release tag. Fails if they differ.
#   scripts/check-version.sh [VERSION]    VERSION is the release version or tag (alx-vX.Y.Z), when known
set -eu
root="$(cd "$(dirname "$0")/.." && pwd)"
first() { sed -n 's/^version = "\([^"]*\)".*/\1/p' "$1" | head -1; }
alx="$(first "$root/agent/Cargo.toml")"
# The first `version =` after [workspace.package] in the harness workspace.
alxa="$(sed -n '/^\[workspace.package\]/,/^\[/{s/^version = "\([^"]*\)".*/\1/p;}' "$root/agent-harness/Cargo.toml" | head -1)"
echo "agent/Cargo.toml: $alx"
echo "agent-harness/Cargo.toml [workspace.package]: $alxa"
status=0
[ -n "$alx" ] && [ "$alx" = "$alxa" ] || { echo "ERROR: alx and alxa versions differ or are missing." >&2; status=1; }
if [ $# -ge 1 ]; then
  tag="${1#alx-v}"
  echo "release: $tag"
  [ "$tag" = "$alx" ] || { echo "ERROR: release version $tag does not match $alx." >&2; status=1; }
fi
[ "$status" -eq 0 ] && echo "ok: version $alx"
exit "$status"
