//! "Poster": each line set as a poster. Heavy condensed capitals, every row
//! stretched to the same width; little words tiny and italic between them;
//! one word knocked out of a block of the album colour. It builds up word by
//! word as it's sung, then clears upwards.

use super::kit::*;
use super::*;

const SMALL: [&str; 18] = [
    "a", "an", "the", "of", "to", "in", "on", "into", "with", "and", "for", "at", "by", "from",
    "as", "or", "but", "so",
];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Plain,
    Boxed,
    Soft,
    Side,
}

struct Item {
    t0: f32,
    sprite: Sprite,
    /// Where the text origin goes, in the block.
    at: (f32, f32),
    /// The middle it scales about.
    mid: (f32, f32),
    big: bool,
    kind: Kind,
    block: Option<D2D_RECT_F>,
}

struct Block {
    i: usize,
    start: f32,
    clear_at: f32,
    w: f32,
    h: f32,
    items: Vec<Item>,
}

#[derive(Default)]
pub(super) struct Poster {
    current: Option<Block>,
    leaving: Option<Block>,
}

struct Tok {
    text: String,
    t0: f32,
    small: bool,
    kind: Kind,
}

fn lay(kit: &mut Kit, f: &Frame, i: usize) -> Result<Option<Block>> {
    let line = Line::of(f.lines, i);
    if line.words.is_empty() {
        return Ok(None);
    }
    let colors = Colors::of(f.look);
    let n = line.words.len();
    let last_t0 = line.words[n - 1].t0;
    let clear_at = line.end.min((last_t0 + 0.35).max(line.end - 0.32));
    let mut rand = Rng::new(hash(&line.text) ^ (i as u32).wrapping_mul(977));
    let mut toks: Vec<Tok> = line
        .words
        .iter()
        .enumerate()
        .map(|(k, w)| {
            let plain: String = w
                .text
                .chars()
                .filter(char::is_ascii_alphabetic)
                .collect::<String>()
                .to_ascii_lowercase();
            Tok {
                t0: w.t0,
                small: k > 0 && k + 1 < n && SMALL.contains(&plain.as_str()),
                text: w.text.clone(),
                kind: Kind::Plain,
            }
        })
        .collect();
    let bigs: Vec<usize> = (0..n).filter(|&k| !toks[k].small).collect();
    // On longer lines the last big word stands on its end down the side.
    let side = (bigs.len() >= 5 && rand.unit() < 0.75).then(|| bigs[bigs.len() - 1]);
    let mut pickable: Vec<usize> = bigs
        .iter()
        .copied()
        .filter(|&k| Some(k) != side && toks[k].text.chars().count() >= 3)
        .collect();
    if side.is_none() && !pickable.is_empty() {
        let k = pickable.remove(rand.below(pickable.len()));
        toks[k].kind = Kind::Boxed;
    }
    if pickable.len() >= 3 && rand.unit() < 0.6 {
        toks[pickable[rand.below(pickable.len())]].kind = Kind::Soft;
    }

    // Rows: one to three big words each, their small words in between.
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let (mut row, mut letters) = (Vec::<usize>::new(), 0);
    for k in (0..n).filter(|&k| Some(k) != side) {
        let len = toks[k].text.chars().count();
        let bigs_here = row.iter().filter(|&&j: &&usize| !toks[j].small).count();
        if !toks[k].small && bigs_here > 0 && (letters + len > 11 || bigs_here >= 3) {
            let mut carry = Vec::new();
            while row.last().is_some_and(|&j| toks[j].small) {
                carry.extend(row.pop());
            }
            carry.reverse();
            rows.push(std::mem::replace(&mut row, carry));
            letters = 0;
        }
        row.push(k);
        if !toks[k].small {
            letters += len;
        }
    }
    if !row.is_empty() {
        rows.push(row);
    }
    for r in (1..rows.len()).rev() {
        if rows[r].iter().all(|&j| toks[j].small) {
            let tail = rows.remove(r);
            rows[r - 1].extend(tail);
        }
    }

    const PROBE: f32 = 100.0;
    let big_ty = |px: f32| Type::new(px, 800.0).stretch(75.0).tracking(-0.01);
    let small_ty = |px: f32| Type::new(px, 400.0).family(Family::Serif).italic(true);
    let block_w = f.look.size;
    // Measure every row at one size, then stretch each to the block's width.
    let mut laid = Vec::new();
    for r in &rows {
        let mut x = 0.0;
        let mut items = Vec::new();
        for (j, &k) in r.iter().enumerate() {
            let big = !toks[k].small;
            let w = if big {
                kit.text(&toks[k].text.to_uppercase(), big_ty(PROBE))?.w
            } else {
                kit.text(&toks[k].text, small_ty(PROBE))?.w * 0.3
            };
            if j > 0 {
                x += if !big {
                    7.0
                } else if toks[r[j - 1]].small {
                    8.0
                } else {
                    20.0
                };
            }
            items.push((k, x, w, big));
            x += w;
        }
        laid.push((items, x.max(1.0)));
    }
    // A single short word can't grow past this.
    let cap = block_w * 0.42 / 100.0;
    let mut scales: Vec<f32> = laid.iter().map(|(_, w)| (block_w / w).min(cap)).collect();
    // Capitals stack tightly; scripts with marks above and below need room.
    let loose = tall(&line.text);
    let (lead, base, box_to) = if loose {
        (1.3, 0.94, 1.22)
    } else {
        (0.84, 0.72, 0.8)
    };
    let backwards = rtl(&line.text);
    let mut height: f32 = scales.iter().map(|k| k * PROBE * lead).sum();
    let max_h = (f.area.h * 1.15).max(160.0);
    if height > max_h {
        let fit = max_h / height;
        scales.iter_mut().for_each(|k| *k *= fit);
        height = max_h;
    }
    let width = laid
        .iter()
        .zip(&scales)
        .map(|((_, w), k)| w * k)
        .fold(0.0, f32::max);

    let white = col([251, 248, 255], 1.0);
    let ink = mix(colors.deep, BLACK, 0.55);
    let mut items = Vec::new();
    let mut y = 0.0;
    for ((row, row_w), k_row) in laid.iter().zip(&scales) {
        let s = k_row * PROBE;
        let rx = (width - row_w * k_row) / 2.0;
        for &(k, x, w, big) in row {
            let tok = &toks[k];
            let px = if big { s } else { s * 0.3 };
            let text = if big {
                kit.text(&tok.text.to_uppercase(), big_ty(px))?
            } else {
                kit.text(&tok.text, small_ty(px))?
            };
            // Right-to-left lines read from the right.
            let x = if backwards { row_w - x - w } else { x };
            let left = rx + x * k_row;
            // The capitals' tops sit on the row's top.
            let top = if big {
                y + s * base - text.baseline
            } else {
                y + s * if loose { 0.55 } else { 0.3 }
            };
            let sprite = match (big, tok.kind) {
                (true, Kind::Boxed) => kit.sharp(&text, col(ink, 1.0))?,
                (true, Kind::Soft) | (false, _) => kit.lit(
                    &text,
                    col(colors.soft, 1.0),
                    &[(s * 0.04, s * 0.14, col(BLACK, 0.35))],
                )?,
                _ => kit.lit(&text, white, &[(s * 0.04, s * 0.18, col(BLACK, 0.35))])?,
            };
            let pad = s * 0.05;
            items.push(Item {
                t0: tok.t0,
                sprite,
                at: (left, top),
                mid: (left + text.w / 2.0, top + text.h * 0.6),
                big,
                kind: tok.kind,
                block: (tok.kind == Kind::Boxed).then_some(D2D_RECT_F {
                    left: left - pad,
                    top: y + s * 0.02,
                    right: left + text.w + pad,
                    bottom: y + s * box_to,
                }),
            });
        }
        y += s * lead;
    }
    let mut total = width;
    if let Some(k) = side {
        // A quarter turn: reads bottom to top, centred in its bar.
        let bar_w = height * 0.26;
        let left = width + height * 0.04;
        let word = toks[k].text.to_uppercase();
        let mw = kit.text(&word, big_ty(PROBE))?.w;
        let fs = (bar_w * 0.95).min(height * 0.92 * PROBE / mw.max(1.0));
        let text = kit.text(&word, big_ty(fs))?;
        let mid = (left + bar_w / 2.0, height / 2.0);
        items.push(Item {
            t0: toks[k].t0,
            sprite: kit.sharp(&text, col(ink, 1.0))?,
            at: (mid.0 - text.w / 2.0, mid.1 - (text.baseline - fs * 0.36)),
            mid,
            big: true,
            kind: Kind::Side,
            block: Some(D2D_RECT_F {
                left,
                top: 0.0,
                right: left + bar_w,
                bottom: height,
            }),
        });
        total = left + bar_w;
    }
    Ok(Some(Block {
        i,
        start: line.start,
        clear_at,
        w: total,
        h: height,
        items,
    }))
}

/// Draws one poster; returns whether something on it is still moving.
fn draw(c: &Canvas, f: &Frame, p: &Block, out: bool, pulse: f32) -> bool {
    let colors = Colors::of(f.look);
    let in_k = if f.reduced {
        1.0
    } else {
        ease((f.t - p.start + 0.05) / 0.35)
    };
    let out_k = if out {
        clamp01((f.t - p.clear_at) / 0.32)
    } else {
        0.0
    };
    let alpha = in_k.min(1.0 - out_k);
    if alpha <= 0.004 {
        return out && f.t < p.clear_at + 0.32;
    }
    let y = (1.0 - in_k) * 24.0 - ease(out_k) * 46.0;
    let s = 1.0 + 0.008 * pulse;
    let whole = place(
        (p.w / 2.0, p.h / 2.0),
        (f.area.cx(), f.area.cy() + y),
        (s, s),
        0.0,
    );
    let mut busy = in_k < 1.0 || (out && out_k < 1.0);
    for it in &p.items {
        let a = f.t - it.t0;
        busy |= (-0.12..0.8).contains(&a);
        if let Some(r) = it.block {
            let side = it.kind == Kind::Side;
            let wipe = if f.reduced {
                1.0
            } else if side {
                ease((f.t - p.start) / 0.4)
            } else {
                ease((a + 0.12) / 0.16)
            };
            let full = ease((a + 0.05) / 0.12);
            let kick = 1.0 + 0.035 * pulse * full;
            let (from, scale) = if side {
                (((r.left + r.right) / 2.0, r.bottom), (kick, wipe * kick))
            } else {
                ((r.left, (r.top + r.bottom) / 2.0), (wipe, kick))
            };
            c.transform(place(from, from, scale, 0.0) * whole);
            let dim = if side { 0.45 + 0.55 * full } else { wipe };
            c.rect(r, col(colors.main, alpha * dim));
        }
        let (word, shown) = if f.reduced {
            (identity(), if a >= 0.0 { 1.0 } else { 0.0 })
        } else if it.big {
            // Big words slam in: a little larger, then a springy settle.
            let s = 1.0 + 0.22 * (1.0 - spring(a, 2.8, 0.55));
            (place(it.mid, it.mid, (s, s), 0.0), clamp01(a / 0.06))
        } else {
            let e = ease(a / 0.25);
            (
                place((0.0, 0.0), (0.0, (1.0 - e) * 10.0), (1.0, 1.0), 0.0),
                e,
            )
        };
        if shown <= 0.0 {
            continue;
        }
        let turn = if it.kind == Kind::Side {
            place(it.mid, it.mid, (1.0, 1.0), -90.0)
        } else {
            identity()
        };
        c.transform(turn * word * whole);
        c.sprite(&it.sprite, it.at.0, it.at.1, alpha * shown);
    }
    c.reset();
    busy
}

impl Scene for Poster {
    fn prepare(&mut self, kit: &mut Kit, f: &Frame) -> Result<()> {
        let index = f.index();
        if self.current.as_ref().map(|p| p.i) == index {
            return Ok(());
        }
        let next = match index {
            Some(i) => lay(kit, f, i)?,
            None => None,
        };
        let old = std::mem::replace(&mut self.current, next);
        // Only the line just before leaves with a motion; a seek cuts.
        self.leaving = old.filter(|p| index == Some(p.i + 1));
        Ok(())
    }

    fn paint(&mut self, c: &Canvas, f: &Frame) -> Result<Option<f32>> {
        let pulse = if f.reduced { 0.0 } else { f.pulse };
        let mut busy = pulse > 0.0;
        if let Some(p) = &self.leaving {
            if f.t - p.clear_at > 0.4 || f.reduced {
                self.leaving = None;
            } else {
                busy |= draw(c, f, p, true, 0.0);
            }
        }
        let mut wait = f.next_line_in();
        if let Some(p) = &self.current {
            busy |= draw(c, f, p, f.t >= p.clear_at, pulse);
            if f.t < p.clear_at {
                wait = wait.min(p.clear_at - f.t);
            }
            // Boxes start a beat before their word.
            for it in &p.items {
                if it.t0 - 0.12 > f.t {
                    wait = wait.min(it.t0 - 0.12 - f.t);
                }
            }
        }
        if busy && f.playing {
            return Ok(NOW_AGAIN);
        }
        Ok(Some(wait))
    }
}
