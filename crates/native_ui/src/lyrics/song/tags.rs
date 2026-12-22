//! "Tags": the line on a string of swinging white tags; each letter rolls
//! through a few symbols and lands as its word comes, and the tags peel away
//! at the end.

use super::kit::*;
use super::*;

const ROLL: [&str; 16] = [
    "#", "%", "&", "@", "*", "+", "=", "?", "§", "◆", "●", "▲", "✦", "0", "7", "X",
];
const PEEL: f32 = 0.76;

struct Letter {
    /// Its box in the word's layout.
    r: D2D_RECT_F,
    word: usize,
    /// Place in its word (the peel staggers by it).
    j: usize,
    lands: f32,
    roll: [usize; 3],
}

struct Tag {
    w: f32,
    h: f32,
    /// Each word: its picture, the accent copy (held words) and its x.
    words: Vec<(Sprite, Sprite, f32)>,
    letters: Vec<Letter>,
    holds: Vec<(f32, f32)>,
    tilt: f32,
}

struct Board {
    i: usize,
    start: f32,
    tags: Vec<Tag>,
    px: f32,
}

#[derive(Default)]
pub(super) struct Tags {
    current: Option<Board>,
    leaving: Option<(Board, f32)>,
    /// The roll's symbols, baked once.
    symbols: Vec<(Sprite, f32)>,
}

fn lay(kit: &mut Kit, f: &Frame, i: usize) -> Result<Option<Board>> {
    let line = Line::of(f.lines, i);
    if line.words.is_empty() {
        return Ok(None);
    }
    let colors = Colors::of(f.look);
    let ink = mix([0x1a, 0x10, 0x20], colors.main, 0.7);
    // The words on tags of about a dozen letters each.
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut len = 0;
    for (k, w) in line.words.iter().enumerate() {
        let n = w.text.chars().count();
        match rows.last_mut() {
            Some(row) if len + n <= 11 => {
                row.push(k);
                len += n + 1;
            }
            _ => {
                rows.push(vec![k]);
                len = n + 1;
            }
        }
    }
    let px = f.look.size * (5.5 / rows.len() as f32).min(1.0);
    let ty = Type::new(px, 800.0);
    let mut tags = Vec::new();
    for (ri, row) in rows.iter().enumerate() {
        let space = px * 0.25;
        let pad = px * 0.38;
        let mut x = pad;
        let mut words = Vec::new();
        let mut letters = Vec::new();
        let mut holds = Vec::new();
        let mut widths = Vec::new();
        let mut h = px;
        for (wi, &k) in row.iter().enumerate() {
            let w = &line.words[k];
            let t = kit.fit(&w.text, ty, f.area.w * 0.86)?;
            h = h.max(t.h);
            let clusters = t.clusters();
            let dur = w.t1 - w.t0;
            let step = (dur.min(0.9) * 0.6 / clusters.len().max(1) as f32).min(0.055);
            for (j, (_, r)) in clusters.iter().enumerate() {
                let mut rnd = Rng::new(
                    ((i * 40 + ri * 8 + wi) as u32)
                        .wrapping_mul(977)
                        .wrapping_add(j as u32 * 31 + 3),
                );
                rnd.unit();
                letters.push(Letter {
                    r: *r,
                    word: wi,
                    j,
                    lands: w.t0 + j as f32 * step,
                    roll: std::array::from_fn(|_| rnd.below(ROLL.len())),
                });
            }
            words.push((
                kit.sharp(&t, col(ink, 1.0))?,
                kit.sharp(&t, col(colors.main, 1.0))?,
                x,
            ));
            holds.push((w.t0, dur));
            widths.push(t.w);
            x += t.w + space;
        }
        // Right-to-left lines read from the right.
        if rtl(&line.text) {
            let full = x - space + pad;
            for (word, w) in words.iter_mut().zip(&widths) {
                word.2 = full - word.2 - w;
            }
        }
        let tilt = if ri % 2 == 1 { 1.0 } else { -1.0 } * -(1.5 + (i % 3) as f32);
        tags.push(Tag {
            w: x - space + pad,
            h: h + px * 0.2,
            words,
            letters,
            holds,
            tilt: -tilt,
        });
    }
    Ok(Some(Board {
        i,
        start: line.start,
        tags,
        px,
    }))
}

impl Tags {
    fn draw(&self, c: &Canvas, f: &Frame, board: &Board, peel: f32) {
        let px = board.px;
        let gap = px * 0.28;
        let height: f32 = px * 0.9 + board.tags.iter().map(|t| t.h + gap).sum::<f32>();
        let top = f.area.cy() - height / 2.0;
        let cx = f.area.cx();
        let since = f.t - board.start;
        // The string swings from its top.
        let swing = if f.reduced {
            0.0
        } else {
            -2.2 * (f.t * std::f32::consts::PI / 3.4).cos()
        };
        let alpha = (1.0 - peel * 2.5 + 1.5).clamp(0.0, 1.0) * (1.0 - peel);
        let pivot = (cx, top);
        let base = place(pivot, pivot, (1.0, 1.0), swing);
        c.transform(base);
        c.rect(
            D2D_RECT_F {
                left: cx - 1.0,
                top,
                right: cx + 1.0,
                bottom: top + height - px * 0.6,
            },
            col(WHITE, 0.55 * (1.0 - peel)),
        );
        let paper = [0xfb, 0xf7, 0xf2];
        let mut y = top + px * 0.9;
        for (i, tag) in board.tags.iter().enumerate() {
            // Each tag drops in with a little bounce.
            let k = if f.reduced {
                1.0
            } else {
                clamp01((since - i as f32 * 0.09) / 0.62)
            };
            let e = back(k);
            let drop = (1.0 - e) * -2.2 * px;
            let turn = tag.tilt * (1.0 + (1.0 - e) * -5.0);
            let seen = clamp01(k * 3.0) * alpha;
            let mid = (cx, y + tag.h / 2.0);
            let m = place(mid, (mid.0, mid.1 + drop), (1.0, 1.0), turn) * base;
            c.transform(m);
            let left = cx - tag.w / 2.0;
            let body = D2D_RECT_F {
                left,
                top: y,
                right: left + tag.w,
                bottom: y + tag.h,
            };
            let shadow = D2D_RECT_F {
                left: body.left,
                top: body.top + px * 0.12,
                right: body.right,
                bottom: body.bottom + px * 0.12,
            };
            c.round_rect(shadow, px * 0.14, col(BLACK, 0.35 * seen));
            c.round_rect(body, px * 0.14, col(paper, seen));
            let ty = y + px * 0.08;
            for letter in &tag.letters {
                let (sharp, accent, wx) = &tag.words[letter.word];
                let wx = left + wx;
                let r = letter.r;
                let lw = r.right - r.left;
                let cell = D2D_RECT_F {
                    left: wx + r.left - 0.5,
                    top: ty,
                    right: wx + r.right + 0.5,
                    bottom: ty + tag.h - px * 0.16,
                };
                // Rolling: three symbols go by before the letter lands.
                let roll = if f.reduced {
                    clamp01((f.t - letter.lands + 0.1) * 1000.0)
                } else {
                    ease((f.t - letter.lands + 0.4) / 0.46)
                };
                let j = letter.j as f32;
                let off = place(
                    (
                        (cell.left + cell.right) / 2.0,
                        (cell.top + cell.bottom) / 2.0,
                    ),
                    (
                        (cell.left + cell.right) / 2.0 - peel * (1.4 * px + j * 0.08 * px),
                        (cell.top + cell.bottom) / 2.0 - peel * 1.2 * px,
                    ),
                    (1.0, 1.0),
                    -50.0 * peel,
                );
                c.transform(off * m);
                if roll >= 1.0 {
                    let (start, dur) = tag.holds[letter.word];
                    let held = if dur > 1.1 && f.t >= start {
                        1.0 - ease((f.t - start) / dur)
                    } else {
                        0.0
                    };
                    c.sprite_clip(
                        sharp,
                        wx,
                        ty,
                        alpha,
                        Some(D2D_RECT_F {
                            left: r.left,
                            top: -px,
                            right: r.right,
                            bottom: tag.h + px,
                        }),
                    );
                    if held > 0.0 {
                        c.sprite_clip(accent, wx, ty, alpha * held, Some(r));
                    }
                    continue;
                }
                c.push_clip(cell);
                let step = cell.bottom - cell.top;
                let gone = roll * 3.0;
                for n in 0..4 {
                    let at = ty + (n as f32 - gone) * step;
                    if at <= cell.top - step || at >= cell.bottom {
                        continue;
                    }
                    if n == 3 {
                        c.sprite_clip(sharp, wx, at, alpha, Some(r));
                    } else if let Some((pic, w)) = self.symbols.get(letter.roll[n]) {
                        let s = (lw / w).min(1.0);
                        let left = wx + r.left + (lw - w * s) / 2.0;
                        c.transform(place((left, at), (left, at), (s, 1.0), 0.0) * off * m);
                        c.sprite(pic, left, at, alpha * 0.9);
                        c.transform(off * m);
                    }
                }
                c.pop_clip();
            }
            y += tag.h + gap;
        }
        c.reset();
    }
}

impl Scene for Tags {
    fn prepare(&mut self, kit: &mut Kit, f: &Frame) -> Result<()> {
        let index = f.index();
        if self.current.as_ref().map(|b| b.i) == index {
            return Ok(());
        }
        if self.symbols.is_empty() {
            let colors = Colors::of(f.look);
            let dim = mix([0x9a, 0x93, 0xa3], colors.main, 0.4);
            for s in ROLL {
                let t = kit.text(s, Type::new(f.look.size, 800.0))?;
                self.symbols.push((kit.sharp(&t, col(dim, 1.0))?, t.w));
            }
        }
        let next = match index {
            Some(i) => lay(kit, f, i)?,
            None => None,
        };
        let old = std::mem::replace(&mut self.current, next);
        self.leaving = old.filter(|b| index == Some(b.i + 1)).map(|b| (b, f.t));
        Ok(())
    }

    fn paint(&mut self, c: &Canvas, f: &Frame) -> Result<Option<f32>> {
        if let Some((board, left)) = &self.leaving {
            let peel = ease((f.t - left) / PEEL);
            if peel >= 1.0 || f.reduced {
                self.leaving = None;
            } else {
                self.draw(c, f, board, peel);
            }
        }
        if let Some(board) = &self.current {
            self.draw(c, f, board, 0.0);
        }
        // The string never stops swinging while it plays.
        let swinging = self.current.is_some() && !f.reduced;
        Ok(if f.playing && (swinging || self.leaving.is_some()) {
            // A slow swing needs no more than 30 frames a second.
            let rolling = self.current.as_ref().is_some_and(|b| {
                f.t - b.start < 1.0
                    || b.tags.iter().any(|t| {
                        t.letters
                            .iter()
                            .any(|l| (-0.45..0.1).contains(&(f.t - l.lands)))
                    })
            });
            if rolling || self.leaving.is_some() {
                NOW_AGAIN
            } else {
                Some(1.0 / 30.0)
            }
        } else {
            Some(f.next_line_in())
        })
    }
}
