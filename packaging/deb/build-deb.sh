#!/usr/bin/env bash
# Baut `humanitl_<version>_amd64.deb` aus fertigen Programmen und dem
# Flutter-Bundle, mit Debians eigenem Werkzeug (`dpkg-shlibdeps`,
# `dpkg-deb`). Die einzigen Maintainer-Skripte, `postinst` und `postrm`,
# setzt `maintscripts.sh` zusammen (HUM-284).
#
# Aufruf: packaging/deb/build-deb.sh <0.Y.Z> <bin-dir> <flutter-bundle> <out-dir>
#
# Das ist die deb-Haelfte von HUM-053 (`backlog/sprint-4.md`), soweit sie heute
# gebaut werden kann. Die Pfade folgen der Spezifikation dort:
#
#   /usr/lib/humanitl/                 Flutter-Bundle (Programm `humanitl`, lib/, data/)
#   /usr/lib/humanitl/bin/             humanitld, humanitl, humanitl-shim
#   /usr/bin/humanitl                  Symlink auf die Kommandozeile
#   /usr/bin/humanitl-app              Symlink auf die Anwendung
#   /usr/lib/systemd/user/humanitld.service
#   /usr/lib/systemd/user/humanitld.socket
#   /usr/lib/systemd/user-generators/humanitl
#   /usr/share/humanitl/{apparmor,systemd}/  Ubuntu mit AppArmor-Sperre (#343)
#   /usr/share/applications/dev.humanitl.humanitl.desktop
#   /usr/share/icons/hicolor/scalable/apps/humanitl.svg
#   /usr/share/icons/hicolor/{64x64,128x128,256x256}/apps/humanitl.png
#   /usr/share/humanitl/catalog/       Domain-Katalog (PACKAGED_CATALOG in humanitld)
#   /usr/share/humanitl/profiles/sandbox/  Sandbox-Profile (PROFILE_DIRS)
#   /usr/share/doc/humanitl/           copyright, changelog.gz
#   /usr/share/man/man1/humanitl*.1.gz Handbuchseiten (GitHub #137)
#
# Was die Maintainer-Skripte tun und was nicht:
# - `postinst` laedt in jeder laufenden systemd-Nutzerinstanz die Units neu
#   und startet einen laufenden Daemon ohne Agenten-Sitzung mit dem neuen
#   Programm neu, als der Mensch, dem die Instanz gehoert (HUM-284,
#   `maintscript-users.sh`); `postrm` laedt nach dem Entfernen neu. Beides
#   bricht nie die Installation ab.
# - Menue und Symbol-Cache aktualisieren die Trigger von `desktop-file-utils`
#   und `hicolor-icon-theme` selbst; das ist genau das, was HUM-053 vom
#   `postinst` verlangt (`update-desktop-database`, `gtk-update-icon-cache`),
#   nur ohne eigene Zeile dafuer.
# - Einen Nutzerdienst aktiviert nie das Paket, sondern jeder Mensch fuer sich
#   mit `humanitl daemon install` (HUM-053 Fallstricke). Das Paket startet nur
#   neu, was schon lief.
#
# Die PNG-Symbole liegen fertig gerechnet unter `packaging/deb/icons/`, aus
# `humanitl.svg` mit Inkscape (`packaging/deb/icons/render.sh`). Eingecheckt
# statt beim Bau gerechnet: Der Bau braucht dann kein Grafikprogramm, und
# dasselbe SVG ergibt nicht auf jedem Rechner dieselben Bytes.
set -euo pipefail

[[ $# -eq 4 ]] || { echo "usage: $0 <0.Y.Z> <bin-dir> <flutter-bundle> <out-dir>" >&2; exit 2; }
version="$1"
bin="$(cd "$2" && pwd)"
bundle="$(cd "$3" && pwd)"
mkdir -p "$4"
out="$(cd "$4" && pwd)"

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
# shellcheck source=packaging/release/version.sh
source "$root/packaging/release/version.sh"
require_release_version "$version"

for f in humanitld humanitl humanitl-shim; do
  [[ -x "$bin/$f" ]] || { echo "error: $bin/$f is missing or not executable" >&2; exit 1; }
done
[[ -x "$bundle/humanitl" && -d "$bundle/lib" && -d "$bundle/data" ]] \
  || { echo "error: $bundle is not a Flutter Linux bundle" >&2; exit 1; }

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
# dpkg-shlibdeps erkennt Bibliotheken unter debian/<paket>/ als eigene und
# verlangt fuer sie keine Abhaengigkeit; deshalb diese Form des Baums.
pkg="$work/debian/humanitl"
lib="$pkg/usr/lib/humanitl"

install -d -m 0755 "$lib" "$lib/bin" "$pkg/usr/bin" "$pkg/usr/lib/systemd/user" \
  "$pkg/usr/share/applications" "$pkg/usr/share/icons/hicolor/scalable/apps" \
  "$pkg/usr/share/humanitl/catalog" "$pkg/usr/share/humanitl/profiles/sandbox" \
  "$pkg/usr/share/doc/humanitl" "$pkg/DEBIAN"

# Das Flutter-Bundle, wie `flutter build linux` es hinterlaesst.
cp -R --no-preserve=ownership "$bundle/." "$lib/"
install -m 0755 "$bin/humanitld" "$bin/humanitl" "$bin/humanitl-shim" "$lib/bin/"
ln -s ../lib/humanitl/bin/humanitl "$pkg/usr/bin/humanitl"
ln -s ../lib/humanitl/humanitl "$pkg/usr/bin/humanitl-app"

# RUNPATH des Build-Rechners entfernen und Symbole strippen, an der Kopie.
"$root/packaging/release/tidy-elf.sh" "$lib" "$lib/bin"

# Die Nutzer-Units sind dieselben Vorlagen, die `humanitl daemon install`
# kennt (HUM-044, HUM-053); in `ExecStart` steht der Pfad des Pakets. Die
# erste Zeile, die Marke fuer `daemon install`, wird ersetzt: Diese Dateien
# gehoeren dem Paket, und `daemon install` aktiviert sie nur.
first_line='# Installed by the humanitl package. To change it, run systemctl --user edit NAME; do not copy it.'
marker='# humanitl daemon install: written by Humanitl'
for name in humanitld.service humanitld.socket; do
  src="$root/packaging/systemd/$name"
  [[ "$(head -n 1 "$src")" == "$marker" ]] \
    || { echo "error: $src must start with the marker line of humanitl daemon install" >&2; exit 1; }
  sed -e "1s|.*|${first_line/NAME/$name}|" \
    -e 's|{humanitld}|/usr/lib/humanitl/bin/humanitld|' \
    "$src" >"$pkg/usr/lib/systemd/user/$name"
  chmod 0644 "$pkg/usr/lib/systemd/user/$name"
done
unit="$pkg/usr/lib/systemd/user/humanitld.service"
[[ "$(grep -c '^ExecStart=/usr/lib/humanitl/bin/humanitld$' "$unit")" -eq 1 ]] \
  || { echo "error: $unit must start /usr/lib/humanitl/bin/humanitld exactly once" >&2; exit 1; }
if grep -q '{humanitld}' "$pkg/usr/lib/systemd/user/"*; then
  echo "error: a placeholder is left in the units of the package" >&2
  exit 1
fi

# Ubuntu ab 23.10 sperrt Nutzer-Namensraeume (GitHub #343): Der Generator
# nimmt dort zurueck, was die Unit nicht bekommt, und das Profil erlaubt der
# Sandbox ihren Namensraum. `postinst` bringt es nach /etc/apparmor.d, wo
# AppArmor es versteht (`maintscript-apparmor.sh`).
install -d -m 0755 "$pkg/usr/lib/systemd/user-generators" \
  "$pkg/usr/share/humanitl/systemd" "$pkg/usr/share/humanitl/apparmor"
install -m 0755 "$root/packaging/systemd/user-generator.sh" \
  "$pkg/usr/lib/systemd/user-generators/humanitl"
install -m 0644 "$root/packaging/systemd/humanitld-restricted-userns.conf" \
  "$pkg/usr/share/humanitl/systemd/"
install -m 0644 "$root/packaging/apparmor/humanitl" "$pkg/usr/share/humanitl/apparmor/humanitl"

# Der Name der Desktop-Datei ist die Anwendungs-ID, damit Fensterleiste und
# Dock das Fenster ihr zuordnen (Begruendung in der Datei selbst, HUM-259).
install -m 0644 "$here/dev.humanitl.humanitl.desktop" \
  "$pkg/usr/share/applications/dev.humanitl.humanitl.desktop"
install -m 0644 "$here/humanitl.svg" "$pkg/usr/share/icons/hicolor/scalable/apps/humanitl.svg"
for size in 64 128 256; do
  install -d -m 0755 "$pkg/usr/share/icons/hicolor/${size}x${size}/apps"
  install -m 0644 "$here/icons/humanitl-$size.png" "$pkg/usr/share/icons/hicolor/${size}x${size}/apps/humanitl.png"
done
install -m 0644 "$root/catalog/domains.yaml" "$root/catalog/ranks-top100k.csv.gz" \
  "$root/catalog/RANKS-LICENSE" "$pkg/usr/share/humanitl/catalog/"
# Nur das Profil "default". "test" gehoert den Escape-Tests und traegt einen
# Platzhalter-Pfad, den erst deren Runner ersetzt.
install -m 0644 "$root/profiles/sandbox/default.toml" "$pkg/usr/share/humanitl/profiles/sandbox/"
install -m 0644 "$here/copyright" "$pkg/usr/share/doc/humanitl/copyright"
# Die Handbuchseiten, mit gzip -9n wie die Policy (12.1) es will.
"$root/packaging/release/install-man.sh" --gzip "$pkg/usr/share/man/man1"

install -d -m 0755 "$pkg/usr/share/lintian/overrides"
install -m 0644 "$here/lintian-overrides" "$pkg/usr/share/lintian/overrides/humanitl"

# Das Changelog: ein Eintrag je Version. Das Datum ist das des Commits,
# damit zwei Baeue desselben Stands dieselbe Datei ergeben. Der Dateiname ist
# `changelog.gz` und nicht `changelog.Debian.gz`: Die Version traegt keine
# Debian-Revision (0.0.3, nicht 0.0.3-1), das Paket ist also ein natives, und
# fuer native Pakete verlangt die Policy (12.7) diesen Namen
# (lintian: wrong-name-for-changelog-of-native-package).
epoch="${SOURCE_DATE_EPOCH:-$(git -C "$root" log -1 --format=%ct 2>/dev/null || date +%s)}"
commit="$(git -C "$root" rev-parse --short=12 HEAD 2>/dev/null || echo unknown)"
# lintian warnt ab 81 Zeichen je Zeile (debian-changelog-line-too-long); mit
# 0.0.10 war die alte Zeile 81 Zeichen lang und check-deb rot (HUM-311). Die
# Pruefung hier faellt schon beim Bauen, auch fuer lange Versionen.
changelog_text="$(
  echo "humanitl ($version) unstable; urgency=medium"
  echo
  echo "  * Release $version from commit $commit."
  echo
  echo " -- Niko Burkert <humanitl@nurkert.de>  $(LC_ALL=C date -u -R -d "@$epoch")"
)"
if awk 'length > 80 { bad = 1 } END { exit !bad }' <<<"$changelog_text"; then
  echo "error: a changelog line is longer than 80 characters (lintian)" >&2
  exit 1
fi
printf '%s\n' "$changelog_text" | gzip -9n >"$pkg/usr/share/doc/humanitl/changelog.gz"
chmod 0644 "$pkg/usr/share/doc/humanitl/changelog.gz"

# Rechte, wie Debian sie erwartet: Verzeichnisse 0755, Dateien 0644, nur die
# Programme 0755. Die Bibliotheken des Bundles sind keine Programme.
find "$pkg" -type d -exec chmod 0755 {} +
find "$pkg/usr" -type f -exec chmod 0644 {} +
chmod 0755 "$lib/humanitl" "$lib/bin/humanitld" "$lib/bin/humanitl" "$lib/bin/humanitl-shim" \
  "$pkg/usr/lib/systemd/user-generators/humanitl"

# Depends: abgeleitet, nicht geraten. dpkg-shlibdeps liest die dynamischen
# Abhaengigkeiten aller ELF-Dateien und uebersetzt sie in Pakete des Systems,
# auf dem gebaut wird. Der Shim ist statisch und hat keine.
elfs=()
while IFS= read -r -d '' f; do
  if [[ "$(head -c 4 "$f" | od -An -c | tr -d ' ')" == "177ELF" ]] \
    && ! ldd "$f" 2>&1 | grep -q 'not a dynamic executable'; then
    elfs+=("-e$f")
  fi
done < <(find "$pkg/usr" -type f -print0)
printf 'Source: humanitl\n\nPackage: humanitl\nArchitecture: amd64\n' >"$work/debian/control"
shlibs="$(cd "$work" && dpkg-shlibdeps -O -l"$lib/lib" "${elfs[@]}" 2>"$work/shlibdeps.err")" || {
  cat "$work/shlibdeps.err" >&2
  exit 1
}
if [[ -s "$work/shlibdeps.err" ]]; then
  echo "dpkg-shlibdeps said:" >&2
  cat "$work/shlibdeps.err" >&2
fi
shlibs="${shlibs#shlibs:Depends=}"
[[ -n "$shlibs" ]] || { echo "error: dpkg-shlibdeps derived no dependencies" >&2; exit 1; }
# bubblewrap ist kein gelinktes, sondern ein gestartetes Programm: Der Daemon
# ruft `bwrap` auf, und ohne ihn gibt es keine Sandbox. Die Mindestversion
# kommt aus `MIN_BWRAP_VERSION` in daemon/crates/sandbox/src/bwrap.rs, damit
# Paket und Laufzeitpruefung dieselbe Zahl nennen.
bwrap_src="$root/daemon/crates/sandbox/src/bwrap.rs"
bwrap_min="$(sed -n 's/^pub const MIN_BWRAP_VERSION: Version = Version(\([0-9]*\), *\([0-9]*\), *\([0-9]*\));.*/\1.\2.\3/p' "$bwrap_src")"
[[ "$bwrap_min" =~ ^[0123456789]+\.[0123456789]+\.[0123456789]+$ ]] \
  || { echo "error: no MIN_BWRAP_VERSION found in $bwrap_src" >&2; exit 1; }
# libegl1 und libgles2: Flutters Engine laedt libEGL.so.1 und libGLESv2.so.2
# ueber libepoxy mit dlopen. Das sieht weder ldd noch dpkg-shlibdeps; ohne
# die beiden bricht `humanitl-app` beim Start mit "Couldn't open libEGL.so.1"
# ab. Dasselbe gilt fuer libGL.so.1 oder libOpenGL.so.0, die libepoxy beim
# Start ebenfalls sucht ("Couldn't open libGL.so.1 or libOpenGL.so.0",
# GitHub #328). Verlangt ist libgl1 und nicht die Alternative mit
# libopengl0: Am 2026-12-23 in der VM gemessen, zeichnet die Anwendung mit
# libopengl0 allein unter Wayland, unter X11 aber nur ein schwarzes Fenster
# ("No GL implementation is available"), weil GTK dort GLX aus libGL.so.1
# braucht; mit libgl1 allein zeichnet sie unter beiden. `check-install.sh`
# startet die Anwendung einmal unter Xvfb, nur mit dem, was das Paket verlangt.
depends="$shlibs, bubblewrap (>= $bwrap_min), libegl1, libgles2, libgl1"

installed_size="$(du -sk --apparent-size --exclude=DEBIAN "$pkg" | cut -f1)"
# `|` trennt in Depends Alternativen und ist zugleich der Trenner der
# sed-Ausdruecke; er und `&` und `\` stehen deshalb maskiert in der Ersetzung.
depends_sed="$(sed 's/[|&\\]/\\&/g' <<<"$depends")"
sed -e "s|@VERSION@|$version|" -e "s|@INSTALLED_SIZE@|$installed_size|" \
  -e "s|@DEPENDS@|$depends_sed|" "$here/control.in" >"$pkg/DEBIAN/control"
(cd "$pkg" && find usr -type f -print0 | sort -z | xargs -0 md5sum) >"$pkg/DEBIAN/md5sums"
chmod 0644 "$pkg/DEBIAN/control" "$pkg/DEBIAN/md5sums"
# `postinst` und `postrm` (HUM-284); `maintscripts.sh` setzt sie mit 0755.
"$here/maintscripts.sh" "$pkg/DEBIAN"

deb="$out/humanitl_${version}_amd64.deb"
SOURCE_DATE_EPOCH="$epoch" dpkg-deb --root-owner-group -Zxz --build "$pkg" "$deb"
echo "Depends: $depends"
echo "built $deb"
