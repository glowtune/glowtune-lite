//! The wallpaper clock is baked separately from the art and shader.

use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{Interface, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use super::wall::{Layer, Motion, d2d};
use crate::color::{Rgba, mix};
use crate::fonts::{Fonts, UiFont};
use crate::gpu::{self, Gpu};
use crate::{ClockStyle, SceneBox, SceneClock, spot};

/// The part of the screen the clock is seen in, device px.
pub(crate) fn area(
    place: SceneBox,
    style: ClockStyle,
    at: Option<[u16; 2]>,
    size: u16,
) -> [f32; 4] {
    let [x, y, w, h] = match style {
        ClockStyle::Flip | ClockStyle::Dial | ClockStyle::Ring => {
            super::clock_looks::seen(place, style, size)
        }
        _ => Layout::new(place, style, size).seen(place),
    };
    let (x, y) = at.map_or((x, y), |at| spot::placed(place, (w, h), at));
    [x, y, w, h]
}

pub(super) struct Painter {
    dw: IDWriteFactory5,
    pub(super) digits: IDWriteFontResource,
    pub(super) factory: ID2D1Factory1,
    labels: UiFont,
    _fonts: Fonts,
}

struct Layout {
    /// How much bigger than usual (1 = usual).
    k: f32,
    left: f32,
    top: f32,
    width: u32,
    height: u32,
    face: f32,
    date: f32,
    date_y: f32,
    baseline: f32,
    suffix: f32,
    suffix_y: f32,
    /// The widest time in this style, as a multiple of `face`.
    wide: f32,
}

impl Layout {
    /// What is seen of it at its usual place: the digits with the date over
    /// them and AM / PM under. The picture itself has wider empty sides.
    fn seen(&self, place: SceneBox) -> [f32; 4] {
        let screen = place.width as f32;
        let width = (self.face * self.wide).ceil().min(screen);
        let bottom = self.suffix_y + self.suffix * 1.4;
        [
            ((screen - width) * 0.5).floor(),
            self.date_y,
            width,
            (bottom - self.date_y).min(place.height as f32),
        ]
    }

    fn outline_stroke(&self) -> f32 {
        (2.4 * self.face / 360.0).max(1.25)
    }

    fn new(place: SceneBox, style: ClockStyle, size: u16) -> Self {
        let usual = Self::at(place, style, 1.0);
        let [_, _, w, h] = usual.seen(place);
        let k = spot::factor(place, (w, h), size);
        if k == 1.0 {
            usual
        } else {
            Self::at(place, style, k)
        }
    }

    fn at(place: SceneBox, style: ClockStyle, k: f32) -> Self {
        let scale = place.scale;
        let (w, h) = (place.width as f32, place.height as f32);
        let face = k * match style {
            ClockStyle::Minimal => (h * 0.15).clamp(90.0 * scale, 230.0 * scale),
            _ => (h * 0.25).clamp(120.0 * scale, 380.0 * scale),
        };
        let date = k * (w * 0.0115).clamp(14.0 * scale, 22.0 * scale);
        let suffix = k * (w * 0.0095).clamp(12.0 * scale, 18.0 * scale);
        let date_y = h * 0.05;
        let face_y = date_y + date * 1.2 - h * 0.012 * k;
        let suffix_y = face_y + face + suffix * 0.35;
        let width = (face * 3.0 + 96.0 * scale * k).ceil().min(w);
        Self {
            k,
            left: ((w - width) * 0.5).floor(),
            top: 0.0,
            width: width.max(1.0) as u32,
            height: (suffix_y + suffix * 1.4 + 3.0 * scale * k)
                .ceil()
                .clamp(1.0, h.max(1.0)) as u32,
            face,
            date,
            date_y,
            baseline: face_y + face * 318.0 / 360.0,
            suffix,
            suffix_y,
            // Measured off screen with "00:00" and "23:48".
            wide: match style {
                ClockStyle::Outline => 1.25,
                ClockStyle::Solid => 1.55,
                _ => 2.3,
            },
        }
    }
}

impl Painter {
    pub(super) fn new(factory: &ID2D1Factory1) -> Result<Self> {
        unsafe {
            let dw = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut fonts = Fonts::new(&dw)?;
            let display = fonts.ui_font("Bricolage Grotesque")?;
            let digits = display.variable[0]
                .CreateFontFace()?
                .cast::<IDWriteFontFace5>()?
                .GetFontResource()?;
            let labels = fonts.ui_font("Instrument Sans")?;
            Ok(Self {
                dw,
                digits,
                factory: factory.clone(),
                labels,
                _fonts: fonts,
            })
        }
    }

    pub(super) fn bake(
        &self,
        gpu: &Gpu,
        clock: &SceneClock,
        place: SceneBox,
        palette: [[u8; 3]; 3],
    ) -> Result<Layer> {
        let mut l = Layout::new(place, clock.style, clock.size);
        if let Some(at) = clock.at {
            let [x, y, w, h] = l.seen(place);
            let (nx, ny) = spot::placed(place, (w, h), at);
            l.left += nx - x;
            l.top += ny - y;
        }
        let ctx = &gpu.ctx;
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
            let glyphs = self.glyphs(gpu, clock, &l)?;
            let bounds = glyphs.GetBounds(None)?;
            let [a, b, _] = palette.map(Rgba::rgb);
            let ink = gradient(
                ctx,
                bounds,
                true,
                mix(a, 0.70, Rgba::white()),
                mix(b, 0.70, Rgba::white()),
            )?;
            let fill = gradient(ctx, bounds, false, a.with_alpha(0.34), b.with_alpha(0.06))?;
            let white = ctx.CreateSolidColorBrush(&d2d(Rgba::white().with_alpha(0.94)), None)?;

            let face = ctx.CreateCommandList()?;
            ctx.SetTarget(&face);
            ctx.SetDpi(96.0, 96.0);
            ctx.BeginDraw();
            match clock.style {
                ClockStyle::Outline => {
                    ctx.DrawGeometry(&glyphs, &ink, l.outline_stroke(), None);
                    ctx.FillGeometry(&glyphs, &fill, None);
                }
                ClockStyle::Solid => ctx.FillGeometry(&glyphs, &ink, None),
                ClockStyle::Minimal => ctx.FillGeometry(&glyphs, &white, None),
                // Drawn by `bake_look`.
                ClockStyle::Flip | ClockStyle::Dial | ClockStyle::Ring => {}
            }
            let draw = ctx.EndDraw(None, None);
            ctx.SetTarget(None);
            draw?;
            face.Close()?;

            let black = Rgba::rgb([0, 0, 0]);
            let minimal = clock.style == ClockStyle::Minimal;
            let black_shadow = shadow(
                ctx,
                &face,
                if minimal { 12.0 } else { 15.0 } * place.scale * l.k,
                black.with_alpha(if minimal { 0.45 } else { 0.35 }),
            )?;
            let glow = if minimal {
                None
            } else {
                let blur = 9.0 * place.scale * l.k;
                Some(shadow(ctx, &face, blur, a.with_alpha(0.55))?)
            };

            ctx.SetTarget(&bitmap);
            ctx.BeginDraw();
            ctx.Clear(Some(&D2D1_COLOR_F::default()));
            let result: Result<()> = (|| {
                if let Some(glow) = glow {
                    paint_image(ctx, &glow, 0.0);
                }
                paint_image(
                    ctx,
                    &black_shadow,
                    if minimal { 4.0 } else { 6.0 } * place.scale * l.k,
                );
                paint_image(ctx, &face.cast()?, 0.0);
                self.label(ctx, &clock.date, l.width, l.date_y, (l.date, 560), 0.72)?;
                if !clock.suffix.is_empty() {
                    self.label(
                        ctx,
                        &clock.suffix,
                        l.width,
                        l.suffix_y,
                        (l.suffix, 600),
                        0.55,
                    )?;
                }
                Ok(())
            })();
            let draw = ctx.EndDraw(None, None);
            ctx.SetTarget(None);
            result?;
            draw?;
            Ok(Layer {
                bitmap,
                motion: Motion::fixed((0.0, 0.0), (l.left, l.top), 1.0, 1.0),
                size: (l.width, l.height),
            })
        }
    }

    fn glyphs(
        &self,
        gpu: &Gpu,
        clock: &SceneClock,
        l: &Layout,
    ) -> Result<ID2D1TransformedGeometry> {
        let (weight, width, tracking) = match clock.style {
            ClockStyle::Outline => (260.0, 75.0, -6.0),
            ClockStyle::Solid => (640.0, 75.0, -6.0),
            _ => (200.0, 100.0, 0.0),
        };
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
        let codepoints: Vec<u32> = clock.time.chars().map(u32::from).collect();
        let n = codepoints.len();
        let mut glyphs = vec![0; n];
        let mut metrics = vec![DWRITE_GLYPH_METRICS::default(); n];
        let em = l.face * 340.0 / 360.0;
        unsafe {
            let font = self
                .digits
                .CreateFontFace(DWRITE_FONT_SIMULATIONS_NONE, &axes)?;
            let mut font_metrics = DWRITE_FONT_METRICS::default();
            IDWriteFontFace::GetMetrics(&font, &mut font_metrics);
            let path = gpu.factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            if n != 0 {
                font.GetGlyphIndices(codepoints.as_ptr(), n as u32, glyphs.as_mut_ptr())?;
                font.GetDesignGlyphMetrics(glyphs.as_ptr(), n as u32, metrics.as_mut_ptr(), false)?;
                let advances: Vec<_> = metrics
                    .iter()
                    .enumerate()
                    .map(|(i, g)| {
                        let separator_gap = clock.style == ClockStyle::Outline
                            && codepoints[i..(i + 2).min(n)]
                                .iter()
                                .any(|&cp| char::from_u32(cp).is_some_and(|c| !c.is_numeric()));
                        g.advanceWidth as f32 * em / f32::from(font_metrics.designUnitsPerEm)
                            + if separator_gap {
                                l.outline_stroke()
                            } else {
                                tracking * l.face / 360.0
                            }
                    })
                    .collect();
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
            }
            sink.Close()?;
            let bounds = path.GetBounds(None)?;
            let width = bounds.right - bounds.left;
            let sx = if width > 0.0 {
                ((l.width as f32 - 4.0) / width).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let transform = Matrix3x2 {
                M11: sx,
                M31: (l.width as f32 - sx * (bounds.left + bounds.right)) * 0.5,
                M32: l.baseline,
                ..Matrix3x2::identity()
            };
            gpu.factory.CreateTransformedGeometry(&path, &transform)
        }
    }

    pub(super) fn label(
        &self,
        ctx: &ID2D1DeviceContext5,
        text: &str,
        width: u32,
        y: f32,
        (size, weight): (f32, i32),
        alpha: f32,
    ) -> Result<()> {
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let format = self.dw.CreateTextFormat(
                &self.labels.family,
                self.labels.collection.as_ref(),
                DWRITE_FONT_WEIGHT(weight),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!(""),
            )?;
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            if let Some(fallback) = &self.labels.fallback {
                format
                    .cast::<IDWriteTextFormat1>()?
                    .SetFontFallback(fallback)?;
            }
            let layout = self
                .dw
                .CreateTextLayout(&wide, &format, width as f32, size * 2.0)?;
            let brush = ctx.CreateSolidColorBrush(&d2d(Rgba::white().with_alpha(alpha)), None)?;
            ID2D1RenderTarget::DrawTextLayout(
                ctx,
                Vector2 { X: 0.0, Y: y },
                &layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            Ok(())
        }
    }
}

pub(super) fn gradient(
    ctx: &ID2D1DeviceContext5,
    bounds: D2D_RECT_F,
    diagonal: bool,
    a: Rgba,
    b: Rgba,
) -> Result<ID2D1LinearGradientBrush> {
    unsafe {
        let stops = ID2D1RenderTarget::CreateGradientStopCollection(
            ctx,
            &[
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: d2d(a),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: d2d(b),
                },
            ],
            D2D1_GAMMA_2_2,
            D2D1_EXTEND_MODE_CLAMP,
        )?;
        ctx.CreateLinearGradientBrush(
            &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 {
                    X: bounds.left,
                    Y: bounds.top,
                },
                endPoint: Vector2 {
                    X: if diagonal { bounds.right } else { bounds.left },
                    Y: bounds.bottom,
                },
            },
            None,
            &stops,
        )
    }
}

pub(super) fn shadow(
    ctx: &ID2D1DeviceContext5,
    face: &ID2D1CommandList,
    blur: f32,
    color: Rgba,
) -> Result<ID2D1Image> {
    unsafe {
        let effect = ctx.CreateEffect(&CLSID_D2D1Shadow)?;
        effect.SetInput(0, face, true);
        effect.SetValue(
            D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION.0 as u32,
            D2D1_PROPERTY_TYPE_FLOAT,
            &blur.to_le_bytes(),
        )?;
        let bytes: Vec<_> = [color.r, color.g, color.b, color.a]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        effect.SetValue(
            D2D1_SHADOW_PROP_COLOR.0 as u32,
            D2D1_PROPERTY_TYPE_VECTOR4,
            &bytes,
        )?;
        effect.GetOutput()
    }
}

pub(super) fn paint_image(ctx: &ID2D1DeviceContext5, image: &ID2D1Image, offset_y: f32) {
    unsafe {
        ctx.DrawImage(
            image,
            Some(&Vector2 {
                X: 0.0,
                Y: offset_y,
            }),
            None,
            D2D1_INTERPOLATION_MODE_LINEAR,
            D2D1_COMPOSITE_MODE_SOURCE_OVER,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_layout_uses_viewport_proportions_and_centers_the_surface() {
        let place = SceneBox {
            x: 0,
            y: 0,
            width: 1600,
            height: 900,
            scale: 1.0,
        };
        let outline = Layout::new(place, ClockStyle::Outline, 100);
        let solid = Layout::new(place, ClockStyle::Solid, 100);
        let minimal = Layout::new(place, ClockStyle::Minimal, 100);
        assert_eq!(outline.face, 225.0);
        assert_eq!(outline.face, solid.face);
        assert_eq!(minimal.face, 135.0);
        assert!((outline.left + outline.width as f32 / 2.0 - 800.0).abs() < 1.0);
        assert!(outline.date_y < outline.baseline && outline.baseline < outline.suffix_y);
        assert!(minimal.height < outline.height);
    }
}
