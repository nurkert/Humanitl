#!/usr/bin/env bash
# Eine frische Maschine im Container (GitHub #201): das gebaute Paket
# installieren, als gewöhnlicher Nutzer `humanitl doctor`, dann der
# Vertragstest jedes Agenten durch Hintergrunddienst und Kommandozeile des
# Pakets (`walk.sh`).
#
# Aufruf, als root im Container: in-container.sh <.deb>
# Das Repository liegt nur lesbar unter /src (für die Stellvertreter und die
# Skripte des Tests); `CONTRACT_201_KEEP` nennt ein Verzeichnis für die
# Protokolle.
#
# Was installiert wird, in dieser Reihenfolge:
# 1. nur das Paket mit seinen Abhängigkeiten (`Depends`, ohne `Recommends`),
#    und danach läuft der Doktor: Er muss Sandbox-Backend, Namensräume,
#    seccomp und Laufzeitordner grün melden, ehe irgendein Werkzeug des Tests
#    dazukommt;
# 2. die Werkzeuge des Tests (python3, openssl, iproute2 für den eigenen
#    Netz-Namensraum) und, was ein Mensch für die Agenten braucht: `curl`
#    (eine Empfehlung des Pakets, das Installationsskript der Anbieter lädt
#    damit) sowie `npm` und `node` für die Agenten, deren Anbieter ein
#    npm-Paket ausliefert.
set -euo pipefail

deb="$1"
src=/src
user=contract
export DEBIAN_FRONTEND=noninteractive

say() { printf 'clean-machine: %s\n' "$*"; }
die() {
    printf 'clean-machine: FAILED: %s\n' "$*" >&2
    if [ "${GITHUB_ACTIONS:-}" = true ]; then
        printf '::error title=clean machine::%s\n' "$(printf '%.3000s' "$*" | tr '\n' ' ')" >&2
    fi
    exit 1
}

. /etc/os-release
say "system: $PRETTY_NAME, kernel $(uname -r)"

apt-get update -qq
apt-get install -y -qq --no-install-recommends "$deb" > /tmp/apt-package.log 2>&1 ||
    die "the package does not install: $(tail -n 20 /tmp/apt-package.log)"
say "installed: $(dpkg-query -W -f '${Package} ${Version}' humanitl)"

useradd --create-home --shell /bin/bash "$user"
uid="$(id -u "$user")"
install -d -m 0700 -o "$user" -g "$user" "/run/user/$uid"
as_user() {
    runuser -u "$user" -- env HOME="/home/$user" XDG_RUNTIME_DIR="/run/user/$uid" \
        GITHUB_ACTIONS="${GITHUB_ACTIONS:-}" CONTRACT_201_KEEP="${CONTRACT_201_KEEP:-}" "$@"
}

# The doctor on the machine as the package leaves it, before any tool of the
# test: no background service yet, so it runs its checks in its own process.
as_user humanitl --json doctor > /tmp/doctor.json 2> /tmp/doctor.err || true
apt-get install -y -qq --no-install-recommends python3 openssl iproute2 util-linux \
    curl ca-certificates nodejs npm > /tmp/apt-tools.log 2>&1 ||
    die "the tools of the test do not install: $(tail -n 20 /tmp/apt-tools.log)"
python3 - /tmp/doctor.json <<'PY' || die "humanitl doctor on the fresh machine: $(cat /tmp/doctor.json /tmp/doctor.err)"
import json, sys
report = json.load(open(sys.argv[1]))
status = {check["id"]: check["status"] for check in report["checks"]}
print("clean-machine: doctor (" + report["source"] + ") " +
      ", ".join(f"{k}={v}" for k, v in sorted(status.items())))
bad = [name for name in ("bwrap", "userns", "seccomp", "runtime_dir") if status.get(name) != "ok"]
sys.exit(1 if bad else 0)
PY

if [ -n "${CONTRACT_201_KEEP:-}" ]; then
    install -d -m 0777 "$CONTRACT_201_KEEP"
    cp /tmp/doctor.json /tmp/apt-package.log "$CONTRACT_201_KEEP/" 2> /dev/null || true
fi
as_user "$src/tests/agent-contract/clean-machine/walk.sh"
