# shellcheck shell=sh
# Das AppArmor-Profil des Pakets (GitHub #343): `postinst` legt es ab und
# laedt es, `postrm` entlaedt und entfernt es. Wie `maintscript-users.sh` kein
# eigenstaendiges Skript, sondern ein Teil, den `maintscripts.sh` einsetzt;
# er benutzt dessen `humanitl_note`.
#
# Kein conffile: dpkg legte es auch dort ab, wo AppArmor die Regel `userns`
# nicht kennt (Debian 12), und dessen apparmor.service scheiterte dann bei
# jedem Start daran. Hier kommt es nur dorthin, wo der Kernel den Schalter
# hat, AppArmor die Sprache spricht und `apparmor_parser` die Datei annimmt.
# Fuer die Datei gelten sonst die Regeln eines conffiles: Eine geaenderte
# behaelt ihre Fassung, eine geloeschte bleibt geloescht, `purge` raeumt auf.
# Was zuletzt abgelegt wurde, steht als Kopie in $HUMANITL_AA_RECORD.
#
# Nichts davon bricht eine Installation ab. Fehlt das Profil am Ende, laeuft
# der Dienst trotzdem, und `humanitl doctor` nennt den Befehl.
HUMANITL_AA_SWITCH=${HUMANITL_AA_SWITCH:-/proc/sys/kernel/apparmor_restrict_unprivileged_userns}
HUMANITL_AA_DIR=${HUMANITL_AA_DIR:-/etc/apparmor.d}
HUMANITL_AA_SHIPPED=${HUMANITL_AA_SHIPPED:-/usr/share/humanitl/apparmor/humanitl}
HUMANITL_AA_RECORD=${HUMANITL_AA_RECORD:-/var/lib/humanitl/apparmor-profile}

# Ob dieser Lauf den Kernel des Rechners meint und nicht den des Wirts.
humanitl_profile_kernel() {
  command -v apparmor_parser >/dev/null 2>&1 || return 1
  ! systemd-detect-virt --chroot --quiet </dev/null >/dev/null 2>&1
}

# shellcheck disable=SC2317 # `postinst` und `postrm` benutzen je einen Teil
humanitl_profile_install() {
  profile=$HUMANITL_AA_DIR/humanitl
  [ -e "$HUMANITL_AA_SWITCH" ] && [ -e "$HUMANITL_AA_DIR/abi/4.0" ] || return 0
  [ -r "$HUMANITL_AA_SHIPPED" ] && command -v apparmor_parser >/dev/null 2>&1 || return 0
  if [ -e "$HUMANITL_AA_RECORD" ] && [ ! -e "$profile" ]; then
    humanitl_note "$profile was deleted and stays deleted; without it no sandbox starts here, humanitl doctor has the command"
    return 0
  fi
  if [ -e "$profile" ] && ! cmp -s "$profile" "$HUMANITL_AA_SHIPPED" \
    && ! cmp -s "$profile" "$HUMANITL_AA_RECORD"; then
    humanitl_note "$profile was changed and stays as it is; the new version is $HUMANITL_AA_SHIPPED"
  elif ! apparmor_parser -Q -K "$HUMANITL_AA_SHIPPED" </dev/null >/dev/null 2>&1; then
    humanitl_note "this AppArmor does not accept $HUMANITL_AA_SHIPPED; it was not installed"
    return 0
  # Erst das Profil, dann die Kopie: Eine Kopie ohne Profil hiesse beim
  # naechsten Mal „geloescht und bleibt geloescht". Ueber eine Nachbardatei,
  # die AppArmor nie laedt, damit ein Fehler die alte Fassung stehen laesst.
  elif ! { install -T -m 0644 "$HUMANITL_AA_SHIPPED" "$profile.dpkg-new" \
    && mv -f "$profile.dpkg-new" "$profile" \
    && mkdir -p "${HUMANITL_AA_RECORD%/*}" \
    && install -m 0644 "$HUMANITL_AA_SHIPPED" "$HUMANITL_AA_RECORD"; }; then
    rm -f "$profile.dpkg-new"
    humanitl_note "$profile could not be written"
    return 0
  fi
  if [ -e "$HUMANITL_AA_DIR/disable/humanitl" ]; then
    humanitl_note "the AppArmor profile humanitl is disabled in $HUMANITL_AA_DIR/disable and stays so"
  elif humanitl_profile_kernel \
    && ! apparmor_parser -r -T -W "$profile" </dev/null >/dev/null 2>&1; then
    humanitl_note "the AppArmor profile could not be loaded; run: sudo apparmor_parser -r $profile"
  fi
  return 0
}

# humanitl_profile_remove <remove|purge>
# shellcheck disable=SC2317 # `postinst` und `postrm` benutzen je einen Teil
humanitl_profile_remove() {
  profile=$HUMANITL_AA_DIR/humanitl
  # Vor der Kopie gefragt: Nach `remove` ist sie fort, `purge` kommt spaeter.
  if [ "$1" = purge ]; then
    rm -f "$HUMANITL_AA_DIR/disable/humanitl"
  fi
  [ -e "$HUMANITL_AA_RECORD" ] || return 0
  # Entladen geht nach dem Namen; ohne die Datei tut es dieselbe Kopie.
  if humanitl_profile_kernel; then
    apparmor_parser -R "$HUMANITL_AA_RECORD" </dev/null >/dev/null 2>&1 || true
  fi
  if [ "$1" = purge ] || [ ! -e "$profile" ] || cmp -s "$profile" "$HUMANITL_AA_RECORD"; then
    rm -f "$profile" "$HUMANITL_AA_RECORD"
    rmdir "${HUMANITL_AA_RECORD%/*}" 2>/dev/null || true
  else
    humanitl_note "$profile was changed and stays; apt purge humanitl removes it"
  fi
  return 0
}
