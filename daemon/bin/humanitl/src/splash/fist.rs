//! Die Faust als Modell: ein Abstandsfeld aus Grundkörpern, mit Strahlen
//! abgetastet (HUM-496, GitHub #275).
//!
//! Körper, Licht, Zeichenleiter und Farben stehen nicht hier, sondern in
//! `assets/brand/ascii_fist.json`. Dieselbe Datei liest die Anwendung
//! (`app/lib/core/ui/ascii_fist/fist_model.dart`); wer die Faust ändert,
//! ändert die Datei und danach `python3 tools/splash_fist.py`.
//!
//! # Warum beide dasselbe Bild zeichnen
//!
//! Dieses Modul und `fist_model.dart` sind Zeile für Zeile dieselbe Rechnung,
//! und das Bild ist bis auf das letzte Bit gleich, nicht nur ungefähr. Dafür
//! gilt hier wie dort:
//!
//! - nur `f64` und nur `+ - * /`, `sqrt` und Vergleiche; die rundet IEEE 754
//!   auf jeder Plattform gleich. Kein `mul_add`, denn Dart hat keines;
//! - kein `sin`, `cos` oder `powf` aus der Mathematikbibliothek, deren letztes
//!   Bit von der Plattform abhängt: [`sin_cos`] ist eine eigene Reihe,
//!   [`power`] multipliziert;
//! - dieselbe Reihenfolge der Rechenschritte.
//!
//! `assets/brand/ascii_fist.frames.json` hält Bilder und die Bits der
//! Helligkeitssumme fest; beide Seiten prüfen dagegen. Wer hier etwas
//! umstellt, stellt es dort genauso um.

use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;

/// Die geteilte Quelle der Faust.
pub const SOURCE: &str = include_str!("../../../../../assets/brand/ascii_fist.json");

/// Das Format, das dieser Renderer versteht.
const FORMAT: &str = "humanitl.ascii_fist/1";

/// Ein Bildpunkt ohne Faust. Helligkeiten liegen zwischen 0 und 1.
pub const MISS: f64 = -1.0;

/// Weiter weg als alles: der Anfang jeder Faltung.
const FAR: f64 = 1e9;

/// Ein Punkt oder eine Richtung.
type Vec3 = [f64; 3];

/// Eine Farbe in 24 Bit.
pub type Rgb = (u8, u8, u8);

/// Die Form eines Grundkörpers, um seine Mitte gerechnet.
#[derive(Debug, Clone)]
enum Shape {
    /// Ein Stab zwischen zwei Kugeln, der Radius läuft linear.
    Capsule {
        /// Vom Mittelpunkt zum Anfang.
        start: Vec3,
        /// Vom Anfang zum Ende.
        along: Vec3,
        /// Der Kehrwert vom Quadrat der Länge.
        per_length2: f64,
        /// Radius am Anfang.
        radius: f64,
        /// Zunahme des Radius bis zum Ende.
        taper: f64,
    },
    /// Ein Ellipsoid mit den Kehrwerten seiner Halbachsen.
    Ellipsoid(Vec3),
    /// Ein Quader mit runden Kanten.
    Block {
        /// Halbe Kanten ohne die Rundung.
        core: Vec3,
        /// Radius der Rundung.
        round: f64,
    },
}

/// Ein Grundkörper mit der Kugel, in der er liegt.
#[derive(Debug, Clone)]
struct Primitive {
    /// Die Form.
    shape: Shape,
    /// Die Mitte, auch die der Hüllkugel.
    centre: Vec3,
    /// Radius der Hüllkugel.
    reach: f64,
    /// Um wie viel das Feld dieser Form hinter dem wahren Abstand
    /// zurückbleiben kann; 1 außer beim Ellipsoid.
    stretch: f64,
    /// Breite des weichen Übergangs zu allem davor.
    blend: f64,
}

/// Das Licht, in der Welt des Betrachters.
#[derive(Debug, Clone)]
struct Light {
    key_dir: Vec3,
    key: f64,
    ambient: f64,
    spec: f64,
    spec_power: usize,
    rim_dir: Vec3,
    rim: f64,
    rim_power: usize,
    ao_samples: usize,
    ao_dist: f64,
    ao_strength: f64,
    ao_falloff: f64,
    shadow_steps: usize,
    shadow_lift: f64,
    shadow_start: f64,
    shadow_step: [f64; 2],
    shadow_dist: f64,
    shadow_softness: f64,
    shadow_floor: f64,
}

/// Die Faust samt allem, was ihr Bild bestimmt.
#[derive(Debug, Clone)]
pub struct Model {
    primitives: Vec<Primitive>,
    light: Light,
    tilt: f64,
    cell_aspect: f64,
    margin: f64,
    steps: usize,
    hit_eps: f64,
    relax: f64,
    /// Wie weit neben seiner Hüllkugel ein Körper über seinen Übergang
    /// hinaus noch zu einem Strahl zählt.
    slack: f64,
    normal_eps: f64,
    edge_contrast: f64,
    edge_offset: f64,
    fade_y: [f64; 2],
    reach_x: f64,
    reach_y: [f64; 2],
    /// Die Zeichenleiter, dunkel nach hell; das erste ist der Hintergrund.
    ramp: Vec<char>,
    /// Die Farbe je Stufe.
    colours: Vec<Rgb>,
    /// Das Gelb der Marke.
    brand: Rgb,
}

/// Ein Bild: je Zelle zwei quadratische Bildpunkte übereinander.
#[derive(Debug, Clone)]
pub struct Frame {
    /// Zellen je Zeile.
    pub cols: usize,
    /// Helligkeiten, zeilenweise, `2 * rows` Zeilen; [`MISS`] ohne Faust.
    pub pixels: Vec<f64>,
}

impl Frame {
    /// Die Helligkeit eines Bildpunkts; `row` zählt halbe Zellen.
    #[must_use]
    pub fn pixel(&self, col: usize, row: usize) -> f64 {
        self.pixels
            .get(row * self.cols + col)
            .copied()
            .unwrap_or(MISS)
    }

    /// Die Helligkeit einer ganzen Zelle: das Mittel ihrer beiden Punkte,
    /// der Hintergrund zählt als dunkel.
    #[must_use]
    pub fn cell(&self, col: usize, row: usize) -> f64 {
        let top = self.pixel(col, 2 * row);
        let bottom = self.pixel(col, 2 * row + 1);
        if top < 0.0 && bottom < 0.0 {
            return MISS;
        }
        (larger(top, 0.0) + larger(bottom, 0.0)) * 0.5
    }
}

impl Model {
    /// Die Faust aus [`SOURCE`]. `None` heißt, dass die eingebettete Datei
    /// nicht zum Renderer passt; ein Test hält fest, dass sie passt.
    #[must_use]
    pub fn fist() -> Option<Self> {
        Self::parse(SOURCE)
    }

    /// Liest ein Modell im Format von [`SOURCE`].
    #[must_use]
    pub fn parse(source: &str) -> Option<Self> {
        let file: Value = serde_json::from_str(source).ok()?;
        if file.get("format")?.as_str()? != FORMAT {
            return None;
        }
        let r = file.get("renderer")?;
        let march = r.get("march")?;
        let edge = r.get("edge")?;
        let bounds = r.get("bounds")?;
        let primitives = file
            .get("primitives")?
            .as_array()?
            .iter()
            .map(primitive)
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            primitives,
            light: light(r.get("light")?)?,
            tilt: number(r, "tilt")?,
            cell_aspect: number(r, "cell_aspect")?,
            margin: number(r, "margin")?,
            steps: count(march, "steps")?,
            hit_eps: number(march, "hit_eps")?,
            relax: number(march, "relax")?,
            slack: number(march, "slack")?,
            normal_eps: number(r, "normal_eps")?,
            edge_contrast: number(edge, "contrast")?,
            edge_offset: number(edge, "offset")?,
            fade_y: numbers(r, "fade_y")?,
            reach_x: number(bounds, "reach_x")?,
            reach_y: numbers(bounds, "reach_y")?,
            ramp: r
                .get("ramp")?
                .as_str()
                .filter(|ramp| ramp.chars().count() >= 2)?
                .chars()
                .collect(),
            colours: colours(r.get("colour_stops")?, count(r, "colour_steps")?)?,
            brand: hex(r.get("brand")?.as_str()?)?,
        })
    }

    /// Das Gelb der Marke.
    #[must_use]
    pub const fn brand(&self) -> Rgb {
        self.brand
    }

    /// Das Zeichen zu einer Helligkeit: ein Leerzeichen nur ohne Faust, damit
    /// sie auch im Schatten nie ein Loch bekommt.
    #[must_use]
    pub fn glyph(&self, level: f64) -> char {
        let index = if level < 0.0 {
            0
        } else {
            1 + nearest(level, self.ramp.len() - 2)
        };
        self.ramp[index]
    }

    /// Die Farbstufe zu einer Helligkeit.
    #[must_use]
    pub fn tone(&self, level: f64) -> usize {
        nearest(larger(level, 0.0), self.colours.len() - 1)
    }

    /// Die Farbe zu einer Helligkeit. Auf Stufen gerundet, damit
    /// Nachbarzellen dieselbe Steuerfolge teilen.
    #[must_use]
    pub fn colour(&self, level: f64) -> Rgb {
        self.colours[self.tone(level)]
    }

    /// Die Farben aller Stufen, dunkel nach hell.
    #[cfg(test)]
    pub fn colours(&self) -> &[Rgb] {
        &self.colours
    }

    /// Das Bild nach `turn` Umdrehungen, `cols` × `rows` Zellen groß.
    ///
    /// Zuerst trifft ein Strahl die Mitte jedes Bildpunkts. Wo sich zwei
    /// Nachbarn stark unterscheiden, am Umriss und in den Furchen, ersetzen
    /// vier Strahlen den einen: Das glättet die Kanten für einen Bruchteil
    /// dessen, was vier Strahlen überall kosten.
    ///
    /// `None`, sobald `cancel` gesetzt ist; geprüft wird je Zeile von
    /// Bildpunkten. So überdauert ein langsames Bild das Ende der Animation
    /// nur um eine Zeile, nicht um ein ganzes Bild.
    #[must_use]
    pub fn frame(&self, turn: f64, cols: usize, rows: usize, cancel: &AtomicBool) -> Option<Frame> {
        let height = 2 * rows;
        if cols == 0 || rows == 0 {
            return Some(Frame {
                cols,
                pixels: Vec::new(),
            });
        }
        let [low, high] = self.reach_y;
        let mut view = View::new(self, turn);
        let pixel = self.cell_aspect / 2.0;
        // Einheiten je Zellbreite: Die Faust passt bei jeder Drehung hinein.
        let scale = larger(
            2.0 * self.reach_x / (real(cols) * self.margin),
            (high - low) / (real(height) * pixel * self.margin),
        );
        let middle = (high + low) * 0.5;
        let mut ray = |col: usize, row: usize, dx: f64, dy: f64| {
            let sx = (real(col) + 0.5 + dx - real(cols) / 2.0) * scale;
            let sy = middle - (real(row) + 0.5 + dy - real(rows)) * pixel * scale;
            view.trace(sx, sy)
        };
        let mut coarse = Vec::with_capacity(cols * height);
        for row in 0..height {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            for col in 0..cols {
                coarse.push(ray(col, row, 0.0, 0.0));
            }
        }
        let differs = |a: f64, b: f64| {
            (a < 0.0) != (b < 0.0) || a - b > self.edge_contrast || b - a > self.edge_contrast
        };
        let mut pixels = coarse.clone();
        for row in 0..height {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            for col in 0..cols {
                let at = row * cols + col;
                let own = coarse[at];
                let edge = (col > 0 && differs(own, coarse[at - 1]))
                    || (col + 1 < cols && differs(own, coarse[at + 1]))
                    || (row > 0 && differs(own, coarse[at - cols]))
                    || (row + 1 < height && differs(own, coarse[at + cols]));
                if !edge {
                    continue;
                }
                let o = self.edge_offset;
                let mut sum = 0.0;
                let mut hits = 0;
                for (dx, dy) in [(-o, -o), (o, -o), (-o, o), (o, o)] {
                    let level = ray(col, row, dx, dy);
                    if level >= 0.0 {
                        sum += level;
                        hits += 1;
                    }
                }
                pixels[at] = if hits >= 2 { sum / 4.0 } else { MISS };
            }
        }
        Some(Frame { cols, pixels })
    }
}

/// Der Abstand eines Punkts zur Oberfläche aus `bodies`, innen negativ.
///
/// Gefaltet wird in der Reihenfolge der Datei. Ein Körper, dessen Hüllkugel
/// weiter weg ist als der bisherige Abstand samt Übergang, änderte das
/// Ergebnis nicht und wird übersprungen.
fn distance(bodies: &[&Primitive], p: Vec3) -> f64 {
    let mut d = FAR;
    for body in bodies {
        let q = sub(p, body.centre);
        let limit = d + body.blend;
        if limit > 0.0 {
            let reach = body.reach + limit * body.stretch;
            if dot(q, q) >= reach * reach {
                continue;
            }
        }
        d = join(d, body.distance(q), body.blend);
    }
    d
}

impl Primitive {
    /// Der Abstand eines Punkts, der schon um die Mitte gerechnet ist.
    fn distance(&self, q: Vec3) -> f64 {
        match &self.shape {
            Shape::Capsule {
                start,
                along,
                per_length2,
                radius,
                taper,
            } => {
                let from = sub(q, *start);
                let h = clamp(dot(from, *along) * per_length2, 0.0, 1.0);
                let off = [
                    from[0] - along[0] * h,
                    from[1] - along[1] * h,
                    from[2] - along[2] * h,
                ];
                dot(off, off).sqrt() - (radius + taper * h)
            }
            Shape::Ellipsoid(per) => {
                let a = [q[0] * per[0], q[1] * per[1], q[2] * per[2]];
                let b = [a[0] * per[0], a[1] * per[1], a[2] * per[2]];
                let k0 = dot(a, a).sqrt();
                let k1 = dot(b, b).sqrt();
                k0 * (k0 - 1.0) / larger(k1, 1e-9)
            }
            Shape::Block { core, round } => {
                let x = q[0].abs() - core[0];
                let y = q[1].abs() - core[1];
                let z = q[2].abs() - core[2];
                let out = [larger(x, 0.0), larger(y, 0.0), larger(z, 0.0)];
                let inside = smaller(larger(x, larger(y, z)), 0.0);
                dot(out, out).sqrt() + inside - round
            }
        }
    }
}

/// Der Betrachter bei einer Drehung, in den Achsen des Modells.
///
/// Die drei Listen halten die Körper, die für den laufenden Strahl, für die
/// Umgebung seines Treffers und für den Weg von dort zum Licht überhaupt in
/// Frage kommen; alle anderen liegen zu weit daneben. Meist sind es eine
/// Handvoll von dreißig, und neben der Faust keiner: Das trägt den größten
/// Teil der Geschwindigkeit. `the_short_lists_do_not_change_the_picture`
/// vergleicht mit dem Bild aus allen Körpern.
struct View<'a> {
    model: &'a Model,
    seen: Vec<&'a Primitive>,
    near: Vec<&'a Primitive>,
    lit: Vec<&'a Primitive>,
    /// Rechts, oben und in die Tiefe.
    right: Vec3,
    up: Vec3,
    ahead: Vec3,
    /// Zum Hauptlicht, zum Glanz und zum Streiflicht.
    key: Vec3,
    half: Vec3,
    rim: Vec3,
}

impl<'a> View<'a> {
    fn new(model: &'a Model, turn: f64) -> Self {
        let (sy, cy) = sin_cos(turn);
        let (st, ct) = sin_cos(model.tilt / std::f64::consts::TAU);
        let right = [cy, 0.0, sy];
        let up = [-(st * sy), ct, st * cy];
        let ahead = [-(ct * sy), -st, ct * cy];
        let turned = |v: Vec3| {
            [
                right[0] * v[0] + up[0] * v[1] + ahead[0] * v[2],
                right[1] * v[0] + up[1] * v[1] + ahead[1] * v[2],
                right[2] * v[0] + up[2] * v[1] + ahead[2] * v[2],
            ]
        };
        let key = unit(model.light.key_dir);
        Self {
            model,
            seen: Vec::new(),
            near: Vec::new(),
            lit: Vec::new(),
            right,
            up,
            ahead,
            key: turned(key),
            half: turned(unit([key[0], key[1], key[2] - 1.0])),
            rim: turned(unit(model.light.rim_dir)),
        }
    }

    /// Die Helligkeit am Punkt (`sx`, `sy`) der Bildebene oder [`MISS`].
    fn trace(&mut self, sx: f64, sy: f64) -> f64 {
        let m = self.model;
        // Der Strahl beginnt, wo er die erste Hüllkugel betritt, und endet, wo
        // er die letzte verlässt.
        self.seen.clear();
        let mut t = FAR;
        let mut end = -FAR;
        for body in &m.primitives {
            let dx = sx - dot(body.centre, self.right);
            let dy = sy - dot(body.centre, self.up);
            let reach = body.reach + body.blend + m.slack;
            let inside = reach * reach - (dx * dx + dy * dy);
            if inside <= 0.0 {
                continue;
            }
            let half = inside.sqrt();
            let middle = dot(body.centre, self.ahead);
            t = smaller(t, middle - half);
            end = larger(end, middle + half);
            self.seen.push(body);
        }
        if self.seen.is_empty() {
            return MISS;
        }
        let origin = [
            self.right[0] * sx + self.up[0] * sy,
            self.right[1] * sx + self.up[1] * sy,
            self.right[2] * sx + self.up[2] * sy,
        ];
        for _ in 0..m.steps {
            let p = along(origin, self.ahead, t);
            let d = distance(&self.seen, p);
            if d < m.hit_eps {
                return self.shade(p);
            }
            t += d * m.relax;
            if t > end {
                return MISS;
            }
        }
        MISS
    }

    /// Die Helligkeit der Oberfläche bei `p`: Grundlicht, Hauptlicht mit
    /// weichem Schatten, Glanz und Streiflicht am Rand; in den Furchen
    /// dunkler, nach unten ausgeblendet.
    fn shade(&mut self, p: Vec3) -> f64 {
        let light = &self.model.light;
        let [fade_low, fade_high] = self.model.fade_y;
        let fade = clamp((p[1] - fade_low) / (fade_high - fade_low), 0.0, 1.0);
        if fade <= 0.0 {
            return MISS;
        }
        self.gather(p);
        let n = self.normal(p);
        let open = self.openness(p, n);
        let diffuse = larger(dot(n, self.key), 0.0);
        // Was dem Licht abgewandt ist, braucht keinen Schattenstrahl.
        let lit = if diffuse > 0.0 {
            self.lit_share(p, n)
        } else {
            0.0
        };

        let shine = power(larger(dot(n, self.half), 0.0), light.spec_power);
        let facing = clamp(-dot(n, self.ahead), 0.0, 1.0);
        let grazing = power(1.0 - facing, light.rim_power);
        let rim = grazing * clamp(dot(n, self.rim) * 0.5 + 0.5, 0.0, 1.0);
        let shadow = light.shadow_floor + (1.0 - light.shadow_floor) * lit;
        let level = light.ambient * open
            + light.key * diffuse * shadow * (0.5 + 0.5 * open)
            + light.spec * shine * lit
            + light.rim * rim * open;
        clamp(level * smooth(fade), 0.0, 1.0)
    }

    /// Sammelt die Körper um einen Treffer und die auf dem Weg zum Licht.
    fn gather(&mut self, p: Vec3) {
        let light = &self.model.light;
        self.near.clear();
        self.lit.clear();
        let shade_reach = light.shadow_dist / light.shadow_softness;
        for body in &self.model.primitives {
            let to = sub(body.centre, p);
            let square = dot(to, to);
            let near = body.reach + (body.blend + 2.0 * light.ao_dist) * body.stretch;
            if square < near * near {
                self.near.push(body);
            }
            let lit = body.reach + (body.blend + shade_reach) * body.stretch;
            let ahead = dot(to, self.key);
            if ahead > -lit && square - ahead * ahead < lit * lit {
                self.lit.push(body);
            }
        }
    }

    /// Die Normale bei `p`, aus vier Proben auf den Ecken eines Tetraeders.
    fn normal(&self, p: Vec3) -> Vec3 {
        let e = self.model.normal_eps;
        let probe = [
            distance(&self.near, [p[0] + e, p[1] - e, p[2] - e]),
            distance(&self.near, [p[0] - e, p[1] - e, p[2] + e]),
            distance(&self.near, [p[0] - e, p[1] + e, p[2] - e]),
            distance(&self.near, [p[0] + e, p[1] + e, p[2] + e]),
        ];
        unit([
            probe[0] - probe[1] - probe[2] + probe[3],
            probe[2] - probe[0] - probe[1] + probe[3],
            probe[1] - probe[0] - probe[2] + probe[3],
        ])
    }

    /// Wie offen die Stelle liegt: 1 auf freier Fläche, weniger in Furchen.
    fn openness(&self, p: Vec3, normal: Vec3) -> f64 {
        let light = &self.model.light;
        let mut occlusion = 0.0;
        let mut weight = 1.0;
        for sample in 1..=light.ao_samples {
            let height = light.ao_dist * real(sample) / real(light.ao_samples);
            occlusion += (height - distance(&self.near, along(p, normal, height))) * weight;
            weight *= light.ao_falloff;
        }
        clamp(1.0 - light.ao_strength * occlusion, 0.0, 1.0)
    }

    /// Wie viel vom Hauptlicht die Stelle erreicht, mit weichem Rand.
    fn lit_share(&self, p: Vec3, normal: Vec3) -> f64 {
        let light = &self.model.light;
        let from = along(p, normal, light.shadow_lift);
        let mut share = 1.0;
        let mut t = light.shadow_start;
        for _ in 0..light.shadow_steps {
            let free = distance(&self.lit, along(from, self.key, t));
            share = smaller(share, light.shadow_softness * free / t);
            if share <= 0.0 {
                break;
            }
            t += clamp(free, light.shadow_step[0], light.shadow_step[1]);
            if t > light.shadow_dist {
                break;
            }
        }
        smooth(clamp(share, 0.0, 1.0))
    }
}

/// Die weiche Vereinigung zweier Abstände, `k` breit.
fn join(a: f64, b: f64, k: f64) -> f64 {
    if k <= 0.0 {
        return smaller(a, b);
    }
    let h = clamp(0.5 + 0.5 * (b - a) / k, 0.0, 1.0);
    b * (1.0 - h) + a * h - k * h * (1.0 - h)
}

/// Sinus und Kosinus von `turn` Umdrehungen.
///
/// Auf ein Achtel um die nächste Viertelumdrehung zurückgeführt und dort als
/// Reihe bis zur 15. Potenz; genauer als `f64` auflöst, und auf jeder
/// Plattform dasselbe Bit.
fn sin_cos(turn: f64) -> (f64, f64) {
    let turn = turn - turn.floor();
    let quarter = (turn * 4.0 + 0.5).floor();
    let x = (turn - quarter / 4.0) * std::f64::consts::TAU;
    let x2 = x * x;
    let mut sin = 1.0;
    let mut cos = 1.0;
    let mut k = 14.0;
    while k > 0.0 {
        sin = 1.0 - x2 * sin / (k * (k + 1.0));
        cos = 1.0 - x2 * cos / (k * (k - 1.0));
        k -= 2.0;
    }
    let sin = x * sin;
    if quarter > 0.5 && quarter < 1.5 {
        (cos, -sin)
    } else if quarter > 1.5 && quarter < 2.5 {
        (-sin, -cos)
    } else if quarter > 2.5 && quarter < 3.5 {
        (-cos, sin)
    } else {
        (sin, cos)
    }
}

/// `base` hoch `exponent`, als Produkt.
fn power(base: f64, exponent: usize) -> f64 {
    let mut product = 1.0;
    for _ in 0..exponent {
        product *= base;
    }
    product
}

/// Der weiche Übergang von 0 nach 1.
fn smooth(x: f64) -> f64 {
    x * x * (3.0 - 2.0 * x)
}

/// Der größere Wert, als Vergleich wie in der Anwendung.
fn larger(a: f64, b: f64) -> f64 {
    if a > b { a } else { b }
}

/// Der kleinere Wert, als Vergleich wie in der Anwendung.
fn smaller(a: f64, b: f64) -> f64 {
    if a < b { a } else { b }
}

/// `x`, begrenzt auf `low` bis `high`.
fn clamp(x: f64, low: f64, high: f64) -> f64 {
    smaller(larger(x, low), high)
}

/// Die Differenz zweier Punkte.
fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Das Skalarprodukt.
fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Der Punkt `t` hinter `from` in der Richtung `dir`.
fn along(from: Vec3, dir: Vec3, t: f64) -> Vec3 {
    [
        from[0] + dir[0] * t,
        from[1] + dir[1] * t,
        from[2] + dir[2] * t,
    ]
}

/// Ein Vektor auf die Länge 1 gebracht; der Nullvektor bleibt fast null.
fn unit(v: Vec3) -> Vec3 {
    let length = larger(dot(v, v).sqrt(), 1e-12);
    [v[0] / length, v[1] / length, v[2] / length]
}

/// Eine kleine Zählzahl als Gleitkommazahl.
#[allow(clippy::cast_precision_loss)]
const fn real(n: usize) -> f64 {
    n as f64
}

/// Die nächste von `steps` Stufen zu einer Helligkeit zwischen 0 und 1.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn nearest(level: f64, steps: usize) -> usize {
    ((clamp(level, 0.0, 1.0) * real(steps) + 0.5).floor() as usize).min(steps)
}

/// Ein Grundkörper aus der Datei.
fn primitive(value: &Value) -> Option<Primitive> {
    let blend = number(value, "blend")?;
    let (shape, centre, reach, stretch) = match value.get("type")?.as_str()? {
        "capsule" => {
            let a: Vec3 = numbers(value, "a")?;
            let b: Vec3 = numbers(value, "b")?;
            let [first, last]: [f64; 2] = numbers(value, "r")?;
            let centre = [
                (a[0] + b[0]) * 0.5,
                (a[1] + b[1]) * 0.5,
                (a[2] + b[2]) * 0.5,
            ];
            let span = sub(b, a);
            let length2 = dot(span, span);
            let shape = Shape::Capsule {
                start: sub(a, centre),
                along: span,
                per_length2: 1.0 / length2,
                radius: first,
                taper: last - first,
            };
            (
                shape,
                centre,
                length2.sqrt() / 2.0 + larger(first, last),
                1.0,
            )
        }
        "ellipsoid" => {
            let r: Vec3 = numbers(value, "r")?;
            let longest = larger(r[0], larger(r[1], r[2]));
            let shortest = smaller(r[0], smaller(r[1], r[2]));
            let centre = numbers(value, "c")?;
            (
                Shape::Ellipsoid(r.map(|r| 1.0 / r)),
                centre,
                longest,
                longest / shortest,
            )
        }
        "box" => {
            let half: Vec3 = numbers(value, "half")?;
            let round = number(value, "round")?;
            let core = [half[0] - round, half[1] - round, half[2] - round];
            let reach = dot(core, core).sqrt() + round;
            (
                Shape::Block { core, round },
                numbers(value, "c")?,
                reach,
                1.0,
            )
        }
        _ => return None,
    };
    Some(Primitive {
        shape,
        centre,
        reach,
        stretch,
        blend,
    })
}

/// Das Licht aus der Datei.
fn light(value: &Value) -> Option<Light> {
    Some(Light {
        key_dir: numbers(value, "key_dir")?,
        key: number(value, "key")?,
        ambient: number(value, "ambient")?,
        spec: number(value, "spec")?,
        spec_power: count(value, "spec_power")?,
        rim_dir: numbers(value, "rim_dir")?,
        rim: number(value, "rim")?,
        rim_power: count(value, "rim_power")?,
        ao_samples: count(value, "ao_samples")?,
        ao_dist: number(value, "ao_dist")?,
        ao_strength: number(value, "ao_strength")?,
        ao_falloff: number(value, "ao_falloff")?,
        shadow_steps: count(value, "shadow_steps")?,
        shadow_lift: number(value, "shadow_lift")?,
        shadow_start: number(value, "shadow_start")?,
        shadow_step: numbers(value, "shadow_step")?,
        shadow_dist: number(value, "shadow_dist")?,
        shadow_softness: number(value, "shadow_softness")?,
        shadow_floor: number(value, "shadow_floor")?,
    })
}

/// Die Farbe jeder der `count + 1` Stufen, linear zwischen den Haltepunkten.
fn colours(stops: &Value, count: usize) -> Option<Vec<Rgb>> {
    if count == 0 {
        return None;
    }
    let stops = stops
        .as_array()?
        .iter()
        .map(|stop| Some((stop.get(0)?.as_f64()?, hex(stop.get(1)?.as_str()?)?)))
        .collect::<Option<Vec<_>>>()?;
    let last = stops.last()?.1;
    Some(
        (0..=count)
            .map(|step| {
                let level = real(step) / real(count);
                for pair in stops.windows(2) {
                    let ((from, a), (to, b)) = (pair[0], pair[1]);
                    if level <= to {
                        let f = clamp((level - from) / (to - from), 0.0, 1.0);
                        return (mix(a.0, b.0, f), mix(a.1, b.1, f), mix(a.2, b.2, f));
                    }
                }
                last
            })
            .collect(),
    )
}

/// Ein Farbkanal zwischen zweien.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn mix(a: u8, b: u8, f: f64) -> u8 {
    let (a, b) = (f64::from(a), f64::from(b));
    (a + (b - a) * f + 0.5).floor() as u8
}

/// Eine Farbe aus `#RRGGBB`.
fn hex(text: &str) -> Option<Rgb> {
    let digits = text
        .strip_prefix('#')
        .filter(|digits| digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let channel = |from: usize| u8::from_str_radix(digits.get(from..from + 2)?, 16).ok();
    Some((channel(0)?, channel(2)?, channel(4)?))
}

/// Eine Zahl unter `key`.
fn number(value: &Value, key: &str) -> Option<f64> {
    value.get(key)?.as_f64()
}

/// Eine Anzahl unter `key`.
fn count(value: &Value, key: &str) -> Option<usize> {
    usize::try_from(value.get(key)?.as_u64()?).ok()
}

/// Genau `N` Zahlen unter `key`.
fn numbers<const N: usize>(value: &Value, key: &str) -> Option<[f64; N]> {
    value
        .get(key)?
        .as_array()?
        .iter()
        .map(Value::as_f64)
        .collect::<Option<Vec<_>>>()?
        .try_into()
        .ok()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::fmt::Write as _;
    use std::path::Path;

    use serde_json::{Value, json};

    use std::sync::atomic::{AtomicBool, Ordering};

    use super::{FORMAT, Frame, MISS, Model, SOURCE, distance, sin_cos};

    /// Die Bilder, gegen die dieser Renderer und der der Anwendung prüfen.
    const FRAMES: &str = "assets/brand/ascii_fist.frames.json";

    /// Was die Datei zeigt: Umdrehung, Spalten, Zeilen. Klein bleiben die
    /// Winkel; die Größe des Splash und eine kleine stehen je einmal da.
    const SHOTS: [(f64, usize, usize); 7] = [
        (0.0, 40, 20),
        (0.083, 40, 20),
        (0.25, 40, 20),
        (0.5, 40, 20),
        (0.91, 40, 20),
        (0.0, 60, 30),
        (0.4, 17, 9),
    ];

    /// Ein Zeichen je Farbstufe, `.` ohne Faust.
    fn tones(model: &Model, frame: &Frame) -> Vec<String> {
        (0..frame.pixels.len() / frame.cols)
            .map(|row| {
                (0..frame.cols)
                    .map(|col| match frame.pixel(col, row) {
                        level if level < 0.0 => '.',
                        level => char::from(b'a' + u8::try_from(model.tone(level)).unwrap()),
                    })
                    .collect()
            })
            .collect()
    }

    /// FNV-1a über die Bits jedes Bildpunkts, in 64 Bit mit Überlauf; die
    /// Anwendung rechnet dasselbe. Ein einziges anderes Bit in einem einzigen
    /// Bildpunkt ändert den Wert.
    fn pixel_hash(pixels: &[f64]) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for level in pixels {
            hash ^= level.to_bits();
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    /// Alles, was ein Bild ausmacht, in der Form der Datei.
    fn shot(model: &Model, (turn, cols, rows): (f64, usize, usize)) -> Value {
        let frame = model.frame(turn, cols, rows, &go()).unwrap();
        let glyphs: Vec<String> = (0..rows)
            .map(|row| {
                (0..cols)
                    .map(|col| model.glyph(frame.cell(col, row)))
                    .collect()
            })
            .collect();
        json!({
            "turn": turn,
            "cols": cols,
            "rows": rows,
            "pixel_bits": format!("{:016x}", pixel_hash(&frame.pixels)),
            "glyphs": glyphs,
            "tones": tones(model, &frame),
        })
    }

    /// Der Renderer zeichnet die festgehaltenen Bilder, bis auf das letzte
    /// Bit jedes Bildpunkts. `app/test/core/ui/ascii_fist_test.dart`
    /// prüft dieselbe Datei; `UPDATE_FIST_FRAMES=1` schreibt sie neu.
    #[test]
    fn the_frames_are_the_shared_ones() {
        let model = Model::fist().expect("the embedded model");
        let mut colours = Vec::new();
        for (r, g, b) in model.colours() {
            let mut text = String::new();
            write!(text, "#{r:02X}{g:02X}{b:02X}").unwrap();
            colours.push(text);
        }
        let now = json!({
            "about": "Frames of assets/brand/ascii_fist.json that the Rust and the Dart renderer must both draw. \
                      Written by UPDATE_FIST_FRAMES=1 cargo test -p humanitl --bin humanitl splash::",
            "colours": colours,
            "frames": SHOTS.map(|at| shot(&model, at)),
        });
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .join(FRAMES);
        if std::env::var_os("UPDATE_FIST_FRAMES").is_some() {
            let text = serde_json::to_string_pretty(&now).unwrap() + "\n";
            std::fs::write(&path, text).unwrap();
            return;
        }
        let kept: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(kept["colours"], now["colours"], "colours of {FRAMES}");
        let (kept, now) = (
            kept["frames"].as_array().unwrap(),
            now["frames"].as_array().unwrap(),
        );
        assert_eq!(kept.len(), now.len(), "number of frames in {FRAMES}");
        for (kept, now) in kept.iter().zip(now) {
            let at = format!("turn {} at {}x{}", now["turn"], now["cols"], now["rows"]);
            for key in ["turn", "cols", "rows", "glyphs", "tones", "pixel_bits"] {
                assert_eq!(
                    kept[key], now[key],
                    "{at}: {key} differs from {FRAMES}; after a deliberate change run \
                     UPDATE_FIST_FRAMES=1 cargo test -p humanitl --bin humanitl splash::"
                );
            }
        }
    }

    /// Die eigene Reihe trifft Sinus und Kosinus der Plattform.
    #[test]
    fn the_own_sine_is_the_sine() {
        for step in -40..80 {
            let turn = f64::from(step) / 37.0;
            let (sin, cos) = sin_cos(turn);
            let (s, c) = (turn * std::f64::consts::TAU).sin_cos();
            assert!((sin - s).abs() < 1e-14, "sin at {turn}: {sin} {s}");
            assert!((cos - c).abs() < 1e-14, "cos at {turn}: {cos} {c}");
        }
    }

    /// Die Hüllkugeln sparen Zeit und ändern nichts: Das Feld ist dasselbe,
    /// wenn jeder Körper gerechnet wird. Sie dürfen nie einen Körper
    /// überspringen, der mitzählte.
    #[test]
    fn skipping_far_primitives_changes_nothing() {
        let model = Model::fist().expect("the embedded model");
        let mut open = model.clone();
        for primitive in &mut open.primitives {
            primitive.reach = 1e12;
        }
        let quick: Vec<_> = model.primitives.iter().collect();
        let full: Vec<_> = open.primitives.iter().collect();
        let axis = |n: i32| f64::from(n) * 0.37;
        for x in -12..=12 {
            for y in -14..=14 {
                for z in -12..=12 {
                    let p = [axis(x), axis(y), axis(z)];
                    let (quick, full) = (distance(&quick, p), distance(&full, p));
                    assert!((quick - full).abs() < 1e-9, "{p:?}: {quick} {full}");
                }
            }
        }
    }

    /// Die kurzen Listen je Strahl, Treffer und Schatten lassen nur weg, was
    /// man nicht sieht: Das Bild aus allen Körpern ist dasselbe, bis auf
    /// einzelne Stufen der Helligkeit.
    #[test]
    fn the_short_lists_do_not_change_the_picture() {
        let model = Model::fist().expect("the embedded model");
        let mut open = model.clone();
        for primitive in &mut open.primitives {
            // Zählt überall mit; `distance` überspringt ihn auch nicht.
            primitive.reach = 1e3;
        }
        for turn in [0.0, 0.2, 0.55, 0.8] {
            let quick = model.frame(turn, 40, 20, &go()).unwrap();
            let full = open.frame(turn, 40, 20, &go()).unwrap();
            let mut moved = 0;
            for (a, b) in quick.pixels.iter().zip(&full.pixels) {
                assert_eq!(*a < 0.0, *b < 0.0, "the outline at turn {turn}");
                if (a - b).abs() > 1.0 / 24.0 {
                    moved += 1;
                }
            }
            assert!(moved <= 4, "{moved} pixels moved a step at turn {turn}");
        }
    }

    /// Bei keiner Drehung stößt die Faust an den Rand: Die Grenzen aus
    /// `tools/splash_fist.py` gelten.
    #[test]
    fn no_turn_touches_the_border() {
        let model = Model::fist().expect("the embedded model");
        for step in 0..12 {
            let frame = model.frame(f64::from(step) / 12.0, 40, 20, &go()).unwrap();
            for row in 0..40 {
                assert!(frame.pixel(0, row) < 0.0, "left border, step {step}");
                assert!(frame.pixel(39, row) < 0.0, "right border, step {step}");
            }
            for col in 0..40 {
                assert!(frame.pixel(col, 0) < 0.0, "top border, step {step}");
                assert!(frame.pixel(col, 39) < 0.0, "bottom border, step {step}");
            }
            assert!(frame.pixels.iter().any(|level| *level > 0.9), "a highlight");
        }
    }

    /// Eine fremde Fassung wird abgelehnt statt falsch gezeichnet.
    #[test]
    fn another_format_is_refused() {
        assert!(Model::parse(&SOURCE.replace(FORMAT, "humanitl.ascii_fist/2")).is_none());
        assert!(Model::parse("{}").is_none());
        assert!(Model::parse(&SOURCE.replace("\"relax\"", "\"lax\"")).is_none());
        assert!(Model::parse(&SOURCE.replace("#E8B84B", "#+8B84B")).is_none());
        assert!(Model::parse(&SOURCE.replace("#E8B84B", "#E8B84")).is_none());
        assert!(Model::parse(&SOURCE.replace("\" .:-=+*#%@\"", "\" \"")).is_none());
        assert!(
            Model::parse(&SOURCE.replace("\"colour_steps\": 24", "\"colour_steps\": 0")).is_none()
        );
    }

    /// Ein Zeichen, das nie gesetzt wird.
    fn go() -> AtomicBool {
        AtomicBool::new(false)
    }

    /// Ein gesetztes `cancel` bricht ein Bild ab, bevor es fertig ist.
    #[test]
    fn a_cancel_stops_the_frame() {
        let model = Model::fist().expect("the embedded model");
        let stop = AtomicBool::new(true);
        assert!(model.frame(0.0, 60, 30, &stop).is_none());
        stop.store(false, Ordering::Relaxed);
        let frame = model.frame(0.0, 60, 30, &stop).expect("a frame");
        assert_eq!(
            frame.pixels,
            model.frame(0.0, 60, 30, &go()).unwrap().pixels
        );
    }

    /// Ein Punkt ohne Faust ist ein Leerzeichen, der dunkelste mit Faust
    /// nicht.
    #[test]
    fn a_dark_hit_is_still_drawn() {
        let model = Model::fist().expect("the embedded model");
        assert_eq!(model.glyph(MISS), ' ');
        assert_ne!(model.glyph(0.0), ' ');
        assert_eq!(model.glyph(1.0), '@');
    }
}
