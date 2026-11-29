#!/usr/bin/env bash
# Test fuer install-man.sh und die Wege der Handbuchseiten in jedes Paket
# (GitHub #137), ohne root, ohne Container und ohne einen Paketbau.
#
# Geprueft wird:
#   - install-man.sh legt jede Seite aus docs/man/ mit 0644 ab, gleich der
#     Quelle; mit --gzip als .1.gz, das sich entpackt zur Quelle, und zwei
#     Laeufe ergeben dieselben Bytes (gzip -n, reproduzierbar)
#   - ohne Seiten in docs/man/ bricht es ab
#   - jedes Bauskript ruft install-man.sh mit dem Ort, an dem sein Paket die
#     Seiten traegt: .deb und .rpm gepackt unter /usr/share/man/man1, das
#     Archiv unter share/man/man1, das AUR-Paket aus dem Archiv nach
#     /usr/share/man/man1, AppImage unter usr/share/man/man1, macOS unter
#     Contents/Resources/share/man/man1; das Spec fuehrt die Seiten, install.sh
#     verlinkt sie aus dem Archiv nach PREFIX/share/man/man1, und uninstall.sh
#     nimmt genau diese Links an
#
# Mutationsbeweis: Ein falscher Ort in einem der Bauskripte oder ein fehlendes
# --gzip beim .deb macht den Test rot (von Hand geprueft, siehe Commit).
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/install-man-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
fails=0
ok() { echo "ok   $1"; }
bad() {
  echo "FAIL $1: $2" >&2
  fails=$((fails + 1))
}

pages=("$root"/docs/man/*.1)
count=${#pages[@]}
if [[ "$count" -lt 2 || ! -f "$root/docs/man/humanitl.1" ]]; then
  bad pages "docs/man/ holds no pages; run make man"
fi

# ---- install-man.sh ------------------------------------------------------------

"$here/install-man.sh" "$work/plain/man1" >/dev/null
plain_ok=1
for page in "${pages[@]}"; do
  name="$(basename "$page")"
  if ! cmp -s "$page" "$work/plain/man1/$name"; then
    plain_ok=0
    bad plain "$name differs or is missing"
  elif [[ "$(stat -c '%a' "$work/plain/man1/$name")" != 644 ]]; then
    plain_ok=0
    bad plain "$name is not 0644"
  fi
done
if [[ "$(find "$work/plain/man1" -type f | wc -l)" -ne "$count" ]]; then
  plain_ok=0
  bad plain "other files than the pages of docs/man/"
fi
((plain_ok)) && ok plain

"$here/install-man.sh" --gzip "$work/gz1/man1" >/dev/null
"$here/install-man.sh" --gzip "$work/gz2/man1" >/dev/null
gzip_ok=1
for page in "${pages[@]}"; do
  name="$(basename "$page")"
  if [[ ! -f "$work/gz1/man1/$name.gz" ]] || ! gzip -dc "$work/gz1/man1/$name.gz" | cmp -s - "$page"; then
    gzip_ok=0
    bad gzip "$name.gz is missing or does not unpack to the page"
  elif ! cmp -s "$work/gz1/man1/$name.gz" "$work/gz2/man1/$name.gz"; then
    gzip_ok=0
    bad gzip "$name.gz differs between two runs"
  elif [[ "$(stat -c '%a' "$work/gz1/man1/$name.gz")" != 644 ]]; then
    gzip_ok=0
    bad gzip "$name.gz is not 0644"
  fi
done
((gzip_ok)) && ok gzip_reproducible

# Ohne Seiten: Abbruch. Eine Kopie des Skripts in einem Baum ohne docs/man.
mkdir -p "$work/empty/packaging/release" "$work/empty/docs/man"
cp "$here/install-man.sh" "$work/empty/packaging/release/"
if "$work/empty/packaging/release/install-man.sh" "$work/empty/out" >/dev/null 2>&1; then
  bad no_pages "exit 0 without pages"
else
  ok no_pages
fi

# ---- Die Bauskripte ------------------------------------------------------------

# wired <name> <file> <fixed string>: die Datei enthaelt die Zeile woertlich.
wired() {
  if grep -qF -- "$3" "$root/$2"; then
    ok "$1"
  else
    bad "$1" "$2 does not contain: $3"
  fi
}
# shellcheck disable=SC2016 # die Muster tragen $-Zeichen woertlich
{
  wired deb packaging/deb/build-deb.sh '/packaging/release/install-man.sh" --gzip "$pkg/usr/share/man/man1"'
  wired rpm packaging/rpm/build-rpm.sh '/packaging/release/install-man.sh" --gzip "$tree/usr/share/man/man1"'
  wired rpm_files packaging/rpm/humanitl.spec.in '/usr/share/man/man1/humanitl*.1.gz'
  wired tarball packaging/release/build-tarball.sh '"$here/install-man.sh" "$top/share/man/man1"'
  wired aur packaging/aur/PKGBUILD.in 'install -D -m 0644 -t "$pkgdir/usr/share/man/man1" "$tree"/share/man/man1/humanitl*.1'
  wired appimage packaging/appimage/build-appimage.sh '/packaging/release/install-man.sh" "$appdir/usr/share/man/man1"'
  wired macos packaging/macos/build-app.sh '/packaging/release/install-man.sh" "$resources/share/man/man1"'
  wired install_sh install.sh 'for lm_page in "$tb_dest"/share/man/man1/humanitl*.1; do'
  wired install_sh_dir install.sh 'lm_dir="$prefix/share/man/man1"'
  wired uninstall_sh uninstall.sh '"$prefix/share/man/man1/humanitl"*.1)'
}

if [[ "$fails" -ne 0 ]]; then
  echo "install-man-test: $fails failed" >&2
  exit 1
fi
echo "install-man-test: all green ($count pages)"
