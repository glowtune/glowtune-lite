//! "Depth": the sung line sharp in front; the last few fall back behind it,
//! off to one side, tilted, smaller and out of focus, each in its own cut.

use std::collections::BTreeMap;

use super::kit::*;
use super::*;

const BACK: usize = 3;
/// How long a line takes to move one step back.
const MOVE: f32 = 0.95;

struct Row {
    line: Line,
    text: Text,
    /// Each word's picture and where it sits in the line.
    words: Vec<(Sprite, D2D_RECT_F)>,
    soft: Sprite,
    glow: Sprite,
}

#[derive(Default)]
pub(super) struct Depth {
    rows: BTreeMap<usize, Row>,
}

/// Where a line `age` steps back rests: (x, y) as parts of the box, turn in
/// degrees, scale, opacity.
fn rest(i: usize, age: usize) -> (f32, f32, f32, f32, f32) {
    if age == 0 {
        return (0.0, 0.0, 0.0, 1.0, 1.0);
    }
    let mut r = Rng::new((i as u32).wrapping_mul(4111) + 3);
    let side = if r.unit() < 0.5 { -1.0 } else { 1.0 };
    let up = if i % 2 == 1 { -1.0 } else { 1.0 };
    let a = age as f32;
    let x = side * (5.0 + a * 6.0 + r.unit() * 7.0) / 100.0;
    let y = up * (17.0 + a * 8.0 + r.unit() * 5.0) / 100.0;
    let turn = side * (2.0 + r.unit() * 5.0);
    // The CSS also pushes it away in z: (900 / (900 + 55 age)).
    let depth = 900.0 / (900.0 + 55.0 * a);
    let o = [1.0, 0.34, 0.2, 0.11, 0.0][age.min(4)];
    (x, y, turn, (1.0 - a * 0.13) * depth, o)
}

impl Depth {
    fn cut(i: usize, px: f32) -> (Type, bool) {
        // Four cuts of the same family, so a stack of lines reads as a collage.
        match i % 4 {
            0 => (Type::new(px, 800.0).stretch(75.0), true),
            1 => (Type::new(px, 300.0).italic(true).tracking(-0.02), false),
            2 => (Type::new(px, 680.0).stretch(88.0).tracking(-0.015), false),
            _ => (Type::new(px * 0.8, 440.0).tracking(0.1), false),
        }
    }
}

impl Scene for Depth {
    fn prepare(&mut self, kit: &mut Kit, f: &Frame) -> Result<()> {
        let Some(at) = f.index() else {
            self.rows.clear();
            return Ok(());
        };
        // One extra step: the oldest line fades away rather than vanishing.
        let lo = at.saturating_sub(BACK + 1);
        self.rows.retain(|i, _| (lo..=at).contains(i));
        let colors = Colors::of(f.look);
        let older = mix(colors.second, WHITE, 0.65);
        for i in lo..=at {
            if self.rows.contains_key(&i) {
                continue;
            }
            let mut line = Line::of(f.lines, i);
            if line.words.is_empty() {
                continue;
            }
            let (ty, caps) = Self::cut(i, f.look.size);
            if caps {
                for w in &mut line.words {
                    w.text = w.text.to_uppercase();
                }
            } else if i % 4 == 3 {
                for w in &mut line.words {
                    w.text = w.text.to_lowercase();
                }
            }
            let (joined, ranges) = line.joined();
            let text = kit.wrap(&joined, ty, f.area.w * 0.94, true)?;
            let mut words = Vec::with_capacity(ranges.len());
            for (w, &(start, len)) in line.words.iter().zip(&ranges) {
                let r = text.rect(start, len);
                let t = kit.text(&w.text, ty)?;
                words.push((kit.sharp(&t, col(WHITE, 1.0))?, r));
            }
            let soft = kit.soft(&text, older, 1.0, 2.2)?;
            let glow = kit.glow(&text, &[(0.0, 36.0, col(colors.main, 0.45))])?;
            self.rows.insert(
                i,
                Row {
                    line,
                    text,
                    words,
                    soft,
                    glow,
                },
            );
        }
        Ok(())
    }

    fn paint(&mut self, c: &Canvas, f: &Frame) -> Result<Option<f32>> {
        let Some(at) = f.index() else {
            return Ok(Some(f.next_line_in()));
        };
        let since = f.t - (f.lines[at].time_ms / 1000.0) as f32;
        let k = if f.reduced { 1.0 } else { ease(since / MOVE) };
        let mut busy = since < MOVE;
        for (&i, row) in &self.rows {
            let age = at - i;
            let to = rest(i, age);
            let from = if age == 0 { to } else { rest(i, age - 1) };
            let x = f.area.cx() + lerp(from.0, to.0, k) * f.area.w;
            let y = f.area.cy() + lerp(from.1, to.1, k) * f.area.h;
            let (turn, mut scale) = (lerp(from.2, to.2, k), lerp(from.3, to.3, k));
            let mut alpha = lerp(from.4, to.4, k);
            if age == 0 {
                // Comes forward from a touch closer.
                let e = if f.reduced { 1.0 } else { ease(since / 0.64) };
                scale *= 1.0 + 0.12 * (1.0 - e);
                alpha = e;
            }
            if alpha <= 0.004 {
                continue;
            }
            let mid = (row.text.w / 2.0, row.text.h / 2.0);
            c.transform(place(mid, (x, y), (scale, scale), turn));
            if age > 0 {
                // Losing focus: the sharp words cross over to the soft copy.
                let blur = if age == 1 { k } else { 1.0 };
                if blur < 1.0 {
                    for (sprite, r) in &row.words {
                        c.sprite(sprite, r.left, r.top, alpha * (1.0 - blur));
                    }
                }
                c.sprite(&row.soft, 0.0, 0.0, alpha * blur);
                continue;
            }
            c.sprite(&row.glow, 0.0, 0.0, alpha);
            for (w, (sprite, r)) in row.line.words.iter().zip(&row.words) {
                let e = if f.reduced {
                    clamp01((f.t - w.t0) * 1000.0)
                } else {
                    ease((f.t - w.t0) / 0.48)
                };
                busy |= f.t >= w.t0 && f.t < w.t0 + 0.48;
                let s = 0.8 + 0.2 * e;
                let centre = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
                let word = place(centre, centre, (s, s), 0.0);
                c.transform(word * place(mid, (x, y), (scale, scale), turn));
                c.sprite(sprite, r.left, r.top, alpha * (0.14 + 0.86 * e));
            }
        }
        c.reset();
        if busy && f.playing {
            return Ok(NOW_AGAIN);
        }
        let word = self.rows.get(&at).and_then(|r| r.line.next_word_in(f.t));
        Ok(Some(
            word.map_or(f.next_line_in(), |w| w.min(f.next_line_in())),
        ))
    }
}
