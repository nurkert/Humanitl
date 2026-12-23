# Design

Applies to: Humanitl 0.1

This is the design system of the Humanitl desktop app: the direction, the
tokens, the widget vocabulary and the few rules that hold it together. It is
written for contributors who touch `app/`.

Two other documents cover neighbouring ground and are not repeated here:

- [docs/UX.md](UX.md) (German) describes how motion, colour, text and keyboard
  work together screen by screen, with the reasoning behind every rule. Where
  this page states a value, UX.md states how to use it.
- [docs/GLOSSARY.md](GLOSSARY.md) (German) is the binding list of UI terms in
  English and German.

The values live in code, in [`app/packages/ui`](../app/packages/ui). When this
page and the code disagree, the code wins and this page is out of date. The
token tables below are the output of
[`app/packages/ui/tool/dump_tokens.dart`](../app/packages/ui/tool/dump_tokens.dart);
regenerate them instead of editing them by hand:

```sh
cd app/packages/ui && flutter test tool/dump_tokens.dart
```

The script prints the tables between the markers `BEGIN TOKENS` and
`END TOKENS`. Flutter then reports "No tests ran" and exits with code 79; that
is expected, the script has no test cases.

The screenshots on this page are copies of the golden images in
`app/test/goldens/goldens/ci/`. The golden harness renders every glyph of text
as a solid block (the Ahem test font), so the images show geometry, colour and
state, not wording.

## Contents

- [Direction "Airlock"](#direction-airlock)
- [Tokens](#tokens)
- [Components](#components)
- [Layout](#layout)
- [Interaction](#interaction)
- [Motion](#motion)
- [Signature elements](#signature-elements)
- [Language](#language)
- [Anti-patterns](#anti-patterns)

## Direction "Airlock"

### Mood

A calm control room. Every request the agent makes is a package in an airlock:
the interface makes waiting safe and the decision obvious. The surface is
dense, monochrome and precise. Colour appears only when a state changes, and
then it means that state and nothing else.

### References

| Product | What we take from it |
|---|---|
| Linear | A tinted neutral surface, 13 px density, keyboard first |
| Raycast | The command palette as the primary way to act |
| Zed | Hairlines instead of shadows, a quiet status bar |
| Little Snitch | Allow or deny, times duration, times target, with a countdown |

### Anti-references

| Pattern | Why not |
|---|---|
| Burp and ZAP | Visual noise: every panel shouts, nothing is the one important thing |
| Neon | Colour as decoration competes with colour as state |
| Terminal green | Green means "allowed" here; it cannot also be the ambient colour |
| Modal dialogs for decisions | A decision happens in the queue; a modal is reserved for destructive confirmations |

## Tokens

All tokens are reached through `HTokens`, published by `HTheme` and read with
`HTheme.of(context)`. There is a dark and a light instance; the dark theme is
the one the design is drawn for. Scales (type, spacing, radius, sizes, motion)
are shared by both themes. The constants behind them are `HColors`, `HType`,
`HSpace`, `HRadius`, `HSize` and `HMotion` in
[`app/packages/ui/lib/src/tokens/`](../app/packages/ui/lib/src/tokens).

### Colour rules

- Dark first, with neutral greys (R = G = B). Until HUM-355 the neutrals were
  tinted cool (hue around 230); next to the brand yellow that read cold, so
  every surface, line and text step is now achromatic, at the luminance of the
  old step, and a token test holds the OKLab chroma of every grey below
  0.004.
- One accent, the brand yellow `#E8B84B`; in the light theme the ochre
  `#A57A1C`. Text and glyphs on the accent are dark, `#161616`, in both
  themes. The accent marks focus, the primary button, selection and links,
  and nothing else. Before HUM-260 the accent was the blue `#7C9CF5`, which
  was then the `info` colour until HUM-355.
- No blue next to the yellow (HUM-355). `held` is a light orchid, `info` a
  neutral silver (dark) or graphite (light). Blue and cyan survive only in the
  terminal palette, because an agent that writes `ESC [ 34 m` means blue.
- State colours mean states. Red means blocked and nothing else, which is why
  error and secret findings are orange.
- Tints are at most 10 percent alpha (`HColors.tintAlpha`).
- Every colour has an area variant and a text variant. Areas (rails, arcs,
  glyphs, fills) must reach 3:1 against every surface; words must reach 4.5:1,
  including on their own tint. The text variants are derived at runtime by
  `HColorDerivation.textVariant`, never written by hand.
- The light state colours are derived from the dark ones by
  `HColorDerivation.lightState`: 12 percent lower HSL lightness, then lowered
  further in 1 percent steps until the colour reaches 3:1 on all four light
  surfaces.
- Colour is never the only channel. Every state also has a glyph (see
  [`HStateGlyph`](#hstateglyph)), because in the light theme `allowed` and
  `blocked` measure 1.01:1 under deuteranopia.

The rules behind these numbers, and the list of surfaces each colour is
measured against, are in [docs/UX.md, section 3.3](UX.md#33-colour-means-state)
and [section 6](UX.md#6-accessibility-as-numbers).

### Surfaces, text and accent

| Token | Dark | Light |
|---|---|---|
| `bg0` | `#111111` | `#FBFBFB` |
| `bg1` | `#171717` | `#FFFFFF` |
| `bg2` | `#1E1E1E` | `#F5F5F5` |
| `bg3` | `#262626` | `#ECECEC` |
| `line` | `#2E2E2E` | `#E5E5E5` |
| `lineStrong` | `#3D3D3D` | `#CFCFCF` |
| `fg0` | `#E8E8E8` | `#181818` |
| `fg1` | `#A8A8A8` | `#515151` |
| `fg2` | `#707070` | `#828282` |
| `accent` | `#E8B84B` | `#A57A1C` |
| `accentText` | `#E8B84B` | `#755714` |
| `accentFill` | `#E8B84B` | `#A57A1C` |
| `onAccent` | `#161616` | `#161616` |
| `warning` | `#E8B84B` | `#A57A1C` |
| `warningText` | `#E8B84B` | `#755714` |
| `info` | `#E0E0E0` | `#404040` |
| `infoText` | `#E0E0E0` | `#404040` |

What the surfaces are for: `bg0` is the application background, `bg1` a
panel, `bg2` a raised surface inside a panel (rows, inputs, hover), `bg3` the
highest surface (selection, pressed). `fg0` is primary text, `fg1` secondary,
`fg2` tertiary and truly disabled. `warning` has the value of the accent on
purpose (yellow means caution, as on barrier tape), so a warning always comes
with a glyph or a word, never as colour alone.

### State colours

| State | Dark area | Dark text | Light area | Light text |
|---|---|---|---|---|
| `held` | `#D8B1E1` | `#D8B1E1` | `#B56BC6` | `#883B9A` |
| `allowed` | `#4FBF8C` | `#4FBF8C` | `#36956A` | `#26684A` |
| `allowedEdited` | `#57B99F` | `#5BBBA1` | `#3E957E` | `#2B6656` |
| `blocked` | `#E5646E` | `#EB878F` | `#DC303D` | `#A81C27` |
| `timedOut` | `#909090` | `#A7A7A7` | `#717171` | `#5A5A5A` |
| `autoRule` | `#994FBF8C` | `#99E8F7F0` | `#991C4E38` | `#99020705` |
| `passthroughLlm` | `#B48AF0` | `#BD98F2` | `#9154E9` | `#7122E3` |
| `error` | `#F0784F` | `#F28A66` | `#EB4D17` | `#A2340E` |

Eight-digit values are `#AARRGGBB`: `autoRule` is `allowed` at 60 percent
alpha. `held` is a light orchid since HUM-355; from HUM-260 to HUM-355 it
was the sky cyan `#79C9EC`, which read as blue next to the yellow, and
before that the amber `#E0B24A`, which would now collide with the yellow
accent. The orchid is the one hue that keeps an OKLab distance of at least
0.09 to every other state colour and the accent in both themes, under
protanopia and deuteranopia too. `allowedEdited` is
its own teal green and carries an accent pencil dot in its glyph.

Each row of the image below shows, from left to right: the state rail, the
glyph, the label in the text colour, the area swatch, the 10 percent tint and
the text swatch.

| Dark | Light |
|---|---|
| ![State palette, dark](img/design-state-palette-dark.png) | ![State palette, light](img/design-state-palette-light.png) |

### Method colours

HTTP methods borrow hues but are never states: a `DELETE` is not a block.

| Method | Dark area | Dark text | Light area | Light text |
|---|---|---|---|---|
| GET, HEAD | `#E8B84B` | `#E8B84B` | `#A57A1C` | `#755714` |
| POST | `#B48AF0` | `#BD98F2` | `#9154E9` | `#7122E3` |
| PUT, PATCH | `#D8B1E1` | `#D8B1E1` | `#B56BC6` | `#883B9A` |
| DELETE | `#B3E5646E` | `#B3F5C4C8` | `#B3D42431` | `#B3560F14` |
| other | `#707070` | `#9E9E9E` | `#828282` | `#5C5C5C` |

`DELETE` is the blocked hue at 70 percent alpha. In a list the method badge
stands neutral on `bg2` (`HMethodBadge(neutral: true)`), so that a reddish
badge next to a red rail does not read as two blocks.

### Terminal palette

The sandbox terminal maps the 16 ANSI colours onto the same ladder
(`HTerminalPalette`, HUM-042).

| Slot | Dark | Light |
|---|---|---|
| background | `#111111` | `#FBFBFB` |
| foreground | `#E8E8E8` | `#181818` |
| cursor | `#E8B84B` | `#A57A1C` |
| selection | `#1AE8B84B` | `#1AA57A1C` |
| black | `#1E1E1E` | `#CFCFCF` |
| red | `#E5646E` | `#DC303D` |
| green | `#4FBF8C` | `#36956A` |
| yellow | `#E8B84B` | `#A57A1C` |
| blue | `#6F8FEF` | `#3864E9` |
| magenta | `#B48AF0` | `#9154E9` |
| cyan | `#79C9EC` | `#1C91C5` |
| white | `#A8A8A8` | `#515151` |
| bright black | `#707070` | `#828282` |
| bright red | `#EC9097` | `#BA1F2B` |
| bright green | `#74CDA4` | `#28704F` |
| bright yellow | `#EECA78` | `#795A15` |
| bright blue | `#9DB3F4` | `#1847D6` |
| bright magenta | `#D1B7F6` | `#7427E3` |
| bright cyan | `#A6DBF2` | `#167098` |
| bright white | `#E8E8E8` | `#181818` |

### Typography

Two families. Inter for the UI, with the single-storey `cv11`. Its tabular
figures (`tnum`) also widen the space, the full stop and the hyphen, so only
numbers that stand in a column or count have them (`.figures`). JetBrains Mono
for URLs, headers, bodies, hashes, rules and method badges, with tabular
figures. Neither family joins characters: `->` stays two signs. The application
brings both along (`app/assets/fonts`), so it looks the same on every computer.
Each family has a fallback stack (`HType.uiFallback`, `HType.monoFallback`) for
the characters it does not have, such as CJK and emoji.

| Token | Family | Size/line (px) | Weight |
|---|---|---|---|
| `ui11` | Inter | 11/16 | 400 |
| `ui12` | Inter | 12/16 | 400 |
| `ui13` | Inter | 13/20 | 400 |
| `ui14` | Inter | 14/22 | 400 |
| `ui16` | Inter | 16/24 | 400 |
| `ui20` | Inter | 20/28 | 400 |
| `mono11` | JetBrains Mono | 11/16 | 400 |
| `mono12` | JetBrains Mono | 12/16 | 400 |
| `mono13` | JetBrains Mono | 13/20 | 400 |
| `mono14` | JetBrains Mono | 14/22 | 400 |

Weights are 400, 500 (`.medium`) and 600 (`.semibold`). There is no 700.
Line length is capped at 90 monospace characters (`HSize.measureChars`); spare
pane width becomes gutter, never line length.

### Spacing

Everything is a multiple of the 4 px base unit.

| Token | px |
|---|---|
| `unit` | 4 |
| `x1` | 4 |
| `x2` | 8 |
| `x3` | 12 |
| `x4` | 16 |
| `x5` | 20 |
| `x6` | 24 |
| `x7` | 28 |
| `x8` | 32 |
| `panelPadding` | 12 |

### Radius

| Token | px | Used for |
|---|---|---|
| `control` | 4 | Buttons, pills, inputs |
| `card` | 6 | Cards, modals, sheets |
| `panel` | 0 | Panels: square |
| `badge` | 2 | Badges |

### Sizes

| Token | Value (px) |
|---|---|
| `headerBar` | 40 |
| `statusBar` | 24 |
| `paneHeaderHeight` | 48 |
| `railItemHeight` | 48 |
| `borderWidth` | 1 |
| `row` | 36 |
| `rowSelected` | 56 |
| `rowHistory` | 28 |
| `rowBody` | 24 |
| `rowActionSlot` | 28 |
| `hitMin` | 28 |
| `hitDecision` | 120 x 32 |
| `paneMinQueue` | 280 |
| `paneMinInspector` | 480 |
| `paneMinContext` | 260 |
| `paneRatio` | 28/44/28 (percent) |
| `terminalStrip` | 240 x 28 |
| `measureChars` | 90 (characters) |
| `stateRail` | 4 |
| `selectionRail` | 2 |
| `cautionTape` | 4 |
| `hairline` | 1 |
| `splitter` | 7 |
| `glyph` | 16 |
| `tick` | 14 (box of a checkbox, mark of a choice) |
| `ringStroke` | 1.5 |

Row heights are minimum heights, not fixed heights: at a text scale of 2.0 a
row grows with its text. `rowSelected` (56) is now the two-line detail row of
History; a queue row stays 36 px in every state.

### Motion tokens

| Token | Value |
|---|---|
| `enter` | cubic-bezier(0.2, 0.0, 0.0, 1.0) |
| `exit` | cubic-bezier(0.4, 0.0, 1.0, 1.0) |
| `arrive` | 180 ms |
| `press` | 120 ms |
| `sweep` | 200 ms |
| `leave` | 220 ms |
| `ruleDraw` | 240 ms |
| `breathe` | 1200 ms |
| `holdToConfirm` | 400 ms |
| `holdToBlock` | 250 ms |
| `stagger` | 30 ms |
| `rearm` | 350 ms |
| `checkStagger` | 120 ms |
| `cautionTape` | 1200 ms |
| `arriveOffset` | 8 px |
| `hoverGrow` | 2 px |
| `leaveOffset` | 12 px |
| `breatheBelow` | 0.2 |
| `breatheMinOpacity` | 0.72 |

How these combine into the visible micro-interactions is described under
[Motion](#motion).

## Components

A screen builds its look only from the `H*` widgets of `app/packages/ui`.
Behind them stands `shadcn_flutter`, pinned exactly; only this package may
import it (`tools/check-deps.sh` enforces that). `HTheme` builds the library's
theme from `HTokens`, so there is one palette, not two. The developer gallery
`HGalleryPage` shows every token and widget in both themes.

Every interactive widget is a focus stop, at least `hitMin` (28 px) tall, and
shows focus with `HFocusRing`. Interaction states that a golden test cannot
produce with a pointer can be forced with a `preview` argument (gallery and
tests only).

### HButton

Four roles, no fifth (`HButtonVariant`):

| Variant | Look | Use |
|---|---|---|
| `primary` | Filled with `accentFill`, text in `onAccent` | The one action a surface wants |
| `secondary` | Tinted surface with a hairline | A second, equal action |
| `ghost` | No surface until hovered | Quiet actions, the isolation ring |
| `danger` | The blocked hue | Destructive actions, including Block |

Sizes: `sm` is 28 px minimum height (`hitMin`), `md` is 32 px (the height of
`hitDecision`), both read from the tokens in scope, and `bar` is 20 px with
`ui11`, the one named exception below `hitMin`: it exists only for the 24 px
status bar, where 20 px plus the ring on both sides is exactly the bar and the
label shares the baseline of the text beside it. States: rest, hovered,
pressed, focused (ring outside the button, 2 px gap on the primary button),
disabled (`onPressed: null`). Every role reserves the same 2 px for the ring in
the layout; the gap of the primary button is painted beyond that, so buttons of
different roles in one row are equally tall and stand on one baseline. The pressed fill runs for `press` (120 ms) and
keeps its full duration under reduced motion.

### HIconButton

A glyph that is also a 28 px hit target, for close affordances and wherever a
label would be noise. Quiet role: no surface at rest, `bg2` under the pointer,
`bg3` when pressed, focus ring outside. Always has a `semanticsLabel`.
`HIconButton.builder` takes any glyph (the shell's own) in the stroke colour of
the state; an icon-only control is never an `HButton` with a glyph as label,
which stood 6 px wider and put glyph centres of two stacked strips 3 px apart.

### HKeyHint

The shortcut after a label (`Enter`, `E`, `B`), `mono11` in `fg1`, set on the
baseline of the `ui13` label before it in any centred row and at any text
scale.

### HMiddleEllipsis

One line that shortens in the middle, for paths: the whole path when it fits,
otherwise a third of the room for the start, two thirds for the end, and `…`
between them, so the project name stays readable.

### HPill

The split pill behind the [Release Valve](#release-valve). Left half: the plain
action once; holding it for `holdToConfirm` (400 ms) fills and performs the
remembered variant. Right half: a chevron that opens the duration and target
grid. Both halves are separate focus stops; Enter or Space kept pressed does the same
as holding the pointer. States: rest (6 percent fill), hovered, pressed,
holding (fill grows to 20 percent), focused per half.

### HRow

One row of the queue, the rule list or History. Three densities: `row` (36),
`rowHistory` (28), `rowBody` (24), all minimum heights.

| State | Look |
|---|---|
| Rest | 4 px state rail on the left, glyph, title, trailing content |
| Hovered | `bg2` fill and the hover scale (see below); the action slot on the right fades in its action |
| Selected | `bg3` fill; the accent replaces the state rail over the full 4 px |
| In selection | Accent rail without the cursor fill (multi-select) |
| Focused | Ring drawn on the row's own edge (`HFocusRing.inline`) |

Hover and selection never share a fill: Enter allows the selected row, and
allowing cannot be undone. The action slot is always reserved (28 px) and never
moves text; the row content is vertically centred, so a revealed control taller
than the text cannot push it down.

**Hover in every list** (rules, History, queue, audit, changes; `HHoverScale`):
the fill changes over `press` (120 ms) on `enter`, and the row scales evenly
around its centre until its side edges stand `hoverGrow` (2 px) further out,
over the same duration. The scale is painted only: the row keeps its layout
size, its neighbours and its hit area never move, and it is never a
translation. Under reduced motion (`MediaQuery.disableAnimations`) only the
colour changes.

| Waiting | Hovered | Selected |
|---|---|---|
| ![Queue row, waiting](img/design-row-held.png) | ![Queue row, hovered](img/design-row-hover.png) | ![Queue row, selected](img/design-row-selected.png) |

### HStateGlyph

The glyph of a flow state, 16 px, optionally inside a countdown ring
(`ringStroke` 1.5 px). Glyph per state: `held` hourglass, `allowed` arrow up
right, `allowedEdited` arrow with accent pencil, `blocked` shield with cross,
`timedOut` clock with cross, `autoRule` bolt, `passthroughLlm` double chevron,
`error` warning triangle. The ring shows the remaining decision deadline as arc
length; used time is a gap, not a track. It never turns red. Below 20 percent
and again below 5 percent the glyph breathes three times, never below
72 percent opacity, then rests. Under reduced motion a second, still ring at
40 percent alpha replaces the breath.

### HGlyphIcon

Draws one `HGlyph` (21 shapes after the Lucide icons) at a size and colour. The
glyphs are painted, not loaded from an icon font. `info`, `search` and `check`
came with the settings overlay (HUM-404), the filled `star` with the default
model server (HUM-405).

### HBadge and HMethodBadge

`HMethodBadge` is at least four monospace characters wide (`POST`), so hosts
after it form one column in the queue; longer methods grow.

`HBadge` is a small tinted label: 11/500, radius 2, 10 percent area tint, chip
18 px tall inside a reserved 28 px. Area colour and text colour are separate
(`color` and `textColor`); the text defaults to the text variant of the area
colour. With `onTap` it becomes a focus stop. `mono: true` uses the monospace
family for protocol tokens.

`HMethodBadge` is an uppercase monospace `HBadge` in the method hue, or
neutral on `bg2` in lists.

### HTextField

A one-line input on `bg2` with a hairline border and the accent as cursor.
Monospace by default, because most inputs are compared with something
(hosts, paths). States: empty with `fg2` placeholder, filled, focused (ring
drawn by the library with our metrics: 2 px accent, 2 px gap), disabled.
`onChanged` reports only what a person typed.

### HCheckbox

A box with its label and an optional `hint` sentence that says what ticking it
costs. Box 14 px (`tick`), centred on the first line of the label at any text
scale; the box lines up with the left edge of a button below it. States: off, on (accent fill, `onAccent` tick),
focused, disabled (label in `fg2`, no accent). The border of an empty box is
`fg2`, at least 3:1, and `lineStrong` when disabled, so that a box that takes
no tick is weaker than one that does.

### HSegmented and HChoiceChips

`HSegmented` is a row of mutually exclusive options; `HChoiceChips` is a row
of independent toggles. The chosen option gets the highest surface and primary
text, never the accent fill: the accent belongs to the one action of a screen.
Each segment is its own focus stop, at least 28 px tall. `HSegment` and
`HSegmentOption` are their building blocks. `HChoiceChips` takes a
`WrapAlignment`, so chips that wrap at the right edge of a row keep that edge
(HUM-404).

### HPanel

A persistent region of the shell: `bg1`, hairline border, no radius, no
shadow. Optional title (13/600) with actions, a hairline below it, 12 px body
padding.

### HSheet

A panel that slides in from the right, 360 px wide by default: rule from
request, history detail, isolation details, settings. It never asks a question
that would block the queue. It holds the focus while open and closes on
Escape. Title 16/600, close affordance is an `HIconButton`.

### HModal

A centred card (420 px default) over a scrim. Reserved for destructive
confirmations: blocking more than five flows at once, deleting a forever rule,
stopping a running sandbox. Traps focus, returns it on close, Escape dismisses
when the modal is dismissible. Title 16/600, actions right-aligned.

### Settings overlay

Not a widget of `packages/ui` but a pattern of the app (`app/lib/features/settings/`,
HUM-404), built from the parts above. The settings come up from below:

- **Shape.** A panel over 75 % of the window height, the full width minus
  16 px (`x4`) on each side, flush with the bottom edge, `bg1` with a
  `lineStrong` hairline and the `card` radius on the two top corners. The
  application behind it is dimmed with `bg0` at 72 %, the scrim of `HModal`.
  It lies above everything, the floating terminal included, which stays
  where it is under the scrim; only the command palette lies above it.
- **Head.** One row of `paneHeaderHeight`, but outside the shell grid: the
  title (16/600) over the column of categories, the search field starting on
  the left text edge of the rows (glyph `search`, at most 360 px wide), and
  the close `HIconButton` at the right.
- **Categories.** A column on the left, 200 px wide (160 px when the panel is
  narrower than 760 px): Models, Agent, Sandbox, Requests, Interface,
  Network, Background service. Each entry looks like a rail entry: hover `bg2`, chosen
  `bg3` with the 2 px accent mark (`selectionRail`) on the left edge.
- **Rows.** Name (13/500) and one short help sentence (12, `fg1`) on the
  left, the control on the right, every control of a page on the same right
  edge. A text field takes 320 px; a segmented control keeps its own width.
  When a control would leave the text less than 200 px, or the row is under
  560 px, the control moves under the text, on the left edge, instead of
  squeezing it. A hairline separates two rows; a row is inset 12 px, so the
  1.2 s highlight after a jump (accent at 12 %) has a margin of its own.
  Longer explanations stand behind an `info` button beside the name and open
  in place. "Applies from the next session" (12, `fg2`) stands only under
  rows a running session does not pick up. All controls are 28 px high
  (`hitMin`); on/off is two segments, On and Off, not a checkbox with a
  label that repeats the name. The restart on the Background service page is the
  control of the status bar at row size (`HButtonSize.sm`), handed in by
  the shell. "Saved" takes no width while hidden, so a long name wraps
  only where it must.
- **Writing.** A choice writes at once; "Saved" with the `check` glyph fades
  in beside the name (`arrive`) and out after 2 s (`copyFeedback`). A refusal
  of the background service stands under the row in `stateText.error`.
- **Motion.** In from below over `arrive` on `enter`, out on `exit`; under
  reduced motion it only fades.
- **Search.** Hits replace the page, grouped by category under a 12/600
  heading, each a list entry with its help as a second line. No hits: one
  sentence and a "Clear search" button.
- **Models (HUM-405).** The saved model servers stand as cards in a grid that
  fits as many as possible at 216 px or more and stretches them to fill the
  row: `bg2` with the `line` hairline and the `card` radius, the hairline
  `lineStrong` and the card a little larger under the pointer (`HHoverScale`,
  scale only). A card shows the name (mono 12/500), the host (mono 11, `fg1`),
  the default model (13), a hairline, the key state with the `lock` glyph and
  the last check of this app session (`check` in `allowed`, `triangleAlert` in
  `error`, `minus` in `fg2` before any). The default carries the filled `star`
  in the accent and the word "Default" (11/500, `accentText`). The card "Add
  server" is the same size, `bg1` until hovered, with the `plus` glyph. A
  click opens the detail view in place of the cards: "All servers" as a
  ghost button with a left chevron, the name (mono 14/600), the star, "More"
  (Rename, Remove) as a menu at the right edge, then the rows Endpoint, Model
  and Access key in the row grid above, and a footer with "Make default" on
  the left and "Unsaved changes", Cancel and the primary Save on the right.
  Under the cards, "Who uses which server" is a bordered table of rows, each
  with a name, a second line in `fg2` and a menu button with the current
  server at the right edge; an unconfirmed project server adds a line with
  `triangleAlert` in `warningText`.

The keys are in [Interaction](#shortcuts) and in
[docs/UX.md, section 4.12](UX.md#412-settings).

### HPopover

A small box with an arrow that explains a control once (a coach mark). It sits
beside its target in the layout, never over it, takes no focus and binds no
key. It arrives with `arrive` and `arriveOffset`, without blinking. Arrow up or
down (`HPopoverArrow`).

### HNoticeLayer and HNoticeCard

Notices float; they never take a band of the layout (HUM-302). `HNoticeLayer`
lays them over the top right of their region, 8 px from the edges: the window
below the header row of the panes for window-wide notices (at the header's real
height, which grows with the text scale), the area under the sandbox header
for its findings (never over the bottom two rows of the terminal). The queue
cards stand at the bottom right of the list area, so the newest rows at the
top stay clickable. A card is as wide as the region minus its insets, at most 420 px
(`noticeMaxWidth`); cards stack with an 8 px gap and scroll beyond a bounded
height. The region keeps its full size, so nothing moves and no terminal is
resized when a notice comes or goes. `HNoticeCard` is the surface: `bg2`,
`lineStrong` hairline, `card` radius, an optional state rail, no shadow. Its
close affordance (`HNoticeDismiss`) is an `HIconButton` inside the card, 4 px
from its top right corner, with its label on hover. Only the first line of
the card (its `header`, the badges of a diagnostic) keeps clear of it; the
text below runs to the inner edge. A diagnostic as a notice is an
`HDiagnosticCard` with `dense: true` and the same affordance in its `dismiss`
slot. Notices take no focus, bind no key and do not close on Escape; window-wide
notices wait while any layer (`HLayerScope.openLayers`) is open.

### HKeepClear and the floating terminal

`HKeepClear` marks a region nothing floating covers on its own (HUM-300): the queue
pane, the Decisions action bar, every notice column of an `HNoticeLayer`,
every `HSheet` and every `HModal` inside the work (the command palette opts
out, it lies above everything). It draws nothing and takes no pointer or
focus; a region in a hidden section or without height counts as nothing.
The floating terminal is the one floater today: a window over the sections
only (never rail, header or status bar), `bg1` with a `lineStrong` hairline
and the `card` radius, no shadow. A 28 px title bar in `bg2` (title `ui12`
semibold, drag by it) carries a ghost button back to the Sandbox section and
an `HIconButton` close; below it the terminal with its usual banner, which
there keeps only the full-window button. A 14 px grip in the window's
corner across from its anchor resizes it between 320 x 200 and 80 % of the
sections (at most 1280 x 800, #129), the same at every anchor; on a middle axis it
sits right or bottom and the window grows on both sides. When the grip sits
in the top row, title bar and banner leave its 14 px free on its side
(HUM-352). The window holds to one of nine anchors (the corners, the middles
of the edges, the centre), 12 px (`x3`) from the edges it holds to, bottom
right by default. Let go calmly, it snaps to the nearest anchor; thrown
(from 400 px/s), to the next anchor in the direction of the throw, and it
glides there in `arrive` (HUM-352). Without a free corner it shrinks to a title strip of `terminalStrip`
(240 x 28, HUM-315): `bg2` with the `lineStrong` hairline and the `card`
radius like the window, the picture-in-picture glyph, "profile · tab" in
`ui12` semibold, and a ghost button with the maximize glyph that opens it
again. The strip takes the first free corner in the same order as the
window; on the Sandbox page the window and the strip give way to the pane.
Notices inside the window (`HKeepClearExempt`) keep nothing clear from it,
and the bar with Allow and Block keeps clear only while a request waits.
All of this holds only until the person drags or resizes the window (#129):
from then on the anchor and size they chose win, over regions to keep
clear too, and only a window that does not fit into the sections at all
still shrinks or turns into the strip.

### HContextMenu

The right-click menu (`HMenuItem`, `HContextMenuController`). It appears
without motion; every entry is at least 28 px tall and fills under the
pointer. Disabled entries stay in place so the order never changes.

### HHairline

A 1 px separator, horizontal or vertical, in `line` or `lineStrong`. The design
uses hairlines where others use shadows.

It takes `hairline` (1 logical px) in the layout and draws whole physical
pixels (HUM-356, `RenderHairline`). Where a logical pixel is a whole number of
physical ones (100 %, 200 %, a screen of double density) it draws exactly as
before, a line through the middle of its box. At a fractional ratio, such as
the application scaled to 125 % or 175 %, it rounds its thickness to whole
physical pixels (at least one) and draws without anti-aliasing, so the line
covers whole rows of pixels instead of a soft band across two. The ratio comes
from the `MediaQuery` (device pixel ratio times scale), so a change of scale
reaches every line, also one in a cached layer.

It deliberately does not ask where it stands on the screen: a list that moves
its rows as layers while scrolling does not repaint them, and a position read
at paint time would go stale. A rectangle exactly one physical pixel thick
without anti-aliasing covers exactly one row wherever it starts; that holds for
Skia's aliased rasterization. A renderer that always smooths edges (Impeller
with MSAA) still draws a narrow band at a fractional position. Borders of boxes
(`borderWidth`) are not snapped yet; they behave like any Flutter border at a
fractional device pixel ratio.

### HFocusRing

The one focus ring of the system: 2 px of accent outside the control, shown in
one frame, never animated, never recolouring an existing border. A 2 px gap
appears only where the ring would otherwise touch a fill of the same colour
(the primary button). `HFocusRing.inline` draws on the child's own edge for
edge-to-edge rows.

### HSkeleton and HWait

`HSkeleton` draws the hairlines of the rows that are about to arrive, in `fg2`,
without motion, at the height of the list it stands in. There is no spinner in
the app. `HWait` applies the two thresholds: nothing for the first 150 ms, then
the skeleton for at least 400 ms.

### HCautionTape

The barrier tape: diagonal stripes in brand yellow and black, 4 px tall, moving
sideways at one period (16 px) per 1200 ms. It is a brand mark, not a state and
not a control, and stands still under reduced motion. Where it may appear is
ruled in [docs/UX.md, section 3.6](UX.md#36-the-caution-tape).

### HAnimatedFill

Animates one colour with a duration that survives the platform's
`disableAnimations` flag. Used for press fills, which keep their full duration
under reduced motion.

### Editor decorations

`HDecoratedTextController`, `HEditorDecoration` and `HEditorDecorations` paint
the three editor marks: `secret` (wavy underline in `error`), `pii` (wavy
underline in `warning`) and `replaced`, the [Diff-Glow](#diff-glow).

### Theme plumbing

`HTheme` (with `HTheme.dark`, `HTheme.light`) publishes the tokens;
`HThemeMode` (`dark`, `light`, `system`) maps the `ui.theme` setting to them;
`hLocalizationsDelegates` supplies the library's own strings.

## Layout

The shell is a 40 px header bar, a left icon rail, the active section and a
24 px status bar. Panes are persistent and resizable; sheets come in from the
right; the settings come up from below as an overlay (see
[Settings overlay](#settings-overlay)); modals are only for destructive
confirmations.

![Decisions screen with three requests that wait for a decision](img/design-intercept-layout.png)

### Shell

| Part | Size | Notes |
|---|---|---|
| Header bar | 40 px | App mark, session, isolation ring, window controls |
| Chip row | 40 px, border included | Under the header bar while a session view is open; rail, panes and sheets start under it; the fields of the status line (#148, [docs/UX.md, section 4.14](UX.md#414-the-chip-row-above-a-session)) |
| Icon rail | 48 px collapsed, 200 px expanded | Decisions, History, Rules, Sandbox, Audit, Setup; `Ctrl+Shift+0` toggles |
| Status bar | 24 px | Background service connection, quiet text |
| Pane header | 48 px, border included | `paneHeaderHeight`, always `HPaneHeader`; the same row as the first rail item |
| Rail item | 48 px | `railItemHeight`; starts directly under the header bar |
| Active section marker | 2 px accent on the rail, full item height | `selectionRail` |

Every pane and side sheet header ends on one line across the window, and two
adjacent regions share one divider. The rules are in
[docs/UX.md, section 3.7](UX.md#37-layout-grid).

![Icon rail, expanded](img/design-icon-rail.png)

### Decisions: three panes

| Pane | Default share | Minimum width | Content |
|---|---|---|---|
| Queue | 28 % | 280 px | Requests that wait for a decision, grouped by host |
| Inspector | 44 % | 480 px | The request card, the action bar, or the editor |
| Context (domain) | 28 % | 260 px | What is known about the target domain |

Splitters are 7 px grips with a 1 px hairline in the middle, 2 px while
dragged, and move 8 px per arrow key of their axis when focused; a double
click restores the default split. Every boundary between two panes is one,
side by side or stacked (the Sandbox terminal above its tabs, HUM-305). Each
screen's ratios persist in the UI state file (`$XDG_STATE_HOME/humanitl/ui-state.json`)
under `paneSplit.<screen>`, written when a drag ends.

### Queue row

36 px minimum height in every state, single line: 4 px state rail, 16 px state
glyph with its countdown ring, neutral method badge, host (13/500), path in
mono 12 shortened in the middle, findings chip, and the reserved 28 px action
slot, where hover or focus reveals Block (250 ms hold). The remaining time is
the arc of the ring, not `mm:ss` digits, and a row never allows; allowing
needs the full URL on the card. Hosts are never shortened at the end. The full
anatomy is in [docs/UX.md, section 3.4](UX.md#34-the-queue-row-written-out). A 4 px
caution tape runs under the queue header while at least one request waits for a decision.

### Onboarding stage

The first-run flow has the window to itself, so it is composed as one picture
instead of a form in a corner (#274). `StageLayout`
(`app/lib/core/ui/stage/stage_layout.dart`) computes every measure
below from the room there is, never from the platform; the widgets only place.

| Layout | When | Composition |
|---|---|---|
| Compact | narrower than 1080 px or lower than 620 px | One centred column of at most 640 px, above it the brand and "Step 2 of 5" with five dots, level cards below each other |
| Wide | from 1080 x 620 px | Rail and pane over the whole room |
| Framed | from 1536 px width, or from 986 px height at 1200 px width | The same as one panel in the middle, with a `lineStrong` hairline and the `card` radius on `bg0` |

- **Proportions.** The golden section divides the stage into rail (0.382,
  `bg1`) and pane (0.618, `bg0`), and gives the framed panel its shape. The
  content column stands in the middle of the pane.
- **Scale.** On a large screen panel, type, spacing and controls grow together
  (`StageScale`), so that a full screen looks composed and not like a
  dialog on an empty desktop. Every size takes the next token of its scale, or
  the one after it; only the heading leaves the scale, and only here.

  | Scale | Room from | Panel at most | Column | Body | Heading | Button `sm`/`md` | Check mark |
  |---|---|---|---|---|---|---|---|
  | `standard` | | 1440 x 890 px | 640 px | 13/20 | 20/28 | 28/32 | 14 |
  | `large` | 1760 x 980 px | 1760 x 1088 px | 720 px | 14/22 | 26/34 | 32/36 | 16 |
  | `grand` | 2176 x 1300 px | 2080 x 1286 px | 880 px | 16/24 | 32/40 | 36/40 | 18 |

- **Rail.** Mark and name, one line about Humanitl, and the five steps with a
  check, an accent dot or a ring; below them the rail belongs to the fist. It
  has no control. The caution tape runs the full height of its edge and stands
  still. In the wide layout rail and tape are painted on behind the title bar
  up to the window's edge, because the bar has no surface of its own and the
  rail would look cut off below it. They only paint there: the bar still drags
  the window. Under the banner of a lost connection they end at the banner.
- **Height.** The title stands at one height on every step of a window: 16 px
  below the brand line in the compact layout, 0.146 of the stage (the golden
  section taken four times) beside the rail. A title that moves from step to
  step makes the window restless, so this comes before a balanced free height.
  The content grows downwards only, so a row that starts to install never moves
  the field somebody types in. The footer is pinned on the edges of the column.
- **More below.** Content that does not fit ends above its lower edge after a
  whole line or button, never in the middle of one (#325), and a small "More
  below" says so and scrolls on to what was hidden, because a cut line alone
  reads as the end. Only where very large type leaves too little room may the
  edge cut a button, and even then never its line. It has a strip of its own above the footer line, because a chip over
  the content covered what one had to read or press. Both are gone as soon as
  the end is in view.
- **Waiting.** An answer of the background service that takes longer than 3 s
  puts one quiet line above the actions, "Waiting for the background service…".
  The screen, the choice and "Back" stay; the line goes with the answer.
- **Coming back.** Opened again before it is finished, the flow goes on at the
  step where it was, with the level and the agents chosen there; codes and keys
  are never kept. Opening the app sends nothing out, so with an install still
  to start it goes on at the agents, and "Install and continue" starts it.
  Beside a run that still goes it shows that run, and what waits starts with
  "Continue installing".
- **Cancelled.** After `humanitl agents cancel` nothing further starts by
  itself, on the install screen, on the last screen and after the flow (#325).
  The agents still waiting name the button that goes on: "Waits for “Continue
  installing”."
- **Interrupted.** An install or a sign-in whose run is gone without a result,
  because the background service restarted or somebody cancelled it, says so
  and offers "Try again" or "Sign in again". Both rows carry the same word,
  "Interrupted". Nothing starts again by itself.
- **No agent.** The last screen of a walk without an agent offers "Choose an
  agent", which leads back to the list and from there on as usual (#325).
- **Ready.** Only an agent that needs no sign-in any more is called "Ready", and
  the line under it says why when none is stored: it uses the model server or a
  stored access key, or it is the installation of this computer, whose sign-in
  Humanitl cannot see. One that asks for its sign-in in its first session stands
  as "Installed" and says so (#325).
- **Closing.** While an agent installs or waits, the close button of the window
  asks once and says truly what goes on and what does not, also after the
  flow while its last installs wait. The question goes when nothing is open. The window buttons
  are no stop of the Tab order in the flow; assistive technology reaches them.
- **Parts.** Stage, frame, heading, actions, steps and scrolling part live in
  `app/lib/core/ui/stage/` and know no feature. A page hands its steps in as
  names, so every guided page is made of the same parts.
- **One edge.** Text, cards, footer line and the words of quiet buttons start
  on the same line. A control with a focus ring outside keeps 2 px for it, and
  everything else takes the same 2 px (`StageInset`).
- **Fist.** The [ASCII fist](#ascii-fist) follows these rules:
  - *Place beside a rail:* on the axis of the rail, its middle on the lower
    line of the thirds, because on an intersection of the thirds of the whole
    stage it would be cut by the tape and lie under the content.
  - *Height beside a rail:* 0.618 of the stage, because the rail then has one
    subject and not a small ornament.
  - *Distance from the steps:* at least `x3` below the step list; where the
    list reaches further down the fist keeps its foot and gives up height at
    the top, because a fist that touches a step reads as a mistake. At 1280 x
    800, 1920 x 1080 and 2560 x 1440 it is up to 11 percent smaller and its
    middle less than 4 percent of the height lower. With less than 200 px left
    it is left out.
  - *Compact layout:* only beside the welcome, small, on the right line of the
    thirds, because only there it stands free and whole: the heading ends
    before it and the list begins below it. Every other step has content in
    that place, and a fragment behind a card reads as dirt. It is left out
    where the heading would keep less than 320 px (times the text scale), and
    below 480 px height.
  - *Strength:* 18 percent on dark and 24 percent on light, because at 4 to 8
    percent its thin glyphs could not be told from a dirty surface. Text over
    it keeps 4.5:1.
  - *Colour:* washed with the accent, because its own browns read as grey when
    they are this faint; the glyphs are a little larger than their cells so
    that no scan lines show.
  - *Motion:* a turn takes 24 s at five pictures a second, because it should
    be noticed and not watched. It stands still under reduced motion, while
    the window is not in front, and 20 to 40 s after the last touch: every picture
    paints the window again. Where one costs more than 20 ms, as without a
    graphics card, it stays still for good.
- **One yellow button.** The accent fill is always the next thing to do: in a
  sign-in "Open in browser", then "Sign in" once a code is entered, then
  "Continue". While an install runs, "Continue" can be pressed and stays
  quiet until an agent is ready. A failed row takes the accent until then.
- **Choices.** Level cards show the levels this kind of computer has: two
  under Linux, one on macOS. Name, state words, sentence, what the level does
  not protect against; the technical name comes last. A level that cannot start
  shows name, state word, sentence and one plain line that it is not available.
  Reason, command and technical name wait behind "Details" and open below the
  cards over their full width, because they are a wall of text in a column, and
  no card changes its height. The state words have a row of their own, so
  that the sentences of two cards start at one height. "Available" is not said
  beside "Recommended here". Agents are tiles, two in a row; the box carries
  the name of the agent. Cards and tiles share the gap (12 px to the eye) and
  the look of a choice: accent hairline and 6 percent accent on `bg1`.
- **Contrast.** Text to read is at least `fg1`, also in a card that cannot be
  chosen. That a card is locked says its ring, its state word and its sentence,
  never paler text.

### Other fixed widths

| Element | Width |
|---|---|
| `HSheet` default | 360 px |
| `HModal` default | 420 px |
| Decision hit target (Allow, Block) | at least 120 x 32 px |
| Smallest hit target | 28 px |

Screen-by-screen layout (History, Rules, Sandbox, Audit, Setup, empty states)
is in [docs/UX.md](UX.md).

## Interaction

The keyboard is a first-class way to work: every pointer path has a key
([docs/UX.md, section 5](UX.md#5-keyboard-and-mouse)). Single-letter keys never
fire while a text field has focus; the chords (`Ctrl+F`, `Ctrl+L`) do. The two
decision keys ignore key repeat, and Allow re-arms only 350 ms after a new
request is selected, so an Enter kept pressed cannot allow the queue unread.

### Shortcuts

The vocabulary is fixed in
[backlog/CONVENTIONS.md, section 3.9](../backlog/CONVENTIONS.md#39-flutter-app).
The table lists each binding as the app has it in 0.1, checked against
`app/lib/core/shortcuts/intents.dart`, `app/lib/features/intercept/intents.dart`,
`app/lib/features/history/history_screen.dart` and
`app/lib/features/editor/editor_intents.dart`.

| Key | Action | Intent | Where |
|---|---|---|---|
| `Enter`, `A`, `Ctrl+F` | Allow the selected request once, unchanged | `AllowIntent` | Decisions |
| `B`, `Ctrl+L` | Block the selected request | `BlockIntent` | Decisions |
| `Ctrl+Enter` | Block with the note, from inside the note field | `BlockIntent` | Decisions |
| `E` | Open the editor for the selected request | `EditIntent` | Decisions |
| `N` | Focus the block note | `NoteIntent` | Decisions |
| `Shift+Enter` | Open the remember grid without deciding | `OpenRememberIntent` | Decisions |
| `1` to `4` | Remember duration: once, session, one hour, always | `RememberDurationIntent` | Decisions |
| `Shift+1` to `Shift+4` | Remember target: exact URL, host, domain, host and method | `RememberTargetIntent` | Decisions |
| `Ctrl+Shift+F` | Allow the selection or the group under the cursor | `AllowGroupIntent` | Decisions |
| `Ctrl+Shift+L` | Block the selection or the group under the cursor | `BlockGroupIntent` | Decisions |
| `Ctrl+A` | Select the group under the cursor | `SelectGroupIntent` | Decisions |
| `Left`, `Right` | Fold or open the group | `ToggleGroupIntent` | Decisions |
| `Shift+J` | Merge requests that arrived while reading | `MergeArrivalsIntent` | Decisions |
| `J`, `Down` / `K`, `Up` | Next / previous row | `NextFlowIntent` / `PrevFlowIntent` | Decisions, History |
| `Esc` | Close the coach mark | `CloseCoachMarkIntent` | Decisions |
| `S` / `P` / `Esc` | Send anyway / pseudonymize / close, in the findings pause | `SendAnywayIntent` / `PseudonymizeIntent` / `CloseFindingsPauseIntent` | Findings pause |
| `Ctrl+R` | Pseudonymize the selection | `PseudonymizeSelectionIntent` | Editor |
| `Ctrl+Enter` | Send the edited version | `SendEditedIntent` | Editor |
| `F3` | Next finding | `NextFindingIntent` | Editor |
| `Esc` | Close the editor | `CloseEditorIntent` | Editor |
| `Enter` | Open the selected row | `OpenFlowIntent` | History |
| `/` | Focus the filter | `FilterIntent` | History |
| `Alt+Up`, `Alt+Down` | Move a rule up or down | `MoveRuleIntent` | Rules |
| `Ctrl+1` to `Ctrl+6` | Go to Decisions, History, Rules, Sandbox, Audit, Setup | `NavIntent` | Everywhere |
| `Ctrl+K` | Command palette | `PaletteIntent` | Everywhere |
| `Ctrl+,` | Settings | `SettingsIntent` | Everywhere |
| `Ctrl+F`, or typing outside a text field | Search the settings | none, local to the overlay | Settings overlay |
| `Up` / `Down`, `Home` / `End` | Previous / next category, first / last; the choice follows | none, local to the column | Settings overlay, categories |
| `Enter` | Open the first hit | none | Settings overlay, search field |
| `Esc` | Empty the search; with an empty search, close | `DismissIntent` | Settings overlay |
| `Ctrl+Shift+0` | Expand or collapse the icon rail (`Ctrl+0` until HUM-356) | `ToggleRailIntent` | Everywhere |
| `Ctrl` + `+` (also `Ctrl+=`, numpad `+`) / `Ctrl` + `-` (also numpad `-`) / `Ctrl+0` (also numpad `0`); `Cmd` on macOS | Scale the whole application one step of 10 % larger / smaller / back to 100 %, between 50 and 300 %, kept across restarts (HUM-356) | `UiScaleIntent` | Everywhere, also inside the terminal |
| `Ctrl+Shift+Enter` (also numpad `Enter`) | Show the terminal over the whole window, and back (HUM-298) | `ToggleTerminalFullWindowIntent` | Everywhere, also inside the terminal |
| `Ctrl+Shift+P` | Let the terminal float as a small window over the sections, and put it back (HUM-300); nothing while no agent runs | `ToggleTerminalFloatIntent` | Everywhere, also inside the terminal |
| ``Ctrl+` `` (the key left of `1`, by position) | Give the keyboard to the terminal that is shown, without changing the layout; with a running agent and no terminal on the screen it lets the terminal float first (HUM-303, HUM-300) | `FocusTerminalIntent` | Everywhere, also inside the terminal |
| `Ctrl+Alt` + `+` (also `Ctrl+Alt+=`, numpad `+`) / `Ctrl+Alt` + `-` (also numpad `-`) | Terminal text one step larger / smaller, 10 to 28 px, kept across restarts; `Ctrl` + wheel over the terminal does the same (HUM-301; `Ctrl` alone until HUM-356) | `TerminalZoomIntent` | While a terminal is shown, also inside it |
| `Ctrl+Alt+0` (also `Ctrl+Alt` + numpad `0`) | Terminal text back to its default size (HUM-301, HUM-356) | `TerminalZoomIntent` | While a terminal is shown, also inside it |
| `Ctrl+Shift+C` / `Ctrl+Shift+V` (`Cmd+C` / `Cmd+V` on Apple platforms) | Copy the terminal selection / paste into the terminal; plain `Ctrl+C` and `Ctrl+V` stay with the agent (HUM-313), except that plain `Ctrl+C` copies while text is selected (HUM-353, not on Apple platforms) | `TerminalClipboardActivator`, no intent | Only inside the terminal |
| `Ctrl+Shift+T` | Open a further shell in the running sandbox as a tab of the terminal; only while the background service offers `sandbox.exec` and a session runs (HUM-314) | `OpenShellIntent` | Only in the terminal and its tabs |
| `Ctrl+PageUp` / `Ctrl+PageDown` | Previous / next tab of the terminal, around the end; with the agent's tab alone the chords stay with the agent (HUM-314) | `SwitchTerminalTabIntent` | Only in the terminal and its tabs |

Three intents of CONVENTIONS 3.9 have no binding in 0.1, because a key that
does nothing is worse than no key ([docs/UX.md, section 5](UX.md#5-keyboard-and-mouse)):

| Key in CONVENTIONS 3.9 | Intent | State in 0.1 |
|---|---|---|
| `R` | `ScopeIntent` | Not bound; `Shift+Enter` opens the remember grid instead |
| `Ctrl+D` | `ToggleDomainPanelIntent` | Intent exists, not bound |
| `Ctrl+B` | `AddRuleIntent` | Not bound |

CONVENTIONS 3.9 also names `DurationIntent(n)` on `1/2/3` and `TargetIntent(n)`
on `Shift+1..4`; the app implements them as `RememberDurationIntent` and
`RememberTargetIntent` with four durations, and `Ctrl+1..5` became
`Ctrl+1..6` when the Setup section arrived.

### Decision rules

- Allow and Block are never adjacent.
- New requests never steal focus, and the list is never re-sorted under the
  cursor; arrivals wait behind a "+3 new" pill (`Shift+J` merges them).
- Requests are grouped by host. A batch button names its target ("Allow 14 to
  registry.npmjs.org"), never "Allow all".
- Before a decision is remembered, the rule is shown as a sentence, for
  example `allow · GET · *.npmjs.org · this session`.
- The default duration is the session, not forever.
- A saved rule confirms inline ("Rule saved · Undo"), not with a toast.
- A request allowed by a rule shows only as a feed row with a rule chip and a
  counter in the rail.
- When the queue goes from 0 to 1: a desktop notification with Allow and Block,
  a tray badge, and on return a banner ("The agent has been waiting for
  4 min").

The action bar below the request card, with the release valve on the left and
Block on the far right:

![Action bar](img/design-action-bar.png)

## Motion

Motion explains a state change; it does not decorate. Entries use `enter`
(`cubic-bezier(0.2, 0, 0, 1)`), exits use `exit` (`cubic-bezier(0.4, 0, 1, 1)`).
Under reduced motion distances drop to zero and loops stop, but the durations
that confirm a decision (fade, press fill, rail sweep) stay
([docs/UX.md, section 2.10](UX.md#210-reduced-motion)).

| # | Micro-interaction | Duration | Easing | What moves |
|---|---|---|---|---|
| 1 | Arrival | 180 ms (`arrive`), rows of one burst 30 ms apart, at most 5 staggered | `enter` | The row slides 8 px down into place and fades in |
| 2 | Countdown | Breath period 1200 ms (`breathe`), 3 breaths at 20 % and again at 5 % remaining | ease in-out | The ring around the glyph shrinks; the glyph breathes, never below 72 % opacity, never turning red |
| 3 | Decision | Fill 120 ms (`press`), rail sweep 200 ms (`sweep`) | `enter` | The pressed control fills, then the state rail sweeps to the new state colour |
| 4 | Leave | 220 ms (`leave`) | `exit` | Glide and fade in the first 60 %, height collapse in the last 60 %; allowed rows glide right, blocked and timed-out rows glide left, 12 px |
| 5 | Rule draw-in | 240 ms (`ruleDraw`) | `enter` | A new rule row grows and fades into the rule list, once |

Holding has its own timings: 400 ms (`holdToConfirm`) on the release valve,
250 ms (`holdToBlock`) for Block in a row and in the action bar. The three
isolation checks appear 120 ms apart (`checkStagger`), so three proofs read as
three, not as one switch. What never animates (focus rings, context menus,
row heights) is listed in [docs/UX.md, section 2](UX.md#2-the-motion-language).

## Signature elements

### Release Valve

Allow is a split pill (`HPill`, used by the Decisions action bar). The left
half says "Allow" and sends the request once. The right half, a chevron, opens
the duration by target grid. Holding the left half for 400 ms fills it green
and sends the request with the remembered rule; the label switches to the
remembered action while pressed. Allowing cannot be undone, so the protection is
in time, not in a modal or a smaller target. Enter or Space kept pressed does the same
from the keyboard; a key repeat never decides.

![Release valve while pressed](img/design-release-valve-holding.png)

### Isolation Ring

A 20 px ring in the header bar, one arc per guarantee of the sandbox (no
network interface, exactly one socket to Humanitl, no new sockets under
seccomp). Each arc is grey while unmeasured or disconnected, yellow and
breathing while it is being measured, green when the guarantee holds and red
when it does not. A closed green ring is only ever three measured results.
The ring is a ghost button: a click opens the Sandbox section on its isolation
tab, which lists each guarantee with the evidence the shim wrote, opens the
exact sandbox command line, and adds a fourth line in the warning colour for
the declared exception, for example "Exception: LLM at 192.168.1.20:11434 --
passthrough, recorded, never waits for a decision.".

Ring states, left to right: 3 of 3 passed, 2 of 3 with one failed, no report
(all failed), not yet measured.

![Isolation ring states](img/design-isolation-ring-states.png)

The isolation tab with three passed guarantees and the exception line:

![Isolation panel](img/design-isolation-panel.png)

### Diff-Glow

In the request editor, every span a person replaced with a pseudonym gets a
1 px accent underline and a 10 percent accent fill
(`HEditorDecorations.glowAlpha`, `underlineWidth`). This is the one place
where the accent means something other than focus. Findings are drawn
differently, with a wavy underline: orange for checksum-verified secrets,
yellow for personal data, so "look here" and "done" differ without colour.
Which pseudonym replaced what is listed in the mapping strip below the editor,
collapsed until opened, with the original value masked; the mapping stays on
the host and never reaches the agent. BACKLOG.md section 5 sketched a hover
that shows original and pseudonym side by side; 0.1 has no such hover.

![Editor with replaced spans](img/design-diff-glow.png)

### ASCII fist

The raised fist of the logo as a lit body made of glyphs, turning on its own
axis. `humanitl go` shows it while a session starts; the app has it as the
widget `AsciiFist` (`app/lib/core/ui/ascii_fist/`), meant as a quiet
background at low opacity, never as a progress indicator.

`assets/brand/ascii_fist.json` is its one brand source: the bodies, the tilt,
the light, the glyph ramp and the colour stops around the brand yellow. The
command line embeds the file and the app bundles a copy of it, so no number of
the fist stands in code. To change it, edit the file and run:

```sh
python3 tools/splash_fist.py   # fingers from the logo, bounds, the app's copy
cd daemon && UPDATE_FIST_FRAMES=1 cargo test -p humanitl --bin humanitl splash::
```

The first line derives what follows from the logo
(`packaging/deb/humanitl.svg`) and from the model; `make fist-lint` fails when
that is out of date. The second writes `assets/brand/ascii_fist.frames.json`,
the pictures both renderers must draw to the last bit: after it the Dart test
`app/test/core/ui/ascii_fist_test.dart` has to pass unchanged.

In the app the fist stands still under reduced motion and stops while its
window is not in front or its section is out of sight. It shows at most twelve
pictures a second, rests after one to two times `AsciiFist.restAfter` without a touch, and stays
still for good on a machine that needs more than 20 ms to paint one. It fills the box its parent
gives it; a side the parent leaves unbounded gets the natural size of eight
logical pixels per column. The pictures it keeps are bounded
(`AsciiFist.maxCachedCells`), and a model or a picture that fails leaves it
empty rather than breaking the screen around it.

## Language

English is the source language, German is first-class from day one. Every UI
string goes through ARB files: [`app/l10n/app_en.arb`](../app/l10n/app_en.arb)
is the source, [`app/l10n/app_de.arb`](../app/l10n/app_de.arb) the
translation. German addresses the user with "du". Protocol terms stay English
in both languages (GET, POST, Header, Body, Status), and so does everything
that is stored (`allow`, `block`, `ask`, `redact` in `rules.yaml` and audit
records).

Key terms (the full list is [docs/GLOSSARY.md](GLOSSARY.md#ui-terms)):

<!-- lang: de -->
| Concept | English | German | Note |
|---|---|---|---|
| State that waits for a decision | Waits for a decision | Wartet auf Entscheidung | Never "abgefangen" |
| Allow button on a request | Allow | Senden | The button says what happens |
| Allow in a rule | Allow | Erlauben | Only in rules |
| Block | Block | Blockieren | Never "Ablehnen" |
| Remember | Remember | Merken | |
| Duration (of a rule) | Duration | Gültigkeit | |
| Target (scope of a rule) | Target | Ziel | |
| This session | This session | Diese Session | "Session" stays |
| Forever | Always | Immer | |
| Redact / pseudonymize | Pseudonymize | Pseudonymisieren | Never "Anonymisieren", which is legally different |
| Finding | Finding | Fund | Never "Treffer" |
| Timed out | Timed out | Zeit abgelaufen | |
| LLM passthrough | LLM passthrough | LLM-Durchleitung | |
| Queue | Queue | Warteschlange | |
| History | History | Verlauf | |
<!-- /lang -->

## Anti-patterns

1. **Red as ambience.** Red means blocked. Errors and secrets are orange,
   warnings yellow.
2. **Modals for decisions.** Decisions happen in the queue; modals are for
   destructive confirmations only.
3. **Toast spam.** Confirmation is inline and tied to what changed.
4. **Hit targets under 28 px.** `hitMin` is the floor; decisions get 120 x 32.
5. **Stacked shadows.** Depth comes from the surface ladder and hairlines.
6. **Truncating hosts at the end.** The end of a host is the part that
   matters (`registry.npmjs.org.example.com`); paths are shortened in the
   middle, hosts not at all.
7. **Automatic favicon loading.** It would be a network request the agent did
   not make and the user did not approve.
8. **Dashboard gradients.** Flat surfaces only; colour is reserved for state.
