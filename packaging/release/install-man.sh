#!/usr/bin/env bash
# Legt die Handbuchseiten (GitHub #137) in ein Paket: jede Seite aus
# `docs/man/*.1` nach <man1-dir>, mit 0644, mit `--gzip` als `.1.gz`.
#
# Aufruf: packaging/release/install-man.sh [--gzip] <man1-dir>
#
# Die Seiten entstehen aus der clap-Struktur der Kommandozeile und liegen
# erzeugt im Repository (`make man`, geprueft vom Test `man_pages_in_sync`);
# kein Paketbau muss dafuer das Programm starten, auch nicht beim Kreuzbau.
# Jedes Paket nimmt dieses Skript, damit alle dieselben Seiten tragen:
#
#   .deb, .rpm    /usr/share/man/man1/*.1.gz  (gzip -9n, ohne Name und Zeit)
#   AUR           usr/share/man/man1/*.1 aus dem Archiv; makepkg packt selbst
#   AppImage      usr/share/man/man1/*.1 im Bild, `--cli --man` gibt sie aus
#   Archiv        share/man/man1/*.1 (install.sh verlinkt sie nach PREFIX)
#   macOS         Humanitl.app/Contents/Resources/share/man/man1/*.1
#
# `gzip -n` laesst Name und Zeit der Quelle weg; zwei Baeue desselben Stands
# ergeben dieselben Bytes.
set -euo pipefail

gzip=0
if [[ "${1:-}" == "--gzip" ]]; then
  gzip=1
  shift
fi
[[ $# -eq 1 ]] || { echo "usage: $0 [--gzip] <man1-dir>" >&2; exit 2; }
dest="$1"

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
src="$root/docs/man"

shopt -s nullglob
pages=("$src"/humanitl*.1)
shopt -u nullglob
[[ ${#pages[@]} -gt 0 && -f "$src/humanitl.1" ]] \
  || { echo "error: no manual pages in $src; run make man" >&2; exit 1; }

install -d -m 0755 "$dest"
for page in "${pages[@]}"; do
  name="$(basename "$page")"
  if [[ "$gzip" -eq 1 ]]; then
    gzip -9n -c "$page" >"$dest/$name.gz"
    chmod 0644 "$dest/$name.gz"
  else
    install -m 0644 "$page" "$dest/$name"
  fi
done
echo "man: ${#pages[@]} pages in $dest"
