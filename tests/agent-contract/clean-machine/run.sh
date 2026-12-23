#!/usr/bin/env bash
# Der Vertragstest jedes Agenten auf frischen Distributionen (GitHub #201),
# der Job `clean-machine` in .github/workflows/ci.yml.
#
# Aufruf: tests/agent-contract/clean-machine/run.sh <.deb> [debian|ubuntu|fedora]...
#   ohne System alle drei; Protokolle unter target/clean-machine/<system>/
#
# Fedora (GitHub #346) läuft nicht den Vertragstest, sondern
# `fedora-sandbox.sh`: einen Probestart auf dem Userland von Fedora, dessen
# Bundle-Pfad ein Verweis ist.
#
# Je System ein frischer Container aus dem Abbild, festgelegt über seinen
# Digest wie in tools/tests/install_sh_containers.sh: Debian stable (trixie)
# und Ubuntu LTS (24.04). Darin `in-container.sh`: das Paket installieren,
# `humanitl doctor` als gewöhnlicher Nutzer, dann `walk.sh` durch
# Hintergrunddienst und Kommandozeile des Pakets.
#
# Was das beweist und was nicht: Paket, Abhängigkeiten, Doktor und der Weg
# jedes Agenten (Installation in Isolation, Anmeldung, zwei Sitzungen) auf
# dem Userland einer frischen Distribution, mit ihrem bwrap, ihrem Python,
# ihrem npm. Der Kernel ist der des Läufers (Ubuntu 24.04), mit dessen
# Regel für unprivilegierte Nutzer-Namensräume, die der Job vorher öffnet
# wie die anderen Jobs mit bwrap. Docker legt um jeden Container eigene
# Grenzen, die eine Distribution auf einem Rechner nicht hat: sein
# seccomp-Profil verbietet `unshare` mit Nutzer-Namensraum, sein
# AppArmor-Profil `mount`, und seine maskierten Pfade unter /proc verhindern
# ein neues procfs. Diese drei Grenzen nimmt der Lauf weg
# (`--security-opt seccomp=unconfined`, `apparmor=unconfined`,
# `systempaths=unconfined`); keine Fähigkeit kommt hinzu, kein
# `--privileged`, und der Test selbst läuft als gewöhnlicher Nutzer ohne
# root. Nie lokal auf einem Arbeitsrechner fahren: Der Job in CI ist der
# Ort dafür.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../../.." && pwd)"

[ "$#" -ge 1 ] || { echo "usage: run.sh <.deb> [debian|ubuntu]..." >&2; exit 2; }
deb="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
[ -f "$deb" ] || { echo "run.sh: no package at $deb" >&2; exit 2; }
shift
systems=("$@")
[ "${#systems[@]}" -gt 0 ] || systems=(debian ubuntu fedora)

declare -A image=(
    [debian]='docker.io/library/debian:trixie-slim@sha256:a72b4433de1cf7d6bae0c4cee74d0547f58601a643b3375f070c51600d63b6b2'
    [ubuntu]='docker.io/library/ubuntu:24.04@sha256:b3cc40b72b93588182b5410f723c7aaf142363311c2aa993d8a453ddcbb3ae15'
    [fedora]='docker.io/library/fedora:44@sha256:43b29f65a41eb9c35e1cd5323e3bdf3b655c2357a9f4f1ff2f9c2798e5045d80'
)
declare -A script=(
    [debian]=in-container.sh
    [ubuntu]=in-container.sh
    [fedora]=fedora-sandbox.sh
)

command -v docker > /dev/null || { echo "run.sh: docker is missing" >&2; exit 1; }
failed=()
for system in "${systems[@]}"; do
    [ -n "${image[$system]:-}" ] || { echo "run.sh: unknown system $system" >&2; exit 2; }
    logs="$repo/target/clean-machine/$system"
    rm -rf "$logs"
    mkdir -p "$logs"
    chmod 0777 "$logs"
    echo "== $system: ${image[$system]}"
    if docker run --rm --pull=missing \
        --security-opt seccomp=unconfined \
        --security-opt apparmor=unconfined \
        --security-opt systempaths=unconfined \
        -v "$repo:/src:ro" \
        -v "$(dirname "$deb"):/deb:ro" \
        -v "$logs:/logs" \
        -e GITHUB_ACTIONS="${GITHUB_ACTIONS:-}" \
        -e CONTRACT_201_KEEP=/logs \
        "${image[$system]}" \
        bash "/src/tests/agent-contract/clean-machine/${script[$system]}" "/deb/$(basename "$deb")"; then
        echo "== $system: green"
    else
        echo "== $system: red"
        failed+=("$system")
    fi
done
if [ "${#failed[@]}" -gt 0 ]; then
    echo "run.sh: red on ${failed[*]}" >&2
    exit 1
fi
echo "run.sh: green on ${systems[*]}"
