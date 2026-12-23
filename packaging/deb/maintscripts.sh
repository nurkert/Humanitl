#!/usr/bin/env bash
# Setzt `postinst` und `postrm` des Pakets zusammen (HUM-284).
#
# Aufruf: packaging/deb/maintscripts.sh <out-dir>
#
# Die Zeilen `#HUMANITL_USERS#` und `#HUMANITL_APPARMOR#` in `postinst.in` und
# `postrm.in` werden durch `maintscript-users.sh` und
# `maintscript-apparmor.sh` (GitHub #343) ersetzt, so wie debhelper `#DEBHELPER#` ersetzt;
# danach steht in keinem Skript mehr eine Marke. `build-deb.sh` ruft das fuer
# `DEBIAN/`, `maintscripts-test.sh` fuer seine Probe: Beide pruefen damit
# dieselben Skripte.
set -euo pipefail

[[ $# -eq 1 ]] || { echo "usage: $0 <out-dir>" >&2; exit 2; }
out="$1"
here="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$out"

for name in postinst postrm; do
  template="$here/$name.in"
  for marker in '#HUMANITL_USERS#' '#HUMANITL_APPARMOR#'; do
    [[ "$(grep -cx "$marker" "$template")" -eq 1 ]] \
      || { echo "error: $template must carry the line $marker exactly once" >&2; exit 1; }
  done
  while IFS= read -r line || [[ -n "$line" ]]; do
    case "$line" in
      '#HUMANITL_USERS#') cat "$here/maintscript-users.sh" ;;
      '#HUMANITL_APPARMOR#') cat "$here/maintscript-apparmor.sh" ;;
      *) printf '%s\n' "$line" ;;
    esac
  done <"$template" >"$out/$name"
  if grep -q '^#HUMANITL_[A-Z]*#$' "$out/$name"; then
    echo "error: a marker is left in $out/$name" >&2
    exit 1
  fi
  chmod 0755 "$out/$name"
done
