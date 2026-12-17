#!/bin/sh
# Installs or updates ALX: the `alx` program and the `alxa` agent, always the same version.
#   curl -fsSL https://raw.githubusercontent.com/alx-reborn/agent/main/install.sh | sh
# `alx update` runs this same script. With an argument it installs that local archive (its .sha256 beside it).
set -eu
REPO="alx-reborn/agent"
APP="${ALX_APP_DIR:-$HOME/.alx/app}"
BIN="${ALX_BIN_DIR:-$HOME/.local/bin}"
die() { echo "$*" >&2; exit 1; }

# begin newer: succeeds if version $1 is newer than $2, comparing each number (0.0.10 is newer than 0.0.9)
newer() {
  a="$1"; b="$2"
  while [ -n "$a$b" ]; do
    x="${a%%.*}"; y="${b%%.*}"
    [ "${x:-0}" -eq "${y:-0}" ] || { [ "${x:-0}" -gt "${y:-0}" ]; return; }
    case "$a" in *.*) a="${a#*.}" ;; *) a="" ;; esac
    case "$b" in *.*) b="${b#*.}" ;; *) b="" ;; esac
  done
  return 1
}
# end newer

[ "$(uname -s) $(uname -m)" = "Linux x86_64" ] || die "ALX releases are built for Linux x86_64 only."

mkdir -p "$APP" "$BIN"
tmp="$(mktemp -d "$APP/.install.XXXXXX")"; trap 'rm -rf "$tmp"' EXIT
current="$(readlink "$APP/current" || true)"
installed() { [ "$1" = "$current" ] && [ -x "$APP/current/alx" ]; }

archive="${1:-}"
if [ -z "$archive" ]; then
  curl -fsSL "https://api.github.com/repos/$REPO/releases/latest" -o "$tmp/release.json"
  version="$(sed -n 's/.*"tag_name": *"alx-v\([^"]*\)".*/\1/p' "$tmp/release.json" | head -1)"
  [ -n "$version" ] || die "Cannot read the latest release version, nothing installed."
  if installed "$version" || { [ -n "$current" ] && ! newer "$version" "$current"; }; then
    echo "ALX $current is up to date (latest release: $version)."; exit 0
  fi
  name="alx-$version-linux-x86_64.tar.gz"
  archive="$tmp/$name"
  echo "Downloading ALX $version"
  curl -fsSL "https://github.com/$REPO/releases/download/alx-v$version/$name" -o "$archive"
  curl -fsSL "https://github.com/$REPO/releases/download/alx-v$version/$name.sha256" -o "$archive.sha256"
fi

expected="$(cut -d' ' -f1 "$archive.sha256")"
actual="$(sha256sum "$archive" | cut -d' ' -f1)"
[ "$expected" = "$actual" ] || die "Checksum mismatch, nothing installed."

# Unpack aside and run both programs before anything the user has is touched.
mkdir "$tmp/new"
tar xzf "$archive" -C "$tmp/new"
reported="$("$tmp/new/alx" --version)" || die "The new alx does not start, nothing installed."
version="${reported##* }"
# It names the directory replaced below: an empty one would point at the whole install.
case "$version" in [0-9]*.[0-9]*) ;; *) die "Unexpected version '$reported', nothing installed." ;; esac
agent="$("$tmp/new/alxa" --version)" || die "The new alxa does not start, nothing installed."
[ "${agent##* }" = "$version" ] || die "alx is $version but alxa is '$agent', nothing installed."
if installed "$version"; then echo "ALX $version is already up to date."; exit 0; fi

rm -rf "${APP:?}/$version"
mv "$tmp/new" "$APP/$version"
ln -sfn "$version" "$APP/current.new" && mv -Tf "$APP/current.new" "$APP/current"

ln -sfn "$APP/current/alx" "$BIN/alx"
ln -sfn "$APP/current/alxa" "$BIN/alxa"
rm -f "$BIN/alx-agent" # launcher of the Node harness in older installs

# Keep the new version and the one before it.
for old in "$APP"/[0-9]*; do
  case "${old##*/}" in "$version" | "$current") ;; *) rm -rf "$old" ;; esac
done

echo "Installed ALX $version: alx, alxa (in $BIN)"
case ":$PATH:" in *":$BIN:"*) ;; *) echo "Add $BIN to your PATH." ;; esac
