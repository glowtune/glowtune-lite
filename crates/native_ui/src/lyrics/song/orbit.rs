//! "Orbit": the line's words on a ring around a glowing orb; the ring turns
//! to bring each word to the front as it's sung. Tilted like a planet's ring,
//! with the far side hidden behind.

use super::kit::*;
use super::*;

struct Word {
    t0: f32,
    t1: f32,
    angle: f32,
    rest: Sprite,
    lit: Sprite,
    w: f32,
    h: f32,
}

struct Ring {
    i: usize,
    start: f32,
    radius: f32,
    words: Vec<Word>,
}

#[derive(Default)]
pub(super) struct Orbit {
    current: Option<Ring>,
    leaving: Option<(Ring, f32)>,
}

/// How tall Glowtune's orbit block is on this screen (the words' size is
/// taken from it, so it can be read back).
fn height(f: &Frame) -> f32 {
    f.look.size / 0.062
}

fn lay(kit: &mut Kit, f: &Frame, i: usize) -> Result<Option<Ring>> {
    let line = Line::of(f.lines, i);
    if line.words.is_empty() {
        return Ok(None);
    }
    let colors = Colors::of(f.look);
    let widths: Vec<f32> = line
        .words
        .iter()
        .map(|w| w.text.chars().count() as f32 * 0.56 + 0.9)
        .collect();
    let total: f32 = widths.iter().sum();
    let radius = (f.area.w * 0.3).min(height(f) * 0.42).max(110.0);
    let size = (std::f32::consts::TAU * radius * 0.85 / total)
        .min(f.look.size)
        .max(14.0);
    let ty = Type::new(size, 700.0).stretch(88.0);
    let glow = mix(WHITE, colors.main, 0.7);
    let mut acc = 0.0;
    let mut words = Vec::new();
    for (w, width) in line.words.iter().zip(widths) {
        let angle = (acc + width / 2.0) / total * 360.0;
        acc += width;
        let t = kit.text(&w.text, ty)?;
        words.push(Word {
            t0: w.t0,
            t1: w.t1,
            angle,
            rest: kit.sharp(&t, col(WHITE, 1.0))?,
            lit: kit.lit(&t, col(WHITE, 1.0), &[(0.0, 22.0, col(glow, 0.6))])?,
            w: t.w,
            h: t.h,
        });
    }
    Ok(Some(Ring {
        i,
        start: line.start,
        radius,
        words,
    }))
}

/// How far the ring has turned at `t`: each word arrives as it's sung.
fn turned(ring: &Ring, t: f32) -> f32 {
    let ws = &ring.words;
    let mut angle = ws[0].angle;
    for k in 1..ws.len() {
        let lead = ((ws[k].t0 - ws[k - 1].t0) * 0.7).clamp(0.01, 0.34);
        let p = clamp01((t - (ws[k].t0 - lead)) / lead);
        // cubic-bezier(0.3, 0.6, 0.25, 1), near enough.
        angle = lerp(angle, ws[k].angle, ease(p));
    }
    angle
}

/// A point in the ring's own space (y down, z towards us) as the camera sees
/// it: on screen, and how much nearness enlarges it.
fn see(f: &Frame, radius: f32, (x, y, z): (f32, f32, f32)) -> (f32, f32, f32) {
    // Seen a little from above (-20° about x), leaning -14° sideways.
    let (ts, tc) = 20f32.to_radians().sin_cos();
    let (y, z) = (y * tc + z * ts, z * tc - y * ts);
    let (ls, lc) = (-14f32).to_radians().sin_cos();
    let (x, y) = (x * lc - y * ls, x * ls + y * lc);
    let cam = radius * 3.4;
    let k = cam / (cam - z);
    (f.area.cx() + x * k, f.area.y + f.area.h * 0.47 + y * k, k)
}

/// The point of the ring `at` degrees round from the front.
fn on_ring(radius: f32, at: f32) -> (f32, f32, f32) {
    let (s, c) = at.to_radians().sin_cos();
    (radius * s, 0.0, radius * c)
}

fn draw(c: &Canvas, f: &Frame, ring: &Ring, t: f32, alpha: f32, scale: f32, far: bool) {
    let turn = turned(ring, t);
    let colors = Colors::of(f.look);
    // The ring's path, a half at a time: the near half goes over the orb.
    let path: Vec<(f32, f32)> = (0..=48)
        .map(|i| {
            let a = if far { 90.0 } else { -90.0 } + 180.0 * i as f32 / 48.0;
            let (x, y, _) = see(f, ring.radius, on_ring(ring.radius, a));
            (x, y)
        })
        .collect();
    c.polyline(
        &path,
        1.0,
        col(mix(colors.second, WHITE, 0.6), 0.34 * alpha),
    );
    for w in &ring.words {
        let at = w.angle - turn;
        let face = at.to_radians().cos();
        // Words face outward: the far side of the ring is hidden.
        if face <= 0.02 || far {
            continue;
        }
        let lit = ease((t - w.t0) / 0.3);
        let settle = ease((t - w.t1) / 0.7);
        let on = lit * (1.0 - settle);
        let shown = lerp(lerp(0.3, 1.0, lit), 0.66, settle * lit);
        let s = 0.92 * (1.0 + 0.35 * on) * scale;
        // The word stands on the ring facing outwards: see where a step along
        // it and a step down it land, so it turns away as a real one would.
        let mid = on_ring(ring.radius, at);
        let (sin, cos) = at.to_radians().sin_cos();
        let step = 10.0;
        let (x, y, _) = see(f, ring.radius, mid);
        let along = see(
            f,
            ring.radius,
            (mid.0 + cos * step, 0.0, mid.2 - sin * step),
        );
        let down = see(f, ring.radius, (mid.0, step, mid.2));
        let (ax, ay) = ((along.0 - x) / step * s, (along.1 - y) / step * s);
        let (bx, by) = ((down.0 - x) / step * s, (down.1 - y) / step * s);
        c.transform(Matrix3x2 {
            M11: ax,
            M12: ay,
            M21: bx,
            M22: by,
            M31: x - ax * w.w / 2.0 - bx * w.h / 2.0,
            M32: y - ay * w.w / 2.0 - by * w.h / 2.0,
        });
        let a = alpha * shown * clamp01(face * 2.5);
        c.sprite(&w.rest, 0.0, 0.0, a * (1.0 - on));
        c.sprite(&w.lit, 0.0, 0.0, a * on);
    }
    c.reset();
}

fn orb(c: &Canvas, f: &Frame) {
    let colors = Colors::of(f.look);
    let breathe = if f.reduced {
        1.0
    } else {
        1.035 - 0.035 * (f.t * std::f32::consts::TAU / 5.5).cos()
    };
    let r = (height(f) * 0.2).clamp(56.0, 190.0) / 2.0 * breathe;
    let at = (f.area.cx(), f.area.y + f.area.h * 0.47);
    c.radial(
        at,
        r * 3.4,
        r * 3.4,
        &[
            (0.22, col(colors.main, 0.42)),
            (0.45, col(colors.main, 0.16)),
            (0.7, col(colors.second, 0.07)),
            (1.0, col(colors.second, 0.0)),
        ],
    );
    // `radial-gradient(circle at 34% 30%, …)`, out to the farthest corner.
    c.gradient(
        (at.0 - r * 0.32, at.1 - r * 0.4),
        r * 1.92,
        r * 1.92,
        (at, r, r),
        &[
            (0.0, col(mix(colors.main, WHITE, 0.65), 1.0)),
            (0.3, col(colors.main, 1.0)),
            (1.0, col(mix(colors.second, BLACK, 0.3), 1.0)),
        ],
    );
}

impl Scene for Orbit {
    fn prepare(&mut self, kit: &mut Kit, f: &Frame) -> Result<()> {
        let index = f.index();
        if self.current.as_ref().map(|r| r.i) == index {
            return Ok(());
        }
        let next = match index {
            Some(i) => lay(kit, f, i)?,
            None => None,
        };
        let old = std::mem::replace(&mut self.current, next);
        self.leaving = old.filter(|r| index == Some(r.i + 1)).map(|r| (r, f.t));
        Ok(())
    }

    fn paint(&mut self, c: &Canvas, f: &Frame) -> Result<Option<f32>> {
        let gone = match &self.leaving {
            Some((_, left)) => ease((f.t - left) / 0.7),
            None => 1.0,
        };
        if gone >= 1.0 || f.reduced {
            self.leaving = None;
        }
        let since = self.current.as_ref().map_or(1.0, |r| f.t - r.start);
        let form = if f.reduced { 1.0 } else { ease(since / 0.52) };
        if let Some(ring) = &self.current {
            draw(c, f, ring, f.t, form, 0.97 + 0.03 * form, true);
        }
        orb(c, f);
        if let Some((ring, left)) = &self.leaving {
            // The old ring drifts away.
            let o = 1.0 - gone;
            draw(c, f, ring, *left, o * o * o, 1.0 - 0.06 * gone, false);
        }
        if let Some(ring) = &self.current {
            draw(c, f, ring, f.t, form, 0.97 + 0.03 * form, false);
        }
        if !f.playing {
            return Ok(None);
        }
        let moving = since < 0.6
            || self.leaving.is_some()
            || self.current.as_ref().is_some_and(|r| {
                r.words.iter().any(|w| {
                    (-0.36..0.35).contains(&(f.t - w.t0)) || (0.0..0.72).contains(&(f.t - w.t1))
                })
            });
        // Between words only the orb breathes: a gentle 30.
        Ok(if moving { NOW_AGAIN } else { Some(1.0 / 30.0) })
    }
}
