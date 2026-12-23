# Third-party works in Humanitl

Humanitl is licensed under GPL-3.0-only (`LICENSE`). This file names the
third-party works that the repository itself contains and that require
attribution. Dependencies that come from their registries at build time (Rust
crates, Dart packages, the Flutter engine) are listed with their licences in
the package metadata and in the application bundle under
`data/flutter_assets/NOTICES.Z`; for the `.deb`, `packaging/deb/copyright`
sums everything up.

## App icon: the fist

- **File:** `packaging/deb/humanitl.svg`, rendered from it
  `packaging/deb/icons/humanitl-{64,128,256}.png` (HUM-259).
- **Source:** "hand-fist" from Font Awesome Free 6.6.0, © Fonticons, Inc.,
  <https://fontawesome.com/icons/hand-fist>.
- **Licence of the source:** Creative Commons Attribution 4.0 International
  (CC BY 4.0), <https://creativecommons.org/licenses/by/4.0/>; an overview of
  the Font Awesome Free licences: <https://fontawesome.com/license/free>.
- **Changes:** index and middle finger are reshaped. The fist is scaled down to
  34 per cent,
  filled in `#14161C` and placed on a yellow rounded tile with a vertical
  gradient (`#EBC05A` at the top, `#D49E34` at the bottom). Tile and
  composition are drawn for Humanitl.
- **Licence of the icon:** the icon as a whole is licensed under CC BY 4.0,
  with the attribution above. The origin is also given as a comment in the SVG
  file, so that it travels along where this file does not come along (the
  AppImage contains only the SVG).
- **In the package:** `/usr/share/doc/humanitl/copyright` names the installed
  icons under `/usr/share/icons/hicolor/` with the same origin.
- **On the website:** `website/public/favicon.svg` is a copy of the SVG,
  `website/public/apple-touch-icon.png` is rendered from it, and
  `website/src/components/Logo.astro` draws the same paths (HUM-333); each
  carries the attribution above.
- **The ASCII fist:** `assets/brand/ascii_fist.json` (its copy in
  `app/assets/brand/`) places the fingers of a new three-dimensional model on
  those of this icon, so it follows the same source with the attribution
  above.

## Typefaces: Inter and JetBrains Mono

The application brings both along, unchanged, with all their characters
(`app/assets/fonts`, `app/pubspec.yaml`). Nothing is fetched while building or
running. Each is one variable file; the weights 400, 500 and 600 of the design
come from its weight axis.

- **Licence of both:** SIL Open Font License 1.1, <https://openfontlicense.org>.
  The texts with the copyright notices are `app/assets/fonts/Inter-OFL.txt` and
  `app/assets/fonts/JetBrainsMono-OFL.txt`. They are in the application bundle
  beside the fonts and on the licence page of the application.

**Inter 4.1**, © 2016 The Inter Project Authors, <https://github.com/rsms/inter>

- **Source:** <https://github.com/rsms/inter/releases/download/v4.1/Inter-4.1.zip>
- **SHA-256 of the archive:**
  `9883fdd4a49d4fb66bd8177ba6625ef9a64aa45899767dde3d36aa425756b11e`
- `InterVariable.ttf` from `InterVariable.ttf`:
  `4989b125924991b90d05b2d16e0e388c48f7d5bb8b30539bbf9c755278d0ccaf`
- `Inter-OFL.txt` from `LICENSE.txt`:
  `262481e844521b326f5ecd053e59b98c8b2da78c8ee1bdbb6e8174305e54935a`

**JetBrains Mono 2.304**, © 2020 The JetBrains Mono Project Authors,
<https://github.com/JetBrains/JetBrainsMono>

- **Source:**
  <https://github.com/JetBrains/JetBrainsMono/releases/download/v2.304/JetBrainsMono-2.304.zip>
- **SHA-256 of the archive:**
  `6f6376c6ed2960ea8a963cd7387ec9d76e3f629125bc33d1fdcd7eb7012f7bbf`
- `JetBrainsMono-Variable.ttf` from `fonts/variable/JetBrainsMono[wght].ttf`:
  `662a196d58f1183bf2d77428b6d5283fe3f45161ab021bea4036bc98e5cac016`
- `JetBrainsMono-OFL.txt` from `OFL.txt`:
  `30f0c136e3c88e422d0791acd97238870f9054a9729bc34cf2ff0d4ed8cac4ad`

`packaging/release/check-fonts.sh` compares the files in each finished package
with those in the repository, and `app/test/features/about/fonts_test.dart`
compares those with the sums above.

## Described elsewhere

- Excerpt from the Majestic Million (CC BY 3.0): `catalog/RANKS-LICENSE`.
- Icons of the domain catalogue (drawn for Humanitl, GPL-3.0-only):
  `catalog/icons/LICENSES.md`.
