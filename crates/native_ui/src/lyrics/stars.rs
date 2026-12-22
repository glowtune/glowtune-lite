//! The Stars constellation. Word layout is cached at full size, then scaled on the GPU.

use super::*;
use crate::LyricLine;

const STAR_STYLE: LineStyle = LineStyle {
    size: 1.0,
    line_height: 1.12,
    weight: 720.0,
    width: 100.0,
    letter_spacing_em: -0.01,
};

pub(super) struct Word<'a> {
    pub text: &'a str,
    pub start: f32,
    pub dur: f32,
}

pub(super) fn timings(line: &LyricLine, duration: f32, rate: f32) -> Vec<Word<'_>> {
    if line.text.trim().is_empty() {
        return Vec::new();
    }
    let glyphs = |c: &char| !c.is_whitespace();
    let complete = !line.words.is_empty()
        && line.words.iter().all(|w| {
            let delta = w.time_ms - line.time_ms;
            delta >= 0.0 && delta <= f64::from(duration * rate) && !w.text.trim().is_empty()
        })
        && line.words.windows(2).all(|w| w[0].time_ms <= w[1].time_ms)
        && line
            .words
            .iter()
            .flat_map(|w| w.text.chars())
            .filter(glyphs)
            .eq(line.text.chars().filter(glyphs));
    if complete {
        return line
            .words
            .iter()
            .enumerate()
            .map(|(i, word)| {
                let start = ((word.time_ms - line.time_ms) / f64::from(rate)) as f32;
                let end = line
                    .words
                    .get(i + 1)
                    .map_or(duration.min(start + 1500.0 / rate), |next| {
                        ((next.time_ms - line.time_ms) / f64::from(rate)) as f32
                    });
                Word {
                    text: &word.text,
                    start,
                    dur: (end - start).max(120.0),
                }
            })
            .collect();
    }
    let words: Vec<_> = line.text.split_whitespace().collect();
    let weight = |w: &str| (w.encode_utf16().count() + 2) as f32;
    let total: f32 = words.iter().map(|word| weight(word)).sum();
    let sung = (duration * 0.85).min((words.len() as f32 * 420.0).max(900.0));
    let mut start = 0.0;
    words
        .into_iter()
        .map(|text| {
            let dur = sung * weight(text) / total;
            let word = Word { text, start, dur };
            start += dur;
            word
        })
        .collect()
}

fn random(seed: u32) -> impl FnMut() -> f64 {
    let mut state = seed.max(1);
    move || {
        state = state.wrapping_add(0x6d2b79f5);
        let mut t = (state ^ (state >> 15)).wrapping_mul(1 | state);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t));
        f64::from(t ^ (t >> 14)) / 4294967296.0
    }
}

fn positions(text: &str, index: usize, n: usize, size: (f32, f32)) -> Vec<Vector2> {
    let seed = (index as u32)
        .wrapping_mul(7919)
        .wrapping_add((text.encode_utf16().count() as u32).wrapping_mul(31))
        .wrapping_add(17);
    let mut rng = random(seed);
    let (w, h) = (f64::from(size.0), f64::from(size.1));
    let step = ((w * h / n.max(1) as f64).sqrt() * 0.9).max(80.0);
    let mut points: Vec<(f64, f64)> = Vec::with_capacity(n);
    for _ in 0..n {
        let mut best = (w / 2.0, h / 2.0);
        let mut best_score = f64::NEG_INFINITY;
        for _ in 0..14 {
            let x = w * (0.08 + rng() * 0.84);
            let y = h * (0.14 + rng() * 0.72);
            let clear = points
                .iter()
                .fold(step, |d, &(px, py)| d.min(((x - px) * 0.55).hypot(y - py)));
            let score = points.last().map_or(0.0, |&(px, py)| {
                clear - ((x - px).hypot(y - py) - step).abs() * 0.45
            });
            if score > best_score {
                best_score = score;
                best = (x, y);
            }
        }
        points.push(best);
    }
    points
        .into_iter()
        .map(|(x, y)| Vector2 {
            X: x as f32,
            Y: y as f32,
        })
        .collect()
}

struct Star {
    point: Vector2,
    layout: IDWriteTextLayout,
    glow: Baked,
    width: f32,
    em: f32,
    start: f32,
    dur: f32,
}

fn active_scale(duration: f32) -> f32 {
    if duration > 1100.0 { 1.21 } else { 1.0 }
}

fn bottom_margin(height: f32) -> f32 {
    (height * 0.12).min(5.0)
}

fn word_offset(em: f32, scale: f32, height: f32) -> f32 {
    (0.35 * em * scale).max((height * 0.10).min(3.5))
}

fn anchor_y(y: f32, height: f32, label_height: f32, em: f32, big: f32) -> f32 {
    y.min(
        (height - bottom_margin(height) - label_height * big - word_offset(em, big, height))
            .max(0.0),
    )
}

pub(in crate::lyrics) struct Stars {
    words: Vec<Star>,
    size: (f32, f32),
    glow: D2D1_COLOR_F,
    thread: D2D1_COLOR_F,
    span: f32,
    spark: ID2D1PathGeometry,
    brush: ID2D1SolidColorBrush,
}

pub(in crate::lyrics) fn long_line(line: &LyricLine) -> bool {
    // shortcut: bound constellation placement and glow surfaces, use a fitted line for oversized input.
    line.words.len() > 64
        || line.text.split_whitespace().take(65).count() > 64
        || line.text.encode_utf16().take(4097).count() > 4096
}

fn tint(c: [u8; 3], white: f32) -> D2D1_COLOR_F {
    let blend = |v| f32::from(v) / 255.0 * (1.0 - white) + white;
    D2D1_COLOR_F {
        r: blend(c[0]),
        g: blend(c[1]),
        b: blend(c[2]),
        a: 1.0,
    }
}

fn spark_shape(painter: &Painter) -> Result<ID2D1PathGeometry> {
    unsafe {
        let geometry = ID2D1Factory::CreatePathGeometry(&painter.gpu.factory)?;
        let sink = geometry.Open()?;
        let rot = |(mut x, mut y): (f32, f32), turns| {
            for _ in 0..turns {
                (x, y) = (-y, x);
            }
            Vector2 { X: x, Y: y }
        };
        sink.BeginFigure(rot((0.0, -10.0), 0), D2D1_FIGURE_BEGIN_FILLED);
        for q in 0..4 {
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: rot((0.9, -2.4), q),
                point2: rot((2.4, -0.9), q),
                point3: rot((10.0, 0.0), q),
            });
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        Ok(geometry)
    }
}

impl Stars {
    pub(in crate::lyrics) fn prepare(
        painter: &mut Painter,
        line: Option<&LyricLine>,
        index: usize,
        (duration, rate): (f32, f32),
        look: &LyricsLook,
        size: (f32, f32),
        scale: f32,
    ) -> Result<Self> {
        let glow = tint(look.colors[0], 0.30);
        let brush = unsafe { painter.gpu.ctx.CreateSolidColorBrush(&glow, None)? };
        let size_scale = look.size / 50.0;
        let mut words = Vec::new();
        if let Some(line) = line {
            let timed = timings(line, duration, rate);
            let font = painter.fonts.ui_font(&look.font)?;
            let points = positions(&line.text, index, timed.len(), size);
            for (mut point, word) in points.into_iter().zip(timed) {
                let mut em =
                    ((0.095 * size.1).clamp(28.0, 80.0) * size_scale).min((size.1 * 0.55).max(1.0));
                let max_w = (em * word.text.encode_utf16().count() as f32 * 1.8).max(em);
                let (mut layout, _, _) =
                    painter.layout(word.text, &font, &STAR_STYLE, em, max_w)?;
                let mut m = DWRITE_TEXT_METRICS::default();
                unsafe {
                    // The cached glow is glyph-width, so its layout must start at the origin.
                    layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
                    layout.GetMetrics(&mut m)?;
                }
                // Bound the largest active label before baking its glow.
                let big = active_scale(word.dur);
                let max_label = (size.0 - 10.0).max(1.0) / big;
                let height_budget = (size.1 - 2.0 * bottom_margin(size.1)).max(1.0);
                let label_span = m.height * big + word_offset(em, big, size.1);
                let fit = (max_label / m.width.max(1.0)).min(height_budget / label_span.max(1.0));
                if fit < 1.0 {
                    em *= fit;
                    (layout, _, _) = painter.layout(word.text, &font, &STAR_STYLE, em, max_w)?;
                    unsafe {
                        layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
                        layout.GetMetrics(&mut m)?;
                    }
                }
                point.Y = anchor_y(point.Y, size.1, m.height, em, big);
                let glow = painter.bake(
                    &layout,
                    0.0,
                    0.0,
                    m.width,
                    m.height,
                    &[(0.0, 28.0, D2D1_COLOR_F { a: 0.55, ..glow })],
                    None,
                    scale,
                )?;
                words.push(Star {
                    point,
                    layout,
                    glow,
                    width: m.width,
                    em,
                    start: word.start,
                    dur: word.dur,
                });
            }
        }
        Ok(Self {
            words,
            size,
            glow,
            thread: tint(look.colors[1], 0.65),
            span: (size.1 * 0.1).clamp(34.0, 84.0) * size_scale / 20.0,
            spark: spark_shape(painter)?,
            brush,
        })
    }

    /// Time until the next useful frame. Settled lines can sleep.
    pub(in crate::lyrics) fn frame_in(&self, elapsed: f32, reduce: bool) -> Option<f32> {
        if self.words.is_empty() {
            return (!reduce).then_some(0.0);
        }
        self.words
            .iter()
            .filter_map(|w| {
                let start = w.start - 320.0;
                (elapsed < w.start + w.dur + 900.0).then_some((start - elapsed).max(0.0))
            })
            .reduce(f32::min)
    }

    pub(in crate::lyrics) fn paint(
        &self,
        ctx: &ID2D1DeviceContext5,
        elapsed: f32,
        enter_ms: f32,
        leave_ms: Option<f32>,
        reduce: bool,
    ) {
        let enter = cubic_out((enter_ms / 520.0).clamp(0.0, 1.0));
        let drift = leave_ms.map(|ms| cubic_out((1.0 - ms / 700.0).clamp(0.0, 1.0)));
        let opacity = drift.map_or(enter, |d| d.powi(3) * enter);
        if opacity <= 0.0 {
            return;
        }
        let (w, h) = self.size;
        let (scale, dx, dy) = drift.map_or((0.97 + enter * 0.03, 0.0, 0.0), |d| {
            let u = 1.0 - d;
            (1.0 - u * 0.06, -w * u * 0.05, -h * u * 0.07)
        });
        let group = transform(
            scale,
            0.0,
            w / 2.0 * (1.0 - scale) + dx,
            h / 2.0 * (1.0 - scale) + dy,
        );
        unsafe {
            ctx.SetTransform(&group);
            if self.words.is_empty() && !reduce {
                for k in 0..7 {
                    let mut rng = random(k * 104729 + 7);
                    let point = Vector2 {
                        X: w * (0.10 + rng() as f32 * 0.80),
                        Y: h * (0.14 + rng() as f32 * 0.72),
                    };
                    let phase =
                        ((elapsed + (rng() * 2400.0).round() as f32) / 3200.0).rem_euclid(1.0);
                    let radius = 2.0 * (0.6 + rng() as f32 * 0.8);
                    let lit = (phase * std::f32::consts::PI).sin().powi(2);
                    self.dot(ctx, point, radius, lit, opacity * (0.12 + lit * 0.68));
                }
            }
            self.brush.SetColor(&self.thread);
            self.brush.SetOpacity(0.5 * opacity);
            for words in self.words.windows(2) {
                let (a, b) = (words[0].point, &words[1]);
                let t = THREAD.at(((elapsed - b.start + 320.0) / 320.0).clamp(0.0, 1.0));
                if t > 0.0 {
                    let end = Vector2 {
                        X: a.X + (b.point.X - a.X) * t,
                        Y: a.Y + (b.point.Y - a.Y) * t,
                    };
                    ID2D1RenderTarget::DrawLine(ctx, a, end, &self.brush, 1.1, None);
                }
            }
            for star in &self.words {
                let age = elapsed - star.start;
                let lit = LIT.at((age / 300.0).clamp(0.0, 1.0));
                let rest = CSS_EASE.at(((age - star.dur) / 700.0).clamp(0.0, 1.0));
                let dot_lit = EASE_OUT.at((age / 260.0).clamp(0.0, 1.0));
                let dot_rest = CSS_EASE.at(((age - star.dur) / 900.0).clamp(0.0, 1.0));
                let spark_t = EASE_IN_OUT.at((age / star.dur.max(1.0)).clamp(0.0, 1.0));
                if !reduce && spark_t > 0.0 && spark_t < 1.0 {
                    let (alpha, scale, angle) = spark_frame(spark_t);
                    ctx.SetTransform(
                        &(transform(self.span * scale, angle, star.point.X, star.point.Y) * group),
                    );
                    self.brush.SetColor(&self.glow);
                    self.brush.SetOpacity(alpha * opacity);
                    ID2D1RenderTarget::FillGeometry(ctx, &self.spark, &self.brush, None);
                    ctx.SetTransform(&group);
                }
                self.dot(
                    ctx,
                    star.point,
                    2.5,
                    dot_lit * (1.0 - dot_rest * 0.75),
                    opacity * (0.35 + dot_lit * 0.65 - dot_rest * 0.15),
                );
                let big = active_scale(star.dur);
                let scale = if rest > 0.0 {
                    big + (0.41 - big) * rest
                } else {
                    0.347 + (big - 0.347) * lit
                };
                let label_op = if rest > 0.0 {
                    1.0 - 0.28 * rest
                } else {
                    0.3 + 0.7 * lit
                };
                let x = (star.point.X - star.width * scale / 2.0)
                    .clamp(0.0, (w - star.width * scale).max(0.0));
                let y = star.point.Y + word_offset(star.em, scale, h);
                ctx.SetTransform(&(transform(scale, 0.0, x, y) * group));
                draw_baked(ctx, &star.glow, lit * (1.0 - rest) * opacity, None);
                self.brush.SetColor(&rgb([255; 3], 1.0));
                self.brush.SetOpacity(label_op * opacity);
                ID2D1RenderTarget::DrawTextLayout(
                    ctx,
                    Vector2 { X: 0.0, Y: 0.0 },
                    &star.layout,
                    &self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                );
                ctx.SetTransform(&group);
            }
            ctx.SetTransform(&Matrix3x2::identity());
        }
    }

    unsafe fn dot(
        &self,
        ctx: &ID2D1DeviceContext5,
        point: Vector2,
        r: f32,
        lit: f32,
        opacity: f32,
    ) {
        unsafe {
            if lit > 0.0 {
                self.brush.SetColor(&self.glow);
                for (radius, alpha) in [(9.0, 0.05), (6.0, 0.10), (3.5, 0.22)] {
                    self.brush.SetOpacity(lit * alpha * opacity);
                    ctx.FillEllipse(
                        &D2D1_ELLIPSE {
                            point,
                            radiusX: r + radius,
                            radiusY: r + radius,
                        },
                        &self.brush,
                    );
                }
            }
            self.brush.SetColor(&rgb([255; 3], 1.0));
            self.brush.SetOpacity(opacity);
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point,
                    radiusX: r,
                    radiusY: r,
                },
                &self.brush,
            );
        }
    }
}

const THREAD: crate::motion::Bezier = crate::motion::Bezier::new(0.3, 0.7, 0.3, 1.0);
const LIT: crate::motion::Bezier = crate::motion::Bezier::new(0.2, 0.8, 0.2, 1.0);
const CSS_EASE: crate::motion::Bezier = crate::motion::Bezier::new(0.25, 0.1, 0.25, 1.0);
const EASE_OUT: crate::motion::Bezier = crate::motion::Bezier::new(0.0, 0.0, 0.58, 1.0);
const EASE_IN_OUT: crate::motion::Bezier = crate::motion::Bezier::new(0.42, 0.0, 0.58, 1.0);

fn transform(scale: f32, degrees: f32, x: f32, y: f32) -> Matrix3x2 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    Matrix3x2 {
        M11: scale * cos,
        M12: scale * sin,
        M21: -scale * sin,
        M22: scale * cos,
        M31: x,
        M32: y,
    }
}

fn spark_frame(t: f32) -> (f32, f32, f32) {
    let (a, b, f) = if t < 0.18 {
        ((0.0, 0.3, -30.0), (1.0, 1.0, 0.0), t / 0.18)
    } else if t < 0.8 {
        ((1.0, 1.0, 0.0), (0.9, 0.92, 12.0), (t - 0.18) / 0.62)
    } else {
        ((0.9, 0.92, 12.0), (0.0, 0.5, 20.0), (t - 0.8) / 0.2)
    };
    let blend = |v, w| crate::motion::lerp(v, w, f);
    (blend(a.0, b.0), blend(a.1, b.1), blend(a.2, b.2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_cues_with_rate_and_holds() {
        let line = LyricLine {
            time_ms: 1000.0,
            text: "long tone".into(),
            words: vec![
                crate::LyricWord {
                    time_ms: 1200.0,
                    text: "long".into(),
                },
                crate::LyricWord {
                    time_ms: 3600.0,
                    text: "tone".into(),
                },
            ],
        };
        let words = timings(&line, 1600.0, 2.0);
        assert_eq!((words[0].start, words[0].dur), (100.0, 1200.0));
        assert_eq!((words[1].start, words[1].dur), (1300.0, 300.0));
    }

    #[test]
    fn fallback_weights_utf16_lengths_and_leaves_a_gap() {
        let line = LyricLine {
            time_ms: 0.0,
            text: "a belle 🌙".into(),
            words: vec![],
        };
        let words = timings(&line, 10_000.0, 1.0);
        assert!(words[0].dur < words[2].dur && words[2].dur < words[1].dur);
        assert!((words[2].start + words[2].dur - 1260.0).abs() < 0.01);
    }

    #[test]
    fn constellation_is_repeatable_and_inside_a_small_box() {
        let text = "a little sky";
        let a = positions(text, 5, 3, (60.0, 20.0));
        let b = positions(text, 5, 3, (60.0, 20.0));
        assert!(a.iter().zip(b).all(|(a, b)| a.X == b.X && a.Y == b.Y));
        assert!(
            a.iter()
                .all(|p| (4.8..55.2).contains(&p.X) && (2.8..17.2).contains(&p.Y))
        );
        assert_ne!(a[0].X, positions(text, 6, 3, (60.0, 20.0))[0].X);
    }

    #[test]
    fn incomplete_cues_fall_back_to_the_whole_line() {
        let line = LyricLine {
            time_ms: 0.0,
            text: "a full sentence".into(),
            words: vec![crate::LyricWord {
                time_ms: 25.0,
                text: "full".into(),
            }],
        };
        let words = timings(&line, 2000.0, 1.0);
        assert_eq!(
            words.iter().map(|w| w.text).collect::<Vec<_>>(),
            ["a", "full", "sentence"]
        );
    }

    #[test]
    fn very_long_lines_bypass_constellation_layout() {
        let mut line = LyricLine {
            time_ms: 0.0,
            text: "a ".repeat(64),
            words: vec![],
        };
        assert!(!long_line(&line));
        line.text.push('a');
        assert!(long_line(&line));
    }

    #[test]
    fn short_box_lifts_only_anchors_without_label_clearance() {
        let (height, label, em) = (42.0, 18.0, 16.0);
        let big = active_scale(1500.0);
        assert_eq!(anchor_y(6.0, height, label, em, big), 6.0);
        let lifted = anchor_y(34.0, height, label, em, big);
        let label_top = lifted + word_offset(em, big, height);
        assert!(lifted < 34.0);
        assert!(label_top - lifted >= 3.5);
        assert!(label_top + label * big <= height - bottom_margin(height) + 0.001);
    }
}
