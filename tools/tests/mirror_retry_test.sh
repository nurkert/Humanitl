#!/usr/bin/env bash
# Test fuer tools/mirror-retry.sh und seinen Platz in
# tools/tests/install_sh_containers.sh (GitHub #338), ohne Container.
#
# Die Paketmanager sind Stellvertreter vorn im PATH: Sie schreiben jeden
# Aufruf in ein Protokoll und scheitern die ersten $FAILS Male. Geprueft wird
# der Abschnitt "prepare the container" aus dem Skript selbst, nicht eine
# Abschrift. Die Container-Engine ist ebenfalls ein Stellvertreter, der nur
# einen Exit-Code liefert.
#
# Mutationsbeweis: Mit nur einer Pause in MIRROR_PAUSES (zwei Versuche) wird
# "fails twice" rot; der Test fuehrt das selbst vor.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
containers="$here/install_sh_containers.sh"
export MIRROR_RETRY="$here/../mirror-retry.sh"

work="$(mktemp -d "${TMPDIR:-/tmp}/mirror-retry-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
fails=0
ok() { echo "ok   $1"; }
bad() {
  echo "FAIL $1: $2"
  fails=$((fails + 1))
}

mkdir -p "$work/bin"
cat > "$work/bin/zypper" << 'STUB'
#!/bin/sh
echo "$(basename "$0") $*" >> "$CALLS"
[ -z "${HANG:-}" ] || exec sleep 60
[ "$(wc -l < "$CALLS")" -gt "$FAILS" ]
STUB
chmod 755 "$work/bin/zypper"
cp "$work/bin/zypper" "$work/bin/apt-get"
cp "$work/bin/zypper" "$work/bin/dnf"

# Der Abschnitt des Containers, der Pakete holt, bis vor `useradd`.
{
  printf 'set -eu\nstep() { :; }\n'
  sed -n '/^step "prepare the container"$/,/^useradd /p' "$containers" | sed '$d'
} > "$work/prepare.sh"
grep -q '^esac$' "$work/prepare.sh" || { echo "mirror_retry_test: section not found" >&2; exit 2; }

# prepare <system> <fails>: setzt $code, $out und $calls.
prepare() {
  export CALLS="$work/calls" FAILS="$2" SYSTEM="$1"
  : > "$CALLS"
  code=0
  out="$(PATH="$work/bin:$PATH" TMPDIR="$work" MIRROR_PAUSES="${pauses:-0 0}" sh "$work/prepare.sh" 2>&1)" || code=$?
  calls="$(wc -l < "$CALLS")"
}

prepare opensuse 2
fails_twice="exit $code after $calls calls"
if [[ "$fails_twice" == "exit 0 after 3 calls" ]]; then ok "fails twice, then works"; else bad "fails twice, then works" "$fails_twice: $out"; fi

prepare opensuse 0
if [[ $code -eq 0 && $calls -eq 1 ]]; then ok "works at once: one call"; else bad "works at once" "exit $code after $calls calls"; fi

for system in opensuse fedora debian; do
  prepare "$system" 99
  if [[ $code -eq 75 && $calls -eq 3 && "$(tail -n 1 <<< "$out")" == *"the package mirror did not answer"* ]]; then
    ok "fails always on $system"
  else
    bad "fails always on $system" "exit $code after $calls calls: $out"
  fi
done

start=$SECONDS
HANG=1 MIRROR_TRY_SECONDS=1 prepare opensuse 99
if [[ $code -eq 75 && $calls -eq 3 && $((SECONDS - start)) -lt 30 ]]; then
  ok "a mirror that hangs is given up on"
else
  bad "a mirror that hangs" "exit $code after $calls calls, $((SECONDS - start)) s"
fi

pauses=0 prepare opensuse 2
if [[ "exit $code after $calls calls" != "$fails_twice" ]]; then ok "mutation: two tries are not enough"; else bad mutation "still green"; fi

# Nur die Vorbereitung wiederholt etwas.
outside="$(sed '/^step "prepare the container"$/,/^useradd /d' "$containers" | grep -c '"\$mirror"' || :)"
if [[ "$outside" -eq 0 ]]; then ok "no checked step is repeated"; else bad "no checked step is repeated" "$outside uses outside the preparation"; fi

# Die letzte Zeile des ganzen Laufs.
cat > "$work/bin/engine" << 'STUB'
#!/bin/sh
exit "$ENGINE_EXIT"
STUB
chmod 755 "$work/bin/engine"
mkdir -p "$work/assets"
(
  cd "$work/assets"
  for f in humanitl_9.9.9_amd64.deb humanitl-9.9.9-1.x86_64.rpm humanitl-9.9.9-linux-x86_64.tar.gz; do echo "$f" > "$f"; done
  sha256sum humanitl* > SHA256SUMS
)
run_all() {
  code=0
  out="$(ENGINE="$work/bin/engine" ENGINE_EXIT="$1" INSTALL_ASSETS="$work/assets" INSTALL_VERSION=9.9.9 TMPDIR="$work" \
    "$containers" opensuse 2>&1)" || code=$?
  last="$(tail -n 1 <<< "$out")"
}
run_all 75
if [[ $code -eq 1 && "$last" == *"preparing failed on opensuse; most likely the package mirror did not answer" ]]; then ok "the job is red and its last line names the mirror"; else bad "last line" "exit $code: $last"; fi
run_all 1
if [[ $code -eq 1 && "$last" == *"red on opensuse" ]]; then ok "another failure does not blame the mirror"; else bad "another failure" "exit $code: $last"; fi
run_all 0
if [[ $code -eq 0 ]]; then ok "green stays green"; else bad "green" "exit $code: $last"; fi

if [[ $fails -ne 0 ]]; then
  echo "mirror_retry_test: $fails failed"
  exit 1
fi
echo "mirror_retry_test: all green"
