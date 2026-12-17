#!/bin/sh
# Tests the `newer` function of install.sh (numeric comparison per component).
set -eu
eval "$(sed -n '/^# begin newer/,/^# end newer/p' "$(dirname "$0")/../install.sh")"
t() { # expected result (0 = newer) for: newer A B
  rc=0; newer "$2" "$3" || rc=$?
  [ "$rc" -eq "$1" ] || { echo "FAIL: newer $2 $3 returned $rc, expected $1" >&2; exit 1; }
  echo "ok: newer $2 $3 -> $rc"
}
t 0 0.0.10 0.0.9
t 1 0.0.9 0.0.10
t 0 0.0.2 0.0.1
t 1 0.0.1 0.0.1
t 1 0.0.1 0.0.2
t 0 0.1.0 0.0.99
t 0 1.0.0 0.99.99
t 1 0.0.1 0.0.1.0
