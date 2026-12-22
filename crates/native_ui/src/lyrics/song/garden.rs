//! "Garden": as each word is sung, stems sprout from the edges of its
//! letters, curl, put out leaves and buds, and open a flower in the album's
//! colours. Flowers swell on the kick. When a line ends its petals let go and
//! fall; on fast songs the last gardens stay dimmed behind the new one.

use windows::Win32::Graphics::Direct2D::*;

use super::kit::*;
use super::*;

type Pt = (f32, f32);
/// How far a stem may lean off straight up (or down), in radians.
const MAX_OFF: f32 = 0.8;
const STEPS: usize = 40;

struct Flower {
    r: f32,
    petals: usize,
    layers: usize,
    spin: f32,
    tone: usize,
}

struct Plant {
    pts: Vec<Pt>,
    start: f32,
    grow: f32,
    pace: f32,
    /// (how far up the stem, side, length)
    leaves: Vec<(f32, f32, f32)>,
    flower: Option<Flower>,
    width: f32,
    /// (how far up, side, length, radius)
    bud: Option<(f32, f32, f32, f32)>,
}

struct Placed {
    t0: f32,
    at: Pt,
    dim: Sprite,
    lit: Sprite,
}

struct Petal {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    a: f32,
    va: f32,
    r: f32,
    color: Rgb,
    born: f32,
}

struct Bed {
    i: usize,
    words: Vec<Placed>,
    plants: Vec<Plant>,
    petals: Vec<Petal>,
    fast: bool,
    /// When it started to wither (the stems stand as they were then).
    withering: Option<f32>,
    rested: f32,
    dim: f32,
}

#[derive(Default)]
pub(super) struct Garden {
    current: Option<Bed>,
    past: Vec<Bed>,
    pulse: f32,
    line: Option<Option<usize>>,
    shapes: Option<Shapes>,
}

/// One petal and one leaf, a unit long; every other is a copy, turned and sized.
struct Shapes {
    petal: ID2D1PathGeometry,
    leaf: ID2D1PathGeometry,
    /// The light round a bloom, one per tone.
    glows: [ID2D1RadialGradientBrush; 2],
}

impl Shapes {
    fn new(c: &Canvas, tones: [Rgb; 2]) -> Option<Self> {
        Some(Self {
            glows: [
                c.glow_brush(col(tones[0], 0.33))?,
                c.glow_brush(col(tones[1], 0.33))?,
            ],
            petal: c.path(&[
                (0.0, 0.0),
                (0.5, -0.55),
                (1.1, -0.32),
                (1.0, 0.0),
                (1.1, 0.32),
                (0.5, 0.55),
                (0.0, 0.0),
            ])?,
            // Two quadratic curves written as cubics.
            leaf: c.path(&[
                (0.0, 0.0),
                (0.37, -0.28),
                (0.70, -0.28),
                (1.0, 0.0),
                (0.70, 0.28),
                (0.37, 0.28),
                (0.0, 0.0),
            ])?,
        })
    }
}

/// [bloom, bloom 2], stem, leaf from the album palette.
fn colors(look: &LyricsLook) -> ([Rgb; 2], Rgb, Rgb) {
    let [a, b] = look.colors;
    let stem = lift(look.accent, 0.45, 0.42, 0.6);
    (
        [lift(a, 0.6, 0.55, 0.68), lift(b, 0.55, 0.6, 0.74)],
        stem,
        mix(stem, WHITE, 0.18),
    )
}

fn inside(g: &ID2D1PathGeometry, x: f32, y: f32) -> bool {
    unsafe {
        g.FillContainsPoint(windows_numerics::Vector2 { X: x, Y: y }, None, 0.25)
            .is_ok_and(|b| b.as_bool())
    }
}

/// Points on the letters' top and bottom edges.
fn edges(g: &ID2D1PathGeometry, w: f32, h: f32, step: f32) -> (Vec<Pt>, Vec<Pt>) {
    let (mut top, mut bottom) = (Vec::new(), Vec::new());
    let mut x = step / 2.0;
    while x < w {
        let mut was = false;
        let mut y = 0.0;
        while y < h {
            let is = inside(g, x, y);
            if is && !was {
                top.push((x, y));
            }
            if !is && was {
                bottom.push((x, y - step));
            }
            was = is;
            y += step;
        }
        x += step * 1.5;
    }
    (top, bottom)
}

/// A stem: a walk whose bend drifts, ending in a flower or a curl, always
/// heading away from the text.
#[allow(clippy::too_many_arguments)]
fn plant((x, y): Pt, up: bool, edge: f32, px: f32, start: f32, rand: &mut Rng, pace: f32) -> Plant {
    use std::f32::consts::{FRAC_PI_2, TAU};
    let mut len = px * (0.8 + rand.unit() * 1.9) * (0.7 + 0.3 * pace);
    let mut pts = vec![(x, y)];
    let away = if up { -FRAC_PI_2 } else { FRAC_PI_2 };
    let mut a = away + (rand.unit() - 0.5) * 1.5;
    let mut bend = (rand.unit() - 0.5) * 0.08;
    let flower = rand.unit() < 0.74;
    let r = px * (0.22 + rand.unit() * 0.24);
    if flower {
        len = len.max(((y - edge).abs() + r * 1.3 + px * 0.12) / MAX_OFF.cos());
    }
    for s in 1..=STEPS {
        bend += (rand.unit() - 0.5) * 0.03;
        let curling = !flower && s as f32 > STEPS as f32 * 0.62;
        let tail = if curling {
            (s as f32 - STEPS as f32 * 0.62) * 0.05 * if bend < 0.0 { -1.0 } else { 1.0 }
        } else {
            0.0
        };
        a += bend + tail;
        if !curling && (a - away).abs() > MAX_OFF {
            a = away + (a - away).signum() * MAX_OFF;
            bend *= -0.5;
        }
        let (qx, qy) = pts[s - 1];
        pts.push((
            qx + a.cos() * (len / STEPS as f32),
            qy + a.sin() * (len / STEPS as f32),
        ));
    }
    let leaves = (0..2 + rand.below(3))
        .map(|k| {
            (
                0.25 + rand.unit() * 0.55,
                if k % 2 == 1 { 1.0 } else { -1.0 },
                px * (0.2 + rand.unit() * 0.14),
            )
        })
        .collect();
    let kind = rand.unit();
    let flower = flower.then(|| Flower {
        r,
        petals: if kind < 0.4 {
            5
        } else if kind < 0.75 {
            6
        } else {
            8
        },
        layers: if kind < 0.3 {
            1
        } else if kind < 0.8 {
            2
        } else {
            3
        },
        spin: rand.unit() * TAU,
        tone: usize::from(rand.unit() >= 0.7),
    });
    let bud = (rand.unit() < 0.45).then(|| {
        (
            0.35 + rand.unit() * 0.3,
            if rand.unit() < 0.5 { -1.0 } else { 1.0 },
            px * (0.25 + rand.unit() * 0.25),
            px * (0.08 + rand.unit() * 0.05),
        )
    });
    Plant {
        pts,
        start,
        grow: (0.9 + rand.unit() * 0.7) * pace,
        pace,
        leaves,
        flower,
        width: (px * 0.036).max(1.6),
        bud,
    }
}

fn lay(kit: &mut Kit, f: &Frame, i: usize) -> Result<Option<Bed>> {
    let line = Line::of(f.lines, i);
    if line.words.is_empty() {
        return Ok(None);
    }
    let max_w = f.area.w * 0.9;
    let (joined, _) = line.joined();
    let mut px = f.look.size;
    let mut whole = kit.text(&joined, Type::new(px, 650.0))?;
    for _ in 0..6 {
        if whole.w < max_w * 1.8 || px < f.look.size * 0.5 {
            break;
        }
        px *= 0.9;
        whole = kit.text(&joined, Type::new(px, 650.0))?;
    }
    let ty = Type::new(px, 650.0);
    let space = px * 0.26;
    let mut texts = Vec::new();
    for w in &line.words {
        texts.push(kit.fit(&w.text, ty, max_w)?);
    }
    let width = |r: std::ops::Range<usize>| {
        texts[r.clone()].iter().map(|t| t.w).sum::<f32>() + space * r.len().saturating_sub(1) as f32
    };
    let n = texts.len();
    let rows = if width(0..n) > max_w && n > 1 {
        // Two rows, split where they come out about even.
        let best = (1..n)
            .min_by(|&a, &b| {
                let d = |k| (width(0..k) - width(k..n)).abs();
                d(a).total_cmp(&d(b))
            })
            .unwrap_or(1);
        vec![0..best, best..n]
    } else {
        std::iter::once(0..n).collect()
    };
    let two = rows.len() > 1;
    let line_h = px * 1.18;
    let top = f.area.cy() - rows.len() as f32 * line_h / 2.0;
    // Where each word goes: (x, baseline, row).
    let mut at = vec![(0.0, 0.0, 0); n];
    for (r, row) in rows.iter().enumerate() {
        let mut x = f.area.x + (f.area.w - width(row.clone())) / 2.0;
        let (from, full) = (x, width(row.clone()));
        for k in row.clone() {
            // Right-to-left lines read from the right.
            let left = if rtl(&joined) {
                2.0 * from + full - x - texts[k].w
            } else {
                x
            };
            at[k] = (left, top + r as f32 * line_h + px * 0.86, r);
            x += texts[k].w + space;
        }
    }
    let dur = line.end - line.start;
    let fast = dur < 3.2;
    let pace = (dur / 4.2).clamp(0.35, 1.0);
    let budget = ((dur * 3.2).round() as usize).clamp(5, 14);
    let letters: Vec<usize> = line.words.iter().map(|w| w.text.chars().count()).collect();
    let mut counts = vec![0; n];
    let mut order: Vec<usize> = (0..n).filter(|&k| !fast || letters[k] > 2).collect();
    order.sort_by_key(|&k| std::cmp::Reverse(letters[k]));
    let mut left = budget;
    for _ in 0..4 {
        for &k in &order {
            if left > 0 && counts[k] < letters[k].div_ceil(2) {
                counts[k] += 1;
                left -= 1;
            }
        }
    }
    let mut rand = Rng::new(hash(&joined) ^ (i as u32).wrapping_mul(7919));
    let mut plants = Vec::new();
    let mut words = Vec::new();
    let halo = [(0.0, 12.0, col(BLACK, 0.5))];
    let ink = [245, 244, 248];
    for (k, t) in texts.iter().enumerate() {
        let (x, base, row) = at[k];
        let origin = (x, base - t.baseline);
        let w = &line.words[k];
        let next = line.words.get(k + 1).map_or(w.t0 + 0.6, |w| w.t0);
        if counts[k] > 0 {
            let shape = outline::geometry(&kit.painter.gpu.factory, &t.layout, (0.0, 0.0))?;
            let step = (px / 26.0).max(1.5);
            let (tops, bottoms) = edges(&shape, t.w, t.h, step);
            let count = counts[k];
            for j in 0..count {
                // A two-row line grows up from the top row and down from
                // the bottom row, never into the other one.
                let up = match (two, row) {
                    (true, 0) => true,
                    (true, _) => false,
                    _ => rand.unit() < 0.62,
                };
                let pool = if up { &tops } else { &bottoms };
                if pool.is_empty() {
                    continue;
                }
                let lo = t.w * j as f32 / count as f32;
                let hi = t.w * (j + 1) as f32 / count as f32;
                let slice: Vec<Pt> = pool
                    .iter()
                    .copied()
                    .filter(|p| p.0 >= lo && p.0 <= hi)
                    .collect();
                let from = if slice.is_empty() { pool } else { &slice };
                let (rx, ry) = from[rand.below(from.len())];
                let start = w.t0 + (next - w.t0) * (j as f32 / count as f32) * 0.8;
                let edge = if up {
                    base - px * 0.8
                } else {
                    base + px * 0.26
                };
                plants.push(plant(
                    (origin.0 + rx, origin.1 + ry),
                    up,
                    edge,
                    px,
                    start,
                    &mut rand,
                    pace,
                ));
            }
        }
        words.push(Placed {
            t0: w.t0,
            at: origin,
            dim: kit.lit(t, col(ink, 0.3), &halo)?,
            lit: kit.lit(t, col(ink, 1.0), &halo)?,
        });
    }
    Ok(Some(Bed {
        i,
        words,
        plants,
        petals: Vec::new(),
        fast,
        withering: None,
        rested: 0.0,
        dim: 1.0,
    }))
}

fn turn(p: Pt, angle: f32, q: Pt) -> Pt {
    let (s, c) = angle.sin_cos();
    (p.0 + q.0 * c - q.1 * s, p.1 + q.0 * s + q.1 * c)
}

fn leaf(c: &Canvas, shapes: &Shapes, at: Pt, angle: f32, s: f32, k: f32, color: Rgb) {
    if k <= 0.0 {
        return;
    }
    let p = |x: f32, y: f32| turn(at, angle, (x * s * k, y * s * k));
    let m = place((0.0, 0.0), at, (s * k, s * k), angle.to_degrees());
    c.shape(&shapes.leaf, m, col(color, 1.0));
    c.line(p(0.1, 0.0), p(0.8, 0.0), 1.0, col(BLACK, 0.25));
}

fn bloom(c: &Canvas, shapes: &Shapes, f: &Flower, at: Pt, open: f32, beat: f32, tones: [Rgb; 2]) {
    if open <= 0.0 {
        return;
    }
    let r = f.r * (0.35 + 0.65 * open) * (1.0 + beat * 0.14);
    let color = tones[f.tone];
    let turned = f.spin + open * 0.6;
    c.shine(&shapes.glows[f.tone], at, r * 2.2);
    // Outer layers first; inner ones open later, turned half a petal.
    for layer in (1..=f.layers).rev() {
        let inner = (f.layers - layer) as f32;
        let lr = r
            * (1.0 - inner * 0.26)
            * if inner > 0.0 {
                (open * (1.0 + inner * 0.1)).min(1.0)
            } else {
                1.0
            };
        let fill = mix(color, if inner > 0.0 { WHITE } else { BLACK }, 0.08);
        for k in 0..f.petals {
            let a = turned
                + k as f32 / f.petals as f32 * std::f32::consts::TAU
                + inner * (std::f32::consts::PI / f.petals as f32);
            let m = place((0.0, 0.0), at, (lr, lr), a.to_degrees());
            c.shape(&shapes.petal, m, col(mix(color, BLACK, 0.45), 1.0));
            // The same petal a little smaller, leaving a darker edge.
            let inset = place((0.5, 0.0), (0.5, 0.0), (0.9, 0.9), 0.0);
            c.shape(&shapes.petal, inset * m, col(fill, 1.0));
        }
        c.ellipse(at, lr * 0.38, lr * 0.38, col(mix(color, BLACK, 0.3), 0.55));
    }
    let eye = mix(tones[1 - f.tone], WHITE, 0.12);
    c.ellipse(at, r * 0.2, r * 0.2, col(eye, 1.0));
}

fn draw_plant(
    c: &Canvas,
    shapes: &Shapes,
    p: &Plant,
    t: f32,
    beat: f32,
    palette: ([Rgb; 2], Rgb, Rgb),
) {
    let (tones, stem, leaves) = palette;
    let age = (t - p.start) / p.grow;
    if age <= 0.0 {
        return;
    }
    let grown = ease(age);
    // Tapered: thick at the root, thin at the tip; one filled ribbon.
    let last = p.pts.len() - 1;
    let n = ((grown * last as f32) as usize).max(1);
    let mut left = Vec::with_capacity(n * 2 + 2);
    let mut right = Vec::with_capacity(n + 1);
    for s in 0..=n {
        let (ax, ay) = p.pts[s.saturating_sub(1)];
        let (bx, by) = p.pts[(s + 1).min(n)];
        let d = (bx - ax).hypot(by - ay).max(0.001);
        let hw = p.width * (1.0 - 0.65 * s as f32 / last as f32) / 2.0;
        let (x, y) = p.pts[s];
        left.push((x - (by - ay) / d * hw, y + (bx - ax) / d * hw));
        right.push((x + (by - ay) / d * hw, y - (bx - ax) / d * hw));
    }
    left.extend(right.into_iter().rev());
    c.polygon(&left, col(stem, 1.0));
    let along = |at: f32| {
        let i = ((at * last as f32) as usize).min(last - 1);
        let (a, b) = (p.pts[i], p.pts[i + 1]);
        (a, (b.1 - a.1).atan2(b.0 - a.0))
    };
    if let Some((at, side, len, r)) = p.bud
        && grown > at
    {
        let (from, a) = along(at);
        let ang = a + side * 0.75;
        let k = ease((grown - at) * 2.5);
        let end = (from.0 + ang.cos() * len * k, from.1 + ang.sin() * len * k);
        let via = (
            from.0 + (ang - side * 0.5).cos() * len * 0.6 * k,
            from.1 + (ang - side * 0.5).sin() * len * 0.6 * k,
        );
        c.polyline(&[from, via, end], p.width * 0.45, col(stem, 1.0));
        if k > 0.8 {
            let br = r * back((k - 0.8) * 5.0) * (1.0 + beat * 0.1);
            let q = |x: f32, y: f32| turn(end, ang, (x * br, y * br));
            c.curves(
                &[
                    q(-0.6, 0.0),
                    q(-0.6, -0.85),
                    q(1.4, -0.85),
                    q(1.4, 0.0),
                    q(1.4, 0.85),
                    q(-0.6, 0.85),
                    q(-0.6, 0.0),
                ],
                col(mix(tones[1], BLACK, 0.15), 1.0),
            );
        }
    }
    for &(at, side, s) in &p.leaves {
        if grown >= at {
            let (from, a) = along(at);
            leaf(
                c,
                shapes,
                from,
                a + side * 0.9,
                s,
                back((grown - at) * 4.0),
                leaves,
            );
        }
    }
    if let Some(flower) = &p.flower
        && age > 0.85
    {
        let tip = p.pts[n];
        let open = back((t - p.start - p.grow * 0.85) / (0.7 * p.pace));
        bloom(c, shapes, flower, tip, open, beat, tones);
    }
}

fn let_go(bed: &mut Bed, t: f32, reduced: bool, tones: [Rgb; 2]) {
    if bed.withering.is_some() {
        return;
    }
    if reduced {
        bed.withering = Some(t - 3.0);
        return;
    }
    bed.withering = Some(t);
    let mut rand = Rng::new((bed.i as u32).wrapping_mul(131) + 7);
    for p in &bed.plants {
        let Some(flower) = &p.flower else { continue };
        if t - p.start < p.grow {
            continue;
        }
        let tip = p.pts[p.pts.len() - 1];
        for _ in 0..flower.petals {
            bed.petals.push(Petal {
                x: tip.0,
                y: tip.1,
                vx: (rand.unit() - 0.5) * 60.0,
                vy: -20.0 - rand.unit() * 40.0,
                a: rand.unit() * std::f32::consts::TAU,
                va: (rand.unit() - 0.5) * 4.0,
                r: flower.r * 0.5,
                color: tones[flower.tone],
                born: t,
            });
        }
    }
}

fn petals(c: &Canvas, f: &Frame, bed: &mut Bed) {
    for q in &mut bed.petals {
        q.vy += 90.0 * f.dt;
        q.vx *= 0.99;
        q.x += (q.vx + ((f.t - q.born) * 3.0 + q.a).sin() * 22.0) * f.dt;
        q.y += q.vy * f.dt;
        q.a += q.va * f.dt;
        let life = 1.0 - (f.t - q.born) / 2.2;
        if life <= 0.0 {
            continue;
        }
        c.transform(place((q.x, q.y), (q.x, q.y), (1.0, 1.0), q.a.to_degrees()));
        c.ellipse((q.x, q.y), q.r, q.r * 0.45, col(q.color, life));
    }
    c.reset();
}

impl Scene for Garden {
    fn prepare(&mut self, kit: &mut Kit, f: &Frame) -> Result<()> {
        let index = f.index();
        if self.line == Some(index) {
            return Ok(());
        }
        let step = self
            .line
            .is_some_and(|was| was.map_or(Some(0), |i| Some(i + 1)) == index);
        self.line = Some(index);
        match self.current.take() {
            Some(mut bed) if step => {
                bed.rested = f.t;
                self.past.insert(0, bed);
            }
            _ => self.past.clear(),
        }
        self.current = match index {
            Some(i) => lay(kit, f, i)?,
            None => None,
        };
        let keep = if self.current.as_ref().is_some_and(|b| b.fast) {
            2
        } else {
            0
        };
        let tones = colors(f.look).0;
        for (k, bed) in self.past.iter_mut().enumerate() {
            if k >= keep {
                let_go(bed, f.t, f.reduced, tones);
            }
        }
        Ok(())
    }

    fn paint(&mut self, c: &Canvas, f: &Frame) -> Result<Option<f32>> {
        if self.shapes.is_none() {
            self.shapes = Shapes::new(c, colors(f.look).0);
        }
        let Some(shapes) = &self.shapes else {
            return Ok(None);
        };
        let palette = colors(f.look);
        if f.pulse > self.pulse {
            self.pulse = f.pulse;
        }
        self.pulse *= (-f.dt / 0.18).exp();
        let beat = if f.reduced || self.pulse < 0.02 {
            0.0
        } else {
            self.pulse
        };
        let mut busy = beat > 0.0;
        self.past
            .retain(|b| b.withering.is_none_or(|end| f.t - end < 2.4));
        for (k, bed) in self.past.iter_mut().enumerate().rev() {
            if let Some(end) = bed.withering {
                let fade = (1.0 - (f.t - end) / 0.9) * bed.dim;
                if fade > 0.01 {
                    c.push_alpha(fade);
                    for p in &bed.plants {
                        draw_plant(c, shapes, p, end, 0.0, palette);
                    }
                    c.pop();
                }
                petals(c, f, bed);
                busy = true;
            } else {
                let target = if k == 0 { 0.5 } else { 0.28 };
                let e = ease((f.t - bed.rested) / 0.5);
                bed.dim = 1.0 - (1.0 - target) * e;
                busy |= e < 1.0 || bed.plants.iter().any(|p| f.t - p.start < p.grow * 1.6);
                c.push_alpha(bed.dim);
                for p in &bed.plants {
                    draw_plant(c, shapes, p, f.t, beat * 0.5, palette);
                }
                c.pop();
            }
        }
        let mut wait = f.next_line_in();
        if let Some(bed) = &self.current {
            for p in &bed.plants {
                // Reduced motion: the grown garden, no growth.
                let t = if f.reduced { p.start + 60.0 } else { f.t };
                draw_plant(c, shapes, p, t, beat, palette);
                let age = f.t - p.start;
                busy |= age >= 0.0 && age < p.grow * 0.85 + 0.7 * p.pace + 0.05;
                if age < 0.0 {
                    wait = wait.min(-age);
                }
            }
            for w in &bed.words {
                let k = if f.t >= w.t0 {
                    ease((f.t - w.t0) / 0.25)
                } else {
                    0.0
                };
                busy |= k > 0.0 && k < 1.0;
                if f.t < w.t0 {
                    wait = wait.min(w.t0 - f.t);
                }
                let (x, y) = (w.at.0, w.at.1 - k * 2.0);
                c.sprite(&w.dim, x, y, 1.0 - k);
                c.sprite(&w.lit, x, y, k);
            }
        }
        if busy && f.playing {
            // Growth is slow: thirty a second is as smooth as it needs.
            return Ok(Some(1.0 / 30.0));
        }
        Ok(Some(wait))
    }
}
