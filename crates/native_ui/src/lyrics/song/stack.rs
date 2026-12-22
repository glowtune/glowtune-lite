//! "Stack": one word at a time, coming towards you. The next few wait small
//! in the distance, zigzagging; each comes to the front big and sharp with a
//! glow as it's sung, then drops away. Streaks of light fly out from the
//! middle, faster on the kick.

use std::collections::BTreeMap;

use super::kit::*;
use super::*;

/// How far ahead the waiting words go (in words), and how soon (s).
const AHEAD: f32 = 3.6;
const SHOW_AHEAD: f32 = 3.0;
const FALL: f32 = 0.45;

struct Word {
    text: String,
    t0: f32,
    line: usize,
    fall_at: f32,
    /// Its place from side to side.
    x: f32,
}

struct Pics {
    white: Sprite,
    tint: Sprite,
    soft: Sprite,
    glow: Sprite,
    w: f32,
    h: f32,
}

struct Streak {
    a: f32,
    r: f32,
    v: f32,
    w: f32,
}

#[derive(Default)]
pub(super) struct Stack {
    words: Vec<Word>,
    pics: BTreeMap<usize, Pics>,
    streaks: Vec<Streak>,
    seed: u32,
}

fn scale_at(d: f32) -> f32 {
    if d >= 0.0 {
        1.0 / (1.0 + 1.1 * d)
    } else {
        1.0 - d * 0.35
    }
}

/// Height of each depth above the front: each word sits just above the one
/// in front of it.
fn y_at(d: f32, size: f32) -> f32 {
    if d <= 0.0 {
        return 0.0;
    }
    let step = |k: f32| size * 0.5 * (scale_at(k) + scale_at(k + 1.0)) * 0.9;
    let mut y = 0.0;
    let mut k = 0.0;
    while k + 1.0 <= d {
        y -= step(k);
        k += 1.0;
    }
    y - (d - k) * step(k)
}

fn streak(seed: &mut u32, anywhere: bool) -> Streak {
    *seed = seed.wrapping_add(1);
    let mut r = Rng::new(seed.wrapping_mul(2_654_435_761));
    r.unit();
    Streak {
        a: r.unit() * std::f32::consts::TAU,
        r: 0.15 + r.unit() * if anywhere { 0.8 } else { 0.1 },
        v: 0.18 + r.unit() * 0.35,
        w: 0.6 + r.unit() * 1.1,
    }
}

impl Stack {
    /// Every word of the song with its time and its place. Sides mostly
    /// alternate, sometimes step the same way twice.
    fn lay(&mut self, f: &Frame) {
        let size = f.look.size;
        let mut rand = Rng::new(7);
        let (mut side, mut x, mut before) = (1.0, 0.0, 0.0);
        for i in 0..f.lines.len() {
            let line = Line::of(f.lines, i);
            let Some(last) = line.words.last() else {
                continue;
            };
            let fall_at = line.end.min((last.t0 + 0.3).max(line.end - 0.35));
            for w in line.words {
                // A rough width is enough to space them.
                let width = w.text.chars().count() as f32 * size * 0.5;
                if !self.words.is_empty() {
                    if rand.unit() < 0.72 {
                        side = -side;
                    }
                    x += side * (0.35 + rand.unit() * 0.55) * (before / 2.0 + width / 2.0) * 1.5;
                }
                before = width;
                self.words.push(Word {
                    text: w.text,
                    t0: w.t0,
                    line: i,
                    fall_at,
                    x,
                });
            }
        }
    }

    fn pics(kit: &mut Kit, f: &Frame, text: &str) -> Result<Pics> {
        let size = f.look.size;
        let colors = Colors::of(f.look);
        let t = kit.fit(
            text,
            Type::new(size, 700.0).family(Family::Serif),
            f.area.w * 0.9,
        )?;
        Ok(Pics {
            white: kit.lit(&t, col(WHITE, 1.0), &[(0.0, size * 0.12, col(BLACK, 0.55))])?,
            tint: kit.sharp(&t, col(colors.soft, 1.0))?,
            soft: kit.soft(&t, WHITE, 1.0, size * 0.07)?,
            glow: kit.lit(
                &t,
                col(WHITE, 1.0),
                &[(0.0, size * 0.4, col(colors.main, 0.9))],
            )?,
            w: t.w,
            h: t.h,
        })
    }

    fn current(&self, t: f32) -> Option<usize> {
        self.words.partition_point(|w| w.t0 <= t).checked_sub(1)
    }

    fn draw_streaks(&mut self, c: &Canvas, f: &Frame) {
        if self.streaks.is_empty() {
            self.streaks = (0..48).map(|_| streak(&mut self.seed, true)).collect();
        }
        let colors = Colors::of(f.look);
        let (ox, oy) = (f.area.cx(), f.area.y + f.area.h * 0.55);
        let (rx, ry) = (ox.min(f.size.0 - ox), oy.min(f.size.1 - oy));
        let head = mix(WHITE, colors.main, 0.3);
        let speed = 1.0 + 4.0 * f.pulse;
        for s in &mut self.streaks {
            s.r += s.v * s.r * speed * f.dt;
            if s.r > 1.0 {
                *s = streak(&mut self.seed, false);
            }
            let r1 = s.r;
            let r0 = r1 * (1.0 - 0.12 * (1.0 + 1.2 * f.pulse));
            let rm = (r0 + r1) / 2.0;
            let (cx, cy) = (s.a.cos() * rx, s.a.sin() * ry);
            let alpha =
                clamp01((s.r - 0.15) * 1.8) * clamp01((1.0 - s.r) * 5.0) * (0.2 + 0.32 * f.pulse);
            let at = |r: f32| (ox + cx * r, oy + cy * r);
            c.line(at(r0), at(rm), s.w, col(colors.main, alpha * 0.35));
            c.line(at(rm), at(r1), s.w, col(head, alpha));
        }
    }

    /// How far word `k` has come forward: a smooth glide, then a slow creep.
    fn step_at(&self, k: usize, t: f32) -> f32 {
        let cur = &self.words[k];
        let until = self
            .words
            .get(k + 1)
            .filter(|n| n.line == cur.line)
            .map_or(cur.fall_at, |n| n.t0);
        let span = (until - cur.t0).max(0.05);
        let glide = (span * 0.75).min(0.42);
        0.85 * ease_in_out((t - cur.t0) / glide) + 0.15 * clamp01((t - cur.t0) / span)
    }

    /// The words in sight at `t`.
    fn window(&self, t: f32) -> std::ops::Range<usize> {
        let k = self.current(t);
        let lo = k.map_or(0, |k| k.saturating_sub(1));
        let hi = k.map_or(0, |k| k + 1) + AHEAD.ceil() as usize + 1;
        lo..hi.min(self.words.len())
    }
}

impl Scene for Stack {
    fn prepare(&mut self, kit: &mut Kit, f: &Frame) -> Result<()> {
        if self.words.is_empty() {
            self.lay(f);
        }
        let window = self.window(f.t);
        self.pics.retain(|k, _| window.contains(k));
        for k in window {
            if !self.pics.contains_key(&k) {
                let p = Self::pics(kit, f, &self.words[k].text)?;
                self.pics.insert(k, p);
            }
        }
        Ok(())
    }

    fn paint(&mut self, c: &Canvas, f: &Frame) -> Result<Option<f32>> {
        if self.words.is_empty() {
            return Ok(None);
        }
        if !f.reduced {
            self.draw_streaks(c, f);
        }
        let t = f.t;
        let size = f.look.size;
        let k = self.current(t);
        if k.is_none() && self.words[0].t0 - t > SHOW_AHEAD {
            return Ok(if f.playing { NOW_AGAIN } else { None });
        }
        let cur = k.map(|k| &self.words[k]);
        let (cx, mid) = (f.area.cx(), f.area.y + f.area.h * 0.62);
        let arrive = match k {
            Some(k) if !f.reduced => self.step_at(k, t),
            _ => 1.0,
        };
        let last_of_line = k.is_some_and(|k| {
            self.words
                .get(k + 1)
                .is_none_or(|n| n.line != self.words[k].line)
        });
        let fall = match cur {
            Some(cur) if last_of_line && t >= cur.fall_at => (t - cur.fall_at) / FALL,
            _ => 0.0,
        };
        // The view swings from the last word to the new one.
        let cam = match (k, cur) {
            (Some(k), Some(cur)) if k > 0 && self.words[k - 1].line == cur.line => {
                lerp(self.words[k - 1].x, cur.x, arrive)
            }
            (_, Some(cur)) => cur.x,
            _ => self.words[0].x,
        };
        let k = k.map_or(-1, |k| k as isize);
        for j in self.window(t).rev() {
            let (Some(w), Some(p)) = (self.words.get(j), self.pics.get(&j)) else {
                continue;
            };
            let rel = j as isize - k;
            let mut d = rel as f32 + 1.0 - arrive;
            if rel == -1 && cur.is_some_and(|c| c.line != w.line) {
                continue;
            }
            if rel == 0 && fall > 0.0 {
                d = -fall;
            } else if rel > 0 && fall > 0.0 {
                d = rel as f32;
            }
            if !(-1.0 / 1.6..=AHEAD).contains(&d) {
                continue;
            }
            let s = scale_at(d) * (1.0 + 0.035 * f.pulse * clamp01(1.0 - d.abs()));
            let soon = clamp01((SHOW_AHEAD - (w.t0 - t)) / 0.8);
            let back = if d > AHEAD - 1.0 {
                clamp01(AHEAD - d)
            } else {
                1.0
            };
            let alpha = if d < 0.0 {
                clamp01(1.0 + d * 1.6)
            } else {
                (1.0 - 0.16 * d).max(0.0) * soon * back
            };
            if alpha <= 0.004 {
                continue;
            }
            // Falls like a weight: slow, then fast.
            let drop = if d < 0.0 { d * d * f.area.h * 0.9 } else { 0.0 };
            let x = cx + (w.x - cam) * s;
            let y = mid + y_at(d.max(0.0), size) + drop;
            let near = if d < 0.0 { 1.0 } else { clamp01(1.0 - d) };
            let glow = clamp01(1.0 - d.abs() * 1.6);
            let soft = if d < 0.0 { clamp01(-d * 2.5) } else { 0.0 };
            let from = (p.w / 2.0, p.h / 2.0);
            if drop > 1.0 {
                for i in (1..=4).rev() {
                    let up = y - drop * 0.35 * i as f32 / 4.0;
                    c.transform(place(from, (x, up), (s, s), 0.0));
                    c.sprite(&p.soft, 0.0, 0.0, alpha * 0.16 * (1.0 - i as f32 / 5.0));
                }
            }
            c.transform(place(from, (x, y), (s, s), 0.0));
            if near < 1.0 {
                c.sprite(&p.tint, 0.0, 0.0, alpha * (1.0 - soft));
            }
            if near > 0.0 {
                c.sprite(
                    &p.white,
                    0.0,
                    0.0,
                    alpha * near * (1.0 - soft) * (1.0 - glow),
                );
            }
            if glow > 0.0 {
                c.sprite(&p.glow, 0.0, 0.0, alpha * glow * (1.0 - soft));
            }
            if soft > 0.0 {
                c.sprite(&p.soft, 0.0, 0.0, alpha * soft);
            }
        }
        c.reset();
        // The streaks and the creep never stop while it plays.
        Ok(if f.playing { NOW_AGAIN } else { None })
    }
}
