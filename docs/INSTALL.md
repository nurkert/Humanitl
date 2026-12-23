# Installation: maintainer notes

Applies to: Humanitl 0.1

**To install Humanitl, read [the install guide](guides/install.md).** It covers
the prerequisites, the `.deb`, the `.rpm`, the AUR package, the AppImage, the
archive, the macOS disk image, enabling the user service, checking the
installation and uninstalling. How the
macOS app and its disk image are built is in `packaging/macos/` (HUM-326).

This page keeps what the guide leaves out: the APT repository, switching
between install forms, why the systemd unit is hardened the way it is, the
runtime directory without logind, building the packages and the manual test
matrix. Shipped code links to three sections of this page (`#hardening`,
`#xdg_runtime_dir-ohne-logind` and `#runtime-directory-on-macos`); all three
anchors stay.

## Install script

`install.sh` in the repository root is the universal installer behind
`curl -fsSL https://humanitl.de/install | sh` (HUM-528); the website build
copies it byte for byte to `/install` and renders a read page from the same
file. What it does per system and its options are in
[the install guide](guides/install.md#the-install-script). On Debian and Ubuntu
it sets up the APT repository below, with the same key, source line and file
names as the script on `apt.nurkert.de`, so either script can run after the
other.

On that path it downloads and checks everything before the first `sudo`: the
repository key `https://apt.nurkert.de/KEY.gpg` against the SHA-256 pinned in
`install.sh` (`apt_key_sha256` in `main`), and the release's `.deb` against
`SHA256SUMS`. The first installation is that checked `.deb`
(`apt-get install ./humanitl_<version>_amd64.deb`, dependencies from the
distribution); later versions come from the repository with `apt upgrade`. It
decodes the armored key itself and needs no gnupg.

When the repository key changes, the script refuses the new key until it is
updated: check the new key with
`curl -fsSL https://apt.nurkert.de/KEY.gpg | gpg --show-keys`, put
`curl -fsSL https://apt.nurkert.de/KEY.gpg | sha256sum` into `apt_key_sha256`
and the fingerprint into the comment above it, replace
`tools/tests/fixtures/install/apt-nurkert-KEY.gpg` with the new file (the test
checks that pin and fixture match), and publish the website. Today's key is
"Nurkert APT <apt@nurkert.de>", fingerprint
`0FE4 E9CF DD78 E971 5BBF 01F6 454A D85D A868 B52A`.

Its counterpart is `uninstall.sh`, behind
`curl -fsSL https://humanitl.de/uninstall | sh` (HUM-550), copied the same way
to `/uninstall` with a read page of its own. The helpers both need (output,
questions, `--yes`, `--dry-run`, the platform) sit between the two
`# ---- Shared by install.sh and uninstall.sh` markers and are the same bytes
in both files; `tools/tests/uninstall_sh_test.sh` compares them, so a change
goes into both. The uninstall script finds every installation instead of
guessing (dpkg, rpm, pacman, `INSTALLED-FILES` under the prefix, the app),
stops while an agent session runs, runs `humanitl daemon uninstall` while the
program is still there, removes the program the way it came and, on a question
of its own, the APT source and key. User data stays unless `--purge` is given;
the locations come from `humanitl config paths`, so the script carries no list
of its own. Versions up to 0.4.1 do not know that command; there `--purge`
stops before changing anything.

## APT repository

Every release also lands in the APT repository `apt.nurkert.de`, so later
versions arrive with `apt upgrade`. The universal script above sets it up; the
script on the repository server does the same, run as root:

```sh
curl -fsSL https://apt.nurkert.de/install/humanitl | sudo sh
humanitl daemon install
humanitl daemon status
```

The script places the signing key of the repository at
`/usr/share/keyrings/nurkert-archive-keyring.gpg`, the source at
`/etc/apt/sources.list.d/nurkert.list`, and installs the package. Whoever does
not trust a pipe into a root shell reads the script first, or takes the `.deb`
from the release page as the guide describes.

## The package in detail

The menu and the icon cache are updated by the triggers of `desktop-file-utils`
and `hicolor-icon-theme`. The package has two maintainer scripts, both about
the user service (HUM-284):

- `postinst` finds every user with a running systemd user manager
  (`loginctl list-users`, then `user@UID.service`; not in a chroot, not
  without systemd) and, as that user via `setpriv`, runs `systemctl --user
  daemon-reload`. If that user's `humanitld.service` is active and comes from
  the package, it runs `humanitl daemon retire-if-idle`: the background service itself
  decides, under the lock a start takes its claim with, that no agent session
  holds it, and from then on no session can start. Only after `retired` does
  `systemctl --user restart humanitld.service` start the new version. A
  session that runs keeps its background service; a background service from this version on ends by
  itself once the session is over, and the next connection starts the new
  program through the socket. Until then the app shows the version notice
  with a "Update background service" button. The background service of 0.0.6 does not know the
  request; for it `postinst` asks `humanitl --json daemon status` and runs
  `try-restart` only on `agent_session` `none`. That old background service reports
  `stopped` for the whole of a start, so a start that runs or begins before
  the restart can be cut off; only this one upgrade has that window. Every call as
  the user runs under a root-side `timeout`, separated from the terminal, and
  `policy-rc.d` returning 101 forbids the restart.
- `postrm` runs the same `daemon-reload` after `remove` and `purge`.
- Before that, `postinst` installs the AppArmor profile where the kernel has
  the switch of Ubuntu's restriction and AppArmor knows the rule `userns`
  (GitHub #343): from `/usr/share/humanitl/apparmor/humanitl` to
  `/etc/apparmor.d/humanitl`, checked with `apparmor_parser -Q` and then
  loaded. It is no conffile, because dpkg would also put it on Debian 12, whose
  AppArmor rejects it at every boot. The rules are those of a conffile all the
  same: a changed file stays, a deleted one stays deleted, `remove` deletes an
  unchanged one, `purge` deletes both. `/var/lib/humanitl/apparmor-profile` is
  the copy it compares with.

Neither ever fails the installation. Whatever did not work is written to the
journal (`journalctl -t humanitl`) and to the output of apt, with the command
to run by hand, usually `systemctl --user restart humanitld`.

`humanitl daemon install` enables only the socket, not the service (HUM-164).
Whoever ran `humanitl daemon install` before that change enabled the service
too; a new call does not remove that link, and the service keeps starting with
the session. That does no harm. To have it start on the first client only, run
`systemctl --user disable humanitld.service` once; the socket stays enabled.

## Switching between install forms

Whoever installed from the archive or the AppImage before still has the unit
that `humanitl daemon install` wrote under `~/.config/systemd/user/`. It hides
the unit of the package. `humanitl daemon install` from the package recognises
that unit by its first line, announces it, moves it and its enablement link
aside as `humanitld.service.bak` (or `.bak.1`, `.bak.2` and so on if the name is
taken) and restarts the service, so that the unit of the package runs. Under
`--no-start` or without `systemctl` it stays where it is, and the output says
that it still hides the packaged unit.

Moving it aside uses `renameat2` with `RENAME_NOREPLACE`. If `~/.config` lies on
NFS, which refuses that call with `EINVAL`, the command stops with `DAEMON_006`
and leaves everything as it was. A file without the first line of
`daemon install` is never touched; the command stops with `DAEMON_005`. That
file belongs to somebody else, who removes it or moves the changes into
`systemctl --user edit`.

## Hardening

`packaging/systemd/humanitld.service` is hardened as far as the sandbox allows.
Every line was measured on 2026-09-18 on Debian 14 with systemd 262 and
bubblewrap 0.12.0, with `systemd-run --user` and the same properties: the escape
tests (`tests/escape/run.sh`) pass under it with 124 of 124 cases, including the
three sandbox guarantees and the agent's terminal; a writable project under
`$HOME` is writable in the sandbox; node, python3 and java run under it. This
matters because **every child of the background service inherits the restrictions of the
unit**: the sandbox backend, the shim and the agent. What stands here applies to
the agent as well.

`systemd-analyze --user security --offline=true` on the unit with the path of
the package:

Overall exposure level: 3.8 (systemd 262, Debian 14, 2026-11-17; limit from HUM-053: 4.0)

The test `the_exposure_stays_at_or_below_the_documented_value` in
`daemon/bin/humanitl/src/cmd/unit.rs` reads the value above and measures the
unit again on every run where `systemd-analyze` can, and keeps both at 4.0 or
below.

### What is set

| Line | Reason |
|---|---|
| `Type=notify` | The background service sends `READY=1` as soon as token and socket are in place. |
| `NoNewPrivileges=yes` | bubblewrap runs without setuid through user namespaces and needs no new privileges. |
| `PrivateTmp=yes` | The background service's `/tmp` is its own. A project under `/tmp` is therefore invisible to it. |
| `ProtectSystem=strict` | In a user unit, everything is read-only afterwards except `$HOME`, the runtime directory and the API file systems (measured, not read). |
| `ReadWritePaths=-%h/.local/share/humanitl -%h/.config/humanitl -%t/humanitl` | The three directories of the background service, each with `-`, because systemd does not start a unit with a missing path. |
| `PrivateIPC=yes`, `PrivateMounts=yes`, `PrivateUsers=yes` | Own IPC and mount namespaces, only the own user visible. |
| `ProtectClock=yes`, `ProtectControlGroups=yes` | Clock and cgroups are none of the background service's business. |
| `ProtectProc=invisible` | Processes of other users are invisible. |
| `KeyringMode=private`, `LockPersonality=yes`, `RestrictRealtime=yes` | Standard hardening without effect on the sandbox. |
| `RestrictFileSystems=~@privileged-api` | No file systems such as `bpf` or `debugfs`. |
| `CapabilityBoundingSet=CAP_SYS_ADMIN` | A user service has no capabilities; the bound acts on programs with file capabilities. It must not be empty (see below). |
| `SystemCallFilter=@system-service @mount @sandbox sethostname`, `SystemCallErrorNumber=EPERM` | `@mount`, because bubblewrap mounts and calls `pivot_root`; `@sandbox`, because the shim sets its own seccomp filter with `seccomp(2)`; `sethostname`, because bubblewrap names the UTS namespace of the sandbox `sandbox` ("Can't set hostname to sandbox" without it). The host name of the machine does not change. |
| `SystemCallFilter=~@module` | `init_module`, `finit_module` and `delete_module` stay denied for the background service and every child. The allow list above does not reach them either; this line says so by name (HUM-529). |
| `RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6 AF_NETLINK` | bubblewrap needs `AF_NETLINK` for `lo` in the namespace, the proxy needs IPv4 and IPv6 to reach the destination. |

### What is left out on purpose

| Line | Measured consequence |
|---|---|
| `RestrictNamespaces` | bubblewrap: "No permissions to create a new namespace". The sandbox needs user, mnt, pid, net, ipc and uts. |
| `ProtectKernelTunables=yes` | bubblewrap: "Can't mount proc on /proc: Operation not permitted". A covered `/proc/sys` forbids a new `/proc`. |
| `ProtectKernelLogs=yes` | The same error, because of the covered `/proc/kmsg`. |
| `ProtectHostname=yes` | Harmless alone; together with the other lines the same error when `/proc` is mounted. |
| `RestrictSUIDSGID=yes` | bubblewrap: "Can't open source /usr: Function not implemented". |
| `MemoryDenyWriteExecute=yes` | Inherited by the agent: node (V8) aborts at start with "Check failed: 12 == (*__errno_location ())", as does every other JIT runtime. |
| `CapabilityBoundingSet=` (empty) | bubblewrap does not start. |
| `SystemCallArchitectures=native` | The shim checks its own filter with an x32 call of `socket` and dies of `SIGSYS`; the sandbox does not start (`SANDBOX_016`, "families not reported"). |
| `PrivateDevices=yes` | Without `/dev/ptmx` the background service opens no terminal for the agent (`TERM_002`, "cannot open a pseudo terminal"). |
| `UMask=0077` | Inherited by the agent: every file it creates in the project would get other permissions than without Humanitl. |
| `ProtectHome=read-only` | A project under `$HOME` would be read-only in the sandbox; `sandbox.work_mode = rw` is the default. |
| `ProcSubset=pid` | `humanitl doctor` reads `/proc/sys/kernel/*` and `/proc/modules`; those findings would be lost. |
| `ProtectKernelModules=yes` | Puts a read-only tmpfs over `/usr/lib/modules` in the background service's mount namespace. bubblewrap binds `/usr` recursively and carries that mount into the sandbox, where the shim refuses it as a mount outside the plan (`SANDBOX_049`): with Humanitl 0.4.0 no session started through the background service. The isolation level "Own kernel" also lost the modules of its guest kernel (`SANDBOX_045`). A user service has no `CAP_SYS_MODULE` and loads no module anyway; the module calls stay filtered (`SystemCallFilter=~@module`). Exposure 3.7 before, 3.8 without it (HUM-529). |
| `PrivateNetwork`, `IPAddressDeny` | The proxy has to reach the destination that a person approves. |

### Ubuntu with restricted user namespaces

Where `kernel.apparmor_restrict_unprivileged_userns` is 1, the service manager
of a user cannot create the user namespace that nine of these lines need. Each
line was measured alone on Ubuntu 24.04 (kernel 6.8, systemd 255) on
2026-12-22: the unit ends with `218/CAPABILITIES`, or the background service
runs without the right to start a sandbox. The drop-in
`packaging/systemd/humanitld-restricted-userns.conf` takes back exactly these:
`PrivateUsers`, `PrivateTmp`, `PrivateIPC`, `PrivateMounts`, `ProtectSystem`,
`ReadWritePaths`, `ProtectClock`, `ProtectControlGroups` and
`CapabilityBoundingSet`. Everything else in the table above stays.

The unit file of the package is the same everywhere. The user generator
`/usr/lib/systemd/user-generators/humanitl` adds the drop-in at login and at
each `daemon-reload` while the switch is 1, and nothing otherwise. A drop-in of
your own named `zz-humanitl-restricted-userns.conf` replaces it.
`humanitl daemon install` of the archive and the AppImage appends the same text
to the unit it writes; when the switch changes, run it again.
When the two do not fit, `humanitl doctor` says so (`DOCTOR_016`).

`packaging/deb/check-restricted-userns.sh` proves package, service and session
with the restriction on in CI.

### Projects outside `$HOME`

Under `ProtectSystem=strict`, a project outside the home directory, for example
under `/srv` or on a separate disk, is read-only for the background service and therefore in
the sandbox. A drop-in for the unit makes it writable:

```sh
systemctl --user edit humanitld.service
# [Service]
# ReadWritePaths=/srv/demo-project
systemctl --user restart humanitld.service
```

**Not on
[Ubuntu with restricted user namespaces](#ubuntu-with-restricted-user-namespaces).**
There the project is writable without this drop-in; with it, the service asks
for a namespace it does not get, ends with `218/CAPABILITIES` and does not
start.

A project under `/tmp` is invisible to the background service because of `PrivateTmp`.

<a id="xdg_runtime_dir-ohne-logind"></a>

## XDG_RUNTIME_DIR without logind

Socket and token of the background service live in the runtime directory
`$XDG_RUNTIME_DIR/humanitl`. If `XDG_RUNTIME_DIR` is unset and there is no
`/run/user/<uid>`, for example without logind, background service, command line and app fall
back to `$TMPDIR/humanitl-<uid>`. Any other account can create that name first.
Humanitl refuses such a foreign directory (`DAEMON_001`, `DAEMON_004`) and does
not start while it is there ([SECURITY.md](SECURITY.md)).

The fix is a runtime directory of your own under your home directory. Background service,
command line and app must see the same variable, so it belongs in the login and
not in front of a single command. Create the directory once:

```sh
mkdir -p "$HOME/.cache/humanitl-run"
chmod 700 "$HOME/.cache/humanitl-run"
```

Then add the following line to the file your login reads. It sets the variable
only if it is missing and `/run/user/<uid>` does not exist, so a later session
with logind keeps its own sockets for Wayland, PipeWire and D-Bus.

```sh
[ -n "$XDG_RUNTIME_DIR" ] || [ -d "/run/user/$(id -u)" ] || export XDG_RUNTIME_DIR="$HOME/.cache/humanitl-run"
```

Which file that is depends on the shell:

- `bash` reads at login only the first existing file of `~/.bash_profile`,
  `~/.bash_login` and `~/.profile`. The line belongs in exactly that file.
  Create `~/.profile` only if neither `~/.bash_profile` nor `~/.bash_login`
  exists.
- `zsh` reads `~/.zprofile`, not `~/.profile`. The line belongs in
  `~/.zprofile`; the file may be created for it.
- Display managers without a systemd session usually read `~/.profile`. Whoever
  starts the app from there adds the line there as well.

The line takes effect after the next login. From then on background service, command line
and app find the same directory. That the clients find it without this line is
HUM-222.

## Runtime directory on macOS

On macOS socket and token lie in `~/Library/Application Support/Humanitl/run`, for background service, CLI and
app alike. `XDG_RUNTIME_DIR` is not part of a macOS session, and `/run/user` does not exist.

Only when that path is too long for a Unix socket (104 bytes, which takes a very long account
name) do all three use `$TMPDIR/humanitl-<uid>` instead; macOS clears that directory of files
nobody touched for three days. If a client refuses the directory there, compare it with `ls -ld`:
it has to belong to your account with mode `0700`. Correct the mode with `chmod 700`. A directory
that belongs to another account takes an administrator to remove. Then restart the background service, so it
writes socket and token anew:

```sh
/Applications/Humanitl.app/Contents/MacOS/bin/humanitl daemon restart
```

## macOS at a glance

The command line lies in the app and not on `PATH`. The table gives the full path; the guide shows
how to [link it](guides/install.md#install-on-macos).

| Task | On macOS |
|---|---|
| Install | Drag `Humanitl.app` from the disk image into Applications, allow the first start, then "Set up" in the welcome of the app, or `/Applications/Humanitl.app/Contents/MacOS/bin/humanitl daemon install`. This writes the launchd agent `~/Library/LaunchAgents/dev.humanitl.humanitld.plist`. |
| Update | Replace `Humanitl.app` in Applications with the new version, then `/Applications/Humanitl.app/Contents/MacOS/bin/humanitl daemon restart`. There is no package manager and no `apt upgrade`; the agent keeps pointing at the same path. |
| Check | `/Applications/Humanitl.app/Contents/MacOS/bin/humanitl doctor`. The [lines on macOS](cli.md#the-lines-on-macos) say what it measures there. |
| Log | `/Applications/Humanitl.app/Contents/MacOS/bin/humanitl daemon logs`, which reads `~/Library/Logs/Humanitl/humanitld.log`. |
| Uninstall | `/Applications/Humanitl.app/Contents/MacOS/bin/humanitl daemon uninstall`, then delete the app. |

## Building the packages

```sh
make package PACKAGE_VERSION=0.0.N
```

The target builds `humanitld`, `humanitl` and the static shim
(`packaging/release/build-binaries.sh`) into `app/linux/bundle-extra/`, then the
Flutter bundle (`app/linux/CMakeLists.txt` puts the three into `bin/`), then
`dist/humanitl_<version>_amd64.deb` (`packaging/deb/build-deb.sh`) and
`dist/Humanitl-<version>-x86_64.AppImage`
(`packaging/appimage/build-appimage.sh`), and checks the AppImage
(`packaging/appimage/check-appimage.sh`). It needs `dpkg-dev`, `patchelf`,
`curl` and, for the static shim, `musl-tools`. The script downloads
`appimagetool` and the AppImage runtime in pinned versions and checks their
SHA-256 sums before running them.

`Depends` of the `.deb` is derived, not written by hand: `dpkg-shlibdeps` reads
the libraries of the built programs, and `build-deb.sh` adds
`bubblewrap (>= MIN_BWRAP_VERSION)` from `daemon/crates/sandbox/src/bwrap.rs`,
`libegl1`, `libgles2` and `libgl1`, the libraries the app loads with dlopen at
its start. The packages are built on Ubuntu 24.04, so the
derived library versions are those of that system.

The PNG icons under `packaging/deb/icons/` are rendered from
`packaging/deb/humanitl.svg` with Inkscape 1.x. Whoever changes the SVG renders
them again and commits the three images in the same commit:

```sh
packaging/deb/icons/render.sh
```

Origin and licence of the icon (Font Awesome Free, CC BY 4.0) are in
`THIRD_PARTY.md` and, in the package, in `/usr/share/doc/humanitl/copyright`.

The `.deb` is never installed on a workstation but checked in a throwaway
container, with `packaging/deb/check-install.sh` (installation, libraries, start
of the app under Xvfb, units, icons, `daemon install --print`, removal with
`--purge`) and `packaging/deb/lintian.sh` (no errors, no warnings; every
exception stands with its reason in `packaging/deb/lintian-overrides`).

## Manual test matrix

What no container shows, a person checks on real hardware, for every pre-release
and before 0.1.0. Result and date go into the table; an empty cell means: not
checked yet.

| Check | Debian 13 GNOME Wayland (Intel) | Debian 13 KDE Wayland (NVIDIA proprietary) | Ubuntu 24.04 GNOME X11 |
|---|---|---|---|
| `sudo apt install ./humanitl_…deb` on a fresh VM, then `humanitl daemon install` and `humanitl daemon status` with exit 0 | | | |
| App starts, setup shows the background service green | | | |
| Tray icon (GNOME needs the extension "AppIndicator and KStatusNotifierItem Support"; the setup points it out) | | | |
| Window sharp and complete at 200 % scaling | | | |
| Notification for a request that waits for a decision | | | |
| Sandbox start with a writable project under `$HOME` under the unit | | | |
| Impeller renders (window not black, `humanitl doctor` without `DOCTOR_010`) | | | |
| AppImage starts without bundled GTK | | | |
| [Install guide](guides/install.md) and [first session](guides/first-session.md) followed step by step on a fresh Debian 13 VM with only the `.deb`, until the first request that waits for a decision, in under 15 minutes | | | |

If Impeller fails on a driver (black window, crash at start), the finding goes
into this table with driver and version. The release build has no fallback to
another renderer yet: switches of the Flutter engine such as
`--no-enable-impeller` are passed by the Linux runner to the Dart code, not to
the engine, and the engine's environment variables apply, according to its
source, only outside release builds. Neither is measured here (HUM-168).
