#!/usr/bin/env bash
# Prueft das Paket auf einem Ubuntu, das Nutzer-Namensraeume ueber AppArmor
# sperrt, so wie es ausgeliefert ist (GitHub #343).
#
# Aufruf (als gewoehnlicher Nutzer mit sudo, nur in GitHub Actions):
#   check-restricted-userns.sh <deb>
#
# Nie auf einem echten Rechner ausfuehren: Das Skript installiert mit sudo,
# entfernt danach mit `--purge` und startet den Daemon des Nutzers. Es weigert
# sich ausserhalb von GitHub Actions.
#
#   1. Die Sperre ist an und wird nie angefasst; ein fremdes `bwrap` scheitert.
#   2. Eine alte Fassung installieren, deren Dienst hier nicht startet,
#      darueber die neue, `humanitl daemon install`, und der Dienst laeuft, unter
#      dem Profil des Pakets und mit dem Teil der Haertung, der ohne
#      Namensraum geht.
#   3. Eine Sitzung laeuft in der Sandbox; das fremde `bwrap` scheitert weiter.
#   4. Ohne das Profil laeuft der Dienst weiter, und der Doctor nennt den
#      Befehl; der Befehl aus dem Doctor bringt es zurueck. Keine Zahl von
#      Neustarts sperrt den Dienst (`StartLimitIntervalSec=0` in der Unit).
#   5. `purge` nimmt Profil und Generator mit.
set -euo pipefail

[[ $# -eq 1 ]] || { echo "usage: $0 <deb>" >&2; exit 2; }
deb="$(readlink -f "$1")"
# Dieselbe alte Fassung mit derselben Pruefsumme wie check-upgrade.sh.
# shellcheck source=/dev/null
source <(grep '^OLD_[A-Z0-9]*=' "$(dirname "$0")/check-upgrade.sh")
[[ "${GITHUB_ACTIONS:-}" == true ]] \
  || { echo "error: this installs packages with sudo and runs only in GitHub Actions" >&2; exit 1; }
[[ "$(id -u)" -ne 0 ]] || { echo "error: run as the ordinary CI user, not as root" >&2; exit 1; }

uid="$(id -u)"
export XDG_RUNTIME_DIR="/run/user/$uid"
export DBUS_SESSION_BUS_ADDRESS="unix:path=$XDG_RUNTIME_DIR/bus"
export DEBIAN_FRONTEND=noninteractive
switch=/proc/sys/kernel/apparmor_restrict_unprivileged_userns
# Unter dem Heimatverzeichnis: Einen Ordner anderswo haengt die Sandbox nur
# ein, wenn ein Mensch ihn nennt (SANDBOX_006).
project="$(mktemp -d "$HOME/humanitl-check.XXXXXX")"
old="$(mktemp -d)"
trap 'rm -rf "$project" "$old"' EXIT

die() {
  echo "error: $*" >&2
  systemctl --user show humanitld.service >&2 \
    -p ActiveState -p SubState -p Result -p ExecMainStatus -p NRestarts -p StartLimitIntervalUSec || true
  systemctl --user status --no-pager humanitld.service >&2 || true
  journalctl --user -u humanitld.service --no-pager -n 40 >&2 || true
  exit 1
}

foreign_bwrap_is_blocked() {
  if bwrap --unshare-user --unshare-net --ro-bind / / true 2>/dev/null; then
    die "bwrap started by somebody else gets a user namespace; the profile is too wide"
  fi
}

# Der Befund zu den Namensraeumen, als "code|befehl".
userns_finding() {
  { humanitl --json doctor || true; } | python3 -c '
import json, sys
for check in json.load(sys.stdin)["checks"]:
    if check["id"] == "userns":
        found = check.get("diagnostic") or {}
        fix = found.get("fix") or {}
        print(found.get("code", check["status"]), json.dumps(fix), sep="|")
'
}

echo "== 1. the restriction is on"
[[ "$(cat "$switch")" == 1 ]] || die "$switch is not 1; this machine proves nothing"

echo "== 2. over $OLD_VERSION, whose service cannot start here, and the new one runs"
curl -fsSL --retry 3 -o "$old/old.deb" "$OLD_URL"
echo "$OLD_SHA256  $old/old.deb" | sha256sum -c -
chmod 0755 "$old"
sudo apt-get install -y --no-install-recommends "$old/old.deb"
sudo loginctl enable-linger "$USER"
for _ in $(seq 60); do
  systemctl --user show-environment >/dev/null 2>&1 && break
  sleep 1
done
systemctl --user show-environment >/dev/null || die "no service manager for this user after 60 s"
humanitl daemon install || true
if humanitl daemon status >/dev/null 2>&1; then
  die "the service of $OLD_VERSION runs with the restriction on; this step proves nothing"
fi
sudo apt-get install -y --no-install-recommends --allow-downgrades "$deb"
foreign_bwrap_is_blocked
humanitl daemon install || die "daemon install failed"
humanitl daemon status || die "the daemon does not answer"
pid="$(systemctl --user show -p MainPID --value humanitld.service)" || die "no main process"
[[ "$(cat "/proc/$pid/attr/current")" == "humanitl (unconfined)" ]] \
  || die "the daemon runs as '$(cat "/proc/$pid/attr/current")', not under the profile of the package"
grep -q '^NoNewPrivs:[[:space:]]*1$' "/proc/$pid/status" || die "the service lost NoNewPrivileges"
grep -q '^Seccomp:[[:space:]]*2$' "/proc/$pid/status" || die "the service lost its system call filters"

echo "== 3. a session in the sandbox"
# shellcheck disable=SC2016 # gerechnet wird in der Sandbox
said="$(cd "$project" && humanitl run --direct --yes -- sh -c 'echo inside-$((40 + 2))' 2>&1)" \
  || die "no session started: $said"
grep -q 'inside-42' <<<"$said" || die "the session said nothing: $said"
foreign_bwrap_is_blocked
[[ "$(cat "$switch")" == 1 ]] || die "something turned the restriction off"

echo "== 4. without the profile the doctor has the command"
sudo apparmor_parser -R /etc/apparmor.d/humanitl
systemctl --user restart humanitld.service || die "the service needs the profile to start"
finding="$(userns_finding)"
echo "$finding"
[[ "$finding" == SANDBOX_058* && "$finding" == *"sudo apparmor_parser -r /etc/apparmor.d/humanitl"* ]] \
  || die "the doctor does not name the profile: $finding"
sudo apparmor_parser -r /etc/apparmor.d/humanitl
systemctl --user try-restart humanitld.service || die "the service did not restart with the profile"
[[ "$(userns_finding)" == ok* ]] || die "the command of the doctor did not help: $(userns_finding)"
for i in 1 2 3 4 5 6; do
  systemctl --user restart humanitld.service || die "restart $i of 6 in a row was refused"
done
humanitl daemon status || die "the daemon does not answer after six restarts"

echo "== 5. purge"
systemctl --user stop humanitld.socket humanitld.service || die "the service did not stop"
sudo apt-get remove --purge -y humanitl
for left in /etc/apparmor.d/humanitl /var/lib/humanitl /usr/lib/systemd/user-generators/humanitl; do
  [[ ! -e "$left" ]] || die "left behind: $left"
done
if sudo grep -q '^humanitl ' /sys/kernel/security/apparmor/profiles; then
  die "the profile is still loaded"
fi
# `purge` laesst die Daten des Nutzers stehen, und so soll es sein. Der naechste
# Schritt desselben Laeufers (`check-upgrade.sh`) installiert eine alte Fassung,
# die eine Aufzeichnung der neuen nicht liest (RECORDER_001). Geloescht wird nur
# hier, im Wegwerf-Laeufer von GitHub Actions (siehe oben).
systemctl --user reset-failed humanitld.service humanitld.socket 2>/dev/null || true
rm -rf "$HOME/.local/share/humanitl" "$HOME/.local/state/humanitl" \
  "$HOME/.config/humanitl" "$HOME/.cache/humanitl"
echo "== check-restricted-userns: service and session run with the restriction on"
