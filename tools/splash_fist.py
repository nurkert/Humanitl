#!/usr/bin/env python3
"""Derive the generated parts of the shared ASCII fist (HUM-496, GitHub #275).

`assets/brand/ascii_fist.json` is the one source of the rotating fist: the
splash of `humanitl go` embeds it (`daemon/bin/humanitl/src/splash/`), the app
bundles a copy (`app/lib/core/ui/ascii_fist/`). The file holds the body of the
fist and every tuning value by hand. Three things in it follow from something
else, and this script writes them back into the same file:

* the finger primitives (`index.*`, `middle.*`, `ring.*`, `pinky.*`): placed
  on the four finger rectangles of `packaging/deb/humanitl.svg`, shaped by the
  block `fingers`, so the model stays on the logo;
* `renderer.bounds`: how far the model reaches over every turn;
* the layout of the file, one primitive per line.

It also writes the copy in the Flutter asset bundle. To tune the fist, edit
the JSON, run the script, then bless the parity frames:

    python3 tools/splash_fist.py
    cd daemon && UPDATE_FIST_FRAMES=1 cargo test -p humanitl --bin humanitl splash::

`--check` compares instead of writing and exits 1 on a difference. Only the
standard library.
"""

from __future__ import annotations

import json
import math
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SVG = ROOT / "packaging/deb/humanitl.svg"
MODEL = ROOT / "assets/brand/ascii_fist.json"
COPY = ROOT / "app/assets/brand/ascii_fist.json"

FORMAT = "humanitl.ascii_fist/1"

# The glyph of the logo is 448 x 512 units; 64 of them (one finger width) are
# one unit of the model, whose origin is the centre of the glyph.
GLYPH_W, GLYPH_H, UNIT = 448.0, 512.0, 64.0

# The rectangles of the logo from left to right.
FINGERS = ("index", "middle", "ring", "pinky")


def logo_fingers(svg: str) -> list[tuple[float, float, float]]:
    """Centre x, top y and bottom y of each finger, in model units, y up."""
    group = svg.split('fill="#14161C">', 1)[1].split("</g>", 1)[0]
    rects = [
        tuple(float(v) for v in m)
        for m in re.findall(
            r'<rect x="([\d.]+)" y="([\d.]+)" width="([\d.]+)" height="([\d.]+)"', group
        )
    ]
    if len(rects) != len(FINGERS):
        raise SystemExit(f"{SVG.name}: expected {len(FINGERS)} finger rectangles, got {len(rects)}")
    return [
        (
            (x + w / 2 - GLYPH_W / 2) / UNIT,
            (GLYPH_H / 2 - y) / UNIT,
            (GLYPH_H / 2 - y - h) / UNIT,
        )
        for x, y, w, h in sorted(rects)
    ]


def finger_parts(name: str, rect: tuple[float, float, float], f: dict) -> dict[str, dict]:
    """The five primitives of one finger, by name."""
    r = f["radius"]
    x = rect[0] * f["spread"]
    top = rect[1] - r
    knuckle = (x, top - f["knuckle_drop"], f["knuckle_z"])
    pip = (x, top, f["front_z"])
    dip = (x, rect[2] + r * f["curl"], f["front_z"] + f["dip_back"])
    tip = (x, dip[1] + f["tip_up"], f["front_z"] + f["tip_back"])

    def capsule(a, b, taper, blend):
        return {"type": "capsule", "a": a, "b": b, "r": [r * t for t in taper], "blend": blend}

    def ellipsoid(c, radii, blend):
        return {"type": "ellipsoid", "c": c, "r": radii, "blend": blend}

    bump = f["knuckle_r"]
    parts = {
        "proximal": capsule(knuckle, pip, f["proximal_taper"], f["blend"]),
        "knuckle": ellipsoid(
            (x, knuckle[1] + bump[1] * 0.35, knuckle[2] - 0.05), bump, f["knuckle_blend"]
        ),
        "middle": capsule(pip, dip, f["middle_taper"], f["joint_blend"]),
        "distal": capsule(dip, tip, f["distal_taper"], f["joint_blend"]),
        "pip": ellipsoid(
            (x, pip[1] + 0.05, pip[2] - 0.05), [r * k for k in f["pip_r"]], f["joint_blend"]
        ),
    }
    return {f"{name}.{part}": rounded(value) for part, value in parts.items()}


def rounded(value):
    """Three decimals: a thousandth of a finger width, and short numbers."""
    if isinstance(value, dict):
        return {k: rounded(v) for k, v in value.items()}
    if isinstance(value, (list, tuple)):
        return [rounded(v) for v in value]
    if isinstance(value, float):
        return round(value, 3) + 0.0
    return value


def support(prim: dict, d: tuple[float, float, float]) -> float:
    """How far a primitive reaches in the unit direction `d`."""

    def dot(p):
        return sum(a * b for a, b in zip(p, d))

    if prim["type"] == "capsule":
        return max(dot(prim["a"]) + prim["r"][0], dot(prim["b"]) + prim["r"][1])
    if prim["type"] == "ellipsoid":
        return dot(prim["c"]) + math.sqrt(sum((r * v) ** 2 for r, v in zip(prim["r"], d)))
    if prim["type"] == "box":
        core = sum((h - prim["round"]) * abs(v) for h, v in zip(prim["half"], d))
        return dot(prim["c"]) + core + prim["round"]
    raise SystemExit(f"unknown primitive type {prim['type']!r}")


def bounds(prims: list[dict], renderer: dict) -> dict:
    """The reach over every turn, so the fist neither pulses nor clips.

    A smooth union stands out by at most a quarter of its blend. `reach_y` is
    measured on the tilted model; at the bottom it ends where the forearm has
    faded out.
    """
    swell = max(p["blend"] for p in prims) / 4
    sin, cos = math.sin(renderer["tilt"]), math.cos(renderer["tilt"])
    turn = [math.radians(a) for a in range(0, 360, 5)]
    flat = max(support(p, (math.sin(a), 0.0, math.cos(a))) for p in prims for a in turn) + swell
    top = max(support(p, (sin * math.sin(a), cos, sin * math.cos(a))) for p in prims for a in turn)
    fade = renderer["fade_y"][0]
    arm = max(
        support(p, (math.sin(a), 0.0, math.cos(a)))
        for p in prims
        for a in turn
        if support(p, (0.0, -1.0, 0.0)) > -fade
    )
    return rounded(
        {
            "reach_x": flat,
            "reach_y": [fade * cos - arm * sin, top + swell],
        }
    )


def derive(model: dict, svg: str) -> dict:
    """The model with its derived parts written anew."""
    if model.get("format") != FORMAT:
        raise SystemExit(f"{MODEL.name}: format is not {FORMAT}")
    fresh: dict[str, dict] = {}
    for name, rect in zip(FINGERS, logo_fingers(svg)):
        fresh.update(finger_parts(name, rect, model["fingers"]))
    prims = []
    for prim in model["primitives"]:
        if prim["name"].split(".", 1)[0] in FINGERS and prim["name"] in fresh:
            prim = {"name": prim["name"], **fresh.pop(prim["name"])}
        prims.append(prim)
    if fresh:
        raise SystemExit(f"{MODEL.name}: primitives is missing {', '.join(fresh)}")
    renderer = {**model["renderer"], "bounds": bounds(prims, model["renderer"])}
    return {**model, "renderer": renderer, "primitives": prims}


def layout(value, depth: int = 0) -> str:
    """JSON with one key per line; a list or a primitive stays on its line."""
    pad = " " * (depth + 1)
    if isinstance(value, dict) and "type" not in value:
        rows = [f"{pad}{json.dumps(k)}: {layout(v, depth + 1)}" for k, v in value.items()]
        return "{\n" + ",\n".join(rows) + "\n" + " " * depth + "}"
    if isinstance(value, list) and value and isinstance(value[0], dict):
        rows = [pad + layout(v, depth + 1) for v in value]
        return "[\n" + ",\n".join(rows) + "\n" + " " * depth + "]"
    return json.dumps(value, ensure_ascii=False)


def main() -> int:
    source = MODEL.read_text(encoding="utf-8")
    text = layout(derive(json.loads(source), SVG.read_text(encoding="utf-8"))) + "\n"
    stale = [
        path
        for path in (MODEL, COPY)
        if not path.exists() or path.read_text(encoding="utf-8") != text
    ]
    if "--check" in sys.argv[1:]:
        for path in stale:
            print(
                f"{path.relative_to(ROOT)} is stale; run python3 tools/splash_fist.py",
                file=sys.stderr,
            )
        return 1 if stale else 0
    for path in stale:
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
        print(f"wrote {path.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
