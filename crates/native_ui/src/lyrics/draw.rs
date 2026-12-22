//! Draws the desktop lyrics like `app/src/routes/lyrics/+page.svelte` (theme
//! look: rise / static / karaoke). Sizes are CSS px = DIPs.
//!
//! ```text
//!  window (lyrics box, default 1200 × 260)      padding 28 40
//!  ┌──────────────────────────────────────────────────────────┐
//!  │                                                          │
//!  │          The current line, big and lit                   │  .now  size S, line-height 1.12, wght 720, wdth 92
//!  │              the next line, faded                        │  .next 0.56 S, line-height 1.2, wght 520, wdth 96
//!  └──────────────────────────────────────────────────────────┘  (bottom-center: the pair sits on the bottom edge)
//! ```
//! Each line is rasterised once when it arrives (glyphs + its text-shadow
//! layers into GPU bitmaps); a frame then only composites those bitmaps with
//! a translate, an opacity and, for karaoke, a clip. Nothing is drawn between
//! line changes except the karaoke fill.

use std::mem::ManuallyDrop;

use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::System::Com::*;
use windows::core::{Interface, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use crate::fonts::{Fonts, UiFont};
use crate::gpu::{self, Gpu};
use crate::motion::EASE;
use crate::{LyricsAlign, LyricsLook, LyricsStyle};

#[path = "song/mod.rs"]
pub(super) mod song;

#[path = "outline.rs"]
mod outline;

#[path = "stars.rs"]
pub(super) mod stars;

#[path = "pieces.rs"]
pub(super) mod pieces;

const PAD_X: f32 = 40.0;
const PAD_Y: f32 = 28.0;

/// `.now`
const NOW: LineStyle = LineStyle {
    size: 1.0,
    line_height: 1.12,
    weight: 720.0,
    width: 92.0,
    letter_spacing_em: -0.012,
};
/// `.next`
const NEXT: LineStyle = LineStyle {
    size: 0.56,
    line_height: 1.2,
    weight: 520.0,
    width: 96.0,
    letter_spacing_em: 0.0,
};
/// `.next { margin-top: 10px }`
const NEXT_GAP: f32 = 10.0;
/// The face CSS matching picks for 720 and for 520 in a fallback font that
/// has no weight axis (Nirmala UI for Gurmukhi / Devanagari has 400 and 700:
/// above 500 CSS looks heavier first, so both land on Bold).
const STATIC_WEIGHT: i32 = 700;
/// `text-wrap: balance` only balances up to this many lines (Chromium).
const BALANCE_MAX_LINES: u32 = 4;

/// One `p` of the page.
struct LineStyle {
    /// × `--lyrics-size`
    size: f32,
    line_height: f32,
    weight: f32,
    /// `font-stretch` %
    width: f32,
    letter_spacing_em: f32,
}

/// How far letters may reach outside their line box.
fn overhang(layout: &IDWriteTextLayout) -> f32 {
    let size = layout
        .cast::<IDWriteTextFormat>()
        .map_or(0.0, |f| unsafe { f.GetFontSize() });
    size * 0.3 + 4.0
}

/// A CSS text-shadow layer: (y offset, blur radius, color).
type Shadow = (f32, f32, D2D1_COLOR_F);

fn rgb(c: [u8; 3], a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c[0] as f32 / 255.0,
        g: c[1] as f32 / 255.0,
        b: c[2] as f32 / 255.0,
        a,
    }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

fn translation(x: f32, y: f32) -> Matrix3x2 {
    Matrix3x2 {
        M11: 1.0,
        M12: 0.0,
        M21: 0.0,
        M22: 1.0,
        M31: x,
        M32: y,
    }
}

fn tilt((x, y): (f32, f32), degrees: f32, dy: f32) -> Matrix3x2 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    Matrix3x2 {
        M11: cos,
        M12: sin,
        M21: -sin,
        M22: cos,
        M31: x * (1.0 - cos) + y * sin,
        M32: y * (1.0 - cos) - x * sin + dy,
    }
}

fn tint_white(color: [u8; 3], amount: f32, alpha: f32) -> D2D1_COLOR_F {
    rgb(
        color.map(|c| (255.0 + amount * (f32::from(c) - 255.0)).round() as u8),
        alpha,
    )
}

enum Face {
    Gradient(D2D1_COLOR_F),
    Sticker(f32, [[u8; 3]; 2]),
}

/// The exact curve of svelte's `cubicOut`, `1 - (1 - t)³` (not a bezier).
pub(crate) fn cubic_out(t: f32) -> f32 {
    let f = t.clamp(0.0, 1.0) - 1.0;
    f * f * f + 1.0
}

/// How one line change looks: `fly` in/out parameters of the page.
#[derive(Clone, Copy)]
pub(crate) struct Fly {
    pub y: f32,
    pub enter_ms: f32,
    pub leave_ms: f32,
}

impl Fly {
    pub fn of(style: LyricsStyle) -> Self {
        match style {
            LyricsStyle::Rise => Self {
                y: 46.0,
                enter_ms: 520.0,
                leave_ms: 420.0,
            },
            LyricsStyle::Bold | LyricsStyle::Outline | LyricsStyle::Sticker => Self {
                y: 40.0,
                enter_ms: 560.0,
                leave_ms: 420.0,
            },
            LyricsStyle::Static => Self {
                y: 0.0,
                enter_ms: 0.0,
                leave_ms: 0.0,
            },
            LyricsStyle::Karaoke => Self {
                y: 0.0,
                enter_ms: 160.0,
                leave_ms: 160.0,
            },
            LyricsStyle::Rain | LyricsStyle::Shards | LyricsStyle::Code => Self {
                y: 18.0,
                enter_ms: 0.0,
                leave_ms: 420.0,
            },
            LyricsStyle::Melt => Self {
                y: -58.0,
                enter_ms: 0.0,
                leave_ms: 420.0,
            },
            LyricsStyle::Stars => Self {
                y: 0.0,
                enter_ms: 520.0,
                leave_ms: 700.0,
            },
            // The song-wide styles move their own lines.
            _ => Self {
                y: 0.0,
                enter_ms: 0.0,
                leave_ms: 0.0,
            },
        }
    }

    /// svelte `fly` intro at `ms`: (translate y, opacity).
    pub fn enter(&self, ms: f32) -> (f32, f32) {
        if self.enter_ms <= 0.0 {
            return (0.0, 1.0);
        }
        let t = cubic_out(ms / self.enter_ms);
        ((1.0 - t) * self.y, t)
    }

    /// svelte `fly` outro at `ms` (svelte runs t = 1 − easing(p)): the page
    /// gives `y: -46` for rise.
    pub fn leave(&self, ms: f32) -> (f32, f32) {
        if self.leave_ms <= 0.0 {
            return (0.0, 0.0);
        }
        let t = 1.0 - cubic_out(ms / self.leave_ms);
        ((1.0 - t) * -self.y, t)
    }
}

/// `.stage { transition: opacity 700ms ease }`
pub(crate) const STAGE_MS: f32 = 700.0;

pub(crate) fn stage_ease(t: f32) -> f32 {
    EASE.at(t)
}

/// A baked bitmap and where its top-left goes (DIPs, on device pixels).
pub(crate) struct Baked {
    bmp: ID2D1Bitmap1,
    x: f32,
    y: f32,
}

/// One current line (+ next) laid out and rasterised.
pub(crate) struct Pair {
    pub(in crate::lyrics) pieces: Option<pieces::Pieces>,
    /// The current line's text-shadow layers.
    now_glow: Option<Baked>,
    now_angle: f32,
    next_angle: f32,
    pivot: (f32, f32),
    /// The current line's glyphs, white.
    now_text: Baked,
    /// The next line: its shadow and its 50 % white text.
    next: Option<Baked>,
    /// `.now.gap` (an empty line, drawn as "♪" at 60 %).
    gap: bool,
    /// The `.now` box for the karaoke sweep (x, width), DIPs.
    sweep: (f32, f32),
    /// Vertical span of the `.now` box (with shadow room) for its clip.
    now_span: (f32, f32),
}

/// The GPU device, factories and fonts; made once per lyrics thread.
pub(crate) struct Painter {
    pub gpu: Gpu,
    dw: IDWriteFactory5,
    fonts: Fonts,
}

impl Painter {
    pub fn new() -> Result<Self> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let gpu = Gpu::new()?;
            let dw: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let fonts = Fonts::new(&dw)?;
            Ok(Self { gpu, dw, fonts })
        }
    }

    /// Lays out and rasterises one line pair for a `size` (logical) box.
    pub fn prepare(
        &mut self,
        line: &crate::LyricLine,
        timing: (f32, f32),
        alternate: bool,
        next: Option<&str>,
        look: &LyricsLook,
        (size, scale): ((f32, f32), f32),
    ) -> Result<Pair> {
        let font = self.fonts.ui_font(&look.font)?;
        let content_w = (size.0 - 2.0 * PAD_X).max(1.0);
        let gap = line.text.trim().is_empty();
        let now_text = if gap { "♪" } else { &line.text };
        let next_text = next.map(|t| if t.is_empty() { "♪" } else { t });

        let now_style = match look.style {
            LyricsStyle::Bold => LineStyle {
                weight: 780.0,
                width: 78.0,
                line_height: 1.06,
                ..NOW
            },
            LyricsStyle::Outline => LineStyle {
                weight: 700.0,
                width: 75.0,
                line_height: 1.06,
                ..NOW
            },
            LyricsStyle::Sticker => LineStyle {
                weight: 800.0,
                width: 75.0,
                line_height: 1.06,
                ..NOW
            },
            _ => NOW,
        };
        let next_style = match look.style {
            LyricsStyle::Bold | LyricsStyle::Outline => LineStyle {
                weight: 560.0,
                width: 88.0,
                ..NEXT
            },
            LyricsStyle::Sticker => LineStyle {
                weight: 700.0,
                width: 88.0,
                ..NEXT
            },
            _ => NEXT,
        };
        let next_style = LineStyle {
            size: look.next_ratio,
            ..next_style
        };
        let inner_h = size.1 - 2.0 * PAD_Y;
        // Wallpaper lines (a small next line) get the page's wider gap.
        let gap_of = |s: f32| {
            if look.next_ratio < 0.5 {
                (s * 0.22).max(NEXT_GAP)
            } else {
                NEXT_GAP
            }
        };
        // Big type in a small box, or one very long word: shrink to fit
        // rather than cut letters off.
        let mut s = look.size;
        let mut tries = 0;
        let (now_layout, now_w, now_h, next_layout, pair_h) = loop {
            let (now_layout, now_w, now_h) =
                self.layout(now_text, &font, &now_style, s, content_w)?;
            let next_layout = match next_text {
                Some(t) => Some(self.layout(t, &font, &next_style, s, content_w)?),
                None => None,
            };
            let pair_h = now_h + next_layout.as_ref().map_or(0.0, |(_, _, h)| gap_of(s) + h);
            let word_w = unsafe { now_layout.DetermineMinWidth()? };
            let fit = (inner_h / pair_h.max(1.0)).min(content_w / word_w.max(1.0));
            if fit >= 1.0 || tries == 4 || s <= 12.0 {
                break (now_layout, now_w, now_h, next_layout, pair_h);
            }
            s = (s * fit * 0.98).max(12.0);
            tries += 1;
        };
        let top = PAD_Y
            + match look.align {
                LyricsAlign::Top => 0.0,
                LyricsAlign::Center => (inner_h - pair_h) / 2.0,
                LyricsAlign::Bottom => inner_h - pair_h,
            };
        // Centered lines: the balanced layout box sits in the middle.
        let now_x = PAD_X + (content_w - now_w) / 2.0;

        let [c1, c2] = look.colors;
        // text-shadow, first listed = on top; painted last-to-first.
        let standard = [
            (2.0, 14.0, rgb([0, 0, 0], 0.55)),
            (0.0, 54.0, rgb(c2, 0.45)),
            (0.0, 22.0, rgb(c1, 0.75)),
        ];
        // `filter: drop-shadow` blurs are twice as wide as `text-shadow` ones.
        let bold = [
            (4.0, 36.0, rgb([0, 0, 0], 0.45)),
            (0.0, 52.0, rgb(c1, 0.55)),
        ];
        let hollow = [(0.0, 80.0, rgb(c2, 0.50)), (0.0, 24.0, rgb(c1, 0.8))];
        let glow: &[Shadow] = match look.style {
            LyricsStyle::Bold => &bold,
            LyricsStyle::Outline => &hollow,
            LyricsStyle::Sticker => &[],
            _ => &standard,
        };
        let at = rect(now_x, top, now_w, now_h);
        let now_glow = match look.style {
            _ if glow.is_empty() => None,
            // Hollow letters glow from their line only, not from inside.
            LyricsStyle::Outline => {
                Some(self.bake_outline(&now_layout, at, scale, (2.0, 1.0), glow)?)
            }
            _ => Some(self.bake(&now_layout, now_x, top, now_w, now_h, glow, None, scale)?),
        };
        let white = rgb([255, 255, 255], 1.0);
        let now_text_bmp = match look.style {
            LyricsStyle::Bold => self.bake_face(
                &now_layout,
                at,
                scale,
                Face::Gradient(tint_white(c1, 0.45, 1.0)),
            )?,
            LyricsStyle::Outline => self.bake_outline(&now_layout, at, scale, (2.0, 0.92), &[])?,
            LyricsStyle::Sticker => {
                self.bake_face(&now_layout, at, scale, Face::Sticker(s, [c1, c2]))?
            }
            _ => self.bake(
                &now_layout,
                now_x,
                top,
                now_w,
                now_h,
                &[],
                Some(white),
                scale,
            )?,
        };
        let next = match &next_layout {
            Some((layout, w, h)) => {
                let x = PAD_X + (content_w - w) / 2.0;
                let y = top + now_h + gap_of(s);
                Some(match look.style {
                    LyricsStyle::Outline => {
                        self.bake_outline(layout, rect(x, y, *w, *h), scale, (1.0, 0.40), &[])?
                    }
                    _ => {
                        let color = if look.style == LyricsStyle::Sticker {
                            tint_white(c1, 0.50, 0.80)
                        } else {
                            rgb([255, 255, 255], 0.5)
                        };
                        self.bake(
                            layout,
                            x,
                            y,
                            *w,
                            *h,
                            &[(2.0, 10.0, rgb([0, 0, 0], 0.6))],
                            Some(color),
                            scale,
                        )?
                    }
                })
            }
            None => None,
        };
        let (now_angle, next_angle) = if look.style == LyricsStyle::Sticker && !gap {
            (if alternate { 1.6 } else { -2.2 }, -1.0)
        } else {
            (0.0, 0.0)
        };
        let reach = glow
            .iter()
            .map(|(dy, blur, _)| blur * 1.5 + dy.abs())
            .fold(54.0 * 1.5, f32::max)
            + 4.0;
        let pieces = if !gap
            && matches!(
                look.style,
                LyricsStyle::Rain | LyricsStyle::Shards | LyricsStyle::Code | LyricsStyle::Melt
            ) {
            pieces::Pieces::prepare(
                self,
                &now_layout,
                line,
                timing,
                rect(now_x, top, now_w, now_h),
                (
                    &LyricsLook {
                        size: s,
                        ..look.clone()
                    },
                    scale,
                ),
            )?
        } else {
            None
        };
        Ok(Pair {
            pieces,
            now_glow,
            now_angle,
            next_angle,
            pivot: (size.0 / 2.0, top + now_h / 2.0),
            now_text: now_text_bmp,
            next,
            gap,
            sweep: (PAD_X, content_w),
            now_span: (top - reach, top + now_h + reach),
        })
    }

    /// A text layout for one `p`, balanced and centered like the page.
    /// Returns (layout, box width, box height).
    fn layout(
        &mut self,
        text: &str,
        font: &UiFont,
        st: &LineStyle,
        lyrics_size: f32,
        max_w: f32,
    ) -> Result<(IDWriteTextLayout, f32, f32)> {
        let px = st.size * lyrics_size;
        // `font-optical-sizing: auto`, as the browser does: big type uses
        // the font's display shapes.
        let font = &self.fonts.optical(font, px)?;
        unsafe {
            let fmt = self.dw.CreateTextFormat(
                &font.family,
                font.collection.as_ref(),
                DWRITE_FONT_WEIGHT(STATIC_WEIGHT),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                px,
                w!("en-us"),
            )?;
            fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WHOLE_WORD)?;
            if let Some(fb) = &font.fallback {
                fmt.cast::<IDWriteTextFormat1>()?.SetFontFallback(fb)?;
            }
            // Numeric line-height: Chromium's rounded ascent/descent of the
            // primary font, half the leading (floored) above.
            let (ascent, descent) = self.ascent_descent(font, px)?;
            let lh = quantize(st.line_height * px);
            let baseline = ascent + ((lh - ascent - descent) / 2.0).floor();
            fmt.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, lh, baseline)?;

            let wide: Vec<u16> = text.encode_utf16().collect();
            let layout = self.dw.CreateTextLayout(&wide, &fmt, max_w, 10_000.0)?;
            let all = DWRITE_TEXT_RANGE {
                startPosition: 0,
                length: wide.len() as u32,
            };
            if st.letter_spacing_em != 0.0 {
                layout.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(
                    0.0,
                    st.letter_spacing_em * px,
                    0.0,
                    all,
                )?;
            }
            if !font.variable.is_empty() {
                let axes = [
                    DWRITE_FONT_AXIS_VALUE {
                        axisTag: DWRITE_FONT_AXIS_TAG_WEIGHT,
                        value: st.weight,
                    },
                    DWRITE_FONT_AXIS_VALUE {
                        axisTag: DWRITE_FONT_AXIS_TAG_WIDTH,
                        value: st.width,
                    },
                ];
                let l4 = layout.cast::<IDWriteTextLayout4>()?;
                for range in covered_runs(text, font) {
                    l4.SetFontAxisValues(&axes, range)?;
                }
            }
            // text-wrap: balance — the narrowest box with the same line count.
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            let lines = m.lineCount;
            let mut box_w = max_w;
            if lines > 1 && lines <= BALANCE_MAX_LINES {
                let (mut lo, mut hi) = (max_w / lines as f32 * 0.5, max_w);
                for _ in 0..14 {
                    let mid = (lo + hi) / 2.0;
                    layout.SetMaxWidth(mid)?;
                    layout.GetMetrics(&mut m)?;
                    if m.lineCount <= lines {
                        hi = mid;
                    } else {
                        lo = mid;
                    }
                }
                box_w = hi;
                layout.SetMaxWidth(box_w)?;
            }
            Ok((layout, box_w, lh * lines as f32))
        }
    }

    /// Rounded ascent and descent of the font's primary face at `px`.
    fn ascent_descent(&self, font: &UiFont, px: f32) -> Result<(f32, f32)> {
        unsafe {
            let face = match font.variable.first() {
                Some(f) => f.clone(),
                None => {
                    let mut c = None;
                    IDWriteFactory::GetSystemFontCollection(&self.dw, &mut c, false)?;
                    let c = c.expect("system fonts");
                    let (mut i, mut found) = (0u32, windows::core::BOOL(0));
                    c.FindFamilyName(&font.family, &mut i, &mut found)?;
                    c.GetFontFamily(if found.as_bool() { i } else { 0 })?
                        .GetFirstMatchingFont(
                            DWRITE_FONT_WEIGHT(STATIC_WEIGHT),
                            DWRITE_FONT_STRETCH_NORMAL,
                            DWRITE_FONT_STYLE_NORMAL,
                        )?
                }
            };
            let mut m = DWRITE_FONT_METRICS::default();
            face.GetMetrics(&mut m);
            let em = m.designUnitsPerEm as f32;
            Ok((
                (m.ascent as f32 / em * px).round(),
                (m.descent as f32 / em * px).round(),
            ))
        }
    }

    /// Rasterises a laid-out line: its shadows (and its text, if `text` is
    /// given) into a bitmap whose top-left sits on a device pixel.
    #[allow(clippy::too_many_arguments)]
    fn bake(
        &self,
        layout: &IDWriteTextLayout,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        shadows: &[Shadow],
        text: Option<D2D1_COLOR_F>,
        scale: f32,
    ) -> Result<Baked> {
        unsafe {
            let ctx = &self.gpu.ctx;
            // Room for the widest blur (3 σ, σ = blur / 2) and the offset.
            let reach = shadows
                .iter()
                .map(|(dy, blur, _)| blur * 1.5 + dy.abs())
                .fold(2.0f32, f32::max)
                .ceil();
            // Top-left on a whole device pixel, so a resting line is sharp.
            let left = ((x - reach) * scale).floor() / scale;
            let top = ((y - reach) * scale).floor() / scale;
            let pw = ((w + 2.0 * reach) * scale).ceil() as u32 + 2;
            let ph = ((h + 2.0 * reach) * scale).ceil() as u32 + 2;
            let mut props = gpu::target_props(scale, false);
            props.bitmapOptions = D2D1_BITMAP_OPTIONS_TARGET;
            let bmp = ctx.CreateBitmap(
                D2D_SIZE_U {
                    width: pw,
                    height: ph,
                },
                None,
                0,
                &props,
            )?;
            let origin = Vector2 {
                X: x - left,
                Y: y - top,
            };
            let white = ctx.CreateSolidColorBrush(&rgb([255, 255, 255], 1.0), None)?;
            let glyphs = if shadows.is_empty() {
                None
            } else {
                let list = ctx.CreateCommandList()?;
                ctx.SetTarget(&list);
                ctx.SetDpi(96.0 * scale, 96.0 * scale);
                ctx.BeginDraw();
                ID2D1RenderTarget::DrawTextLayout(
                    ctx,
                    origin,
                    layout,
                    &white,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
                ctx.EndDraw(None, None)?;
                list.Close()?;
                Some(list)
            };
            ctx.SetTarget(&bmp);
            ctx.SetDpi(96.0 * scale, 96.0 * scale);
            ctx.BeginDraw();
            ctx.Clear(Some(&D2D1_COLOR_F::default()));
            if let Some(glyphs) = &glyphs {
                for (dy, blur, color) in shadows {
                    let fx = ctx.CreateEffect(&CLSID_D2D1Shadow)?;
                    fx.SetInput(0, glyphs, true);
                    fx.SetValue(
                        D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION.0 as u32,
                        D2D1_PROPERTY_TYPE_FLOAT,
                        &(blur / 2.0).to_le_bytes(),
                    )?;
                    let mut c = Vec::with_capacity(16);
                    for v in [color.r, color.g, color.b, color.a] {
                        c.extend_from_slice(&v.to_le_bytes());
                    }
                    fx.SetValue(
                        D2D1_SHADOW_PROP_COLOR.0 as u32,
                        D2D1_PROPERTY_TYPE_VECTOR4,
                        &c,
                    )?;
                    let out = fx.GetOutput()?;
                    ctx.DrawImage(
                        &out,
                        Some(&Vector2 { X: 0.0, Y: *dy }),
                        None,
                        D2D1_INTERPOLATION_MODE_LINEAR,
                        D2D1_COMPOSITE_MODE_SOURCE_OVER,
                    );
                }
            }
            if let Some(color) = text {
                let brush = ctx.CreateSolidColorBrush(&color, None)?;
                ID2D1RenderTarget::DrawTextLayout(
                    ctx,
                    origin,
                    layout,
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                );
            }
            ctx.EndDraw(None, None)?;
            ctx.SetTarget(None);
            Ok(Baked {
                bmp,
                x: left,
                y: top,
            })
        }
    }

    fn bake_face(
        &self,
        layout: &IDWriteTextLayout,
        bounds: D2D_RECT_F,
        scale: f32,
        face: Face,
    ) -> Result<Baked> {
        let ctx = &self.gpu.ctx;
        let reach = match &face {
            Face::Sticker(size, _) => size * 0.42 + 4.0,
            _ => overhang(layout),
        };
        let x = ((bounds.left - reach) * scale).floor() / scale;
        let y = ((bounds.top - reach) * scale).floor() / scale;
        let origin = Vector2 {
            X: bounds.left - x,
            Y: bounds.top - y,
        };
        let height = bounds.bottom - bounds.top;
        let white = rgb([255, 255, 255], 1.0);
        unsafe {
            let mut props = gpu::target_props(scale, false);
            props.bitmapOptions = D2D1_BITMAP_OPTIONS_TARGET;
            let bmp = ctx.CreateBitmap(
                D2D_SIZE_U {
                    width: ((bounds.right - x + reach) * scale).ceil() as u32,
                    height: ((bounds.bottom - y + reach) * scale).ceil() as u32,
                },
                None,
                0,
                &props,
            )?;
            match face {
                Face::Gradient(bottom) => {
                    let stops = ID2D1RenderTarget::CreateGradientStopCollection(
                        ctx,
                        &[
                            D2D1_GRADIENT_STOP {
                                position: 0.35,
                                color: white,
                            },
                            D2D1_GRADIENT_STOP {
                                position: 1.0,
                                color: bottom,
                            },
                        ],
                        D2D1_GAMMA_2_2,
                        D2D1_EXTEND_MODE_CLAMP,
                    )?;
                    let brush = ctx.CreateLinearGradientBrush(
                        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: origin,
                            endPoint: Vector2 {
                                X: origin.X,
                                Y: origin.Y + height,
                            },
                        },
                        None,
                        &stops,
                    )?;
                    ctx.SetTarget(&bmp);
                    ctx.SetDpi(96.0 * scale, 96.0 * scale);
                    ctx.BeginDraw();
                    ctx.Clear(Some(&D2D1_COLOR_F::default()));
                    ID2D1RenderTarget::DrawTextLayout(
                        ctx,
                        origin,
                        layout,
                        &brush,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }
                Face::Sticker(size, [c1, c2]) => {
                    let shadow = self.bake(
                        layout,
                        bounds.left,
                        bounds.top,
                        bounds.right - bounds.left,
                        height,
                        &[(size * 0.16, size * 0.18, rgb([0, 0, 0], 0.45))],
                        None,
                        scale,
                    )?;
                    let brush = ctx.CreateSolidColorBrush(&white, None)?;
                    ctx.SetTarget(&bmp);
                    ctx.SetDpi(96.0 * scale, 96.0 * scale);
                    ctx.BeginDraw();
                    ctx.Clear(Some(&D2D1_COLOR_F::default()));
                    ctx.SetTransform(&translation(shadow.x - x + size * 0.16, shadow.y - y));
                    let size_dip = shadow.bmp.GetSize();
                    ctx.DrawBitmap(
                        &shadow.bmp,
                        Some(&rect(0.0, 0.0, size_dip.width, size_dip.height)),
                        1.0,
                        D2D1_INTERPOLATION_MODE_LINEAR,
                        None,
                        None,
                    );
                    ctx.SetTransform(&translation(0.0, 0.0));
                    for (off, color) in [(0.10, rgb(c2, 1.0)), (0.05, rgb(c1, 1.0)), (0.0, white)] {
                        let shift = off * size;
                        brush.SetColor(&color);
                        ID2D1RenderTarget::DrawTextLayout(
                            ctx,
                            Vector2 {
                                X: origin.X + shift,
                                Y: origin.Y + shift,
                            },
                            layout,
                            &brush,
                            D2D1_DRAW_TEXT_OPTIONS_NONE,
                        );
                    }
                }
            }
            let result = ctx.EndDraw(None, None);
            ctx.SetTarget(None);
            result?;
            Ok(Baked { bmp, x, y })
        }
    }

    /// A hollow line: the letters' outline, `width` px thick. With
    /// `shadows` it bakes only the glow that line casts.
    fn bake_outline(
        &self,
        layout: &IDWriteTextLayout,
        bounds: D2D_RECT_F,
        scale: f32,
        (width, alpha): (f32, f32),
        shadows: &[Shadow],
    ) -> Result<Baked> {
        let ctx = &self.gpu.ctx;
        let reach = shadows
            .iter()
            .map(|(dy, blur, _)| blur * 1.5 + dy.abs())
            .fold(overhang(layout), f32::max)
            .ceil();
        let x = ((bounds.left - reach) * scale).floor() / scale;
        let y = ((bounds.top - reach) * scale).floor() / scale;
        let letters =
            outline::geometry(&self.gpu.factory, layout, (bounds.left - x, bounds.top - y))?;
        unsafe {
            let join = ID2D1Factory::CreateStrokeStyle(
                &self.gpu.factory,
                &D2D1_STROKE_STYLE_PROPERTIES {
                    lineJoin: D2D1_LINE_JOIN_MITER_OR_BEVEL,
                    miterLimit: 2.0,
                    ..Default::default()
                },
                None,
            )?;
            let white = ctx.CreateSolidColorBrush(&rgb([255, 255, 255], 1.0), None)?;
            let mut props = gpu::target_props(scale, false);
            props.bitmapOptions = D2D1_BITMAP_OPTIONS_TARGET;
            let bmp = ctx.CreateBitmap(
                D2D_SIZE_U {
                    width: ((bounds.right - x + reach) * scale).ceil() as u32,
                    height: ((bounds.bottom - y + reach) * scale).ceil() as u32,
                },
                None,
                0,
                &props,
            )?;
            let line = ctx.CreateCommandList()?;
            ctx.SetTarget(&line);
            ctx.SetDpi(96.0 * scale, 96.0 * scale);
            ctx.BeginDraw();
            ctx.DrawGeometry(&letters, &white, width, &join);
            ctx.EndDraw(None, None)?;
            line.Close()?;
            ctx.SetTarget(&bmp);
            ctx.SetDpi(96.0 * scale, 96.0 * scale);
            ctx.BeginDraw();
            ctx.Clear(Some(&D2D1_COLOR_F::default()));
            for (dy, blur, color) in shadows {
                let fx = ctx.CreateEffect(&CLSID_D2D1Shadow)?;
                fx.SetInput(0, &line, true);
                fx.SetValue(
                    D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION.0 as u32,
                    D2D1_PROPERTY_TYPE_FLOAT,
                    &(blur / 2.0).to_le_bytes(),
                )?;
                let mut c = Vec::with_capacity(16);
                for v in [color.r, color.g, color.b, color.a] {
                    c.extend_from_slice(&v.to_le_bytes());
                }
                fx.SetValue(
                    D2D1_SHADOW_PROP_COLOR.0 as u32,
                    D2D1_PROPERTY_TYPE_VECTOR4,
                    &c,
                )?;
                ctx.DrawImage(
                    &fx.GetOutput()?,
                    Some(&Vector2 { X: 0.0, Y: *dy }),
                    None,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    D2D1_COMPOSITE_MODE_SOURCE_OVER,
                );
            }
            if shadows.is_empty() {
                white.SetOpacity(alpha);
                ctx.DrawGeometry(&letters, &white, width, &join);
            }
            let result = ctx.EndDraw(None, None);
            ctx.SetTarget(None);
            result?;
            Ok(Baked { bmp, x, y })
        }
    }

    /// Draws one pair at `dy` with `opacity` (a CSS group opacity); `fill`
    /// is the karaoke sweep (0..1) or `None` for a plain white line.
    /// Call between BeginDraw / EndDraw.
    pub fn draw_pair(
        &self,
        p: &Pair,
        dy: f32,
        opacity: f32,
        fill: Option<f32>,
        elapsed: Option<f32>,
    ) -> Result<()> {
        if opacity <= 0.0 {
            return Ok(());
        }
        unsafe {
            let ctx = &self.gpu.ctx;
            ctx.SetTransform(&translation(0.0, dy));
            let group = opacity < 1.0;
            if group {
                push_opacity(ctx, opacity);
            }
            if p.now_angle != 0.0 {
                ctx.SetTransform(&tilt(p.pivot, p.now_angle, dy));
            }
            // .now (its own 60 % for a gap line)
            let gap = p.gap;
            if gap {
                push_opacity(ctx, 0.6);
            }
            if let Some(pieces) = &p.pieces {
                pieces.decorate(ctx);
            }
            if let Some((pieces, elapsed)) = p
                .pieces
                .as_ref()
                .zip(elapsed)
                .filter(|(pieces, elapsed)| !pieces.settled(*elapsed))
            {
                pieces.paint(ctx, p, dy, elapsed);
                ctx.SetTransform(&translation(0.0, dy));
            } else {
                if let Some(glow) = &p.now_glow {
                    draw_baked(ctx, glow, 1.0, None);
                }
                match fill {
                    Some(f) if !gap => {
                        let edge = p.sweep.0 + f.clamp(0.0, 1.0) * p.sweep.1;
                        let (top, bottom) = p.now_span;
                        draw_baked(
                            ctx,
                            &p.now_text,
                            1.0,
                            Some(rect(-1e5, top, edge + 1e5, bottom - top)),
                        );
                        draw_baked(
                            ctx,
                            &p.now_text,
                            0.34,
                            Some(rect(edge, top, 1e6, bottom - top)),
                        );
                    }
                    _ => draw_baked(ctx, &p.now_text, 1.0, None),
                }
            }
            if gap {
                ctx.PopLayer();
            }
            if let Some(next) = &p.next {
                if p.next_angle != 0.0 {
                    ctx.SetTransform(&tilt(
                        (p.pivot.0, next.y + next.bmp.GetSize().height / 2.0),
                        p.next_angle,
                        dy,
                    ));
                }
                draw_baked(ctx, next, 1.0, None);
            }
            if group {
                ctx.PopLayer();
            }
            ctx.SetTransform(&translation(0.0, 0.0));
        }
        Ok(())
    }
}

/// Chromium keeps lengths in 1/64 px.
fn quantize(v: f32) -> f32 {
    (v * 64.0).floor() / 64.0
}

/// UTF-16 ranges of characters the variable faces draw (they get the exact
/// axis values; the rest falls back like CSS does).
fn covered_runs(text: &str, font: &UiFont) -> Vec<DWRITE_TEXT_RANGE> {
    let mut out = Vec::new();
    let mut pos = 0u32;
    let mut run: Option<u32> = None;
    for ch in text.chars() {
        match (font.covers(ch), run) {
            (true, None) => run = Some(pos),
            (false, Some(start)) => {
                out.push(DWRITE_TEXT_RANGE {
                    startPosition: start,
                    length: pos - start,
                });
                run = None;
            }
            _ => {}
        }
        pos += ch.len_utf16() as u32;
    }
    if let Some(start) = run {
        out.push(DWRITE_TEXT_RANGE {
            startPosition: start,
            length: pos - start,
        });
    }
    out
}

pub(crate) unsafe fn push_opacity(ctx: &ID2D1DeviceContext5, opacity: f32) {
    unsafe {
        ctx.PushLayer(
            &D2D1_LAYER_PARAMETERS1 {
                contentBounds: rect(-1e6, -1e6, 2e6, 2e6),
                geometricMask: ManuallyDrop::new(None),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: translation(0.0, 0.0),
                opacity,
                opacityBrush: ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            },
            None,
        );
    }
}

unsafe fn draw_baked(ctx: &ID2D1DeviceContext5, b: &Baked, opacity: f32, clip: Option<D2D_RECT_F>) {
    unsafe {
        if let Some(c) = clip {
            ctx.PushAxisAlignedClip(&c, D2D1_ANTIALIAS_MODE_ALIASED);
        }
        let size = b.bmp.GetSize();
        ctx.DrawBitmap(
            &b.bmp,
            Some(&rect(b.x, b.y, size.width, size.height)),
            opacity,
            D2D1_INTERPOLATION_MODE_LINEAR,
            None,
            None,
        );
        if clip.is_some() {
            ctx.PopAxisAlignedClip();
        }
    }
}

/// Window size in device pixels for a logical box.
pub(crate) fn device_size(size: (f32, f32), scale: f32) -> (u32, u32) {
    (
        ((size.0 * scale).round() as u32).max(1),
        ((size.1 * scale).round() as u32).max(1),
    )
}

/// The monitor a physical rect is mostly on: x, y, width, height.
pub(crate) fn screen_of([x, y, w, h]: [i32; 4]) -> Option<[i32; 4]> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::*;
    let rect = RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let monitor = MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut info).as_bool().then(|| {
            let m = info.rcMonitor;
            [m.left, m.top, m.right - m.left, m.bottom - m.top]
        })
    }
}

/// Offscreen frames of a song-wide style: plays up to `t` at 30 fps (so
/// camera moves, petals and messages have built up), then reads the picture.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_song_rgba(
    lines: &[crate::LyricLine],
    look: &LyricsLook,
    (title, artist): (&str, &str),
    size: (f32, f32),
    area: [f32; 4],
    scale: f32,
    t: f32,
    bg: [u8; 3],
) -> Result<(u32, u32, Vec<u8>)> {
    unsafe {
        let mut p = Painter::new()?;
        let (w, h) = device_size(size, scale);
        let mut props = gpu::target_props(scale, false);
        props.bitmapOptions = D2D1_BITMAP_OPTIONS_TARGET;
        let target = p.gpu.ctx.CreateBitmap(
            D2D_SIZE_U {
                width: w,
                height: h,
            },
            None,
            0,
            &props,
        )?;
        let mut art = song::SongArt::new(&p, look.style)?;
        let step = 1.0 / 30.0;
        for k in (0..=90).rev() {
            let at = t - k as f32 * step;
            let input = song::Input {
                lines,
                look,
                title,
                artist,
                duration: lines.last().map(|l| (l.time_ms / 1000.0) as f32 + 12.0),
                t: at,
                playing: true,
                reduced: false,
                // A kick now and then, as with music.
                pulse: (1.0 - (at.rem_euclid(0.5)) / 0.45).max(0.0).powi(3) * 0.7,
                area,
                size,
                scale,
            };
            art.draw(&mut p, &target, 1.0, Some(rgb(bg, 1.0)), &input, Some(step))?;
        }
        let out = gpu::read_rgba(&p.gpu.ctx, &target, w, h, scale)?;
        Ok((w, h, out))
    }
}

/// Offscreen frame for the side-by-side check.
pub(crate) fn render_rgba(
    now: &str,
    next: Option<&str>,
    look: &LyricsLook,
    size: (f32, f32),
    scale: f32,
    moment: crate::LyricsMoment,
    bg: [u8; 3],
) -> Result<(u32, u32, Vec<u8>)> {
    unsafe {
        let mut p = Painter::new()?;
        let line = crate::LyricLine {
            time_ms: 0.0,
            text: now.into(),
            words: Vec::new(),
        };
        let (elapsed, duration) = match moment {
            crate::LyricsMoment::Stars {
                elapsed_ms,
                duration_ms,
            } => (elapsed_ms, duration_ms),
            crate::LyricsMoment::Enter(ms) => (ms, 4000.0),
            crate::LyricsMoment::Leave(ms) => (4000.0 + ms, 4000.0),
            crate::LyricsMoment::Fill(_) => (4000.0, 4000.0),
        };
        let sky = if look.style == LyricsStyle::Stars && !stars::long_line(&line) {
            Some(stars::Stars::prepare(
                &mut p,
                Some(&line),
                0,
                (duration, 1.0),
                look,
                size,
                scale,
            )?)
        } else {
            None
        };
        let pair = if sky.is_none() {
            Some(p.prepare(&line, (duration, 1.0), false, next, look, (size, scale))?)
        } else {
            None
        };
        let (w, h) = device_size(size, scale);
        let mut props = gpu::target_props(scale, false);
        props.bitmapOptions = D2D1_BITMAP_OPTIONS_TARGET;
        let target = p.gpu.ctx.CreateBitmap(
            D2D_SIZE_U {
                width: w,
                height: h,
            },
            None,
            0,
            &props,
        )?;
        let ctx = &p.gpu.ctx;
        ctx.SetTarget(&target);
        ctx.SetDpi(96.0 * scale, 96.0 * scale);
        ctx.BeginDraw();
        ctx.Clear(Some(&rgb(bg, 1.0)));
        let fly = Fly::of(look.style);
        let karaoke = look.style == LyricsStyle::Karaoke;
        let (dy, op, fill) = match moment {
            crate::LyricsMoment::Enter(ms) => {
                let (dy, op) = fly.enter(ms);
                (dy, op, karaoke.then_some(0.0))
            }
            crate::LyricsMoment::Leave(ms) => {
                let (dy, op) = fly.leave(ms);
                (dy, op, karaoke.then_some(1.0))
            }
            crate::LyricsMoment::Fill(f) => (0.0, 1.0, karaoke.then_some(f)),
            crate::LyricsMoment::Stars { .. } => (0.0, 1.0, None),
        };
        if let Some(sky) = sky {
            let leaving = match moment {
                crate::LyricsMoment::Leave(ms) => Some(ms),
                _ => None,
            };
            let enter = match moment {
                crate::LyricsMoment::Enter(ms) => ms,
                _ => 520.0,
            };
            sky.paint(ctx, elapsed, enter, leaving, false);
        } else if let Some(pair) = pair {
            p.draw_pair(&pair, dy, op, fill, Some(elapsed))?;
        }
        ctx.EndDraw(None, None)?;
        ctx.SetTarget(None);
        let out = gpu::read_rgba(ctx, &target, w, h, scale)?;
        Ok((w, h, out))
    }
}

#[cfg(test)]
mod face_tests {
    use super::*;

    #[test]
    fn sticker_tilt_preserves_the_pivot_during_the_line_transition() {
        let (x, y, dy) = (600.0, 130.0, 20.0);
        for degrees in [-2.2, 1.6] {
            let m = tilt((x, y), degrees, dy);
            assert!((x * m.M11 + y * m.M21 + m.M31 - x).abs() < 0.001);
            assert!((x * m.M12 + y * m.M22 + m.M32 - y - dy).abs() < 0.001);
        }
    }
}
