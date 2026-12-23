#!/usr/bin/env bash
# Schreibt die Release-Notes eines Releases 0.Y.Z nach stdout.
#
# Aufruf: packaging/release/release-notes.sh <0.Y.Z> <git-ref>
#
# Die Ausgabe ist Englisch (HUM-225): Die Releases lesen Menschen, die kein
# Deutsch sprechen. Nur diese Kommentare bleiben deutsch.
#
# Die Meilensteine kommen aus der Tabelle im Abschnitt "Status" in
# README.md, nicht aus diesem Skript: Die Zustaende ("delivered", "in
# progress", "planned") stehen hier so, wie sie dort stehen, und eine
# Aenderung der Tabelle aendert die naechsten Notes mit. Die Commit-Liste ist
# die erste-Eltern-Linie von `main` seit dem vorigen v0.*-Tag, also je Issue
# die eine Merge-Zeile.
#
# Ab 0.1.0 (HUM-060) beginnen die Notes mit dem Abschnitt der Version aus
# `CHANGELOG.md` (`changelog-section.sh`); fehlt er oder hat er kein Datum,
# bricht das Skript ab, und der Probelauf ist rot. Die Vorabversionen 0.0.N
# behalten ihren Hinweis "Early release" und haben keinen Abschnitt.
# HUMANITL_CHANGELOG nennt fuer den Test eine andere Datei.
#
# Braucht die ganze Historie samt Tags (`fetch-depth: 0`).
set -euo pipefail

[[ $# -eq 2 ]] || { echo "usage: $0 <0.Y.Z> <git-ref>" >&2; exit 2; }
version="$1"
ref="$2"
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
# shellcheck source=packaging/release/version.sh
source "$here/version.sh"
require_release_version "$version"

commit="$(git -C "$root" rev-parse --verify "$ref^{commit}")"
short="$(git -C "$root" rev-parse --short=12 "$commit")"

# Der vorige Tag dieses Kanals, vom Elternteil aus gesucht, damit ein Tag, der
# genau auf diesem Commit sitzt, nicht sich selbst findet.
previous="$(git -C "$root" describe --tags --abbrev=0 --match 'v0.*' "$commit^" 2>/dev/null || true)"

if is_prerelease_version "$version"; then
  intro="> **Early release on the way to 0.1.0.**
> Humanitl $version is an interim state before release 0.1.0. The artefacts
> are **not signed**; \`SHA256SUMS\` protects against a damaged download,
> not against a tampered release. A changelog comes with 0.1.0 (HUM-060);
> signed packages come with 1.0.0."
  changes=""
else
  intro="> The artefacts of Humanitl $version are **not signed**; \`SHA256SUMS\`
> protects against a damaged download, not against a tampered release.
> Signed packages come with 1.0.0. How to check a download:
> https://github.com/nurkert/Humanitl/blob/main/docs/guides/verify-download.md"
  section="$("$here/changelog-section.sh" "$version" "${HUMANITL_CHANGELOG:-$root/CHANGELOG.md}")"
  changes="## What's new

$section

"
fi

milestones="$(python3 - "$root/README.md" <<'PY'
import re
import sys

text = open(sys.argv[1], encoding="utf-8").read()
start = text.find("## Status\n")
if start < 0:
    sys.exit("error: README.md has no section 'Status'")
rows = []
for line in text[start:].splitlines()[1:]:
    if line.startswith("## "):
        break
    m = re.match(r"^\|\s*(M\d+[^|]*?)\s*\|\s*([^|]*?)\s*\|\s*([^|]*?)\s*\|\s*$", line)
    if m:
        rows.append(m.groups())
if not rows:
    sys.exit("error: no milestone rows in the roadmap table of README.md")
for name, what, status in rows:
    mark = "x" if status == "delivered" else " "
    print(f"- [{mark}] **{name}** ({status}): {what}")
PY
)"

cat <<EOF
$intro

Built from commit \`$short\` on \`main\`, after its CI run was green.

${changes}## Install (amd64)

Built and checked in a container on Ubuntu 24.04. Newer systems with the same
libraries (Debian 13, for example) should install it as well; that is not
checked.

\`\`\`sh
sha256sum -c SHA256SUMS --ignore-missing
sudo apt install ./humanitl_${version}_amd64.deb
humanitl daemon install       # activates the socket of the daemon, for you only
humanitl daemon status
humanitl sandbox check        # three green lines?
humanitl-app
\`\`\`

Ubuntu 23.10 and later lets only programs with an AppArmor profile start a
sandbox. The package brings one for its own programs. For the archive and the
AppImage \`humanitl doctor\` prints one command that writes it (\`SANDBOX_058\`).

The package sets nothing up by itself; \`humanitl daemon install\` only
activates the units it ships. To remove: \`humanitl daemon uninstall\`, then
\`sudo apt purge humanitl\`. The archive
\`humanitl-${version}-linux-x86_64.tar.gz\` runs without installation;
\`INSTALL.txt\` inside it explains how.

The AppImage \`Humanitl-${version}-x86_64.AppImage\` needs no installation
either: make it executable and start it; \`--cli daemon install\` sets up the
service from a copy under \`~/.local/lib/humanitl/\`, and every later start of
a newer image refreshes that copy.

\`\`\`sh
chmod +x Humanitl-${version}-x86_64.AppImage
./Humanitl-${version}-x86_64.AppImage --cli daemon install
./Humanitl-${version}-x86_64.AppImage
\`\`\`

## Install on Fedora and openSUSE (x86_64)

\`humanitl-${version}-1.x86_64.rpm\` holds the same programs and files as the
.deb. It needs glibc 2.39 or newer, so Fedora 40 and newer or openSUSE
Tumbleweed; RHEL 9 and openSUSE Leap 15 are too old for it. The release run
installs it in a Fedora 44 container; Tumbleweed is not checked.

\`\`\`sh
sha256sum -c SHA256SUMS --ignore-missing
sudo dnf install ./humanitl-${version}-1.x86_64.rpm
# openSUSE: sudo zypper install --allow-unsigned-rpm ./humanitl-${version}-1.x86_64.rpm
humanitl daemon install
humanitl-app
\`\`\`

To remove: \`humanitl daemon uninstall\`, then \`sudo dnf remove humanitl\`
(openSUSE: \`sudo zypper remove humanitl\`).

## Install on Arch Linux (AUR)

The AUR package \`humanitl-bin\` installs the archive
\`humanitl-${version}-linux-x86_64.tar.gz\` of this release and checks its
SHA-256. The release run builds it with makepkg and installs it in an Arch
Linux container, but the maintainer publishes it to the AUR by hand after the
release: until https://aur.archlinux.org/packages/humanitl-bin shows
${version}, it is not there yet.

\`\`\`sh
git clone https://aur.archlinux.org/humanitl-bin.git
cd humanitl-bin
makepkg -si
humanitl daemon install
\`\`\`

To remove: \`humanitl daemon uninstall\`, then \`sudo pacman -Rns humanitl-bin\`.

## Install on macOS (Apple Silicon and Intel)

Open \`Humanitl-${version}-macos.dmg\` and drag Humanitl into Applications.
The app is signed ad hoc, not with an Apple Developer ID, so macOS refuses the
first start: open it once, then allow it under System Settings › Privacy &
Security › Open Anyway. Humanitl never asks you to remove the quarantine mark.
To check the download first:

\`\`\`sh
shasum -a 256 -c SHA256SUMS --ignore-missing
\`\`\`

On the setup screen, "Set up the service" installs the daemon as a launchd
agent. The command line is inside the app:
\`/Applications/Humanitl.app/Contents/MacOS/bin/humanitl\`. The sandbox on
macOS is Seatbelt; what it guarantees, and how that differs from Linux, is in
\`docs/SECURITY.md\`. The release run checks the disk image on a fresh macOS
runner: signature, both architectures, the version, a start of the app, and
the Seatbelt escape tests against the binaries inside it.

## Milestone status (from README.md)

$milestones

## What is still missing

- No signature, no man pages.
- The systemd user unit \`humanitld.service\` is hardened as far as the sandbox
  allows, and the package ships \`humanitld.socket\` for socket activation. Some
  protections are left out on purpose because the sandbox needs them (see
  \`docs/INSTALL.md\`, section on hardening); the unit is not as locked down as
  a service without a sandbox could be.
- What the release run tests: build, version number of the programs,
  installation and removal without leftovers of the .deb in an Ubuntu 24.04
  container, of the .rpm in a Fedora 44 container and of \`humanitl-bin\`, built
  with makepkg, in an Arch Linux container, each time a start of the
  application under Xvfb, lintian and rpmlint. A desktop with a real screen is
  not tested.

## Commits since ${previous:-the start of the project}

EOF

if [[ -n "$previous" ]]; then
  range="$previous..$commit"
else
  range="$commit"
fi
count="$(git -C "$root" rev-list --count --first-parent "$range")"
limit=300
# shellcheck disable=SC2016 # Die Backticks sind Markdown, keine Ersetzung.
git -C "$root" log --first-parent --no-decorate --format='- `%h` %s' -n "$limit" "$range"
if [[ "$count" -gt "$limit" ]]; then
  echo "- ... and $((count - limit)) more"
fi
