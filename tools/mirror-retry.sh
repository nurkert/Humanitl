#!/bin/sh
# Fuehrt einen Aufruf des Paketmanagers aus und wiederholt ihn, wenn der
# Paketspiegel nicht antwortet (GitHub #338).
#
# Aufruf: mirror-retry.sh <befehl> [<argument>...]
#
# Drei Versuche, jeder hoechstens 90 Sekunden, dazwischen 5 und 15 Sekunden
# Pause. Nur fuer die Vorbereitung eines Containers: Ein Schritt, den ein Test
# prueft, laeuft nie hierdurch, sonst verdeckte die Wiederholung seinen Fehler.
#
# Exit 0, sobald ein Versuch gelingt; nach dem letzten 75 (EX_TEMPFAIL), damit
# der Aufrufer eine gescheiterte Vorbereitung von einem Befund unterscheidet.
# Meist hat dann der Spiegel nicht geantwortet; den Fehler des Paketmanagers
# zeigt seine eigene Ausgabe darueber.
#
# Laeuft in jedem Abbild von tools/tests/install_sh_containers.sh, also nur
# POSIX-sh und `timeout` aus den coreutils.
#
# Umgebung, fuer den Test:
#   MIRROR_TRY_SECONDS  Zeit je Versuch
#   MIRROR_PAUSES       die Pausen; ihre Zahl plus eins ist die der Versuche
set -u
limit="${MIRROR_TRY_SECONDS:-90}"
pauses="${MIRROR_PAUSES:-5 15}"

try=1
for pause in $pauses last; do
  timeout -k 10 "$limit" "$@" && exit 0
  code=$?
  [ "$pause" != last ] || break
  echo "mirror-retry: try $try of '$1' ended with exit $code, next try in $pause s" >&2
  sleep "$pause"
  try=$((try + 1))
done
echo "mirror-retry: '$*' failed $try times, last with exit $code; most likely the package mirror did not answer" >&2
exit 75
