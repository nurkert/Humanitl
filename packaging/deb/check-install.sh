#!/usr/bin/env bash
# Installiert das .deb in einem Wegwerf-Container, prueft es und entfernt es
# wieder. Nie auf einem echten Rechner ausfuehren: Das Skript installiert als
# root und entfernt danach mit `--purge`.
#
# Aufruf (als root, im Container): check-install.sh <deb> <0.Y.Z>
#
# Geprueft wird, was ein Mensch mit `sudo apt install ./humanitl_…deb` erlebt:
#   1. apt loest die Abhaengigkeiten aus dem Archiv auf (sonst stimmt Depends nicht);
#   2. kein Programm und keine Bibliothek des Pakets vermisst eine Bibliothek (ldd);
#   3. `humanitl --version` und `humanitld --version` nennen die Version;
#   4. `humanitl-app` startet unter Xvfb als gewoehnlicher Nutzer, laeuft
#      nach 20 s noch, zeigt sein Fenster "Humanitl" und meldet keinen
#      Startfehler (faengt Bibliotheken, die erst per dlopen kommen, und
#      Ausnahmen im Dart-Code);
#      die Desktop-Datei ist gueltig (`desktop-file-validate`);
#   5. nichts liegt unter /usr/local, /home, /root, /etc oder /var;
#   6. Dienst- und Socket-Unit liegen unter /usr/lib/systemd/user, ohne die
#      Marke von `daemon install`, die PNG-Symbole haben ihre Groesse, und
#      `humanitl daemon install` plant nur den Socket des Pakets, ohne eine
#      Kopie unter ~/.config zu schreiben (HUM-053);
#   7. Generator und AppArmor-Profil liegen im Paket, und das Profil nennt nur
#      die zwei Programme (GitHub #343); wie beide auf einem gesperrten
#      Ubuntu wirken, prueft `check-restricted-userns.sh`;
#   8. nach `apt-get remove --purge` ist keine Datei des Pakets mehr da, und
#      nirgends im Dateisystem steht noch etwas mit "humanitl" im Namen.
set -euo pipefail

[[ $# -eq 2 ]] || { echo "usage: $0 <deb> <0.Y.Z>" >&2; exit 2; }
deb="$(readlink -f "$1")"
version="$2"
[[ "$(id -u)" -eq 0 ]] || { echo "error: run as root inside a throwaway container" >&2; exit 1; }
[[ -f /.dockerenv || -f /run/.containerenv || "${HUMANITL_CHECK_IN_CONTAINER:-}" == 1 ]] \
  || { echo "error: this does not look like a container; refusing to install here" >&2; exit 1; }

export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
# Das Werkzeug der Pruefung kommt vor der Bestandsaufnahme, damit es nicht als
# Rest des Pakets zaehlt.
apt-get install -y -qq --no-install-recommends desktop-file-utils file xvfb xauth x11-utils procps python3 >/dev/null
# Die Anwendung startet nie als root; der Starttest laeuft als eigener Nutzer.
id smoke >/dev/null 2>&1 || useradd --create-home smoke

# /home/smoke bleibt aussen vor: Was die Anwendung beim Starttest in ihrem
# Heimatverzeichnis anlegt, sind Nutzerdaten, keine Dateien des Pakets.
snapshot() {
  find / -xdev \( -path /proc -o -path /sys -o -path /dev -o -path /tmp -o -path /run \
    -o -path /var/cache -o -path /var/lib/apt -o -path /var/lib/dpkg -o -path /var/log \
    -o -path /home/smoke \) -prune \
    -o -print 2>/dev/null | sort
}
snapshot >/tmp/before.txt

echo "== install"
apt-get install -y --no-install-recommends "$deb"

echo "== files of the package"
dpkg -L humanitl | sort >/tmp/owned.txt
wc -l </tmp/owned.txt
bad="$(grep -E '^/(usr/local|home|root|etc|var|opt)(/|$)' /tmp/owned.txt || true)"
if [[ -n "$bad" ]]; then
  echo "error: the package installs outside /usr:" >&2
  echo "$bad" >&2
  exit 1
fi

# Die Handbuchseiten (GitHub #137): gepackt unter /usr/share/man/man1, eine je
# Befehl. Gelesen aus dem Paket, nicht von der Platte: Ein schlankes Abbild
# darf /usr/share/man beim Installieren auslassen (dpkg path-exclude).
echo "== manual pages"
dpkg-deb --fsys-tarfile "$deb" | tar -t | sed 's|^\./|/|' | grep '^/usr/share/man/man1/.' | sort >/tmp/man.txt
for page in humanitl humanitl-run humanitl-go humanitl-sandbox-check; do
  grep -qxF "/usr/share/man/man1/$page.1.gz" /tmp/man.txt \
    || { echo "error: the package has no /usr/share/man/man1/$page.1.gz" >&2; exit 1; }
done
page="$(dpkg-deb --fsys-tarfile "$deb" | tar -xO ./usr/share/man/man1/humanitl.1.gz | zcat)"
grep -q '^\.TH humanitl 1 ' <<<"$page" \
  || { echo "error: /usr/share/man/man1/humanitl.1.gz is no manual page of humanitl" >&2; exit 1; }
echo "$(wc -l </tmp/man.txt) manual pages under /usr/share/man/man1"

echo "== typefaces"
"$(dirname "$0")/../release/check-fonts.sh" /usr/lib/humanitl/data/flutter_assets

echo "== libraries"
missing=0
while IFS= read -r f; do
  [[ -f "$f" && ! -L "$f" ]] || continue
  if file -b "$f" | grep -q '^ELF'; then
    # Die Plugin-Bibliotheken des Bundles tragen keinen RUNPATH; sie finden
    # libflutter_linux_gtk.so, weil die Anwendung sie ueber ihren eigenen
    # RUNPATH ($ORIGIN/lib) schon geladen hat. ldd sieht sie einzeln, also
    # bekommt es denselben Suchpfad.
    if LD_LIBRARY_PATH=/usr/lib/humanitl/lib ldd "$f" 2>&1 | grep 'not found'; then
      echo "error: $f misses a library" >&2
      missing=1
    fi
  fi
done </tmp/owned.txt
[[ "$missing" -eq 0 ]] || exit 1
echo "every ELF file of the package finds its libraries"

echo "== versions"
for name in humanitl humanitld; do
  exe="$name"
  [[ "$name" == humanitld ]] && exe=/usr/lib/humanitl/bin/humanitld
  got="$("$exe" --version)"
  if [[ "$got" != "$name $version" ]]; then
    echo "error: $exe --version prints '$got', expected '$name $version'" >&2
    exit 1
  fi
  echo "ok: $got"
done
command -v humanitl-app >/dev/null || { echo "error: humanitl-app is not on PATH" >&2; exit 1; }

echo "== the app starts"
# ldd sieht nur gelinkte Bibliotheken. Was die Engine mit dlopen nachlaedt
# (libEGL, libGLESv2), faellt erst beim Start auf. Vier Bedingungen, alle
# muessen gelten:
#
# 1. `timeout` sitzt innerhalb von xvfb-run und umschliesst nur die
#    Anwendung. Exit 124 heisst also: die Anwendung selbst lief nach 20 s
#    noch. Haengt xvfb-run (Display, xauth, Xvfb), greift der aeussere
#    timeout 90, und dann fehlt der Exit-Code der Anwendung ganz.
# 2. Innerhalb von 15 s erscheint ein Fenster mit dem Titel "Humanitl",
#    waehrend die Anwendung laeuft. Gefragt wird einmal je Sekunde, weil ein
#    kalter Start mit llvmpipe auf einem vollen Runner laenger dauern kann
#    als ein fester Zeitpunkt vorsieht. Den Titel setzt der Dart-Code
#    (`configureWindow` in app/lib/main.dart); der native Runner nennt das
#    Fenster "humanitl". Das Fenster beweist, dass Engine und Dart-Code
#    wirklich laufen, und nicht nur die GTK-Schleife. Stirbt die Anwendung
#    nach dem Fenster, faellt das ueber Bedingung 1 auf.
# 3. Die Engine meldet ihr Rendering-Backend (Impeller).
# 4. Die Ausgabe enthaelt keinen fatalen Fehler. Eine Flutter-Anwendung mit
#    einer unbehandelten Ausnahme bleibt in der GTK-Schleife haengen und
#    wuerde sonst ebenfalls mit 124 enden. Harmlose Zeilen, die GTK, GIO und
#    AT-SPI in einem Container ohne D-Bus schreiben ("Failed to load module",
#    "Failed to connect to bus"), zaehlen nicht.
#
# Nur mit dem, was das Paket verlangt (GitHub #328): xvfb zieht libgl1 nach,
# und damit faende die Anwendung libGL.so.1 auch dann, wenn das Paket keine
# der Bibliotheken verlangt, die sie mit dlopen laedt. Solange die Anwendung
# laeuft, liegen deshalb deren Dateien beiseite, wenn ihr Paket nicht zur
# Abhaengigkeitshuelle von humanitl gehoert. Xvfb hat libGL.so.1 da schon
# geladen; die Anwendung startet erst danach.
smoke_dir="$(mktemp -d)"
chown smoke "$smoke_dir"
closure="$(apt-cache depends --recurse --installed --no-recommends --no-suggests --no-conflicts \
  --no-breaks --no-replaces --no-enhances humanitl 2>/dev/null | grep -v '^ ' | sed 's/:.*//' | sort -u)"
hidden=()
restore_libs() {
  local f
  for f in "${hidden[@]}"; do mv -f "$f.hidden-by-check" "$f"; done
  hidden=()
}
trap restore_libs EXIT
# Kann das Beiseitelegen nicht gelingen (eine Bibliothek ohne Paket, ein
# `mv`, das scheitert), ist der Start nichts wert: Er faende sie trotzdem.
# Dann sagt die Funktion es und gibt 1 zurueck.
hide_unrequired_libs() {
  local soname path owner f
  for soname in libGL.so.1 libOpenGL.so.0 libEGL.so.1 libGLESv2.so.2; do
    path="$(ldconfig -p | awk -v s="$soname" '$1 == s && /x86-64/ { print $NF; exit }')"
    [[ -n "$path" ]] || continue
    owner="$(dpkg -S "*/$(basename "$(readlink -f "$path")")" 2>/dev/null | head -n 1 | sed 's/[:,].*//')"
    if [[ -z "$owner" ]]; then
      echo "error: $path ($soname) belongs to no package; the start cannot be checked without it" >&2
      return 1
    fi
    grep -qxF "$owner" <<<"$closure" && continue
    for f in "$path" "$(readlink -f "$path")"; do
      [[ -e "$f" && ! -e "$f.hidden-by-check" ]] || continue
      if ! mv "$f" "$f.hidden-by-check"; then
        echo "error: could not set $f aside" >&2
        return 1
      fi
      hidden+=("$f")
    done
    echo "set aside while the app runs: $soname of $owner, which humanitl does not ask for"
  done
}
set +e
# shellcheck disable=SC2016 # Das innere Skript expandiert selbst, mit $1.
runuser -u smoke -- timeout 90 xvfb-run -a -s '-screen 0 1600x1000x24' sh -c '
  # Erst wenn die Bibliotheken beiseite liegen (Datei libs.ready); ohne
  # sie startet nichts.
  n=0
  while [ ! -e "$1/libs.ready" ] && [ ! -e "$1/libs.failed" ] && [ "$n" -lt 30 ]; do
    sleep 1
    n=$((n + 1))
  done
  [ -e "$1/libs.ready" ] || exit 3
  timeout 20 humanitl-app >"$1/app.log" 2>&1 &
  app=$!
  # Lebt der Prozess wirklich? `kill -0` genuegt nicht: Ist `timeout`
  # beendet, bleibt es bis zum `wait` unten ein Zombie, und `kill -0` auf
  # einen Zombie gelingt. `ps` zeigt ihn mit Status Z.
  running() {
    case "$(ps -o stat= -p "$app" 2>/dev/null)" in
      "" | Z*) return 1 ;;
      *) return 0 ;;
    esac
  }
  # Eine Frist nach der Uhr, nicht nach Durchlaeufen: Unter Last dauert ein
  # Durchlauf mehr als eine Sekunde.
  start=$(date +%s)
  while :; do
    sleep 1
    elapsed=$(( $(date +%s) - start ))
    [ "$elapsed" -lt 15 ] || break
    running || break
    if xwininfo -root -tree 2>/dev/null | grep -qF "\"Humanitl\":"; then
      # Treffer nur, wenn er vor der Frist kam und die Anwendung in diesem
      # Moment noch lief.
      elapsed=$(( $(date +%s) - start ))
      if [ "$elapsed" -lt 15 ] && running; then
        echo "$elapsed" >"$1/window.seen"
      fi
      break
    fi
  done
  echo "$(( $(date +%s) - start ))" >"$1/poll.seconds"
  xwininfo -root -tree >"$1/windows.txt" 2>&1
  wait "$app"
  echo "$?" >"$1/app.rc"
' smoke "$smoke_dir" >"$smoke_dir/xvfb-run.log" 2>&1 &
runner=$!
for _ in $(seq 30); do
  pgrep -u smoke -x Xvfb >/dev/null && break
  sleep 1
done
hide_failed=0
if hide_unrequired_libs; then
  touch "$smoke_dir/libs.ready"
else
  hide_failed=1
  touch "$smoke_dir/libs.failed"
fi
wait "$runner"
outer=$?
restore_libs
set -e
[[ "$hide_failed" -eq 0 ]] \
  || { echo "error: the app start was not checked, because nothing could be set aside (above)" >&2; exit 1; }
app_rc="$(cat "$smoke_dir/app.rc" 2>/dev/null || echo none)"
echo "window polling ended after $(cat "$smoke_dir/poll.seconds" 2>/dev/null || echo '?') s"
echo "--- output of humanitl-app (last 15 lines)"
tail -n 15 "$smoke_dir/app.log" 2>/dev/null || true
echo "---"
start_failed=0
if [[ "$app_rc" != 124 ]]; then
  echo "error: humanitl-app did not run for 20 s (app exit: $app_rc, xvfb-run exit: $outer)" >&2
  cat "$smoke_dir/xvfb-run.log" >&2
  start_failed=1
fi
window_after="$(cat "$smoke_dir/window.seen" 2>/dev/null || true)"
if [[ -z "$window_after" ]]; then
  echo "error: no window titled \"Humanitl\" within 15 s while the app ran; the Dart code did not get as far as configureWindow" >&2
  grep -i humanitl "$smoke_dir/windows.txt" >&2 2>/dev/null || true
  start_failed=1
fi
# Die Engine meldet ihr Rendering-Backend auch im Release-Bau, gemessen
# 2026-09-18: "Using the Impeller rendering backend (OpenGLESSDF)."
if ! grep -q "Using the Impeller rendering backend" "$smoke_dir/app.log" 2>/dev/null; then
  echo "error: the engine never reported its rendering backend" >&2
  start_failed=1
fi
# Unter Xvfb (GLX) stirbt die Anwendung ohne libGL.so.1 nicht, sie meldet
# nur "Failed to create OpenGL context: No GL implementation is available";
# unter Wayland bricht sie mit "Couldn't open libGL.so.1 or libOpenGL.so.0"
# ab (GitHub #328, gemessen 2026-12-23).
if grep -Ei "Unhandled exception|FlutterError|error while loading shared libraries|Couldn't open|No GL implementation" "$smoke_dir/app.log" >&2; then
  echo "error: humanitl-app reported a startup error (lines above)" >&2
  start_failed=1
fi
[[ "$start_failed" -eq 0 ]] || exit 1
rm -rf "$smoke_dir"
echo "humanitl-app ran for 20 s under Xvfb (exit 124), showed its window \"Humanitl\" after ${window_after} s, Impeller started, no fatal error"

echo "== desktop entry"
desktop-file-validate /usr/share/applications/dev.humanitl.humanitl.desktop
echo "desktop-file-validate: ok"

echo "== units"
grep -q '^ExecStart=/usr/lib/humanitl/bin/humanitld$' /usr/lib/systemd/user/humanitld.service \
  || { echo "error: the user unit does not start the packaged daemon" >&2; exit 1; }
echo "ExecStart points at the packaged daemon"
grep -q '^Type=notify$' /usr/lib/systemd/user/humanitld.service \
  || { echo "error: the user unit is not Type=notify" >&2; exit 1; }
grep -q '^ListenStream=%t/humanitl/daemon.sock$' /usr/lib/systemd/user/humanitld.socket \
  || { echo "error: the socket unit does not listen where the client looks" >&2; exit 1; }
for name in humanitld.service humanitld.socket; do
  if [[ "$(head -n 1 "/usr/lib/systemd/user/$name")" == "# humanitl daemon install: written by Humanitl" ]]; then
    echo "error: /usr/lib/systemd/user/$name carries the marker of daemon install; the package owns it" >&2
    exit 1
  fi
done
echo "both units are in place, Type=notify, ListenStream at %t/humanitl/daemon.sock, no marker"

echo "== AppArmor restriction of Ubuntu"
[[ -x /usr/lib/systemd/user-generators/humanitl ]] \
  || { echo "error: the user generator is missing or not executable" >&2; exit 1; }
grep -q '^PrivateUsers=no$' /usr/share/humanitl/systemd/humanitld-restricted-userns.conf \
  || { echo "error: the addition of the generator is missing" >&2; exit 1; }
[[ "$(grep '^profile ' /usr/share/humanitl/apparmor/humanitl)" \
  == 'profile humanitl /usr/lib/humanitl/bin/{humanitl,humanitld} flags=(unconfined) {' ]] \
  || { echo "error: the AppArmor profile does not name exactly the two programs" >&2; exit 1; }
echo "generator, addition and profile are in place"

echo "== icons"
for size in 64 128 256; do
  png="/usr/share/icons/hicolor/${size}x${size}/apps/humanitl.png"
  file -b "$png" | grep -q "^PNG image data, $size x $size," \
    || { echo "error: $png is not a ${size}x${size} PNG: $(file -b "$png" 2>&1)" >&2; exit 1; }
done
echo "PNG icons at 64, 128 and 256 pixels, plus the SVG under scalable"

echo "== daemon install finds the units of the package"
# Als gewoehnlicher Nutzer, mit --print: Es darf nichts geschrieben werden,
# und der Plan nennt nur den Socket des Pakets (HUM-164). Ohne systemd im Container
# gibt es kein systemctl; die Namen stehen trotzdem in `units`.
plan="$(runuser -u smoke -- env -i HOME=/home/smoke PATH=/usr/bin:/bin humanitl --json daemon install --print)"
echo "$plan"
PLAN="$plan" python3 - <<'PY'
import json, os, sys
plan = json.loads(os.environ["PLAN"])
want = {
    "action": "print",
    "unit": "/usr/lib/systemd/user/humanitld.service",
    "exec_start": "/usr/lib/humanitl/bin/humanitld",
    "units": ["humanitld.socket"],
}
bad = {key: (plan.get(key), value) for key, value in want.items() if plan.get(key) != value}
if bad:
    sys.exit(f"error: daemon install --print planned something else: {bad}")
PY
if [[ -e /home/smoke/.config/systemd ]]; then
  echo "error: daemon install --print wrote below /home/smoke/.config/systemd" >&2
  exit 1
fi
runuser -u smoke -- env -i HOME=/home/smoke PATH=/usr/bin:/bin humanitl daemon install --no-start
if [[ -e /home/smoke/.config/systemd ]]; then
  echo "error: daemon install wrote a user unit although the package brings its own" >&2
  exit 1
fi
echo "daemon install plans the socket of the package and writes no copy"

echo "== remove --purge"
apt-get remove --purge -y humanitl
apt-get autoremove --purge -y -qq >/dev/null
left=0
while IFS= read -r f; do
  # Verzeichnisse wie /usr/bin gehoeren auch anderen Paketen.
  if [[ -e "$f" || -L "$f" ]] && ! [[ -d "$f" && ! -L "$f" ]]; then
    echo "left behind: $f" >&2
    left=1
  fi
done </tmp/owned.txt
for dir in /usr/lib/humanitl /usr/share/humanitl /usr/share/doc/humanitl; do
  if [[ -e "$dir" ]]; then
    echo "left behind: $dir" >&2
    left=1
  fi
done
snapshot >/tmp/after.txt
stray="$(comm -13 /tmp/before.txt /tmp/after.txt | grep -i humanitl || true)"
if [[ -n "$stray" ]]; then
  echo "left behind:" >&2
  echo "$stray" >&2
  left=1
fi
[[ "$left" -eq 0 ]] || exit 1
echo "after purge: no file of the package and nothing named humanitl remains"
other="$(comm -13 /tmp/before.txt /tmp/after.txt | head -n 20 || true)"
if [[ -n "$other" ]]; then
  echo "note: paths new since before the install (dependency triggers, not the package):"
  echo "$other"
fi
echo "== check-install: passed"
