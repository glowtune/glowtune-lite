//! "Spark": one thread of light running through space, the lines hanging on
//! it. A spark races along it; where it lands the next line forms around it,
//! and every sung word flares it and turns bold. The view follows a little
//! behind, so the thread you came along streams off the screen.

use std::collections::BTreeMap;

use super::kit::*;
use super::*;

/// A run of points to stroke, with three numbers for how.
type Paint<'a> = dyn FnMut(&[(f32, f32)], f32, f32, f32) + 'a;

type V3 = [f32; 3];

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: V3, k: f32) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn len(a: V3) -> f32 {
    dot(a, a).sqrt()
}
fn norm(a: V3) -> V3 {
    let l = len(a);
    if l > 0.0 { mul(a, 1.0 / l) } else { a }
}
fn lerp3(a: V3, b: V3, k: f32) -> V3 {
    add(a, mul(sub(b, a), k))
}

/// Samples per unit of thread; how much thread behind the spark glows.
const PER: f32 = 12.0;
const TRAIL: f32 = 16.0;
/// How far the spark drifts through a line before racing on.
const LINGER: f32 = 0.3;
/// Distance of the view from what it looks at.
const D: f32 = 3.4;

struct Seq {
    line: Line,
    sung_end: f32,
}

struct Word {
    thin: Sprite,
    bold: Sprite,
    x: f32,
    w: f32,
    thin_w: f32,
}

struct Hung {
    words: Vec<Word>,
    cut: usize,
    /// The point the spark sits in, within the line.
    gx: f32,
    gy: f32,
    h: f32,
}

struct Spot {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    born: f32,
    life: f32,
}

#[derive(Default)]
pub(super) struct Spark {
    seq: Vec<Seq>,
    path: Vec<V3>,
    at: Vec<f32>,
    n1: Vec<V3>,
    n2: Vec<V3>,
    anchors: Vec<f32>,
    lines: BTreeMap<usize, Hung>,
    target: V3,
    back: V3,
    eye: V3,
    forward: V3,
    right: V3,
    up: V3,
    glow: f32,
    sparks: Vec<Spot>,
    star: (f32, f32),
    last_t: Option<f32>,
    sung: usize,
    seed: u32,
}

struct Seen {
    x: f32,
    y: f32,
    z: f32,
    k: f32,
}

impl Spark {
    fn plan(&mut self, f: &Frame) {
        for i in 0..f.lines.len() {
            let line = Line::of(f.lines, i);
            let Some(last) = line.words.last() else {
                continue;
            };
            let sung_end = last.t1;
            self.seq.push(Seq { line, sung_end });
        }
        let mut r = Rng::new(hash(&format!("{}|{}", f.title, f.artist)));
        r.unit();
        let rv = |r: &mut Rng, k: f32| {
            [
                (r.unit() - 0.5) * 2.0 * k,
                (r.unit() - 0.5) * 1.2 * k,
                (r.unit() - 0.5) * 2.0 * k,
            ]
        };
        // Anchors: each line a step on from the last, turning a little.
        let mut dir = norm([0.2, 0.05, 1.0]);
        let mut here = [0.0; 3];
        let mut anchors = vec![here];
        for _ in 1..self.seq.len().max(1) {
            let yaw = (r.unit() - 0.5) * 2.2;
            let pitch = (r.unit() - 0.5) * 0.5;
            dir = norm([
                dir[0] * yaw.cos() - dir[2] * yaw.sin(),
                dir[1] * 0.4 + pitch,
                dir[0] * yaw.sin() + dir[2] * yaw.cos(),
            ]);
            here = add(here, mul(dir, 5.0 + r.unit() * 2.5));
            anchors.push(here);
        }
        let d0 = if anchors.len() > 1 {
            norm(sub(anchors[1], anchors[0]))
        } else {
            [0.0, 0.0, 1.0]
        };
        // Control points: a long lead-in, then per line the anchor, a small
        // curl after it and a loose bend to the next.
        let mut control: Vec<(V3, Option<usize>)> = Vec::new();
        for (back, wob) in [(16.0, 3.0), (9.0, 2.0), (3.5, 1.2)] {
            let w = rv(&mut r, wob);
            control.push((add(anchors[0], add(mul(d0, -back), w)), None));
        }
        for (i, &a) in anchors.iter().enumerate() {
            let next = anchors.get(i + 1).copied().unwrap_or(add(a, mul(d0, 6.0)));
            let d = norm(sub(next, a));
            let side = norm(cross(d, [0.0, 1.0, 0.0]));
            control.push((a, Some(i)));
            let s = (r.unit() - 0.5) * 0.7;
            let drop = -0.25 - r.unit() * 0.25;
            control.push((
                add(a, add(mul(d, 0.55), add(mul(side, s), [0.0, drop, 0.0]))),
                None,
            ));
            let w = rv(&mut r, 1.8);
            control.push((add(lerp3(a, next, 0.5), w), None));
        }
        let end = control[control.len() - 1].0;
        control.push((add(end, mul(d0, 8.0)), None));
        // Catmull-Rom through them, sampled evenly.
        self.anchors = vec![0.0; anchors.len()];
        let mut total = 0.0;
        for k in 0..control.len() - 1 {
            let p0 = control[k.saturating_sub(1)].0;
            let (p1, tag) = control[k];
            let p2 = control[k + 1].0;
            let p3 = control[(k + 2).min(control.len() - 1)].0;
            let n = (len(sub(p2, p1)) * PER).ceil().max(2.0) as usize;
            if let Some(i) = tag {
                self.anchors[i] = total;
            }
            for j in 0..n {
                let u = j as f32 / n as f32;
                let (u2, u3) = (u * u, u * u * u);
                let p: V3 = std::array::from_fn(|c| {
                    0.5 * (2.0 * p1[c]
                        + (-p0[c] + p2[c]) * u
                        + (2.0 * p0[c] - 5.0 * p1[c] + 4.0 * p2[c] - p3[c]) * u2
                        + (-p0[c] + 3.0 * p1[c] - 3.0 * p2[c] + p3[c]) * u3)
                });
                if let Some(last) = self.path.last() {
                    total += len(sub(p, *last));
                }
                self.path.push(p);
                self.at.push(total);
            }
        }
        for i in 0..self.path.len() {
            let tg = norm(sub(
                self.path[(i + 1).min(self.path.len() - 1)],
                self.path[i.saturating_sub(1)],
            ));
            let mut n1 = cross(tg, [0.0, 1.0, 0.0]);
            if len(n1) < 0.1 {
                n1 = cross(tg, [1.0, 0.0, 0.0]);
            }
            let n1 = norm(n1);
            self.n1.push(n1);
            self.n2.push(cross(tg, n1));
        }
    }

    fn index(&self, s: f32) -> usize {
        self.at
            .partition_point(|&v| v < s)
            .min(self.at.len().saturating_sub(1))
    }

    fn point(&self, s: f32) -> V3 {
        let i = self.index(s).max(1);
        let (a, b) = (self.at[i - 1], self.at[i]);
        let k = if b > a {
            clamp01((s - a) / (b - a))
        } else {
            0.0
        };
        lerp3(self.path[i - 1], self.path[i], k)
    }

    fn line_at(&self, t: f32) -> Option<usize> {
        self.seq
            .partition_point(|s| s.line.start <= t)
            .checked_sub(1)
    }

    /// When the spark leaves line `j` for the next one.
    fn leave_at(&self, j: usize) -> f32 {
        let Some(next) = self.seq.get(j + 1) else {
            return f32::INFINITY;
        };
        let travel = (next.line.start - self.seq[j].sung_end + 0.35).clamp(0.45, 1.1);
        (self.seq[j].line.start + 0.3).max(next.line.start - travel)
    }

    /// Where the spark is on the thread.
    fn spark_at(&self, t: f32) -> f32 {
        if self.seq.is_empty() {
            return 0.0;
        }
        let Some(j) = self.line_at(t) else {
            let k = 1.0 - (self.seq[0].line.start - t) / 2.4;
            return self.anchors[0] - 12.0 * (1.0 - ease_in_out(k));
        };
        let leave = self.leave_at(j);
        let start = self.seq[j].line.start;
        if t < leave {
            let span = (leave.min(self.seq[j].sung_end + 1.0) - start).max(0.5);
            return self.anchors[j] + LINGER * ease((t - start) / span);
        }
        let from = self.anchors[j] + LINGER;
        let to = self.seq[j + 1].line.start;
        from + (self.anchors[j + 1] - from) * ease_in_out((t - leave) / (to - leave).max(0.01))
    }

    /// The view: a little behind and above the spark, catching up.
    fn aim(&mut self, head: V3, tangent: V3, dt: f32, snap: bool, t: f32) {
        let k = if snap { 1.0 } else { 1.0 - (-dt * 3.4).exp() };
        let kb = if snap { 1.0 } else { 1.0 - (-dt * 0.9).exp() };
        self.target = lerp3(self.target, head, k);
        self.back = norm(lerp3(self.back, mul(tangent, -1.0), kb));
        let side = norm(cross(self.back, [0.0, 1.0, 0.0]));
        let off = norm(add(
            add(self.back, mul(side, 0.55 * (t * 0.11).sin())),
            [0.0, 0.32, 0.0],
        ));
        self.eye = add(self.target, mul(off, D));
        self.forward = norm(sub(self.target, self.eye));
        self.right = norm(cross(self.forward, [0.0, 1.0, 0.0]));
        self.up = cross(self.right, self.forward);
    }

    fn project(&self, f: &Frame, p: V3) -> Option<Seen> {
        let d = sub(p, self.eye);
        let z = dot(d, self.forward);
        if z < 0.12 {
            return None;
        }
        let k = f.size.1 * 1.05 / z;
        Some(Seen {
            x: f.area.cx() + dot(d, self.right) * k,
            y: f.area.cy() - dot(d, self.up) * k,
            z,
            k: D / z,
        })
    }

    /// Split where the spark sits: near the middle, after a comma if close.
    fn split(words: &[&str]) -> usize {
        if words.len() < 2 {
            return words.len();
        }
        let total: usize = words.iter().map(|w| w.chars().count() + 1).sum();
        let (mut best, mut score, mut run) = (1, f32::MAX, 0);
        for k in 1..words.len() {
            run += words[k - 1].chars().count() + 1;
            let comma = words[k - 1].ends_with([',', ';', ':']);
            let s = (run as f32 - total as f32 / 2.0).abs()
                - if comma { total as f32 * 0.18 } else { 0.0 };
            if s < score {
                score = s;
                best = k;
            }
        }
        best
    }

    fn hang(&self, kit: &mut Kit, f: &Frame, j: usize) -> Result<Hung> {
        let line = &self.seq[j].line;
        let colors = Colors::of(f.look);
        let ink = mix([255, 250, 240], colors.main, 0.3);
        let mut px = f.look.size;
        let mut rand = Rng::new(hash(&line.text).wrapping_add(j as u32));
        rand.unit();
        let texts: Vec<&str> = line.words.iter().map(|w| w.text.as_str()).collect();
        let cut = Self::split(&texts);
        // A few longer words in italics, never two in a row.
        let mut prev = false;
        let italic: Vec<bool> = texts
            .iter()
            .map(|w| {
                let yes = !prev
                    && w.chars().filter(|c| c.is_alphanumeric()).count() >= 5
                    && rand.unit() < 0.42;
                prev = yes;
                yes
            })
            .collect();
        let chars: usize = texts.iter().map(|w| w.chars().count() + 1).sum();
        // Long lines get smaller type, so they stay on the screen.
        let room = f.area.w * 1.05;
        let guess = chars as f32 * px * 0.55 + px * 1.7;
        if guess > room {
            px *= room / guess;
        }
        let shadow = [(1.0, 3.0, col(BLACK, 0.5))];
        let mut tries = 0;
        loop {
            let mut words = Vec::new();
            let (mut x, mut gx, mut h) = (0.0, 0.0, px * 1.3);
            for (k, w) in texts.iter().enumerate() {
                let thin = Type::new(px, 400.0).family(Family::Serif).italic(italic[k]);
                let thin_t = kit.text(w, thin)?;
                let bold_t = kit.text(
                    w,
                    Type::new(px, 700.0).family(Family::Serif).italic(italic[k]),
                )?;
                x += px * 0.13;
                if k == cut {
                    gx = x + px * 0.85;
                    x += px * 1.7;
                }
                h = h.max(thin_t.h);
                words.push(Word {
                    thin: kit.lit(&thin_t, col(WHITE, 0.58), &shadow)?,
                    bold: kit.lit(
                        &bold_t,
                        col(WHITE, 1.0),
                        &[(0.0, 22.0, col(ink, 0.45)), (1.0, 3.0, col(BLACK, 0.5))],
                    )?,
                    x,
                    // As wide as its bold self, so nothing moves when it turns bold.
                    w: bold_t.w,
                    thin_w: thin_t.w,
                });
                x += bold_t.w + px * 0.13;
            }
            if cut >= texts.len() {
                gx = x + px * 0.85;
            }
            // The star sits mid-screen: neither side of it may run off.
            let full = if cut >= texts.len() { x + px * 1.7 } else { x };
            let (reach, room) = (gx.max(full - gx), f.size.0 * 0.46);
            if reach > room && tries < 3 {
                px *= room / reach * 0.98;
                tries += 1;
                continue;
            }
            // Right-to-left lines read from the right.
            if texts.first().is_some_and(|w| rtl(w)) {
                for w in &mut words {
                    w.x = full - w.x - w.w;
                }
                gx = full - gx;
            }
            return Ok(Hung {
                words,
                cut,
                gx,
                gy: h * 0.62,
                h,
            });
        }
    }

    fn flare(&mut self, t: f32, strong: bool) {
        self.glow = (self.glow + if strong { 0.9 } else { 0.5 }).min(1.25);
        let mut r = Rng::new(self.seed.wrapping_mul(2_654_435_761));
        r.unit();
        self.seed = self.seed.wrapping_add(1);
        for _ in 0..if strong { 10 } else { 4 } {
            let a = r.unit() * std::f32::consts::TAU;
            let v = 16.0 + r.unit() * 55.0;
            self.sparks.push(Spot {
                x: self.star.0,
                y: self.star.1,
                vx: a.cos() * v,
                vy: a.sin() * v - 8.0,
                born: t,
                life: 0.7 + r.unit() * 0.6,
            });
        }
        if self.sparks.len() > 80 {
            let extra = self.sparks.len() - 80;
            self.sparks.drain(..extra);
        }
    }

    /// Three strands braided round one line, meeting in the spark.
    fn thread(&self, c: &Canvas, f: &Frame, head: f32) {
        let colors = Colors::of(f.look);
        let warm = [255, 250, 240];
        let ink = mix(warm, colors.main, 0.3);
        let strands = [
            ink,
            mix(warm, colors.second, 0.45),
            mix(WHITE, colors.main, 0.1),
        ];
        let i1 = self.index(head);
        let i0 = self.index(head - TRAIL);
        let under = 0.16;
        let fade = |i: usize| (1.0 - (head - self.at[i]) / TRAIL).max(0.0).powf(1.4);
        let strand = |i: usize, k: usize| {
            let rad = (0.095 + 0.035 * (self.at[i] * 0.55 + k as f32 * 2.0).sin())
                * ((head - self.at[i]) / 1.4).min(1.0);
            let a = self.at[i] * 1.6 + k as f32 * 2.094 + f.t * 1.5;
            let o = add(mul(self.n1[i], a.cos()), mul(self.n2[i], a.sin()));
            (
                add(self.path[i], mul(o, rad)),
                dot(o, norm(sub(self.eye, self.path[i]))),
            )
        };
        let tip = self.point(head);
        // Short runs, so each can have its own brightness and width.
        let walk = |point: &dyn Fn(usize) -> (V3, f32), paint: &mut Paint| {
            let mut run: Vec<(f32, f32)> = Vec::with_capacity(8);
            let mut i = i0;
            while i <= i1 {
                let (p, face) = point(i);
                match self.project(f, p) {
                    Some(q)
                        if q.x > -f.size.0
                            && q.x < 2.0 * f.size.0
                            && q.y > -f.size.1
                            && q.y < 2.0 * f.size.1 =>
                    {
                        run.push((q.x, q.y));
                        if run.len() >= 5 || i == i1 {
                            if run.len() > 1 {
                                paint(&run, fade(i), (2.5 * q.k).clamp(1.4, 15.0), face);
                            }
                            run.clear();
                            run.push((q.x, q.y));
                        }
                    }
                    _ => run.clear(),
                }
                if i == i1 {
                    break;
                }
                i = (i + 2).min(i1);
            }
        };
        walk(
            &|i| (if i == i1 { tip } else { self.path[i] }, 0.0),
            &mut |run, a, w, _| c.polyline(run, w * 7.0, col(ink, a * 0.06)),
        );
        for (k, color) in strands.iter().enumerate() {
            walk(
                &|i| if i == i1 { (tip, 1.0) } else { strand(i, k) },
                &mut |run, a, w, face| {
                    let toward = 0.5 + 0.5 * face;
                    let lit = a * (0.42 + 0.58 * toward);
                    c.polyline(run, w * 2.4, col(BLACK, a * under));
                    c.polyline(run, w * 3.4, col(*color, lit * 0.14));
                    c.polyline(run, w * (0.75 + 0.35 * toward), col(*color, lit));
                },
            );
        }
        // The way ahead, barely there.
        let j1 = self.index((head + 5.0).min(self.at[self.at.len() - 1]));
        let ahead: Vec<_> = (i1..=j1)
            .step_by(3)
            .filter_map(|i| self.project(f, self.path[i]).map(|q| (q.x, q.y)))
            .collect();
        c.polyline(&ahead, 0.9, col(ink, 0.1));
    }

    fn dust(&self, c: &Canvas, f: &Frame, ink: Rgb) {
        let span = [18.0, 10.0, 18.0];
        for i in 0..160u32 {
            let mut r = Rng::new(i * 7919 + 3);
            r.unit();
            let o = [
                r.unit() * 18.0 - 9.0,
                r.unit() * 10.0 - 5.0,
                r.unit() * 18.0 - 9.0,
            ];
            let (ph, sp) = (r.unit() * std::f32::consts::TAU, 0.5 + r.unit());
            let p: V3 = std::array::from_fn(|a| {
                let s: f32 = span[a];
                self.target[a] + (o[a] - self.target[a] + s * 0.5).rem_euclid(s) - s / 2.0
            });
            let Some(q) = self.project(f, p) else {
                continue;
            };
            if q.z > 14.0 {
                continue;
            }
            let a = (0.2 + 0.25 * (f.t * sp * 1.6 + ph).sin())
                * (q.k * 1.2).min(1.0)
                * (1.0 - q.z / 14.0);
            if a > 0.01 {
                let size = (0.5 + 0.7 * q.k).min(2.6);
                c.ellipse((q.x, q.y), size, size, col(ink, a));
            }
        }
    }

    fn star(&mut self, c: &Canvas, f: &Frame, ink: Rgb, head: f32) {
        let Some(q) = self.project(f, self.point(head)) else {
            return;
        };
        self.star = (q.x, q.y);
        self.glow += (0.32 - self.glow) * (f.dt * 2.6).min(1.0);
        let e = self.glow.min(1.25);
        let sc = q.k.clamp(0.6, 1.6);
        let at = (q.x, q.y);
        let halo = (22.0 + 46.0 * e) * sc;
        c.radial(
            at,
            halo,
            halo,
            &[
                (0.0, col(ink, (0.38 * e + 0.1).min(1.0))),
                (0.4, col(ink, 0.12 * e)),
                (1.0, col(ink, 0.0)),
            ],
        );
        for (length, width, angle) in [
            (18.0 + 30.0 * e, 1.3, 90.0f32),
            (22.0 + 40.0 * e, 1.3, 0.0),
            (7.0 + 9.0 * e, 1.0, 45.0),
            (7.0 + 9.0 * e, 1.0, -45.0),
        ] {
            let (s, co) = angle.to_radians().sin_cos();
            // A ray that fades towards its ends.
            for (part, a) in [(1.0, 0.3), (0.62, 0.45), (0.3, 0.9)] {
                let (dx, dy) = (co * length * sc * part, s * length * sc * part);
                c.line(
                    (q.x - dx, q.y - dy),
                    (q.x + dx, q.y + dy),
                    width,
                    col(WHITE, a * 0.6),
                );
            }
        }
        let core = (4.0 + 3.0 * e) * sc;
        c.radial(
            at,
            core,
            core,
            &[
                (0.0, col(WHITE, 1.0)),
                (0.5, col(WHITE, 0.8)),
                (1.0, col(ink, 0.0)),
            ],
        );
    }
}

impl Scene for Spark {
    fn prepare(&mut self, kit: &mut Kit, f: &Frame) -> Result<()> {
        if self.seq.is_empty() {
            self.plan(f);
        }
        let j = self.line_at(f.t + 0.7).unwrap_or(0);
        let lo = j.saturating_sub(1);
        self.lines.retain(|k, _| (lo..=j).contains(k));
        for k in lo..=j {
            if k < self.seq.len() && !self.lines.contains_key(&k) {
                let hung = self.hang(kit, f, k)?;
                self.lines.insert(k, hung);
            }
        }
        Ok(())
    }

    fn paint(&mut self, c: &Canvas, f: &Frame) -> Result<Option<f32>> {
        if self.seq.is_empty() {
            return Ok(None);
        }
        let t = f.t;
        let jump = self
            .last_t
            .is_none_or(|last| (t - last).abs() > 2.5 || t < last - 0.3);
        self.last_t = Some(t);
        let head = self.spark_at(t);
        let tip = self.point(head);
        let tangent = norm(sub(self.point(head + 0.4), self.point(head - 0.4)));
        if jump {
            self.sparks.clear();
            self.target = tip;
            self.back = mul(tangent, -1.0);
            self.glow = 0.32;
        }
        self.aim(tip, tangent, f.dt, jump || f.reduced, t);
        // Every sung word flares the spark.
        let sung: usize = self.line_at(t).map_or(0, |j| {
            j * 1000 + self.seq[j].line.sung(t).map_or(0, |k| k + 1)
        });
        if sung != self.sung && !jump && !f.reduced && !sung.is_multiple_of(1000) {
            self.flare(t, sung % 1000 == 1);
        }
        self.sung = sung;
        if f.playing && f.pulse > 0.3 {
            self.glow = (self.glow + 0.35 * f.pulse * (f.dt * 8.0).min(1.0)).min(1.25);
        }
        let colors = Colors::of(f.look);
        let ink = mix([255, 250, 240], colors.main, 0.3);
        // A soft dark patch under the line being sung.
        if let Some(j) = self.line_at(t + 0.2)
            && let Some(q) = self.project(f, self.point(self.anchors[j]))
        {
            c.radial(
                (q.x, q.y),
                f.area.w * 0.38,
                f.area.h * 0.34,
                &[
                    (0.0, col([4, 3, 8], 0.4)),
                    (0.55, col([4, 3, 8], 0.2)),
                    (1.0, col([4, 3, 8], 0.0)),
                ],
            );
        }
        self.dust(c, f, ink);
        self.thread(c, f, head);
        self.sparks.retain(|p| t - p.born < p.life && t >= p.born);
        for p in &mut self.sparks {
            p.x += p.vx * f.dt;
            p.y += p.vy * f.dt;
            p.vx *= 0.97;
            p.vy *= 0.97;
            let a = 0.9 * (1.0 - (t - p.born) / p.life);
            c.ellipse((p.x, p.y), 1.1, 1.1, col(ink, a));
        }
        self.star(c, f, ink, head);
        for (&j, hung) in &self.lines {
            let seq = &self.seq[j];
            let next = self.seq.get(j + 1).map(|s| s.line.start);
            let formed = seq.line.start - 0.22;
            let until = next.map_or(seq.sung_end + 2.5, |n| n + 0.6);
            if t < formed || t >= until {
                continue;
            }
            let Some(q) = self.project(f, self.point(self.anchors[j])) else {
                continue;
            };
            // Faded once the spark moves on.
            let past = self.leave_at(j).min(seq.sung_end + 3.0);
            let alpha = 1.0 - ease((t - past) / 0.6);
            if alpha <= 0.004 {
                continue;
            }
            let s = q.k.clamp(0.25, 2.4);
            let base = place((hung.gx, hung.gy), (q.x, q.y), (s, s), 0.0);
            let px = hung.h / 1.3;
            for (k, w) in hung.words.iter().enumerate() {
                // The halves slide out from the spark.
                let left = k < hung.cut;
                let d = if left { hung.cut - 1 - k } else { k - hung.cut };
                let in_k = if f.reduced {
                    1.0
                } else {
                    ease((t - formed - 0.04 - d as f32 * 0.06) / 0.45)
                };
                if in_k <= 0.0 {
                    continue;
                }
                let slide = (1.0 - in_k) * 0.5 * px * if left { 1.0 } else { -1.0 };
                let on = clamp01((t - seq.line.words[k].t0) / 0.3);
                c.transform(base);
                let thin_x = if left { w.x + w.w - w.thin_w } else { w.x };
                c.sprite(&w.thin, thin_x + slide, 0.0, alpha * in_k * (1.0 - on));
                c.sprite(&w.bold, w.x + slide, 0.0, alpha * in_k * on);
            }
        }
        c.reset();
        Ok(if f.playing { NOW_AGAIN } else { None })
    }
}
