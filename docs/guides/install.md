# Installing Humanitl

Applies to: Humanitl 0.1

This guide takes a desktop Linux machine from nothing to a running Humanitl
background service with a passing sandbox check. It takes about ten minutes. The next step
after it is [your first session](first-session.md).

Humanitl ships in five forms for x86_64. All of them contain the same four
programs: the desktop app, the command line `humanitl`, the background service `humanitld`
and the static shim `humanitl-shim` that runs inside the sandbox.

| Form | File | Best for |
|---|---|---|
| Debian package | `humanitl_<version>_amd64.deb` | Debian and Ubuntu; updates through apt |
| RPM package | `humanitl-<version>-1.x86_64.rpm` | Fedora 40 and newer, openSUSE Tumbleweed |
| AUR package | `humanitl-bin`, built from the archive | Arch Linux and its derivatives, once it is published |
| AppImage | `Humanitl-<version>-x86_64.AppImage` | other distributions, or trying it without root |
| Archive | `humanitl-<version>-linux-x86_64.tar.gz` | servers and scripted setups without the app |

Flatpak, Snap and arm64 are not part of 0.1, and neither is a dnf repository:
the RPM is installed from the file, like the `.deb` without the APT repository.

## The install script

One command for Linux and macOS picks the form for you:

```sh
curl -fsSL https://humanitl.de/install | sh
```

It detects the system and takes the APT repository `apt.nurkert.de` on Debian
and Ubuntu (the first installation is the release's `.deb`, checked against
`SHA256SUMS`; the repository key is checked against a pin in the script), the `.rpm` with dnf on Fedora, RHEL, Rocky and Alma, the AUR
package through `paru` or `yay` on Arch once it is published, and the archive
under `~/.local` everywhere else, openSUSE included until the `.rpm` is checked
there. On macOS it copies the app from the disk image to Applications. On other
systems and on Linux other than x86_64 it says so and changes nothing.

It runs as your user and calls `sudo` only for the package step, printing the
command first. Before it changes anything it shows every step and asks; without
a terminal it stops unless `--yes` is given. Every download comes from the
GitHub release and is checked against its `SHA256SUMS`; releases before 1.0.0
are not signed, so the checksum protects against a damaged download, not
against a tampered release. On macOS it marks the copied app as downloaded
(`com.apple.quarantine`) and never removes that mark: Gatekeeper checks the app
as after a download in a browser, so allow the first start once under System
Settings › Privacy & Security › Open Anyway. In a terminal the script waits for
that, then offers `humanitl daemon install` and `humanitl sandbox check`, as it
does on Linux right away; with `--yes` it names them as pending.

Read it before you run it: [humanitl.de/en/install-script](https://humanitl.de/en/install-script/)
shows the same file the command fetches, which is
[`install.sh`](https://github.com/nurkert/Humanitl/blob/main/install.sh) in the
repository. Options go after `sh -s --`:

```sh
curl -fsSL https://humanitl.de/install | sh -s -- --dry-run
```

| Option | Effect |
|---|---|
| `--dry-run` | show every step, change nothing |
| `--yes` | answer every question with yes; needed without a terminal |
| `--version X.Y.Z` | install this release instead of the newest |
| `--method apt\|rpm\|aur\|tarball\|dmg` | override the detected form |
| `--prefix DIR` | target of the archive form, default `~/.local` |
| `--no-setup` | do not offer `daemon install` and `sandbox check` |

The archive form unpacks to `~/.local/lib/humanitl`, links `humanitl`,
`humanitld` and `humanitl-app` into `~/.local/bin` and lists these paths in
`~/.local/lib/humanitl/INSTALLED-FILES`. It installs no dependencies: the
sandbox needs `bubblewrap` from your distribution, and the app GTK 3.

The background service always runs as a **systemd user service** of the person who uses it,
never as a system service and never with `sudo`. It reads one person's runtime
directory, configuration and recording, and nobody else's. That is also why no
package switches it on by itself: each person enables it once, with one command
or one click in the app.

## Prerequisites

| What | Why | How to check |
|---|---|---|
| Debian 13 or Ubuntu 24.04, or newer, on x86_64; for the RPM Fedora 40 or newer or openSUSE Tumbleweed; for the AUR package a current Arch Linux | the programs are built on Ubuntu 24.04 and need glibc 2.39 or newer, which RHEL 9 (2.34) and openSUSE Leap 15 (2.31) do not have | `cat /etc/os-release`, `ldd --version` |
| systemd with a user session | the background service is a user service | `systemctl --user is-system-running` answers `running` |
| bubblewrap 0.8.0 or newer | the sandbox backend; older versions are refused (`SANDBOX_002`) | `bwrap --version` |
| unprivileged user namespaces | bubblewrap opens the sandbox without setuid | see [User namespaces](#user-namespaces) |
| a kernel with seccomp, 5.4 or newer | the third guarantee, no new sockets | `grep Seccomp /proc/self/status` |
| GTK 3, GLib, EGL and GLES 2 | the desktop app | the `.deb`, the `.rpm` and the AUR package pull them in |
| `libayatana-appindicator3-1` (optional) | the tray icon; without it the app runs and the window title carries the count of requests that wait for a decision | `humanitl doctor`, line `tray` |
| `libsecret-tools` (recommended) | keeps an access key for the model server in the system keyring; without it the key lives in a file with mode `0600` | `command -v secret-tool` |
| `curl` and `gpg` (recommended; the package is `gpg` or `gnupg` on Debian and Ubuntu, `gnupg2` on Fedora, `gpg2` on openSUSE, `gnupg` on Arch) | installing an agent in isolation (`humanitl agents install`): the download runs with this computer's `curl`, and a vendor's signature is checked with its `gpg`; without them the install is refused and names what is missing (`AGENT_021`), everything else works | `humanitl doctor`, line `agent_install` |
| `nodejs` and `npm` (suggested) | installing an agent in isolation that its vendor ships as an npm package (pi, and Codex where you choose the vendor's installer): that install runs with this computer's `npm` and `node`; without them it is refused with `AGENT_021`, which names the install command of your system (`sudo apt install npm nodejs` on Debian and Ubuntu). Claude Code, OpenCode and the Antigravity CLI install without them | `humanitl doctor`, line `agent_install` |
| `/dev/kvm`, `qemu-system-x86`, `virtiofsd`, `vhost-device-vsock` and a guest kernel (suggested) | the isolation level "Own kernel", a micro-VM with a guest kernel of its own (`sandbox.backend = "qemu"` or `--backend qemu`), only when you choose it. `/dev/kvm` must be readable and writable for you (`sudo usermod -aG kvm "$USER"`, then log in again); the guest kernel is by default the host's own, which must be readable and have virtiofs built in (`CONFIG_VIRTIO_FS=y`), otherwise `sandbox.qemu.kernel` names another one. `vhost-device-vsock` is packaged in Debian testing and unstable, not yet in Debian 13 or Ubuntu 24.04 | `humanitl sandbox backends`, `humanitl doctor` |

The `.deb` declares bubblewrap, EGL and GLES 2 as dependencies, so apt installs
them; the `.rpm` and the AUR package declare the same, for dnf, zypper and pacman. GTK 3 and GLib come in through the libraries of the app. The tray library
and `libsecret-tools` are optional; the package recommends `libsecret-tools`,
`curl` and `gpg`, never depends on them, and installs and runs with
bubblewrap alone (`apt install --no-install-recommends` leaves them out). `nodejs` and
`npm` it only suggests, so a plain install stays small; `sudo apt install npm nodejs`
adds them when you choose an agent that needs them. The
programs of the isolation level "Own kernel" it only suggests too, so apt does not install them;
`sudo apt install qemu-system-x86 virtiofsd vhost-device-vsock` does where all three are
packaged (Debian testing and unstable, Ubuntu from 26.10 on); on Debian 13 or Ubuntu 24.04
`vhost-device-vsock` is missing, and the isolation level "Own kernel" cannot be used there
(`SANDBOX_045`). Under the installed service unit of this version the level does not start yet
on any distribution; `humanitl doctor` says so while the background service is running. The RPM
suggests the same programs, and the AUR package lists them as optional
dependencies.
On macOS nothing is needed for this: the access key lives in your login Keychain,
through the system tool `/usr/bin/security`.

On GNOME the tray icon also needs the shell extension "AppIndicator and
KStatusNotifierItem Support" (Debian: `gnome-shell-extension-appindicator`).
The setup screen of the app points this out when it is missing.

You do not have to check all of this by hand. After installing, `humanitl doctor`
prints one line per precondition, and every line that is not `ok` carries the
command that fixes it.

### User namespaces

Humanitl starts the sandbox with bubblewrap as an ordinary user. That needs
unprivileged user namespaces. Debian and Ubuntu allow them by default, with two
exceptions worth knowing:

- **A Debian kernel switch.** Debian kernels carry the switch
  `kernel.unprivileged_userns_clone`. When it is `0`, nobody can open a user
  namespace. Check and fix:

  ```sh
  sysctl kernel.unprivileged_userns_clone
  sudo sysctl -w kernel.unprivileged_userns_clone=1
  ```

  `sysctl -w` lasts until the next boot. To keep a setting, put it in a file
  under `/etc/sysctl.d/`.

  The general limit `user.max_user_namespaces` must not be `0` either
  (`sysctl user.max_user_namespaces`).

- **The AppArmor restriction of Ubuntu 23.10 and later.** Ubuntu gives user
  namespaces only to programs with an AppArmor profile
  (`kernel.apparmor_restrict_unprivileged_userns = 1`), and its `bwrap` has
  none on 24.04. The `.deb` package brings a profile for `humanitl`,
  `humanitld` and what they start. You have nothing to do, and programs that do
  not go through Humanitl stay restricted. A program that already runs in your
  account can reach the right through Humanitl; it gives no root and no way out
  of a sandbox.

  The archive and the AppImage run without root, so nobody could load a
  profile. The background service starts, but no session does, and the first
  start and `humanitl doctor` show one command (`SANDBOX_058`). It prints the
  profile it writes to `/etc/apparmor.d/humanitl-<your uid>`, asks for your
  password and names only the programs of this installation. Know the
  difference: these programs lie in a folder of yours, so another program of
  your account could also replace them. The files of the
  package belong to root. With the AppImage the profile covers the installed
  background service, so sessions run; commands that start a sandbox
  themselves, such as `--cli sandbox check`, stay blocked, because the mounted
  image has another path at every start.

  On such a system the service also runs without the part of its own hardening
  that needs a user namespace; `humanitl doctor` says so in its line
  `systemd_user`, and [`SECURITY.md`](../SECURITY.md#service-hardening) lists
  it.

`humanitl doctor` measures this with bubblewrap itself (`bwrap --unshare-user`),
not with `unshare`, because that is the path the sandbox takes. Its `userns`
line names what is in the way and the command for it.

## Install the Debian package

Download `humanitl_<version>_amd64.deb` from the release page of the project
and install it with apt, which resolves the dependencies:

```sh
sudo apt install ./humanitl_<version>_amd64.deb
humanitl daemon install
humanitl daemon status
```

An APT repository that carries every release is described in the
[maintainer notes](../INSTALL.md#apt-repository).

What the package puts where:

| Path | Content |
|---|---|
| `/usr/lib/humanitl/` | the app bundle, and under `bin/` the programs `humanitld`, `humanitl` and `humanitl-shim` |
| `/usr/bin/humanitl` | link to the command line |
| `/usr/bin/humanitl-app` | link to the desktop app |
| `/usr/lib/systemd/user/humanitld.service`, `humanitld.socket` | the user units |
| `/usr/share/humanitl/catalog/` | the domain catalog |
| `/usr/share/humanitl/profiles/sandbox/default.toml` | the sandbox profile |
| `/usr/share/applications/`, `/usr/share/icons/hicolor/` | menu entry and icons |

The package writes nothing to your home directory, and nothing under `/etc` or
`/var` except on a kernel with the switch for the
[AppArmor restriction](#user-namespaces) of Ubuntu: there it installs and loads
`/etc/apparmor.d/humanitl` and keeps a copy of it in `/var/lib/humanitl`. A
profile you changed stays as it is on an update, and removing the package
unloads it. Its maintainer scripts also reload the user units of logged-in users after an
install, an upgrade or a removal, and restart a running background service that has no
agent session (see [Update](#update) and `docs/INSTALL.md`).

### Enable the user service

`humanitl daemon install` recognises the units of the package and **writes
nothing**. It only runs what the package cannot do as root:

```sh
systemctl --user daemon-reload
systemctl --user enable --now humanitld.socket
```

Only the socket is enabled, not the service. systemd starts the background service on the
first connection, from the app or the command line, and the socket path
`$XDG_RUNTIME_DIR/humanitl/daemon.sock` stays in place across restarts of the
service. A client that finds no token of the background service yet waits up to ten seconds
for the service to come up, then ends with `DAEMON_001` and points to
`humanitl daemon logs`. To start the background service with every login instead, also run
`systemctl --user enable humanitld.service`.

To change a setting of the unit, do not copy it. Create a drop-in with
`systemctl --user edit humanitld.service`; a copy under
`~/.config/systemd/user/` would hide the packaged unit from every update. Why
the unit is hardened the way it is, and how to give the background service a writable
project outside your home directory, is in the
[maintainer notes](../INSTALL.md#hardening).

Instead of the command, the app offers the same step. On a new computer its
welcome starts the background service with "Set up" or "Skip"; later the row
"Background service" of the setup overview shows the button "Start" when no
background service answers. Both run the `humanitl` next to the app, never one
from `PATH`.

## Install the RPM

For Fedora 40 and newer and openSUSE Tumbleweed. The RPM holds the same files at
the same paths as the `.deb` (see the table above); only the licence texts lie
under `/usr/share/licenses/humanitl/`. The release run installs, checks and
removes it in a Fedora 44 container; Tumbleweed is not tested. Older systems
such as RHEL 9 or openSUSE Leap 15 refuse it, because their glibc is older
than 2.39.

```sh
sudo dnf install ./humanitl-<version>-1.x86_64.rpm
humanitl daemon install
humanitl daemon status
```

On openSUSE the release is not signed, so zypper asks for it explicitly:

```sh
sudo zypper install --allow-unsigned-rpm ./humanitl-<version>-1.x86_64.rpm
```

The package writes nothing under `/etc`, `/var` or your home
directory, and `humanitl daemon install` only enables the socket it ships (see
[Enable the user service](#enable-the-user-service)). Its scriptlets reload the
user units of logged-in users after an install, an upgrade or a removal, and
restart a running background service that has no agent session.

## Install from the AUR

The AUR package `humanitl-bin` takes the archive
`humanitl-<version>-linux-x86_64.tar.gz` of a release, checks its SHA-256 and
installs it with the same layout as the `.deb`, units and menu entry included.
The release run builds it with makepkg and installs and removes it in an Arch
Linux container. The maintainer publishes it to the AUR by hand after each
release, so it can lag behind the release page for a while; as long as
<https://aur.archlinux.org/packages/humanitl-bin> does not exist, the package is
not published yet.

```sh
git clone https://aur.archlinux.org/humanitl-bin.git
cd humanitl-bin
less PKGBUILD humanitl-bin.install   # read what you are about to run as root
makepkg -si
humanitl daemon install
humanitl daemon status
```

An AUR helper such as `yay -S humanitl-bin` does the same. The package needs
`bubblewrap` 0.8.0 or newer from the Arch repositories; `libsecret` and
`libayatana-appindicator` are optional.

## Install the AppImage

```sh
chmod +x Humanitl-<version>-x86_64.AppImage
./Humanitl-<version>-x86_64.AppImage                       # the app
./Humanitl-<version>-x86_64.AppImage --cli daemon install  # the service
./Humanitl-<version>-x86_64.AppImage --cli daemon status
```

`--cli` passes everything after it to the command line inside the image.
`daemon install` sees that it runs from an AppImage (`$APPIMAGE`) and copies the
background service, the shim, the domain catalog and the sandbox profile to
`~/.local/lib/humanitl/<version>.<stamp>/`, because the mount point of the
image disappears with the process. It then writes
`~/.config/systemd/user/humanitld.service`, which starts
`~/.local/lib/humanitl/current/bin/humanitld`, and enables it. The welcome of
the app and the button "Start" of its setup overview do the same.

A newer AppImage refreshes the service on its own: every start of the image
runs `daemon install --refresh` first, which copies the new version, switches
`current` and restarts the service, but only if the service was set up before.
The first setup is never done by simply starting the app.

The image contains only the app bundle and the programs. GTK, GLib, Mesa and the
Wayland libraries come from your system. An AppImage needs `libfuse2` to mount
itself (Ubuntu 24.04: `libfuse2t64`). Without FUSE, run it with
`--appimage-extract-and-run`.

## Install the archive

```sh
tar -xzf humanitl-<version>-linux-x86_64.tar.gz
humanitl-<version>-linux-x86_64/bin/humanitl daemon install
humanitl-<version>-linux-x86_64/bin/humanitl daemon status
```

`daemon install` writes `~/.config/systemd/user/humanitld.service` with the
path of the background service in the unpacked directory and enables it. There is no socket
unit on this path; the background service binds its socket itself. Keep the directory where
it is, or run `daemon install` again after moving it.

## Install on macOS

Humanitl builds for macOS 12 or newer, on Apple Silicon and Intel; the release run tests it on
macOS 15, and it was used on macOS 27. On other versions the isolation check at every start is
what tells you the sandbox holds. The release carries
`Humanitl-<version>-macos.dmg` and the same app as `Humanitl-<version>-macos.zip`.

1. Open the disk image and drag Humanitl into Applications.
2. The app is signed ad hoc, not with an Apple Developer ID, so macOS refuses the first start.
   Allow it once under System Settings › Privacy & Security › Open Anyway. That keeps
   Gatekeeper's check of this app; removing the quarantine mark instead would skip it.

   Start the app from Applications, not from the disk image or Downloads: macOS runs a
   quarantined app from a temporary copy, and the service would point at that copy.
3. In the welcome of the app, "Set up" runs `humanitl daemon install`. It writes
   `~/Library/LaunchAgents/dev.humanitl.humanitld.plist`, and launchd starts the background service now and at
   every login. Its log is `~/Library/Logs/Humanitl/humanitld.log`.

The command line lies in the app; link it into your `PATH` if you use it often:

```sh
ln -s /Applications/Humanitl.app/Contents/MacOS/bin/humanitl /usr/local/bin/humanitl
humanitl daemon status
humanitl sandbox check        # three green lines
humanitl daemon restart       # launchctl kickstart, after an update
humanitl daemon uninstall     # removes the launch agent
```

Socket and token lie in `~/Library/Application Support/Humanitl/run`. The sandbox is Seatbelt,
not bubblewrap; there is nothing to install for it. What it guarantees on macOS is in
[`SECURITY.md` section 12](../SECURITY.md#12-macos-seatbelt-instead-of-bubblewrap). The agent must
be readable from inside the sandbox, and the home directory is not: a single native binary such as
OpenCode's may lie anywhere (the start allows that one file), but an agent with support files,
pi with its Node modules for example, must be installed outside the home directory, through
`npm install -g` with the Node of Homebrew. `brew install opencode` works as well.

## Install the agent

Humanitl 0.1 ships two agent adapters, OpenCode (the default) and pi. Install
OpenCode as its project documents it, for example:

```sh
curl -fsSL https://opencode.ai/install | bash
```

The sandbox mounts `/usr` read-only and searches
`PATH=/usr/local/bin:/usr/bin:/bin`. A binary under your home directory, such as
`~/.opencode/bin/opencode`, is not visible inside it. Put a copy where the
sandbox finds it:

```sh
sudo install -m 0755 ~/.opencode/bin/opencode /usr/local/bin/opencode
```

If you skip this, the start of a session stops with `AGENT_004` and names
exactly this command. The [agent profiles guide](agent-profiles.md) explains
what Humanitl configures for OpenCode and how to run another program as the
agent.

To use pi instead, install it and Node.js 22.19 or newer under `/usr`, where
the sandbox sees them, and select it:

```sh
sudo npm install -g --ignore-scripts @earendil-works/pi-coding-agent
humanitl config set agent.adapter pi
```

pi is a Node.js script; a pi or a Node.js under your home directory (the
`pi.dev` installer, nvm) is not visible in the sandbox. See
[Using pi](agent-profiles.md#using-pi).

## Check the installation

Three commands, in this order:

```sh
humanitl daemon status
humanitl doctor
humanitl sandbox check
```

`humanitl daemon status` asks the background service who it is and exits with 0:

```
FIELD         VALUE
socket        /run/user/1000/humanitl/daemon.sock
unit          active
daemon        0.1.0
proto         1.0
session       7b1c…
capabilities  hold, rules, sandbox
```

Exit code 2 with `DAEMON_001` means nothing answers on the socket; see
[Troubleshooting](#troubleshooting).

`humanitl doctor` prints eleven lines (`bwrap`, `userns`, `seccomp`,
`runtime_dir`, `systemd_user`, `daemon`, `agent`, `llm`, `tray`, `renderer`,
`disk_space`). The first four are the preconditions of the sandbox; nothing
starts while one of them fails. The `llm` line says "not contacted" until you
set a model server: the doctor opens no network connection unless you ask for
it with `--probe-llm`.

`humanitl sandbox check` starts a short-lived sandbox, measures the three
isolation guarantees inside it and stops it again:

```
   CHECK                 EVIDENCE
✓  no_network_interface  …
✓  single_socket         …
✓  seccomp_active        …
```

All three must be `✓`. A failed guarantee ends the command with exit code 3 and
the finding of the first check that failed. What each guarantee means is in
[SECURITY.md](../SECURITY.md).

## Troubleshooting

**`DAEMON_001`, nothing answers.** The finding names a command that sets up or
starts the service: `humanitl daemon install` if there is no unit yet,
`systemctl --user start humanitld.socket` with the package, and
`systemctl --user start humanitld.service` with the unit that `daemon install`
wrote. `humanitl daemon logs` shows the journal of the service
(`journalctl --user -u humanitld`). For debugging only, `humanitld` also runs in
the foreground of a terminal and ends with it.

**No `XDG_RUNTIME_DIR`.** Without logind there may be no
`/run/user/<uid>`. Background service, command line and app then fall back to a directory
under `$TMPDIR` that another account could create first, and Humanitl refuses to
use one it does not own (`DAEMON_001`, `DAEMON_004`). The fix is a runtime
directory of your own under your home directory, set for the whole login:
[XDG_RUNTIME_DIR without logind](../INSTALL.md#xdg_runtime_dir-without-logind).

**`DAEMON_005` on `daemon install`.** There is a file
`~/.config/systemd/user/humanitld.service` that `daemon install` did not write.
Humanitl never overwrites it. Move it away, or turn your changes into a drop-in
with `systemctl --user edit humanitld.service`.

**Black window on start.** A loaded NVIDIA module under Wayland is a known
cause; `humanitl doctor` reports it as `DOCTOR_010`. The release build has no
switch to another renderer yet.

Every code is explained in [DIAGNOSTICS.md](../DIAGNOSTICS.md).

## Update

- **Package:** install the newer `.deb` with `sudo apt install ./…deb` (or
  `apt upgrade` from the APT repository). Nothing else to type: the package
  reloads your user units and restarts your background service with the new version. If an
  agent session is running, the background service keeps running until it ends; a background service of
  any release after 0.0.6 then ends by itself, and the next connection starts the new
  version. Until then the app's status bar names the other version and offers
  **Update background service** once no session runs; the command line equivalent is
  `systemctl --user daemon-reload && systemctl --user restart humanitld`.
- **RPM:** `sudo dnf install ./humanitl-<newer>-1.x86_64.rpm` (openSUSE:
  `sudo zypper install --allow-unsigned-rpm ./…rpm`). The scriptlet reloads and
  restarts like the `.deb` does.
- **AUR:** `git pull` in the `humanitl-bin` checkout, then `makepkg -si`, or
  the update of your AUR helper. The install script reloads and restarts like
  the `.deb` does.
- **AppImage:** start the newer image. It refreshes the service by itself.
- **Archive:** unpack the new version and run its `bin/humanitl daemon install`.
- **Install script:** run it again. It replaces what it installed before; its
  APT form updates with `apt upgrade` like the package above.

## Uninstall

One command for Linux and macOS undoes what the install script or a package
did:

```sh
curl -fsSL https://humanitl.de/uninstall | sh
```

It finds how Humanitl is installed (the package in dpkg, rpm or pacman, the
archive under `~/.local` or `--prefix`, the app in Applications) and lists
every finding; when it finds nothing, it says so and changes nothing. Then,
each step shown and asked for first: it stops while an agent session runs
(end it yourself, then run the script again), runs `humanitl daemon uninstall`
while the program is still there, removes the program the way it came
(`apt-get remove --purge`, `dnf remove`, the AUR helper or `pacman -R`, the
paths in `INSTALLED-FILES`, the app), calling `sudo` only for the package step,
and on a question of its own, asked before that step, removes the source and
the key of `apt.nurkert.de` in the same `sudo` call. When the installed
command line does not run, it stops before changing anything and says how to
make it run, because only that program can remove its service. Your data
stays; `--purge` deletes it, see
[Your data](#your-data). Read it first at
[humanitl.de/en/uninstall-script](https://humanitl.de/en/uninstall-script/),
the same file as
[`uninstall.sh`](https://github.com/nurkert/Humanitl/blob/main/uninstall.sh).
It takes `--dry-run`, `--yes` (needed without a terminal), `--method
apt|rpm|aur|tarball|dmg`, `--prefix DIR` and `--purge` after `sh -s --`.

By hand, first remove the access key of the model server from the keyring, if
you stored one, while the command line is still there:

```sh
humanitl llm key remove
```

Then remove the service and the programs.

**Package:**

```sh
humanitl daemon uninstall
sudo apt remove --purge humanitl
```

`humanitl daemon uninstall` disables the socket and the service (the same as
`systemctl --user disable --now humanitld.socket humanitld.service`). The units
belong to the package, which removes them.

**RPM** on Fedora:

```sh
humanitl daemon uninstall
sudo dnf remove humanitl
```

**RPM** on openSUSE:

```sh
humanitl daemon uninstall
sudo zypper remove humanitl
```

**AUR package** on Arch Linux:

```sh
humanitl daemon uninstall
sudo pacman -Rns humanitl-bin
```

**AppImage:**

```sh
./Humanitl-<version>-x86_64.AppImage --cli daemon uninstall --purge-binaries
rm Humanitl-<version>-x86_64.AppImage
# only if you ran the AppArmor command on Ubuntu:
sudo apparmor_parser -R /etc/apparmor.d/humanitl-$(id -u)
sudo rm /etc/apparmor.d/humanitl-$(id -u)
```

This disables the service and removes the unit, its links, a leftover socket
and everything `daemon install` placed under `~/.local/lib/humanitl/`.

**Archive:**

```sh
humanitl-<version>-linux-x86_64/bin/humanitl daemon uninstall
rm -r humanitl-<version>-linux-x86_64
# only if you ran the AppArmor command on Ubuntu:
sudo apparmor_parser -R /etc/apparmor.d/humanitl-$(id -u)
sudo rm /etc/apparmor.d/humanitl-$(id -u)
```

### Your data

None of the commands above touches your data. Configuration, rules, recording,
the audit log and the private key of the local CA belong to you, not to the
package, and stay where they are:

| Path | Content |
|---|---|
| `~/.config/humanitl/config.toml` | your configuration ([CONFIG.md](../CONFIG.md)) |
| `~/.config/humanitl/rules.yaml` | your saved rules ([rules reference](../reference/rules.md)) |
| `~/.config/humanitl/profiles/` | your own profiles, and under `sandbox/` your own sandbox profiles |
| `~/.local/share/humanitl/humanitl.db` | the recording: every request and response |
| `~/.local/share/humanitl/blobs/` | request and response bodies of the recording |
| `~/.local/share/humanitl/audit/audit.jsonl` | the tamper-evident log |
| `~/.local/share/humanitl/ca/ca.key`, `ca.crt` | the local CA that the proxy uses inside the sandbox; it is never added to the host's trust store |
| `~/.local/share/humanitl/keys/` | an access key stored as a file, when the keyring (on macOS the Keychain) was not available |
| `$XDG_RUNTIME_DIR/humanitl/` | socket and token of the background service; gone after logout |

The table assumes the default `XDG_CONFIG_HOME=~/.config` and
`XDG_DATA_HOME=~/.local/share`; `humanitl config paths` prints the directories
as they are on your machine, on macOS together with
`~/Library/Application Support/Humanitl` and `~/Library/Logs/Humanitl`. The
uninstall script with `--purge` deletes exactly these directories, after
listing each with its size and asking; project folders are never among them. The recording and the audit log may hold
request bodies, so delete them on purpose, not by accident. To remove
everything:

```sh
rm -r ~/.config/humanitl ~/.local/share/humanitl
```

This cannot be undone. Export the tamper-evident log first if you need it later
(`humanitl audit export --format jsonl --out audit-export.jsonl`).
