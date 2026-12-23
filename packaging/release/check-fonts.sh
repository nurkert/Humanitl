#!/usr/bin/env bash
# Checks that a finished build carries the typefaces of the application, unchanged
# from the repository, with their licences (GitHub #318).
#
# Usage: packaging/release/check-fonts.sh <flutter_assets>
#
# <flutter_assets> is the asset folder of the installed application:
# /usr/lib/humanitl/data/flutter_assets on Linux, inside App.framework on macOS.
# Without the files the application still starts and only looks different, so
# nothing else would notice.
set -euo pipefail

[[ $# -eq 1 ]] || { echo "usage: $0 <flutter_assets>" >&2; exit 2; }
assets="$1"
fonts="$(cd "$(dirname "$0")/../../app/assets/fonts" && pwd)"

sum() {
  if command -v sha256sum >/dev/null; then sha256sum <"$1"; else shasum -a 256 <"$1"; fi
}

checked=0
for file in "$fonts"/*; do
  name="$(basename "$file")"
  if [[ ! -f "$assets/assets/fonts/$name" ||
    "$(sum "$file")" != "$(sum "$assets/assets/fonts/$name")" ]]; then
    echo "error: $assets/assets/fonts/$name is missing or differs from app/assets/fonts/$name" >&2
    exit 1
  fi
  checked=$((checked + 1))
done
[[ "$checked" -ge 4 ]] || { echo "error: only $checked files in $fonts" >&2; exit 1; }
for family in 'Inter' 'JetBrains Mono'; do
  grep -qF "\"family\":\"$family\"" "$assets/FontManifest.json" \
    || { echo "error: $assets/FontManifest.json does not name $family" >&2; exit 1; }
done
echo "ok: Inter and JetBrains Mono with their licences, $checked files as in the repository"
