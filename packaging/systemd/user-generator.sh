#!/bin/sh
# systemd generator of the humanitl package (GitHub #343), run by the service
# manager of every user at login and at each daemon-reload.
#
# Where AppArmor restricts user namespaces, humanitld.service cannot start
# with all of its hardening. There this script adds the drop-in that takes
# back exactly the lines that need a namespace. Everywhere else it adds
# nothing, and the unit runs as shipped.
#
# It writes only below the directory systemd names in $1, which is empty at
# every run, so nothing of it outlives the restriction. A drop-in of the same
# name in ~/.config/systemd/user/humanitld.service.d wins over this one. The
# name sorts last, because a line like ReadWritePaths= in a drop-in of the
# person would ask for a namespace again.
#
# Whatever fails, a login and a daemon-reload go on: no addition, exit 0.
PATH=/usr/bin:/bin
switch=/proc/sys/kernel/apparmor_restrict_unprivileged_userns
addition=/usr/share/humanitl/systemd/humanitld-restricted-userns.conf

value=0
[ -r "$switch" ] && read -r value <"$switch" 2>/dev/null
if [ "$value" = 1 ] && [ -r "$addition" ] && [ -n "${1:-}" ]; then
  dir=$1/humanitld.service.d
  mkdir -p "$dir" 2>/dev/null &&
    ln -s "$addition" "$dir/zz-humanitl-restricted-userns.conf" 2>/dev/null
fi
exit 0
