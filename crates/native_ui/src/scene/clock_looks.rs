//! The newer clock looks (the page's ClockLook.svelte): split-flap cards, a
//! round dial and a ring that fills with the song. Sizes are in the page's
//! units: `u` is about 1 % of the screen's height.

use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{Interface, Result};
use windows_numerics::{Matrix3x2, Vector2};

use super::clock::{Painter, gradient, paint_image, shadow};
use super::wall::{Layer, Motion, d2d};
use crate::color::{Rgba, mix};
use crate::gpu::{self, Gpu};
use crate::{ClockStyle, SceneBox, SceneClock};

/// One half of a flip takes this long (top flap down, then bottom flap).
const HALF_FLIP: f32 = 0.28;
pub(super) const FLIP_SECS: f32 = HALF_FLIP * 2.0;

/// The hour and minute cards of a locale-formatted time.
fn digits(time: &str) -> [char; 4] {
    let mut parts = time
        .split(|c: char| !c.is_numeric())
        .filter(|part| !part.is_empty());
    let mut two = || {
        let part: Vec<char> = parts.next().unwrap_or("0").chars().collect();
        match part.as_slice() {
            [] => ['0', '0'],
            [one] => ['0', *one],
            [.., a, b] => [*a, *b],
        }
    };
    let (h, m) = (two(), two());
    [h[0], h[1], m[0], m[1]]
}

/// "Sunday, December 20" → "Sun, Dec 20" (other shapes pass through).
fn short_date(date: &str) -> String {
    let Some((day, rest)) = date.split_once(", ") else {
        return date.into();
    };
    let cut = |word: &str| word.chars().take(3).collect::<String>();
    match rest.split_once(' ') {
        Some((month, number)) => format!("{}, {} {number}", cut(day), cut(month)),
        None => format!("{}, {rest}", cut(day)),
    }
}

struct Look {
    u: f32,
    /// Size of the face itself.
    face: (f32, f32),
    /// Room around it for the glow.
    pad: f32,
    date: f32,
    small: f32,
    width: u32,
    height: u32,
    left: f32,
    top: f32,
    /// Top-left of the face inside the layer.
    at: (f32, f32),
}

impl Look {
    fn new(place: SceneBox, style: ClockStyle, size: u16) -> Self {
        let usual = Self::at(place, style, 1.0);
        let seen = (
            usual.face.0,
            (usual.height as f32 - 2.0 * usual.pad).max(1.0),
        );
        let k = crate::spot::factor(place, seen, size);
        if k == 1.0 {
            usual
        } else {
            Self::at(place, style, k)
        }
    }

    fn at(place: SceneBox, style: ClockStyle, k: f32) -> Self {
        let scale = place.scale;
        let (w, h) = (place.width as f32, place.height as f32);
        let u = k * (h * 0.0095).clamp(6.0 * scale, 14.0 * scale);
        let date = k * (w * 0.0115).clamp(14.0 * scale, 22.0 * scale);
        let small = k * (w * 0.0095).clamp(12.0 * scale, 18.0 * scale);
        let line = date * 1.3;
        // Four cards, two gaps inside the pairs, the colon and its two gaps.
        let face = match style {
            ClockStyle::Flip => ((4.0 * 11.5 + 2.0 * 0.8 + 1.1 + 2.0 * 1.1) * u, 17.0 * u),
            ClockStyle::Dial => (27.0 * u, 27.0 * u),
            _ => (26.0 * u, 26.0 * u),
        };
        let pad = (5.0 * u).ceil();
        let (above, below) = match style {
            ClockStyle::Flip => (line + 1.4 * u, 1.2 * u + small * 1.4),
            ClockStyle::Dial => (0.0, 1.4 * u + line),
            _ => (0.0, 0.0),
        };
        // The room for the glow may reach past the screen.
        let width = (face.0 + 2.0 * pad).ceil().min(w + 2.0 * pad).max(1.0);
        // 5 % down, higher when it is too big to fit there.
        let seen = above + face.1 + below;
        let top = ((h * 0.05).min(h - seen).max(0.0) - pad).floor();
        let height = (pad * 2.0 + above + face.1 + below)
            .ceil()
            .min(h - top + 2.0 * pad)
            .max(1.0);
        Self {
            u,
            face,
            pad,
            date,
            small,
            width: width as u32,
            height: height as u32,
            left: ((w - width) * 0.5).floor(),
            top,
            at: ((width - face.0) * 0.5, pad + above),
        }
    }
}

/// What is seen of one of these looks at its usual place: the face with the
/// lines over and under it, without the room left for the glow.
pub(super) fn seen(place: SceneBox, style: ClockStyle, size: u16) -> [f32; 4] {
    let l = Look::new(place, style, size);
    [
        l.left + l.at.0,
        l.top + l.pad,
        l.face.0.min(place.width as f32),
        (l.height as f32 - 2.0 * l.pad).max(1.0),
    ]
}

impl Painter {
    /// `flip`: the time the cards are turning from, and seconds since then.
    pub(super) fn bake_look(
        &self,
        gpu: &Gpu,
        clock: &SceneClock,
        place: SceneBox,
        palette: [[u8; 3]; 3],
        flip: Option<(&str, f32)>,
    ) -> Result<Layer> {
        let mut l = Look::new(place, clock.style, clock.size);
        if let Some(at) = clock.at {
            let [x, y, w, h] = seen(place, clock.style, clock.size);
            let (nx, ny) = crate::spot::placed(place, (w, h), at);
            l.left += nx - x;
            l.top += ny - y;
        }
        let ctx = &gpu.ctx;
        let [a, b, _] = palette.map(Rgba::rgb);
        unsafe {
            let mut props = gpu::target_props(1.0, false);
            props.bitmapOptions = D2D1_BITMAP_OPTIONS_TARGET;
            let bitmap = ctx.CreateBitmap(
                D2D_SIZE_U {
                    width: l.width,
                    height: l.height,
                },
                None,
                0,
                &props,
            )?;

            // The shape that glows, drawn once and used twice.
            let face = ctx.CreateCommandList()?;
            ctx.SetTarget(&face);
            ctx.SetDpi(96.0, 96.0);
            ctx.BeginDraw();
            let drawn = match clock.style {
                ClockStyle::Flip => self.flip(gpu, &l, clock, a, b, flip),
                ClockStyle::Dial => dial(gpu, &l, clock.live.hands, a, b),
                _ => self.ring(gpu, &l, clock.live.progress, a, b),
            };
            let end = ctx.EndDraw(None, None);
            ctx.SetTarget(None);
            drawn?;
            end?;
            face.Close()?;

            let (blur, strength) = match clock.style {
                ClockStyle::Flip => (1.6, 0.40),
                ClockStyle::Dial => (1.8, 0.45),
                _ => (1.6, 0.50),
            };
            let glow = shadow(ctx, &face, blur * l.u, a.with_alpha(strength))?;

            ctx.SetTarget(&bitmap);
            ctx.BeginDraw();
            ctx.Clear(Some(&D2D1_COLOR_F::default()));
            let drawn: Result<()> = (|| {
                paint_image(ctx, &glow, 0.0);
                paint_image(ctx, &face.cast()?, 0.0);
                self.words(ctx, &l, clock)
            })();
            let end = ctx.EndDraw(None, None);
            ctx.SetTarget(None);
            drawn?;
            end?;
            Ok(Layer {
                bitmap,
                motion: Motion::fixed((0.0, 0.0), (l.left, l.top), 1.0, 1.0),
                size: (l.width, l.height),
            })
        }
    }

    /// The text that doesn't glow: date, AM / PM, the ring's time and song.
    fn words(&self, ctx: &ID2D1DeviceContext5, l: &Look, clock: &SceneClock) -> Result<()> {
        let (x, y) = l.at;
        let below = y + l.face.1;
        match clock.style {
            ClockStyle::Flip => {
                self.label(ctx, &clock.date, l.width, l.pad, (l.date, 560), 0.72)?;
                if !clock.suffix.is_empty() {
                    let at = below + 1.2 * l.u;
                    self.label(ctx, &clock.suffix, l.width, at, (l.small, 600), 0.55)?;
                }
            }
            ClockStyle::Dial => {
                self.label(
                    ctx,
                    &clock.date,
                    l.width,
                    below + 1.4 * l.u,
                    (l.date, 560),
                    0.72,
                )?;
            }
            _ => {
                let time_size = 8.0 * l.u;
                let line = l.small.min(16.0 * l.small / 18.0);
                let has_title = !clock.live.title.is_empty();
                let block =
                    time_size + 0.8 * l.u + line * 1.3 + if has_title { line * 1.7 } else { 0.0 };
                let top = y + (l.face.1 - block) * 0.5;
                let time = self.text_geometry(
                    &clock.time,
                    (300.0, 75.0, -0.03),
                    time_size,
                    Vector2 {
                        X: x + l.face.0 * 0.5,
                        Y: top + time_size * 0.86,
                    },
                )?;
                let white = unsafe { ctx.CreateSolidColorBrush(&d2d(Rgba::white()), None)? };
                if let Some(time) = time {
                    unsafe { ctx.FillGeometry(&time, &white, None) };
                }
                let date = short_date(&clock.date);
                let under = if clock.suffix.is_empty() {
                    date
                } else {
                    format!("{} · {date}", clock.suffix)
                };
                let mut at = top + time_size + 0.8 * l.u;
                self.label(ctx, &under, l.width, at, (line, 400), 0.62)?;
                at += line * 1.3 + 0.4 * l.u;
                if has_title {
                    let room = (l.face.0 * 0.8 / (line * 0.55)).max(4.0) as usize;
                    let mut title = clock.live.title.clone();
                    if title.chars().count() > room {
                        title = title.chars().take(room - 1).collect::<String>() + "…";
                    }
                    self.label(ctx, &title, l.width, at, (line * 1.06, 600), 1.0)?;
                }
            }
        }
        Ok(())
    }

    fn flip(
        &self,
        gpu: &Gpu,
        l: &Look,
        clock: &SceneClock,
        a: Rgba,
        b: Rgba,
        flip: Option<(&str, f32)>,
    ) -> Result<()> {
        let ctx = &gpu.ctx;
        let u = l.u;
        let (x0, y) = l.at;
        let (cw, ch) = (11.5 * u, 17.0 * u);
        let mid = y + ch * 0.5;
        let now = digits(&clock.time);
        let before = flip.map(|(old, _)| digits(old));
        let since = flip.map_or(f32::MAX, |(_, since)| since);
        let hex = |r, g, bl| Rgba::rgb([r, g, bl]);
        let full = |top: f32, height: f32| D2D_RECT_F {
            left: x0,
            top,
            right: x0 + l.face.0,
            bottom: top + height,
        };
        unsafe {
            let upper = gradient(
                ctx,
                full(y, ch * 0.5),
                false,
                mix(a, 0.22, hex(0x1c, 0x18, 0x25)),
                mix(b, 0.10, hex(0x14, 0x11, 0x1b)),
            )?;
            let lower = gradient(
                ctx,
                full(mid, ch * 0.5),
                false,
                mix(a, 0.14, hex(0x17, 0x14, 0x1f)),
                mix(b, 0.08, hex(0x11, 0x0e, 0x17)),
            )?;
            let ink = gradient(
                ctx,
                full(y, ch),
                false,
                mix(a, 0.60, Rgba::white()),
                mix(b, 0.60, Rgba::white()),
            )?;
            let hinge =
                ctx.CreateSolidColorBrush(&d2d(Rgba::rgb([0, 0, 0]).with_alpha(0.6)), None)?;
            let dot = ctx.CreateSolidColorBrush(&d2d(mix(a, 0.55, Rgba::white())), None)?;

            let mut x = x0;
            for i in 0..4 {
                // Half a card: its background and that half of the digit,
                // squashed toward the hinge by `k` while it turns.
                let half = |top: bool, digit: char, k: f32| -> Result<()> {
                    let glyph = self.text_geometry(
                        &digit.to_string(),
                        (600.0, 100.0, 0.0),
                        14.5 * u,
                        Vector2 {
                            X: x + cw * 0.5,
                            Y: mid + 14.5 * u * 0.35,
                        },
                    )?;
                    ctx.SetTransform(&Matrix3x2 {
                        M11: 1.0,
                        M12: 0.0,
                        M21: 0.0,
                        M22: k,
                        M31: 0.0,
                        M32: mid * (1.0 - k),
                    });
                    let clip = D2D_RECT_F {
                        left: x,
                        top: if top { y } else { mid },
                        right: x + cw,
                        bottom: if top { mid } else { y + ch },
                    };
                    ctx.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    ctx.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: x,
                                top: y,
                                right: x + cw,
                                bottom: y + ch,
                            },
                            radiusX: 1.3 * u,
                            radiusY: 1.3 * u,
                        },
                        if top { &upper } else { &lower },
                    );
                    if let Some(glyph) = glyph {
                        ctx.FillGeometry(&glyph, &ink, None);
                    }
                    ctx.PopAxisAlignedClip();
                    ctx.SetTransform(&Matrix3x2::identity());
                    Ok(())
                };
                let old = before.map_or(now[i], |d| d[i]);
                if old != now[i] && since < FLIP_SECS {
                    half(true, now[i], 1.0)?;
                    half(false, old, 1.0)?;
                    if since < HALF_FLIP {
                        let p = since / HALF_FLIP;
                        half(true, old, (p * p * std::f32::consts::FRAC_PI_2).cos())?;
                    } else {
                        let p = 1.0 - (since - HALF_FLIP) / HALF_FLIP;
                        half(false, now[i], (p * p * std::f32::consts::FRAC_PI_2).cos())?;
                    }
                } else {
                    half(true, now[i], 1.0)?;
                    half(false, now[i], 1.0)?;
                }
                ctx.FillRectangle(
                    &D2D_RECT_F {
                        left: x,
                        top: mid - 0.06 * u,
                        right: x + cw,
                        bottom: mid + 0.06 * u,
                    },
                    &hinge,
                );
                x += cw;
                if i == 1 {
                    // The colon.
                    x += 1.1 * u;
                    for dy in [-1.75 * u, 1.75 * u] {
                        ctx.FillEllipse(&ellipse(x + 0.55 * u, mid + dy, 0.55 * u), &dot);
                    }
                    x += 2.2 * u;
                } else {
                    x += 0.8 * u;
                }
            }
        }
        Ok(())
    }

    fn ring(&self, gpu: &Gpu, l: &Look, progress: u16, a: Rgba, b: Rgba) -> Result<()> {
        let ctx = &gpu.ctx;
        let k = l.face.0 / 100.0;
        let (x, y) = l.at;
        let (cx, cy, r) = (x + 50.0 * k, y + 50.0 * k, 47.0 * k);
        let round = round_caps(gpu)?;
        unsafe {
            let track = ctx.CreateSolidColorBrush(&d2d(Rgba::white().with_alpha(0.12)), None)?;
            ctx.DrawEllipse(&ellipse(cx, cy, r), &track, 2.4 * k, None);
            let ink = gradient(
                ctx,
                D2D_RECT_F {
                    left: cx - r,
                    top: cy - r,
                    right: cx + r,
                    bottom: cy + r,
                },
                true,
                mix(a, 0.80, Rgba::white()),
                mix(b, 0.80, Rgba::white()),
            )?;
            let done = f32::from(progress.min(1000)) / 1000.0;
            if done >= 0.999 {
                ctx.DrawEllipse(&ellipse(cx, cy, r), &ink, 2.8 * k, None);
            } else if done > 0.0 {
                let angle = done * std::f32::consts::TAU;
                let path = gpu.factory.CreatePathGeometry()?;
                let sink = path.Open()?;
                sink.BeginFigure(Vector2 { X: cx, Y: cy - r }, D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: Vector2 {
                        X: cx + r * angle.sin(),
                        Y: cy - r * angle.cos(),
                    },
                    size: D2D_SIZE_F {
                        width: r,
                        height: r,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: if done > 0.5 {
                        D2D1_ARC_SIZE_LARGE
                    } else {
                        D2D1_ARC_SIZE_SMALL
                    },
                });
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                ctx.DrawGeometry(&path, &ink, 2.8 * k, &round);
            }
        }
        Ok(())
    }

    /// One line of the display face as an outline, centred on `at` (baseline).
    /// `axes`: weight, width, letter spacing in em.
    fn text_geometry(
        &self,
        text: &str,
        (weight, width, spacing): (f32, f32, f32),
        em: f32,
        at: Vector2,
    ) -> Result<Option<ID2D1TransformedGeometry>> {
        let axes = [
            DWRITE_FONT_AXIS_VALUE {
                axisTag: DWRITE_FONT_AXIS_TAG_WEIGHT,
                value: weight,
            },
            DWRITE_FONT_AXIS_VALUE {
                axisTag: DWRITE_FONT_AXIS_TAG_WIDTH,
                value: width,
            },
        ];
        let codes: Vec<u32> = text.chars().map(u32::from).collect();
        let n = codes.len();
        if n == 0 {
            return Ok(None);
        }
        let mut glyphs = vec![0; n];
        let mut metrics = vec![DWRITE_GLYPH_METRICS::default(); n];
        unsafe {
            let font = self
                .digits
                .CreateFontFace(DWRITE_FONT_SIMULATIONS_NONE, &axes)?;
            let mut design = DWRITE_FONT_METRICS::default();
            IDWriteFontFace::GetMetrics(&font, &mut design);
            font.GetGlyphIndices(codes.as_ptr(), n as u32, glyphs.as_mut_ptr())?;
            font.GetDesignGlyphMetrics(glyphs.as_ptr(), n as u32, metrics.as_mut_ptr(), false)?;
            let advances: Vec<f32> = metrics
                .iter()
                .map(|g| {
                    g.advanceWidth as f32 * em / f32::from(design.designUnitsPerEm) + spacing * em
                })
                .collect();
            let path = self.factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            font.GetGlyphRunOutline(
                em,
                glyphs.as_ptr(),
                Some(advances.as_ptr()),
                None,
                n as u32,
                false,
                false,
                &sink,
            )?;
            sink.Close()?;
            let total: f32 = advances.iter().sum::<f32>() - spacing * em;
            let shift = Matrix3x2::translation(at.X - total * 0.5, at.Y);
            Ok(Some(self.factory.CreateTransformedGeometry(&path, &shift)?))
        }
    }
}

fn ellipse(x: f32, y: f32, r: f32) -> D2D1_ELLIPSE {
    D2D1_ELLIPSE {
        point: Vector2 { X: x, Y: y },
        radiusX: r,
        radiusY: r,
    }
}

fn round_caps(gpu: &Gpu) -> Result<ID2D1StrokeStyle> {
    unsafe {
        ID2D1Factory::CreateStrokeStyle(
            &gpu.factory,
            &D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                ..Default::default()
            },
            None,
        )
    }
}

fn dial(gpu: &Gpu, l: &Look, [hour, minute, second]: [u8; 3], a: Rgba, b: Rgba) -> Result<()> {
    let ctx = &gpu.ctx;
    let k = l.face.0 / 200.0;
    let (x, y) = l.at;
    let (cx, cy) = (x + 100.0 * k, y + 100.0 * k);
    // A point `r` units out from the middle, `turn` of a full circle from 12.
    let at = |r: f32, turn: f32| {
        let angle = turn * std::f32::consts::TAU;
        Vector2 {
            X: cx + r * k * angle.sin(),
            Y: cy - r * k * angle.cos(),
        }
    };
    let round = round_caps(gpu)?;
    let bounds = D2D_RECT_F {
        left: x,
        top: y,
        right: x + l.face.0,
        bottom: y + l.face.1,
    };
    unsafe {
        let ink = gradient(
            ctx,
            bounds,
            true,
            mix(a, 0.70, Rgba::white()),
            mix(b, 0.70, Rgba::white()),
        )?;
        let solid = |c: Rgba| ctx.CreateSolidColorBrush(&d2d(c), None);
        let back = solid(Rgba::rgb([20, 17, 27]).with_alpha(0.55))?;
        let small = solid(Rgba::white().with_alpha(0.35))?;
        let big = solid(Rgba::white().with_alpha(0.85))?;
        let needle = solid(a)?;
        let pin = solid(Rgba::white())?;
        ctx.FillEllipse(&ellipse(cx, cy, 98.0 * k), &back);
        ctx.DrawEllipse(&ellipse(cx, cy, 98.0 * k), &ink, 1.4 * k, None);
        for i in 0..60 {
            let turn = i as f32 / 60.0;
            let five = i % 5 == 0;
            ctx.DrawLine(
                at(if five { 86.0 } else { 90.0 }, turn),
                at(96.0, turn),
                if five { &big } else { &small },
                if five { 2.4 } else { 1.2 } * k,
                None,
            );
        }
        let second_turn = f32::from(second) / 60.0;
        let minute_turn = (f32::from(minute) + second_turn) / 60.0;
        let hour_turn = (f32::from(hour % 12) + f32::from(minute) / 60.0) / 12.0;
        ctx.DrawLine(at(0.0, 0.0), at(42.0, hour_turn), &ink, 4.2 * k, &round);
        ctx.DrawLine(at(0.0, 0.0), at(66.0, minute_turn), &ink, 3.0 * k, &round);
        ctx.DrawLine(
            at(-12.0, second_turn),
            at(74.0, second_turn),
            &needle,
            1.4 * k,
            None,
        );
        ctx.FillEllipse(&ellipse(cx, cy, 3.6 * k), &pin);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flip_cards_read_any_locale_time() {
        assert_eq!(digits("9:41"), ['0', '9', '4', '1']);
        assert_eq!(digits("21.05"), ['2', '1', '0', '5']);
        assert_eq!(digits(""), ['0', '0', '0', '0']);
    }

    #[test]
    fn ring_date_is_shortened() {
        assert_eq!(short_date("Sunday, December 20"), "Sun, Dec 20");
        assert_eq!(short_date("20 December"), "20 December");
    }

    #[test]
    fn newer_clocks_fit_on_a_small_screen() {
        let place = SceneBox {
            x: 0,
            y: 0,
            width: 1280,
            height: 720,
            scale: 1.0,
        };
        for style in [ClockStyle::Flip, ClockStyle::Dial, ClockStyle::Ring] {
            let l = Look::new(place, style, 100);
            assert!(l.left >= 0.0 && l.left + l.width as f32 <= 1280.0);
            assert!(l.top + l.height as f32 <= 720.0);
        }
    }
}
