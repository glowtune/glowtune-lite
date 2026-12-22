//! "Lens" and "Focus": the line sits soft on one row and the sung word comes
//! sharp and swells, the row cut into thin columns and stretched through the
//! bend. Lens shows the glass (rim, sheen, ripples on the kick); Focus has no
//! glass, just a pool of the album's light under the word.

use super::kit::*;
use super::*;

const SQRT_PI_2: f32 = 0.886_227;

struct Placed {
    t0: f32,
    t1: f32,
    x: f32,
    w: f32,
}

struct Row {
    i: usize,
    words: Vec<Placed>,
    text: Text,
    size: f32,
    start: f32,
    end: f32,
    /// How long it takes to come into focus.
    in_t: f32,
    sharp: Sprite,
    sharp_tint: Sprite,
    soft: Sprite,
    soft_tint: Sprite,
    glow: Sprite,
}

pub(super) struct Lens {
    glass: bool,
    current: Option<Row>,
    next: Option<Row>,
    leaving: Option<(Row, f32)>,
    line: Option<Option<usize>>,
    born: f32,
    /// When each ripple started (song time) and how strong.
    ripples: Vec<(f32, f32)>,
    last_pulse: f32,
}

fn erf(x: f32) -> f32 {
    let s = x.signum();
    let x = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * x);
    s * (1.0
        - ((((1.061_405_4 * t - 1.453_152) * t + 1.421_413_7) * t - 0.284_496_72) * t
            + 0.254_829_6)
            * t
            * (-x * x).exp())
}

fn smooth(x: f32) -> f32 {
    let x = clamp01(x);
    x * x * (3.0 - 2.0 * x)
}

/// One word's share of the bend.
#[derive(Clone, Copy)]
struct One {
    c: f32,
    r: f32,
    lo: f32,
    hi: f32,
    reach: f32,
    push: f32,
    gap: f32,
}

impl One {
    fn swell(&self, u: f32) -> f32 {
        u - self.c + self.reach * erf((u - self.c) / self.r)
    }
    /// Where a point of the row lands, as an offset from the lens.
    fn at(&self, u: f32) -> f32 {
        self.swell(u)
            + if u > self.hi {
                self.push * smooth((u - self.hi) / self.gap)
            } else if u < self.lo {
                -self.push * smooth((self.lo - u) / self.gap)
            } else {
                0.0
            }
    }
}

/// The bend: two words' bends blended while the lens glides between them.
struct Bend {
    a: One,
    b: One,
    q: f32,
    /// The lens's middle, row units.
    u: f32,
    span: f32,
    m: f32,
}

impl Bend {
    fn f(&self, u: f32) -> f32 {
        if self.q >= 1.0 {
            self.b.at(u)
        } else {
            lerp(self.a.at(u), self.b.at(u), self.q)
        }
    }
    fn g(&self, u: f32, s: f32) -> f32 {
        let bell = |o: &One| (-((u - o.c) / (o.r * s)).powi(2)).exp();
        lerp(bell(&self.a), bell(&self.b), self.q)
    }
    /// The row point that lands at offset `q` (the bend only grows).
    fn undo(&self, q: f32) -> f32 {
        let (mut lo, mut hi) = (self.u + q - self.span - 2.0, self.u + q + self.span + 2.0);
        for _ in 0..18 {
            let mid = (lo + hi) / 2.0;
            if self.f(mid) < q {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        (lo + hi) / 2.0
    }
}

impl Lens {
    pub fn new(glass: bool) -> Self {
        Self {
            glass,
            current: None,
            next: None,
            leaving: None,
            line: None,
            born: 0.0,
            ripples: Vec::new(),
            last_pulse: 0.0,
        }
    }

    fn mag(&self) -> f32 {
        if self.glass { 0.85 } else { 0.5 }
    }

    fn lay(&self, kit: &mut Kit, f: &Frame, i: usize) -> Result<Option<Row>> {
        let line = Line::of(f.lines, i);
        if line.words.is_empty() {
            return Ok(None);
        }
        let colors = Colors::of(f.look);
        let (joined, ranges) = line.joined();
        let mut size = f.look.size;
        let mut text = kit.text(&joined, Type::new(size, 650.0))?;
        for _ in 0..16 {
            // The bend is as wide as the widest word it has to swell.
            let widest = ranges
                .iter()
                .map(|&(start, len)| {
                    let r = text.rect(start, len);
                    r.right - r.left
                })
                .fold(0.0, f32::max);
            let reach = (size * 1.15).max(widest * 0.6);
            let room = text.w + self.mag() * reach * 2.0 * SQRT_PI_2 * 1.2 + size * 1.2;
            if room < f.area.w * 0.94 || size <= f.look.size * 0.3 {
                break;
            }
            size *= 0.92;
            text = kit.text(&joined, Type::new(size, 650.0))?;
        }
        let words = line
            .words
            .iter()
            .zip(&ranges)
            .map(|(w, &(start, len))| {
                let r = text.rect(start, len);
                Placed {
                    t0: w.t0,
                    t1: w.t1,
                    x: r.left,
                    w: r.right - r.left,
                }
            })
            .collect();
        let blur = size * if self.glass { 0.055 } else { 0.085 };
        let sung = mix(WHITE, colors.second, 0.38);
        Ok(Some(Row {
            i,
            words,
            size,
            start: line.start,
            end: line.end,
            in_t: ((line.end - line.start) * 0.13).clamp(0.22, 0.5),
            sharp: kit.sharp(&text, col(WHITE, 1.0))?,
            sharp_tint: kit.sharp(&text, col(sung, 1.0))?,
            soft: kit.soft(&text, WHITE, 1.0, blur)?,
            soft_tint: kit.soft(&text, sung, 1.0, blur)?,
            glow: kit.soft(&text, colors.main, 1.0, size * 0.2)?,
            text,
        }))
    }

    /// Where the lens is at `t`: (middle, radius, word, how far it has glided).
    fn lens_at(row: &Row, t: f32, reduced: bool) -> (f32, usize, f32) {
        let ws = &row.words;
        let mut k = 0;
        while k + 1 < ws.len() && ws[k + 1].t0 <= t {
            k += 1;
        }
        let centre = |w: &Placed| w.x + w.w / 2.0;
        if k == 0 || reduced {
            return (centre(&ws[k]), k, 1.0);
        }
        let glide = ((ws[k].t1 - ws[k].t0) * 0.6).clamp(0.02, 0.3);
        let p = ease_in_out((t - ws[k].t0) / glide);
        (lerp(centre(&ws[k - 1]), centre(&ws[k]), p), k, p)
    }

    fn glass_half(size: f32, half: f32) -> f32 {
        // An oval narrows towards its top and bottom: wider than the word.
        ((half + size * 0.1) * 1.24).max(size * 0.95)
    }

    fn bend(&self, row: &Row, t: f32, m: f32, reduced: bool) -> Bend {
        let (u, k, p) = Self::lens_at(row, t, reduced);
        let space = row.size * 0.25;
        let one = |j: usize| {
            let w = &row.words[j];
            let c = w.x + w.w / 2.0;
            let r = (row.size * 1.1).max(w.w * 0.6);
            let mut one = One {
                c,
                r,
                lo: w.x,
                hi: w.x + w.w,
                reach: m * r * SQRT_PI_2,
                push: 0.0,
                gap: space.max(1.0),
            };
            if m > 0.0 && self.glass {
                // The neighbours step out so the glass fits round the word.
                let half = (one.swell(one.hi) - one.swell(one.lo)) / 2.0;
                one.push =
                    (Self::glass_half(row.size, half) - half + row.size * 0.12) * (m / self.mag());
            }
            one
        };
        let b = one(k);
        let a = if k > 0 && p < 1.0 { one(k - 1) } else { b };
        let q = if k > 0 && p < 1.0 { p } else { 1.0 };
        let span = (a.reach + a.push).max(b.reach + b.push);
        Bend {
            a,
            b,
            q,
            u,
            span,
            m,
        }
    }

    /// One line through the lens. `k`: how far it has come into focus.
    #[allow(clippy::too_many_arguments)]
    fn draw(
        &self,
        c: &Canvas,
        f: &Frame,
        row: &Row,
        t: f32,
        k: f32,
        cy: f32,
        sc: f32,
        alpha: f32,
        pulse: f32,
    ) {
        if alpha <= 0.004 {
            return;
        }
        let m = if f.reduced {
            0.0
        } else {
            self.mag() * k * (1.0 + 0.12 * pulse)
        };
        let bend = self.bend(row, t, m, f.reduced);
        let pad = row.size * 0.7;
        let line_w = row.text.w;
        // The row centred on what you see; a row too long for the box slides
        // under the lens.
        let cx = if line_w + self.mag() * row.size * 1.15 * 2.0 * SQRT_PI_2 > f.area.w * 1.02 {
            let edge = f.area.w * 0.04 + bend.span * sc;
            f.area.x + edge + bend.u / line_w.max(1.0) * (f.area.w - 2.0 * edge)
        } else {
            f.area.cx() - sc * (bend.f(0.0) + bend.f(line_w)) / 2.0
        };
        let lo = lerp(bend.a.at(bend.a.lo), bend.b.at(bend.b.lo), bend.q);
        let hi = lerp(bend.a.at(bend.a.hi), bend.b.at(bend.b.hi), bend.q);
        let gx = cx + sc * (lo + hi) / 2.0;
        let rx = Self::glass_half(row.size, (hi - lo) / 2.0) * sc;
        let ry = row.size * sc * (0.74 + 0.36 * m);
        let glass = alpha * clamp01(k * 1.4 - 0.4);
        let colors = Colors::of(f.look);
        if self.glass {
            Self::glass_under(c, &colors, (gx, cy), rx, ry, glass);
        } else if glass > 0.01 {
            let a = glass * (0.55 + 0.3 * pulse);
            c.radial(
                (gx, cy),
                rx * 1.3,
                ry * 1.43,
                &[
                    (0.0, col(colors.main, 0.32 * a)),
                    (0.6, col(colors.deep, 0.14 * a)),
                    (1.0, col(colors.deep, 0.0)),
                ],
            );
        }

        // The columns, on whole pixels: fine near the lens, wide away from it.
        let d = f64::from(c_scale(c)) as f32;
        let x_of = |u: f32| cx + sc * bend.f(u);
        let u_of = |x: f32| bend.undo((x - cx) / sc);
        let end = (x_of(line_w + pad) * d).ceil().min(f.size.0 * d);
        let mut x = (x_of(-pad) * d).floor().max(0.0);
        let mut ua = u_of(x / d);
        let mut w = 0;
        let fine = (2.5 * d).round().max(3.0);
        let wide = (24.0 * d).round();
        let high = row.text.h.max(row.size * 2.1);
        let top_u = row.text.h / 2.0 - high / 2.0;
        while x < end {
            let near = bend.m > 0.02 && bend.g(ua, 1.0) > 4e-4;
            let xb = (x + if near { fine } else { wide }).min(end);
            let ub = u_of(xb / d);
            let mid = (ua + ub) / 2.0;
            let g = bend.g(mid, 1.0);
            let h = high * sc * (1.0 + bend.m * g);
            let dest = D2D_RECT_F {
                left: x / d,
                top: cy - h / 2.0,
                right: xb / d,
                bottom: cy + h / 2.0,
            };
            let src = D2D_RECT_F {
                left: ua,
                top: top_u,
                right: ub,
                bottom: top_u + high,
            };
            while w + 1 < row.words.len() && mid > row.words[w].x + row.words[w].w + row.size * 0.12
            {
                w += 1;
            }
            let done = t >= row.words[w].t1;
            let base = if done { 0.7 } else { 0.56 };
            let a = alpha * (base + (1.0 - base) * g * k);
            let sharp = k * bend.g(mid, 1.7);
            if g > 0.05 {
                let glow = k * if self.glass { 0.55 } else { 0.8 } * (0.8 + 0.4 * pulse);
                c.slice(&row.glow, src, dest, glow * g * g);
            }
            let soft = if done { &row.soft_tint } else { &row.soft };
            c.slice(soft, src, dest, a * (1.0 - 0.55 * sharp));
            if sharp > 0.01 {
                let clear = if done { &row.sharp_tint } else { &row.sharp };
                c.slice(clear, src, dest, a * sharp);
            }
            x = xb;
            ua = ub;
        }

        if self.glass {
            Self::glass_over(c, &colors, (gx, cy), rx, ry, glass, pulse);
            for &(born, strength) in &self.ripples {
                let age = (f.t - born) / 0.8;
                if (0.0..1.0).contains(&age) && glass > 0.01 {
                    let grow = 1.0 + 0.42 * ease(age);
                    c.ring(
                        (gx, cy),
                        rx * grow,
                        ry * (1.0 + (grow - 1.0) * 0.7),
                        (ry * 0.05 * (1.0 - age)).max(1.0),
                        col(
                            mix(WHITE, colors.main, 0.35),
                            glass * 0.5 * strength * (1.0 - age) * (1.0 - age),
                        ),
                    );
                }
            }
        }
    }

    /// A soft shadow (the glass sits above the row) and a faint tint.
    fn glass_under(c: &Canvas, colors: &Colors, (x, y): (f32, f32), rx: f32, ry: f32, a: f32) {
        if a <= 0.01 {
            return;
        }
        c.radial(
            (x, y + ry * 0.18),
            rx * 1.25,
            ry * 1.25,
            &[(0.48, col(BLACK, 0.42 * a)), (1.0, col(BLACK, 0.0))],
        );
        c.radial(
            (x, y),
            rx,
            ry,
            &[
                (0.0, col(mix(WHITE, colors.main, 0.5), 0.12 * a)),
                (0.75, col(colors.deep, 0.14 * a)),
                (1.0, col(colors.main, 0.1 * a)),
            ],
        );
    }

    /// The sheen, a rim with a colour fringe and the highlights.
    fn glass_over(
        c: &Canvas,
        colors: &Colors,
        (x, y): (f32, f32),
        rx: f32,
        ry: f32,
        a: f32,
        pulse: f32,
    ) {
        if a <= 0.01 {
            return;
        }
        let lw = (ry * 0.035).max(1.4);
        c.radial(
            (x, y - ry * 0.55),
            rx * 0.8,
            ry * 0.45,
            &[(0.0, col(WHITE, 0.14 * a)), (1.0, col(WHITE, 0.0))],
        );
        let fringe = 0.32 + 0.25 * pulse;
        c.ring((x - lw * 0.9, y), rx, ry, lw, col(colors.main, fringe * a));
        c.ring(
            (x + lw * 0.9, y + lw * 0.3),
            rx,
            ry,
            lw,
            col(colors.second, (fringe - 0.06) * a),
        );
        // The rim: bright on top and bottom, faint at the sides.
        let arc = |from: f32, to: f32, sx: f32, sy: f32, width: f32, color| {
            let pts: Vec<_> = (0..=14)
                .map(|k| {
                    let t = std::f32::consts::PI * lerp(from, to, k as f32 / 14.0);
                    (x + rx * sx * t.cos(), y + ry * sy * t.sin())
                })
                .collect();
            c.polyline(&pts, width, color);
        };
        c.ring((x, y), rx, ry, lw * 0.7, col(WHITE, 0.14 * a));
        arc(1.12, 1.88, 1.0, 1.0, lw * 0.7, col(WHITE, 0.55 * a));
        arc(0.2, 0.8, 1.0, 1.0, lw * 0.7, col(WHITE, 0.28 * a));
        arc(1.08, 1.36, 0.88, 0.8, lw * 1.6, col(WHITE, 0.75 * a));
        arc(1.43, 1.46, 0.88, 0.8, lw * 2.2, col(WHITE, 0.75 * a));
        let tint = mix(WHITE, colors.second, 0.4);
        arc(0.12, 0.32, 0.9, 0.84, lw * 1.1, col(tint, 0.45 * a));
    }
}

/// Device pixels per DIP of the surface being drawn.
fn c_scale(c: &Canvas) -> f32 {
    let (mut x, mut y) = (96.0, 96.0);
    unsafe { c.ctx.GetDpi(&mut x, &mut y) };
    x / 96.0
}

impl Scene for Lens {
    fn prepare(&mut self, kit: &mut Kit, f: &Frame) -> Result<()> {
        let index = f.index();
        if self.line == Some(index) {
            return Ok(());
        }
        let after = |i: Option<usize>| {
            (i.map_or(0, |i| i + 1)..f.lines.len()).find(|&j| !f.lines[j].text.trim().is_empty())
        };
        // A step to the following line hands the old one over; a seek doesn't.
        let step = self
            .line
            .is_some_and(|was| was.map_or(Some(0), |i| Some(i + 1)) == index);
        let old = self.current.take();
        self.leaving = old.filter(|_| step).map(|r| (r, f.t));
        let waiting = self.next.take();
        self.current = match (index, waiting) {
            (Some(i), Some(row)) if row.i == i => Some(row),
            (Some(i), _) => self.lay(kit, f, i)?,
            (None, _) => None,
        };
        self.next = match after(index) {
            Some(j) => self.lay(kit, f, j)?,
            None => None,
        };
        // A seek lands on a settled line.
        self.born = self.current.as_ref().map_or(0.0, |r| {
            if step {
                f.t.min(r.start + 0.05)
            } else {
                r.start
            }
        });
        self.line = Some(index);
        Ok(())
    }

    fn paint(&mut self, c: &Canvas, f: &Frame) -> Result<Option<f32>> {
        let pulse = if f.reduced { 0.0 } else { f.pulse };
        if self.glass && pulse > 0.2 && self.last_pulse <= 0.2 && f.playing {
            self.ripples.push((f.t, pulse));
            if self.ripples.len() > 4 {
                self.ripples.remove(0);
            }
        }
        self.last_pulse = pulse;
        self.ripples.retain(|r| (0.0..0.8).contains(&(f.t - r.0)));
        let mid = f.area.cy();
        let below = |r: &Row| r.size * 1.55;
        let mut busy = !self.ripples.is_empty() || pulse > 0.0;

        if let Some((row, left)) = &self.leaving {
            let k = ease((f.t - left) / (row.in_t * 0.9));
            if k >= 1.0 || f.reduced {
                self.leaving = None;
            } else {
                busy = true;
                self.draw(
                    c,
                    f,
                    row,
                    row.end,
                    1.0 - k,
                    mid - k * row.size * 1.2,
                    1.0 + 0.06 * k,
                    1.0 - k,
                    0.0,
                );
            }
        }
        let mut wait = f.next_line_in();
        if let Some(row) = &self.next {
            let after = self
                .current
                .as_ref()
                .map_or(1.0, |r| ease((f.t - self.born - r.in_t * 0.7) / 0.5));
            let soon = clamp01((6.0 - (row.start - f.t)) / 1.2) * after;
            // It eases in 6 s before its time.
            if row.start - f.t > 4.8 && row.start - f.t < 6.0 {
                busy = true;
            }
            if row.start - f.t >= 6.0 {
                wait = wait.min(row.start - f.t - 6.0);
            }
            if soon > 0.01 {
                let at = self.current.as_ref().unwrap_or(row);
                let y = mid + below(at) + row.size * (0.1 + 0.6 * (1.0 - after));
                self.draw(c, f, row, row.start, 0.0, y, 0.6, 0.4 * soon, 0.0);
            }
        }
        if let Some(row) = &self.current {
            let k = if f.reduced {
                1.0
            } else {
                ease_in_out((f.t - self.born) / row.in_t)
            };
            busy |= k < 1.0;
            let from = mid + below(row) + row.size * 0.1;
            self.draw(
                c,
                f,
                row,
                f.t,
                k,
                lerp(from, mid, k),
                0.6 + 0.4 * k,
                0.4 + 0.6 * k,
                pulse,
            );
            // Still while the lens rests on a word; moving as it glides.
            if let Some(w) = row.words.iter().rfind(|w| w.t0 <= f.t) {
                busy |= f.t < w.t0 + 0.32;
            }
            if let Some(w) = row.words.iter().find(|w| w.t0 > f.t) {
                wait = wait.min(w.t0 - f.t);
            }
            if let Some(w) = row.words.iter().find(|w| w.t1 > f.t) {
                wait = wait.min(w.t1 - f.t);
            }
        }
        if busy && f.playing {
            return Ok(NOW_AGAIN);
        }
        Ok(Some(wait))
    }
}
