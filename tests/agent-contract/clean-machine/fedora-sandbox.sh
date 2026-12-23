#!/usr/bin/env bash
# Eine Sandbox auf Fedora (GitHub #346), im Container des Jobs `clean-machine`.
#
# Aufruf, als root im Container: fedora-sandbox.sh <.deb>
#
# Unter Fedora ist `/etc/ssl/certs/ca-certificates.crt` ein Verweis auf
# `/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem`, und `bwrap` 0.13 hängt
# nicht auf einen Verweis ein; daran scheiterte jede Sandbox. Ein RPM baut die
# CI nicht, die Programme kommen deshalb aus dem .deb, ausgepackt mit `ar`
# und `tar`; geprüft wird nicht das Paket, sondern der Start auf dem Userland
# von Fedora, mit seinem bwrap. Als gewöhnlicher Nutzer startet
# `humanitl doctor --probe` eine leere Sandbox, und deren Zeile `probe` muss
# `ok` sein. Welche Datei unter den üblichen Pfaden liegt, prüft esc-2
# (`ca_bundle_everywhere`) auf dem Läufer.
set -euo pipefail

deb="$1"
user=contract

say() { printf 'clean-machine (fedora): %s\n' "$*"; }
die() {
    printf 'clean-machine (fedora): FAILED: %s\n' "$*" >&2
    if [ "${GITHUB_ACTIONS:-}" = true ]; then
        printf '::error title=fedora sandbox::%s\n' "$(printf '%.3000s' "$*" | tr '\n' ' ')" >&2
    fi
    exit 1
}

. /etc/os-release
say "system: $PRETTY_NAME, kernel $(uname -r)"
dnf install -y -q bubblewrap binutils zstd xz tar ca-certificates util-linux python3 \
    > /tmp/dnf.log 2>&1 || die "the tools do not install: $(tail -n 20 /tmp/dnf.log)"
say "$(bwrap --version)"

link="$(readlink /etc/ssl/certs/ca-certificates.crt || true)"
[ -n "$link" ] || die "/etc/ssl/certs/ca-certificates.crt is no link here; the test would prove nothing"
say "/etc/ssl/certs/ca-certificates.crt -> $link"

unpacked="$(mktemp -d)"
(cd "$unpacked" && ar x "$deb") || die "ar cannot unpack $deb"
tar -xf "$unpacked"/data.tar.* -C / || die "the data of $deb does not unpack"

useradd --create-home --shell /bin/bash "$user"
uid="$(id -u "$user")"
install -d -m 0700 -o "$user" -g "$user" "/run/user/$uid"
as_user() {
    runuser -u "$user" -- env HOME="/home/$user" XDG_RUNTIME_DIR="/run/user/$uid" "$@"
}

as_user humanitl --json doctor --probe > /tmp/doctor.json 2> /tmp/doctor.err || true
if [ -n "${CONTRACT_201_KEEP:-}" ]; then
    install -d -m 0777 "$CONTRACT_201_KEEP"
    cp /tmp/doctor.json /tmp/doctor.err "$CONTRACT_201_KEEP/" 2> /dev/null || true
fi
python3 - /tmp/doctor.json <<'PY' || die "the probe start on Fedora: $(cat /tmp/doctor.json /tmp/doctor.err)"
import json, sys
report = json.load(open(sys.argv[1]))
probes = [
    (group["name"], check)
    for group in report["backends"]
    if group["name"] == "bwrap"
    for check in group["checks"]
    if check["id"] == "probe"
]
for name, check in probes:
    print(f"clean-machine (fedora): {name} probe {check['status']}: {check['evidence']}")
sys.exit(0 if probes and all(check["status"] == "ok" for _, check in probes) else 1)
PY

say "green"
