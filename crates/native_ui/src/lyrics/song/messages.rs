//! "Messages": the song texts you. Each line arrives as a chat bubble that
//! starts as typing dots, opens to the line and pops its words in as they're
//! sung; sides take turns. The first line after a break comes as a shared
//! place: a little night map whose route draws itself.

use super::kit::*;
use super::*;

/// The typing dots show this long before a line.
const AHEAD: f32 = 0.55;
/// Messages kept (older ones have faded out at the top).
const KEEP: usize = 7;

struct Word {
    t0: f32,
    sprite: Sprite,
    at: (f32, f32),
    mid: (f32, f32),
}

struct Map {
    streets_x: Vec<(f32, bool)>,
    streets_y: Vec<(f32, bool)>,
    blocks: Vec<(D2D_RECT_F, bool)>,
    river: (f32, f32, f32, f32),
    route: Vec<(f32, f32)>,
    w: f32,
    h: f32,
}

struct Message {
    mine: bool,
    start: f32,
    sung_to: f32,
    words: Vec<Word>,
    /// The opened bubble (or card) size.
    w: f32,
    h: f32,
    map: Option<Map>,
    /// "title · artist" under a map.
    sub: Option<Sprite>,
    born: f32,
}

#[derive(Default)]
pub(super) struct Messages {
    list: Vec<Message>,
    upto: Option<usize>,
    stamp: Option<(Sprite, f32)>,
    /// The "Arriving in m:ss" picture and the second it shows.
    eta: Option<(u32, Sprite, f32)>,
}

/// Which lines come from "you", and which come as places.
fn plan(f: &Frame, i: usize) -> (bool, bool) {
    let mut k = 0usize;
    let mut last_place = -1e9;
    for (j, line) in f.lines.iter().enumerate().take(i + 1) {
        if line.text.trim().is_empty() {
            continue;
        }
        let prev = j.checked_sub(1).and_then(|p| f.lines.get(p));
        let after_break =
            prev.is_some_and(|p| p.text.trim().is_empty() || line.time_ms - p.time_ms > 9000.0);
        let place = k > 0 && after_break && line.time_ms - last_place >= 20_000.0;
        if place {
            last_place = line.time_ms;
        }
        if j == i {
            return (k % 2 == 1, place);
        }
        k += 1;
    }
    (false, false)
}

fn map(seed: u32, w: f32, h: f32) -> Map {
    let mut r = Rng::new(seed.wrapping_mul(2_654_435_761) ^ 13);
    r.unit();
    let mut streets = |span: f32, lo: f32, hi: f32| {
        let mut out = Vec::new();
        let mut v = -r.unit() * lo;
        while v < span + hi {
            out.push((v, false));
            v += lo + r.unit() * (hi - lo);
        }
        let mut k = 2 + r.below(2);
        while k < out.len() {
            out[k].1 = true;
            k += 3 + r.below(2);
        }
        out
    };
    let xs = streets(w, 38.0, 62.0);
    let ys = streets(h, 30.0, 46.0);
    let mut blocks = Vec::new();
    for (i, x) in xs.windows(2).enumerate() {
        for (j, y) in ys.windows(2).enumerate() {
            let b = D2D_RECT_F {
                left: (x[0].0 + 3.5).max(0.0),
                top: (y[0].0 + 3.5).max(0.0),
                right: (x[1].0 - 3.5).min(w),
                bottom: (y[1].0 - 3.5).min(h),
            };
            if b.right - b.left < 8.0 || b.bottom - b.top < 8.0 {
                continue;
            }
            let mut rr = Rng::new((i as u32 + 1) * 131 + (j as u32 + 1) * 7 + seed * 31);
            rr.unit();
            blocks.push((b, rr.unit() < 0.09));
        }
    }
    let river = (
        h * (0.18 + r.unit() * 0.64),
        8.0 + r.unit() * 10.0,
        16.0 + r.unit() * 8.0,
        r.unit() * 6.0,
    );
    // The route: along the streets, every turn a real turn.
    let inside = |v: &[(f32, bool)], lo: f32, hi: f32| {
        (0..v.len())
            .filter(|&i| v[i].0 > lo && v[i].0 < hi)
            .collect::<Vec<_>>()
    };
    let cx = inside(&xs, w * 0.08, w * 0.9);
    let cy = inside(&ys, h * 0.18, h * 0.85);
    let mut route = Vec::new();
    if let (Some(&first), false) = (cx.first(), cy.is_empty()) {
        let mut ix = first;
        let mut iy = cy[r.below(cy.len())];
        route.push((xs[ix].0, ys[iy].0));
        for k in 0..5 {
            if k % 2 == 0 {
                ix = (ix + 2 + r.below(2)).min(*cx.last().unwrap_or(&ix));
            } else {
                let opts: Vec<_> = cy
                    .iter()
                    .copied()
                    .filter(|&j| (1..=2).contains(&j.abs_diff(iy)))
                    .collect();
                if !opts.is_empty() {
                    iy = opts[r.below(opts.len())];
                }
            }
            route.push((xs[ix].0, ys[iy].0));
        }
    }
    Map {
        streets_x: xs,
        streets_y: ys,
        blocks,
        river,
        route,
        w,
        h,
    }
}

/// The route up to `k` of its length, and where that is.
fn along(route: &[(f32, f32)], k: f32) -> (Vec<(f32, f32)>, (f32, f32)) {
    let lens: Vec<f32> = route
        .windows(2)
        .map(|p| (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1))
        .collect();
    let mut left = clamp01(k) * lens.iter().sum::<f32>();
    let mut out = vec![route[0]];
    for (i, len) in lens.iter().enumerate() {
        if left <= *len || i + 1 == lens.len() {
            let part = if *len > 0.0 {
                (left / len).min(1.0)
            } else {
                1.0
            };
            let head = (
                lerp(route[i].0, route[i + 1].0, part),
                lerp(route[i].1, route[i + 1].1, part),
            );
            out.push(head);
            return (out, head);
        }
        left -= len;
        out.push(route[i + 1]);
    }
    (out, route[0])
}

fn draw_map(c: &Canvas, f: &Frame, m: &Map, (x, y): (f32, f32), k: f32, pulse: f32) {
    let colors = Colors::of(f.look);
    let land = mix([28, 29, 33], colors.deep, 0.15);
    let park = mix([38, 66, 50], colors.second, 0.12);
    let water = mix([30, 52, 78], colors.main, 0.1);
    let shade = |d: u8| land.map(|v| v.saturating_add(d));
    let at = |p: (f32, f32)| (x + p.0, y + p.1);
    let area = D2D_RECT_F {
        left: x,
        top: y,
        right: x + m.w,
        bottom: y + m.h,
    };
    c.push_clip(area);
    c.rect(area, col(land, 1.0));
    for (b, is_park) in &m.blocks {
        let r = D2D_RECT_F {
            left: x + b.left,
            top: y + b.top,
            right: x + b.right,
            bottom: y + b.bottom,
        };
        c.round_rect(r, 3.0, col(if *is_park { park } else { shade(10) }, 1.0));
    }
    let (ry, amp, width, phase) = m.river;
    let river: Vec<_> = (0..=24)
        .map(|i| {
            let px = m.w * i as f32 / 24.0;
            let py = ry + (px / 110.0 + phase).sin() * amp + (px / m.w - 0.5) * 30.0;
            at((px, py))
        })
        .collect();
    c.polyline(&river, width, col(water, 1.0));
    for pass in [false, true] {
        let (color, thick) = if pass {
            (shade(58), 5.0)
        } else {
            (shade(34), 2.6)
        };
        for &(v, main) in &m.streets_x {
            if main == pass {
                c.line(at((v, -5.0)), at((v, m.h + 5.0)), thick, col(color, 1.0));
            }
        }
        for &(v, main) in &m.streets_y {
            if main == pass {
                c.line(at((-5.0, v)), at((m.w + 5.0, v)), thick, col(color, 1.0));
            }
        }
    }
    if m.route.len() > 1 {
        let route = colors.main;
        let whole: Vec<_> = m.route.iter().map(|&p| at(p)).collect();
        c.polyline(&whole, 7.5, col(mix(BLACK, route, 0.45), 0.95));
        c.polyline(&whole, 4.5, col(route, 0.6));
        let (part, head) = along(&m.route, k);
        let part: Vec<_> = part.into_iter().map(at).collect();
        c.polyline(&part, 8.0, col(mix(BLACK, route, 0.55), 1.0));
        c.polyline(&part, 5.0, col(route, 1.0));
        c.ellipse(whole[0], 5.5, 5.5, col(shade(0), 1.0));
        c.ellipse(whole[0], 3.5, 3.5, col(WHITE, 1.0));
        // The end: a marker on a short stem with a note inside.
        let (ex, ey) = whole[whole.len() - 1];
        let top = ey - 20.0;
        c.ellipse((ex, ey + 1.0), 5.0, 2.0, col(BLACK, 0.35));
        c.line((ex, ey), (ex, top + 12.0), 2.2, col(WHITE, 1.0));
        c.ellipse((ex, top), 14.0, 14.0, col(WHITE, 1.0));
        c.ellipse((ex, top), 12.0, 12.0, col(mix(BLACK, route, 0.85), 1.0));
        c.ellipse((ex - 2.5, top + 4.0), 3.2, 2.5, col(WHITE, 1.0));
        c.line(
            (ex + 1.2, top - 5.0),
            (ex + 1.2, top + 4.0),
            1.8,
            col(WHITE, 1.0),
        );
        c.polyline(
            &[
                (ex + 1.2, top - 5.5),
                (ex + 5.0, top - 2.5),
                (ex + 4.8, top),
            ],
            1.8,
            col(WHITE, 1.0),
        );
        // You: a white-rimmed dot with a soft halo.
        let head = at(head);
        let halo = 14.0 + 4.0 * pulse;
        c.ellipse(head, halo, halo, col(route, 0.18 + 0.1 * pulse));
        c.ellipse(head, 8.0, 8.0, col(WHITE, 1.0));
        c.ellipse(head, 5.5, 5.5, col(route, 1.0));
    }
    c.pop_clip();
}

fn lay(kit: &mut Kit, f: &Frame, i: usize) -> Result<Option<Message>> {
    let line = Line::of(f.lines, i);
    if line.words.is_empty() {
        return Ok(None);
    }
    let (mine, place_here) = plan(f, i);
    let px = f.look.size;
    let k = px / 23.0;
    let ty = Type::new(px, 520.0).family(Family::Sans);
    let column = (620.0 * k).min(f.area.w);
    let card_w = (400.0 * k).min(column);
    let max = if place_here {
        card_w - 28.0
    } else {
        column * 0.74 - px * 1.44
    };
    let (joined, ranges) = line.joined();
    let text = kit.wrap(&joined, ty, max.max(px * 4.0), false)?;
    let (pad_x, pad_y) = if place_here {
        (14.0, 10.0)
    } else {
        (px * 0.72, px * 0.45)
    };
    let map_h = if place_here { 170.0 * k } else { 0.0 };
    let (w, h) = if place_here {
        (card_w, map_h + text.h + pad_y * 2.0 + px * 0.8)
    } else {
        (text.w + pad_x * 2.0, text.h + pad_y * 2.0)
    };
    let white = col([243, 241, 247], 1.0);
    let mut words = Vec::new();
    for (word, &(start, len)) in line.words.iter().zip(&ranges) {
        let r = text.rect(start, len);
        let t = kit.text(&word.text, ty)?;
        let at = (pad_x + r.left, map_h + pad_y + r.top);
        words.push(Word {
            t0: word.t0,
            sprite: kit.sharp(&t, white)?,
            at,
            mid: (at.0 + t.w / 2.0, at.1 + t.h * 0.7),
        });
    }
    let sub = if place_here {
        let label = format!("{} · {}", f.title, f.artist);
        let t = kit.fit(
            &label,
            Type::new(12.5 * k, 500.0).family(Family::Sans),
            card_w - 150.0 * k,
        )?;
        Some(kit.sharp(&t, col([245, 244, 248], 0.6))?)
    } else {
        None
    };
    let sung_to = line.words.last().map_or(line.end, |w| w.t1);
    Ok(Some(Message {
        mine,
        start: line.start,
        sung_to,
        words,
        w,
        h,
        map: place_here.then(|| map(i as u32 + 1 + f.title.len() as u32 * 7, card_w, map_h)),
        sub,
        born: line.start - AHEAD,
    }))
}

impl Messages {
    fn bubble_size(m: &Message, f: &Frame) -> (f32, f32) {
        let px = f.look.size;
        let dots = (px * 2.6, px * 2.2);
        if m.map.is_some() {
            return (m.w, m.h);
        }
        // The dots bubble grows into the line.
        let k = back((f.t - m.start) / 0.32);
        if f.t < m.start {
            dots
        } else if f.reduced {
            (m.w, m.h)
        } else {
            (lerp(dots.0, m.w, k), lerp(dots.1, m.h, k))
        }
    }
}

impl Scene for Messages {
    fn prepare(&mut self, kit: &mut Kit, f: &Frame) -> Result<()> {
        let next = f.index_at(f.t + AHEAD);
        let back_in_time = next < self.upto;
        let jumped = self.upto.is_some_and(|u| next.is_some_and(|n| n > u + 2));
        if back_in_time || jumped {
            self.list.clear();
            self.upto = None;
        }
        if self.stamp.is_none() && !f.title.is_empty() {
            let px = 12.5 * f.look.size / 23.0;
            let label = format!("{} · {}", f.title, f.artist);
            let t = kit.fit(
                &label,
                Type::new(px, 560.0).family(Family::Sans),
                f.area.w * 0.6,
            )?;
            let s = kit.lit(
                &t,
                col([245, 244, 248], 0.65),
                &[(1.0, 8.0, col(BLACK, 0.5))],
            )?;
            self.stamp = Some((s, t.w));
        }
        if let Some(next) = next {
            let from = self
                .upto
                .map_or_else(|| next.saturating_sub(KEEP - 1), |u| u + 1);
            for i in from..=next {
                if let Some(mut m) = lay(kit, f, i)? {
                    // Already there before we looked: no entrance.
                    if i < next && self.upto.is_none() {
                        m.born = -1e3;
                    }
                    self.list.push(m);
                }
            }
            self.upto = Some(next);
            while self.list.len() > KEEP {
                self.list.remove(0);
            }
        }
        // The map's arrival time, once a second.
        let live = self.list.iter().any(|m| m.map.is_some());
        if let (true, Some(d)) = (live, f.duration) {
            let left = (d - f.t).max(0.0) as u32;
            if self.eta.as_ref().is_none_or(|e| e.0 != left) {
                let px = 12.5 * f.look.size / 23.0;
                let label = format!("Arriving in {}:{:02}", left / 60, left % 60);
                let t = kit.text(&label, Type::new(px, 600.0).family(Family::Sans))?;
                self.eta = Some((left, kit.sharp(&t, col([245, 244, 248], 0.85))?, t.w));
            }
        }
        Ok(())
    }

    fn paint(&mut self, c: &Canvas, f: &Frame) -> Result<Option<f32>> {
        let colors = Colors::of(f.look);
        let px = f.look.size;
        let k = px / 23.0;
        let column = (620.0 * k).min(f.area.w);
        let left = f.area.cx() - column / 2.0;
        let bottom = f.area.y + f.area.h;
        // Fades out at the top.
        let fade_top = f.area.y - f.area.h * 0.35;
        let mine = mix(colors.main, colors.deep, 0.28);
        let mut busy = false;
        let mut y = bottom;
        let mut newer: Option<bool> = None;
        let mut glide = 0.0;
        // New messages push the older ones up smoothly.
        if let Some(m) = self.list.last()
            && !f.reduced
        {
            let age = f.t - m.born;
            if age < 0.42 {
                glide = (1.0 - back(age / 0.42)) * (px * 2.2 + 4.0);
                busy = true;
            }
        }
        y += glide;
        for (n, m) in self.list.iter().enumerate().rev() {
            let (w, h) = Self::bubble_size(m, f);
            let gap = match newer {
                None => 0.0,
                Some(side) if side == m.mine => 4.0,
                Some(_) => 16.0,
            };
            let tail = newer != Some(m.mine);
            newer = Some(m.mine);
            y -= h + gap;
            let seen = clamp01((y + h - fade_top) / (f.area.h * 0.3).max(1.0));
            if seen <= 0.0 {
                break;
            }
            let x = if m.mine { left + column - w } else { left };
            let age = f.t - m.born;
            // Springs up from its corner.
            let pop = if f.reduced { 1.0 } else { back(age / 0.42) };
            busy |= age < 0.45 || (0.0..0.4).contains(&(f.t - m.start));
            let corner = (if m.mine { x + w } else { x }, y + h);
            let s = lerp(0.35, 1.0, pop);
            let alpha = seen * clamp01(age / 0.2 + if f.reduced { 1.0 } else { 0.0 });
            // Each sung word gives its bubble a small bump.
            let bump = m
                .words
                .iter()
                .filter(|w| f.t >= w.t0)
                .map(|w| f.t - w.t0)
                .fold(f32::MAX, f32::min);
            let bump = if bump < 0.3 && !f.reduced {
                busy = true;
                (bump / 0.3 * std::f32::consts::PI).sin()
            } else {
                0.0
            };
            let s = s * (1.0 + 0.035 * bump);
            let base = place(corner, corner, (s, s), 0.0);
            c.transform(base);
            let r = D2D_RECT_F {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            };
            let radius = if m.map.is_some() { 18.0 } else { 22.0 * k };
            let fill = match (&m.map, m.mine) {
                (Some(_), _) => col([36, 35, 41], 0.96 * alpha),
                (None, true) => col(mine, alpha),
                (None, false) => col([44, 43, 50], 0.94 * alpha),
            };
            if bump > 0.0 {
                let e = 1.5 * bump;
                let rim = D2D_RECT_F {
                    left: r.left - e,
                    top: r.top - e,
                    right: r.right + e,
                    bottom: r.bottom + e,
                };
                c.round_rect(rim, radius + e, col(WHITE, 0.5 * bump * alpha));
            }
            c.round_rect(r, radius, fill);
            if tail && m.map.is_none() {
                // The last bubble of a run squares its corner on its side.
                let q = radius.min(h / 2.0);
                let corner = D2D_RECT_F {
                    left: if m.mine { r.right - q } else { r.left },
                    top: r.bottom - q,
                    right: if m.mine { r.right } else { r.left + q },
                    bottom: r.bottom,
                };
                c.round_rect(corner, 7.0 * k, fill);
            }
            if f.t < m.start && m.map.is_none() {
                // Typing dots.
                for d in 0..3 {
                    let phase = ((f.now() - d as f32 * 0.15) / 1.1).rem_euclid(1.0);
                    let up = (1.0 - (phase - 0.3).abs() / 0.3).max(0.0);
                    let cx = x + w / 2.0 + (d as f32 - 1.0) * 13.0 * k;
                    c.ellipse(
                        (cx, y + h / 2.0 - 3.0 * up * k),
                        4.0 * k,
                        4.0 * k,
                        col(WHITE, (0.35 + 0.65 * up) * alpha),
                    );
                }
                busy = true;
                continue;
            }
            if let Some(map) = &m.map {
                let run = (f.t - m.start) / (m.sung_to - m.start + 0.3).max(0.5);
                let breathing = f.t < m.sung_to + 0.6 && n + 1 == self.list.len();
                let pulse = if breathing && !f.reduced {
                    busy = true;
                    0.5 + 0.5 * (f.now() / 0.38).sin()
                } else {
                    0.5
                };
                draw_map(c, f, map, (x, y), run, pulse);
                let foot = y + h - px * 1.05;
                if let Some(sub) = &m.sub {
                    c.sprite(sub, x + 14.0, foot, alpha);
                }
                if let Some((_, eta, ew)) = &self.eta {
                    c.sprite(eta, x + w - ew - 14.0, foot, alpha);
                }
            }
            for word in &m.words {
                let a = f.t - word.t0;
                if a < 0.0 {
                    continue;
                }
                // Words pop in: small, a little too big, then settled.
                let e = if f.reduced { 1.0 } else { back(a / 0.42) };
                busy |= a < 0.45;
                let s = lerp(0.45, 1.0, e);
                let mid = (x + word.mid.0, y + word.mid.1);
                c.transform(place(mid, mid, (s, s), 0.0) * base);
                c.sprite(
                    &word.sprite,
                    x + word.at.0,
                    y + word.at.1,
                    alpha * clamp01(a / 0.12),
                );
            }
        }
        c.reset();
        // The stamp sits above the oldest message.
        if let Some((stamp, w)) = &self.stamp {
            let top = y - px * 1.6;
            let seen = clamp01((top - fade_top) / (f.area.h * 0.3).max(1.0));
            c.sprite(stamp, f.area.cx() - w / 2.0, top, seen);
        }
        if busy && f.playing {
            return Ok(NOW_AGAIN);
        }
        // The next bubble's dots, and the next word of the newest message.
        let mut wait = f
            .lines
            .get(self.upto.map_or(0, |u| u + 1))
            .map_or(60.0, |l| {
                ((l.time_ms / 1000.0) as f32 - AHEAD - f.t).max(0.016)
            });
        if let Some(m) = self.list.last() {
            if f.t < m.start {
                wait = wait.min(m.start - f.t);
            }
            if let Some(w) = m.words.iter().find(|w| w.t0 > f.t) {
                wait = wait.min(w.t0 - f.t);
            }
            // The arrival clock ticks.
            if m.map.is_some() && f.t < m.sung_to {
                wait = wait.min(1.0);
            }
        }
        Ok(Some(wait))
    }
}
