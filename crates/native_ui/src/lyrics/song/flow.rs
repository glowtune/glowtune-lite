//! "Flow": the whole song as a column. The sung line sits at a fixed height
//! and is lit word by word; the others fade and soften with distance.

use std::collections::BTreeMap;

use super::kit::*;
use super::*;

/// Lines this far from the sung one are drawn.
const REACH: usize = 6;

struct Row {
    text: Text,
    ranges: Vec<(u32, u32)>,
    line: Line,
    sharp: Sprite,
    /// Out-of-focus copies, one and two steps away.
    soft: [Sprite; 2],
    glow: Option<Sprite>,
}

#[derive(Default)]
pub(super) struct Flow {
    rows: BTreeMap<usize, Row>,
    /// How far the column still has to glide to the sung line.
    glide: f32,
    last_index: Option<usize>,
}

impl Flow {
    fn size(f: &Frame) -> f32 {
        f.look.size
    }

    fn pad(f: &Frame) -> f32 {
        Self::size(f) * 0.3
    }

    fn height(&self, f: &Frame, i: usize) -> f32 {
        let one = (Self::size(f) * 1.18).round();
        self.rows.get(&i).map_or(one, |r| r.text.h) + 2.0 * Self::pad(f)
    }

    /// Column y of the middle of line `i`, measured from line `from`'s top.
    fn middle(&self, f: &Frame, from: usize, i: usize) -> f32 {
        let mut y = 0.0;
        if i >= from {
            for k in from..i {
                y += self.height(f, k);
            }
        } else {
            for k in i..from {
                y -= self.height(f, k);
            }
        }
        y + self.height(f, i) / 2.0
    }
}

impl Scene for Flow {
    fn prepare(&mut self, kit: &mut Kit, f: &Frame) -> Result<()> {
        let at = f.index().unwrap_or(0);
        let lo = at.saturating_sub(REACH);
        let hi = (at + REACH + 1).min(f.lines.len());
        self.rows.retain(|i, _| (lo..hi).contains(i));
        let colors = Colors::of(f.look);
        let px = Self::size(f);
        let ty = Type::new(px, 760.0).stretch(90.0).tracking(-0.012);
        for i in lo..hi {
            let line = Line::of(f.lines, i);
            let (joined, ranges) = line.joined();
            let shown = if joined.is_empty() { "♪" } else { &joined };
            let active = i == at && f.index().is_some();
            if let Some(row) = self.rows.get_mut(&i) {
                if active && row.glow.is_none() {
                    row.glow = Some(kit.glow(&row.text, &[(0.0, 34.0, col(colors.main, 0.55))])?);
                }
                if !active {
                    row.glow = None;
                }
                continue;
            }
            let text = kit.wrap(shown, ty, f.area.w * 0.96, false)?;
            let sharp = kit.sharp(&text, col(WHITE, 1.0))?;
            let soft = [
                kit.soft(&text, WHITE, 1.0, 1.4)?,
                kit.soft(&text, WHITE, 1.0, 3.6)?,
            ];
            let glow = active
                .then(|| kit.glow(&text, &[(0.0, 34.0, col(colors.main, 0.55))]))
                .transpose()?;
            self.rows.insert(
                i,
                Row {
                    text,
                    ranges,
                    line,
                    sharp,
                    soft,
                    glow,
                },
            );
        }
        Ok(())
    }

    fn paint(&mut self, c: &Canvas, f: &Frame) -> Result<Option<f32>> {
        let Some(&first) = self.rows.keys().next() else {
            return Ok(None);
        };
        let index = f.index();
        let at = index.unwrap_or(0);
        // A new line: the column keeps its place and glides up to it.
        if let Some(was) = self.last_index.replace(at)
            && was != at
            && self.rows.contains_key(&was)
            && !f.reduced
        {
            self.glide += self.middle(f, first, at) - self.middle(f, first, was);
        }
        self.glide *= (-f.dt * 7.0).exp();
        if self.glide.abs() < 0.3 || f.reduced {
            self.glide = 0.0;
        }
        let middle = self.middle(f, first, at);

        let x = f.area.x + f.area.w * 0.02;
        let anchor = f.area.y + f.area.h * 0.42;
        let mut busy = self.glide != 0.0;
        for (&i, row) in &self.rows {
            let y = anchor + self.middle(f, first, i) - middle + self.glide - row.text.h / 2.0;
            let d = i as isize - at as isize;
            let active = index.is_some() && d == 0;
            // The column fades out at the top and bottom.
            let at_y = (y + row.text.h / 2.0 - f.area.y) / f.area.h;
            let edge = clamp01(at_y / 0.16 + 0.35) * clamp01((1.0 - at_y) / 0.28 + 0.15);
            if edge <= 0.0 {
                continue;
            }
            if !active {
                let far = d.unsigned_abs().max(1);
                let dim = (0.52 - far as f32 * 0.07).max(0.16) * edge;
                match far {
                    1 => c.sprite(&row.soft[0], x, y, dim),
                    2 => c.sprite(&row.soft[0], x, y, dim * 0.9),
                    _ => c.sprite(&row.soft[1], x, y, dim),
                }
                continue;
            }
            if let Some(glow) = &row.glow {
                c.sprite(glow, x, y, edge * ease((f.t - row.line.start) / 0.4));
            }
            if row.line.words.is_empty() {
                c.sprite(&row.sharp, x, y, edge * 0.7);
                continue;
            }
            for (w, &(start, len)) in row.line.words.iter().zip(&row.ranges) {
                let k = clamp01((f.t - w.t0) / (w.t1 - w.t0).max(0.08));
                let lift = (1.0 - ease((f.t - w.t0) / (w.t1 - w.t0 + 0.38))) * f.look.size * 0.06;
                busy |= f.t < w.t1 + 0.38 && f.t >= w.t0;
                for r in row.text.rects(start, len) {
                    let (mut l, mut rr) = (r.left, r.right);
                    // The first and last words keep the letters' overhang.
                    if start == 0 {
                        l -= f.look.size * 0.1;
                    }
                    rr += f.look.size * 0.06;
                    let edge_x = l + (rr - l) * k;
                    let part = |a: f32, b: f32| D2D_RECT_F {
                        left: a,
                        top: r.top,
                        right: b,
                        bottom: r.bottom,
                    };
                    if k > 0.0 {
                        c.sprite_clip(&row.sharp, x, y + lift, edge, Some(part(l, edge_x)));
                    }
                    if k < 1.0 {
                        c.sprite_clip(&row.sharp, x, y + lift, edge * 0.32, Some(part(edge_x, rr)));
                    }
                }
            }
        }
        if busy && f.playing {
            return Ok(NOW_AGAIN);
        }
        let line = Line::of(f.lines, at);
        let word = index.and_then(|_| line.next_word_in(f.t));
        Ok(Some(
            word.map_or(f.next_line_in(), |w| w.min(f.next_line_in())),
        ))
    }
}
