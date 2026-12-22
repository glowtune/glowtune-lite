//! Draws the pop-up pill with Direct2D, one layer per CSS rule of
//! `app/src/routes/osd/+page.svelte` (sizes in CSS px = DIPs).
//!
//! ```text
//!  ╭───────────────────────────────────────────╮  pill: radius = h/2, border 1px
//!  │ (badge 42)  Volume 45%                     │  padding 9 20 9 9, gap 12
//!  │             ▬▬▬▬▬▬▬▬▬▬▬▬────────            │  bar 180 × 4, 7 below the text
//!  ╰───────────────────────────────────────────╯  shadow 0 10px 28px rgba(0,0,0,.45)
//! ```

use std::mem::ManuallyDrop;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{Interface, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use crate::ToastSpec;
use crate::fonts::Fonts;
use crate::gpu::{self, Gpu};
use crate::motion::{Bezier, EASE, lerp};

pub(crate) const W: f32 = crate::TOAST_SIZE.0;
pub(crate) const H: f32 = crate::TOAST_SIZE.1;

const POP_MS: f32 = 260.0;
const LEAVE_MS: f32 = 300.0;
pub(crate) const BAR_MS: f32 = 120.0;
const POP: Bezier = Bezier::new(0.2, 0.9, 0.3, 1.25);

const BORDER: f32 = 1.0;
const PAD_L: f32 = 9.0;
const PAD_R: f32 = 20.0;
const PAD_Y: f32 = 9.0;
const BADGE: f32 = 42.0;
const GAP: f32 = 12.0;
const MIN_W: f32 = 200.0;
const MAX_W: f32 = W - 16.0;
const BAR_W: f32 = 180.0;
const BAR_H: f32 = 4.0;
const BAR_GAP: f32 = 7.0;
const TEXT_PX: f32 = 15.0;
const TEXT_WEIGHT: f32 = 650.0;
/// The face CSS picks for 650 when a font has no 650: the next heavier one
/// (fallback fonts like Nirmala UI → Bold). Variable fonts still get exactly
/// 650 through the `wght` axis.
const STATIC_WEIGHT: i32 = 700;

const MEDIA: [&str; 4] = ["play", "pause", "next", "previous"];

fn icon_path(icon: &str) -> &'static str {
    match icon {
        "play" => "M8 5v14l11-7z",
        "pause" => "M7 5h3.5v14H7zM13.5 5H17v14h-3.5z",
        "next" => "M6 5v14l9-7zM16 5h2.5v14H16z",
        "previous" => "M18 5v14l-9-7zM8 5H5.5v14H8z",
        "volume" => "M4 9v6h4l5 4V5L8 9zM16 9.5a3.5 3.5 0 0 1 0 5M18.5 7a7 7 0 0 1 0 10",
        "lyrics" => "M4 6h16M4 12h10M4 18h13",
        "preset" => "M6 3h12v18l-6-4-6 4z",
        "sleep" => "M20 14.5A8.5 8.5 0 1 1 9.5 4a7 7 0 0 0 10.5 10.5z",
        "player" => "M3 6h18v12H3zM7 14h4",
        "scene" => "M3 5h18v14H3zM3 15l5-5 4 4 3-3 6 6",
        "card" => "M5 3h14v18H5zM8 14h8M8 17h5M9 6h6v5H9z",
        "timing" => "M12 21a8 8 0 1 0 0-16 8 8 0 0 0 0 16zM12 9v4l2.5 2.5M10 2h4",
        "game" => {
            "M7 8h10a5 5 0 0 1 0 10c-1.6 0-2.4-1-3.2-2h-3.6c-.8 1-1.6 2-3.2 2a5 5 0 0 1 0-10zM8 11v4M6 13h4M15.5 12.5h.01M17.5 14.5h.01"
        }
        _ => "M8 5v14l11-7z",
    }
}

/// One moment of the animation: what CSS computes for `.pill` right now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Frame {
    pub opacity: f32,
    pub translate_y: f32,
    pub scale: f32,
    /// Shown bar fill, 0..1.
    pub bar: f32,
}

impl Frame {
    /// `@keyframes pop`: from opacity 0, translateY(10px) scale(.94).
    pub fn pop(ms: f32, bar: f32) -> Self {
        let p = POP.at(ms / POP_MS);
        Self {
            opacity: p.clamp(0.0, 1.0),
            translate_y: lerp(10.0, 0.0, p),
            scale: lerp(0.94, 1.0, p),
            bar,
        }
    }

    /// `@keyframes out`: to opacity 0, translateY(6px) scale(.97).
    pub fn leave(ms: f32, bar: f32) -> Self {
        let q = EASE.at(ms / LEAVE_MS);
        Self {
            opacity: (1.0 - q).clamp(0.0, 1.0),
            translate_y: lerp(0.0, 6.0, q),
            scale: lerp(1.0, 0.97, q),
            bar,
        }
    }

    pub fn pop_done(ms: f32) -> bool {
        ms >= POP_MS
    }

    pub fn leave_done(ms: f32) -> bool {
        ms >= LEAVE_MS
    }
}

/// The GPU device and the factories; made once per toast thread.
pub(crate) struct Painter {
    pub d3d: ID3D11Device,
    pub factory: ID2D1Factory1,
    pub ctx: ID2D1DeviceContext5,
    dw: IDWriteFactory5,
    wic: IWICImagingFactory,
    fonts: Fonts,
}

/// Everything that depends on the toast's content, made once per toast.
pub(crate) struct Content {
    pub spec: ToastSpec,
    pill: D2D_RECT_F,
    text: IDWriteTextLayout,
    text_origin: Vector2,
    bar: Option<D2D_RECT_F>,
    /// Album art already cropped and scaled to the badge.
    art: Option<ID2D1Bitmap1>,
    icon: ID2D1SvgDocument,
    /// Fill icons (play...) vs stroked ones (volume...).
    icon_box: f32,
    shadow: ID2D1Effect,
    outside_pill: ID2D1PathGeometry1,
    c1: D2D1_COLOR_F,
    c2: D2D1_COLOR_F,
}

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

fn rounded(r: D2D_RECT_F, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: r,
        radiusX: radius,
        radiusY: radius,
    }
}

fn identity() -> Matrix3x2 {
    Matrix3x2 {
        M11: 1.0,
        M12: 0.0,
        M21: 0.0,
        M22: 1.0,
        M31: 0.0,
        M32: 0.0,
    }
}

fn translation(x: f32, y: f32) -> Matrix3x2 {
    Matrix3x2 {
        M31: x,
        M32: y,
        ..identity()
    }
}

/// `a` then `b` (row vectors, like D2D).
fn then(a: Matrix3x2, b: Matrix3x2) -> Matrix3x2 {
    Matrix3x2 {
        M11: a.M11 * b.M11 + a.M12 * b.M21,
        M12: a.M11 * b.M12 + a.M12 * b.M22,
        M21: a.M21 * b.M11 + a.M22 * b.M21,
        M22: a.M21 * b.M12 + a.M22 * b.M22,
        M31: a.M31 * b.M11 + a.M32 * b.M21 + b.M31,
        M32: a.M31 * b.M12 + a.M32 * b.M22 + b.M32,
    }
}

/// CSS `linear-gradient(<angle>deg, ...)` over box `r`: start and end points.
fn gradient_line(r: D2D_RECT_F, deg: f32) -> (Vector2, Vector2) {
    let a = deg.to_radians();
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let (dx, dy) = (a.sin(), -a.cos());
    let len = (w * dx).abs() + (h * dy).abs();
    let (cx, cy) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
    (
        Vector2 {
            X: cx - dx * len / 2.0,
            Y: cy - dy * len / 2.0,
        },
        Vector2 {
            X: cx + dx * len / 2.0,
            Y: cy + dy * len / 2.0,
        },
    )
}

impl Painter {
    pub fn new() -> Result<Self> {
        unsafe {
            // WIC needs COM on this thread; harmless if it's already set up.
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let Gpu { d3d, factory, ctx } = Gpu::new()?;
            let dw: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let fonts = Fonts::new(&dw)?;
            Ok(Self {
                d3d,
                factory,
                ctx,
                dw,
                wic,
                fonts,
            })
        }
    }

    /// A bitmap D2D can draw into, `scale` × the logical toast size.
    pub fn target_props(scale: f32, cpu: bool) -> D2D1_BITMAP_PROPERTIES1 {
        gpu::target_props(scale, cpu)
    }

    /// Lays out `spec`; `scale` is the monitor's (for the art's pixel size).
    pub fn prepare(&mut self, spec: &ToastSpec, scale: f32) -> Result<Content> {
        unsafe {
            let font = self.fonts.ui_font(&spec.font)?;
            let fmt = self.dw.CreateTextFormat(
                &font.family,
                font.collection.as_ref(),
                DWRITE_FONT_WEIGHT(STATIC_WEIGHT),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                TEXT_PX,
                w!("en-us"),
            )?;
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            if let Some(fb) = &font.fallback {
                fmt.cast::<IDWriteTextFormat1>()?.SetFontFallback(fb)?;
            }
            let (line_h, baseline) = self.normal_line(&font.family, font.collection.as_ref())?;
            fmt.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line_h, baseline)?;
            // text-overflow: ellipsis
            let ellipsis = self.dw.CreateEllipsisTrimmingSign(&fmt)?;
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            fmt.SetTrimming(&trimming, &ellipsis)?;

            let wide: Vec<u16> = spec.text.encode_utf16().collect();
            let text = self.dw.CreateTextLayout(&wide, &fmt, 10_000.0, line_h)?;
            if !font.variable.is_empty() {
                let axes = [DWRITE_FONT_AXIS_VALUE {
                    axisTag: DWRITE_FONT_AXIS_TAG_WEIGHT,
                    value: TEXT_WEIGHT,
                }];
                let layout4 = text.cast::<IDWriteTextLayout4>()?;
                // Runs of characters the variable font draws (UTF-16 ranges).
                let mut pos = 0u32;
                let mut run: Option<u32> = None;
                for ch in spec.text.chars() {
                    let covered = font.covers(ch);
                    match (covered, run) {
                        (true, None) => run = Some(pos),
                        (false, Some(start)) => {
                            layout4.SetFontAxisValues(
                                &axes,
                                DWRITE_TEXT_RANGE {
                                    startPosition: start,
                                    length: pos - start,
                                },
                            )?;
                            run = None;
                        }
                        _ => {}
                    }
                    pos += ch.len_utf16() as u32;
                }
                if let Some(start) = run {
                    layout4.SetFontAxisValues(
                        &axes,
                        DWRITE_TEXT_RANGE {
                            startPosition: start,
                            length: pos - start,
                        },
                    )?;
                }
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            text.GetMetrics(&mut m)?;

            // The pill is as wide as its content (fit-content), within limits.
            let chrome = BORDER * 2.0 + PAD_L + BADGE + GAP + PAD_R;
            let body_min = if spec.level.is_some() {
                m.width.max(BAR_W)
            } else {
                m.width
            };
            let pill_w = (chrome + body_min).clamp(MIN_W, MAX_W);
            let body_w = pill_w - chrome;
            text.SetMaxWidth(body_w)?;
            let pill_h = BORDER * 2.0 + PAD_Y * 2.0 + BADGE;
            // Chromium paints boxes on whole device pixels.
            let snap = |v: f32| (v * scale).round() / scale;
            let px = (W - pill_w) / 2.0;
            let py = (H - pill_h) / 2.0;
            let pill = D2D_RECT_F {
                left: snap(px),
                top: snap(py),
                right: snap(px + pill_w),
                bottom: snap(py + pill_h),
            };

            let content_top = py + BORDER + PAD_Y;
            let body_x = px + BORDER + PAD_L + BADGE + GAP;
            let body_h = line_h
                + if spec.level.is_some() {
                    BAR_GAP + BAR_H
                } else {
                    0.0
                };
            let body_top = content_top + (BADGE - body_h) / 2.0;
            let text_origin = Vector2 {
                X: body_x,
                Y: body_top,
            };
            let bar = spec.level.map(|_| {
                let (x, y) = (body_x, body_top + line_h + BAR_GAP);
                let w = BAR_W.min(body_w);
                D2D_RECT_F {
                    left: snap(x),
                    top: snap(y),
                    right: snap(x + w),
                    bottom: snap(y + BAR_H),
                }
            });

            let media = MEDIA.contains(&spec.icon.as_str());
            let art = match (&spec.art, media) {
                (Some(bytes), true) => self.art_bitmap(bytes, scale).ok(),
                _ => None,
            };
            let (svg, icon_box) = if art.is_some() {
                (svg_fill(icon_path(&spec.icon)), 10.0)
            } else if media {
                (svg_fill(icon_path(&spec.icon)), 20.0)
            } else {
                (svg_stroke(icon_path(&spec.icon)), 20.0)
            };
            let stream = SHCreateMemStream(Some(svg.as_bytes()))
                .ok_or_else(|| windows::core::Error::from(E_OUTOFMEMORY))?;
            let icon = self.ctx.CreateSvgDocument(
                &stream,
                D2D_SIZE_F {
                    width: icon_box,
                    height: icon_box,
                },
            )?;

            // box-shadow: the pill's shape, blurred (sigma = blur / 2), drawn
            // only outside the pill like CSS does.
            let shape = self.ctx.CreateCommandList()?;
            self.ctx.SetTarget(&shape);
            self.ctx.BeginDraw();
            let black = self.ctx.CreateSolidColorBrush(&rgb([0, 0, 0], 1.0), None)?;
            self.ctx
                .FillRoundedRectangle(&rounded(pill, pill_h / 2.0), &black);
            self.ctx.EndDraw(None, None)?;
            shape.Close()?;
            let shadow = self.ctx.CreateEffect(&CLSID_D2D1Shadow)?;
            shadow.SetInput(0, &shape, true);
            shadow.SetValue(
                D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION.0 as u32,
                D2D1_PROPERTY_TYPE_FLOAT,
                &14.0f32.to_le_bytes(),
            )?;
            let mut color = Vec::new();
            for c in [0.0f32, 0.0, 0.0, 0.45] {
                color.extend_from_slice(&c.to_le_bytes());
            }
            shadow.SetValue(
                D2D1_SHADOW_PROP_COLOR.0 as u32,
                D2D1_PROPERTY_TYPE_VECTOR4,
                &color,
            )?;

            let everything = self.factory.CreateRectangleGeometry(&rect(
                -200.0,
                -200.0,
                W + 400.0,
                H + 400.0,
            ))?;
            let pill_geo = self
                .factory
                .CreateRoundedRectangleGeometry(&rounded(pill, pill_h / 2.0))?;
            let outside_pill = self.factory.CreatePathGeometry()?;
            let sink = outside_pill.Open()?;
            everything.CombineWithGeometry(
                &pill_geo,
                D2D1_COMBINE_MODE_EXCLUDE,
                None,
                0.05,
                &sink,
            )?;
            sink.Close()?;

            let c1 = spec.colors[0];
            let c2 = spec.colors[1];
            Ok(Content {
                spec: spec.clone(),
                pill,
                text,
                text_origin,
                bar,
                art,
                icon,
                icon_box,
                shadow,
                outside_pill,
                c1: rgb(c1, 1.0),
                c2: rgb(c2, 1.0),
            })
        }
    }

    /// CSS `line-height: normal` the way Chromium computes it on Windows:
    /// rounded ascent + descent + line gap, baseline after half the gap.
    fn normal_line(
        &self,
        family: &windows::core::HSTRING,
        coll: Option<&IDWriteFontCollection>,
    ) -> Result<(f32, f32)> {
        unsafe {
            let coll = match coll {
                Some(c) => c.clone(),
                None => {
                    let mut c = None;
                    IDWriteFactory::GetSystemFontCollection(&self.dw, &mut c, false)?;
                    c.expect("system fonts")
                }
            };
            let (mut i, mut found) = (0u32, windows::core::BOOL(0));
            coll.FindFamilyName(family, &mut i, &mut found)?;
            if !found.as_bool() {
                i = 0;
            }
            let font = coll.GetFontFamily(i)?.GetFirstMatchingFont(
                DWRITE_FONT_WEIGHT(TEXT_WEIGHT as i32),
                DWRITE_FONT_STRETCH_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
            )?;
            let mut m = DWRITE_FONT_METRICS::default();
            font.GetMetrics(&mut m);
            let em = m.designUnitsPerEm as f32;
            let a = (m.ascent as f32 / em * TEXT_PX).round();
            let d = (m.descent as f32 / em * TEXT_PX).round();
            let g = (m.lineGap as f32 / em * TEXT_PX).round();
            Ok((a + d + g, a + (g / 2.0).floor()))
        }
    }

    /// Decodes the art, crops it square (object-fit: cover) and scales it to
    /// the badge's size in device pixels.
    fn art_bitmap(&self, bytes: &[u8], scale: f32) -> Result<ID2D1Bitmap1> {
        unsafe {
            let stream = self.wic.CreateStream()?;
            stream.InitializeFromMemory(bytes)?;
            let decoder = self.wic.CreateDecoderFromStream(
                &stream,
                std::ptr::null(),
                WICDecodeMetadataCacheOnDemand,
            )?;
            let frame = decoder.GetFrame(0)?;
            let (mut w, mut h) = (0u32, 0u32);
            frame.GetSize(&mut w, &mut h)?;
            let side = (BADGE * scale).round().max(1.0) as u32;
            let k = side as f32 / w.min(h).max(1) as f32;
            let (sw, sh) = (
                ((w as f32 * k).round() as u32).max(side),
                ((h as f32 * k).round() as u32).max(side),
            );
            let scaler = self.wic.CreateBitmapScaler()?;
            scaler.Initialize(&frame, sw, sh, WICBitmapInterpolationModeHighQualityCubic)?;
            let clipper = self.wic.CreateBitmapClipper()?;
            let crop = WICRect {
                X: ((sw - side) / 2) as i32,
                Y: ((sh - side) / 2) as i32,
                Width: side as i32,
                Height: side as i32,
            };
            clipper.Initialize(&scaler, &crop)?;
            let conv = self.wic.CreateFormatConverter()?;
            conv.Initialize(
                &clipper,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0 * scale,
                dpiY: 96.0 * scale,
                bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
                colorContext: ManuallyDrop::new(None),
            };
            self.ctx.CreateBitmapFromWicBitmap(&conv, Some(&props))
        }
    }

    fn linear(
        &self,
        r: D2D_RECT_F,
        deg: f32,
        stops: &[(f32, D2D1_COLOR_F)],
    ) -> Result<ID2D1LinearGradientBrush> {
        unsafe {
            let stops: Vec<D2D1_GRADIENT_STOP> = stops
                .iter()
                .map(|&(position, color)| D2D1_GRADIENT_STOP { position, color })
                .collect();
            let coll = self.ctx.CreateGradientStopCollection(
                &stops,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_BUFFER_PRECISION_8BPC_UNORM,
                D2D1_EXTEND_MODE_CLAMP,
                D2D1_COLOR_INTERPOLATION_MODE_STRAIGHT,
            )?;
            let (start, end) = gradient_line(r, deg);
            self.ctx.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: start,
                    endPoint: end,
                },
                None,
                &coll,
            )
        }
    }

    /// Draws `c` at `f` into the current target (inside BeginDraw/EndDraw).
    pub fn draw(&self, c: &Content, f: Frame) -> Result<()> {
        unsafe {
            let ctx = &self.ctx;
            let pill = c.pill;
            let radius = (pill.bottom - pill.top) / 2.0;
            // transform: translateY() scale() around the pill's centre.
            let (cx, cy) = (
                (pill.left + pill.right) / 2.0,
                (pill.top + pill.bottom) / 2.0,
            );
            let world = Matrix3x2 {
                M11: f.scale,
                M12: 0.0,
                M21: 0.0,
                M22: f.scale,
                M31: cx - f.scale * cx,
                M32: cy - f.scale * cy + f.translate_y,
            };
            ctx.SetTransform(&world);
            let infinite = rect(-1e6, -1e6, 2e6, 2e6);
            // opacity on the whole element (shadow included).
            ctx.PushLayer(
                &D2D1_LAYER_PARAMETERS1 {
                    contentBounds: infinite,
                    geometricMask: ManuallyDrop::new(None),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: identity(),
                    opacity: f.opacity,
                    opacityBrush: ManuallyDrop::new(None),
                    layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                },
                None,
            );

            // box-shadow, outside the border box only.
            let mask: ID2D1Geometry = c.outside_pill.cast()?;
            let mut params = D2D1_LAYER_PARAMETERS1 {
                contentBounds: infinite,
                geometricMask: ManuallyDrop::new(Some(mask)),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: identity(),
                opacity: 1.0,
                opacityBrush: ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            ctx.PushLayer(&params, None);
            ManuallyDrop::drop(&mut params.geometricMask);
            let shadow_out = c.shadow.GetOutput()?;
            ctx.DrawImage(
                &shadow_out,
                Some(&Vector2 { X: 0.0, Y: 10.0 }),
                None,
                D2D1_INTERPOLATION_MODE_LINEAR,
                D2D1_COMPOSITE_MODE_SOURCE_OVER,
            );
            ctx.PopLayer();

            // background: gradient over rgba(22, 20, 28, .94)
            let shape = rounded(pill, radius);
            let base = ctx.CreateSolidColorBrush(&rgb([22, 20, 28], 0.94), None)?;
            ctx.FillRoundedRectangle(&shape, &base);
            let padding_box = rect(
                pill.left + BORDER,
                pill.top + BORDER,
                pill.right - pill.left - 2.0 * BORDER,
                pill.bottom - pill.top - 2.0 * BORDER,
            );
            // color-mix(in oklab, c1 30%, transparent) = c1 at 30 % alpha.
            let wash = self.linear(
                padding_box,
                100.0,
                &[
                    (0.0, D2D1_COLOR_F { a: 0.3, ..c.c1 }),
                    (0.7, D2D1_COLOR_F { a: 0.0, ..c.c1 }),
                ],
            )?;
            ctx.FillRoundedRectangle(&shape, &wash);
            // border: 1px solid rgba(255, 255, 255, .1), inside the box.
            let edge = ctx.CreateSolidColorBrush(&rgb([255, 255, 255], 0.1), None)?;
            let inset = rect(
                pill.left + 0.5,
                pill.top + 0.5,
                pill.right - pill.left - 1.0,
                pill.bottom - pill.top - 1.0,
            );
            ctx.DrawRoundedRectangle(&rounded(inset, radius - 0.5), &edge, 1.0, None);

            // badge
            let bx = pill.left + BORDER + PAD_L;
            let by = pill.top + BORDER + PAD_Y;
            let badge = rect(bx, by, BADGE, BADGE);
            let circle = |r: D2D_RECT_F| D2D1_ELLIPSE {
                point: Vector2 {
                    X: (r.left + r.right) / 2.0,
                    Y: (r.top + r.bottom) / 2.0,
                },
                radiusX: (r.right - r.left) / 2.0,
                radiusY: (r.bottom - r.top) / 2.0,
            };
            let white = ctx.CreateSolidColorBrush(&rgb([255, 255, 255], 1.0), None)?;
            if let Some(art) = &c.art {
                let brush = ctx.CreateBitmapBrush(
                    art,
                    Some(&D2D1_BITMAP_BRUSH_PROPERTIES1 {
                        extendModeX: D2D1_EXTEND_MODE_CLAMP,
                        extendModeY: D2D1_EXTEND_MODE_CLAMP,
                        interpolationMode: D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                    }),
                    None,
                )?;
                brush.SetTransform(&translation(bx, by));
                ctx.FillEllipse(&circle(badge), &brush);
                // .mini: 20 px with its 2 px border inside (border-box),
                // 3 px past the badge's corner.
                let outer = rect(
                    badge.right + 3.0 - 20.0,
                    badge.bottom + 3.0 - 20.0,
                    20.0,
                    20.0,
                );
                let inner = rect(outer.left + 2.0, outer.top + 2.0, 16.0, 16.0);
                let fill = self.linear(inner, 135.0, &[(0.0, c.c1), (1.0, c.c2)])?;
                ctx.FillEllipse(&circle(outer), &fill);
                let ring = ctx.CreateSolidColorBrush(&rgb([22, 20, 28], 1.0), None)?;
                let mid = rect(outer.left + 1.0, outer.top + 1.0, 18.0, 18.0);
                ctx.DrawEllipse(&circle(mid), &ring, 2.0, None);
                self.icon_at(c, world, inner.left + 3.0, inner.top + 3.0);
            } else {
                let fill = self.linear(badge, 135.0, &[(0.0, c.c1), (1.0, c.c2)])?;
                ctx.FillEllipse(&circle(badge), &fill);
                self.icon_at(
                    c,
                    world,
                    bx + (BADGE - c.icon_box) / 2.0,
                    by + (BADGE - c.icon_box) / 2.0,
                );
            }

            // text
            ID2D1RenderTarget::DrawTextLayout(
                ctx,
                c.text_origin,
                &c.text,
                &white,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );

            // level bar
            if let Some(bar) = c.bar {
                let track = ctx.CreateSolidColorBrush(&rgb([255, 255, 255], 0.16), None)?;
                ctx.FillRoundedRectangle(&rounded(bar, 2.0), &track);
                let fw = (bar.right - bar.left) * f.bar.clamp(0.0, 1.0);
                if fw > 0.0 {
                    let fill_r = rect(bar.left, bar.top, fw, BAR_H);
                    let fill = self.linear(fill_r, 90.0, &[(0.0, c.c1), (1.0, c.c2)])?;
                    // overflow: hidden on the rounded track clips the fill.
                    let track_geo = self
                        .factory
                        .CreateRoundedRectangleGeometry(&rounded(bar, 2.0))?;
                    let mut clip = D2D1_LAYER_PARAMETERS1 {
                        contentBounds: infinite,
                        geometricMask: ManuallyDrop::new(Some(track_geo.cast()?)),
                        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        maskTransform: identity(),
                        opacity: 1.0,
                        opacityBrush: ManuallyDrop::new(None),
                        layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                    };
                    ctx.PushLayer(&clip, None);
                    ManuallyDrop::drop(&mut clip.geometricMask);
                    ctx.FillRoundedRectangle(&rounded(fill_r, 2.0), &fill);
                    ctx.PopLayer();
                }
            }

            ctx.PopLayer();
            ctx.SetTransform(&identity());
            Ok(())
        }
    }

    fn icon_at(&self, c: &Content, world: Matrix3x2, x: f32, y: f32) {
        unsafe {
            self.ctx.SetTransform(&then(translation(x, y), world));
            self.ctx.DrawSvgDocument(&c.icon);
            self.ctx.SetTransform(&world);
        }
    }
}

fn svg_fill(d: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="{d}" fill="#fff"/></svg>"##
    )
}

fn svg_stroke(d: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="{d}" fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>"##
    )
}

/// Size of the toast surface in device pixels.
pub(crate) fn device_size(scale: f32) -> (u32, u32) {
    ((W * scale).round() as u32, (H * scale).round() as u32)
}

/// Offscreen frame for the side-by-side check.
pub(crate) fn render_rgba(
    spec: &ToastSpec,
    moment: crate::Moment,
    scale: f32,
    bg: [u8; 3],
) -> Result<(u32, u32, Vec<u8>)> {
    unsafe {
        let mut p = Painter::new()?;
        let content = p.prepare(spec, scale)?;
        let (w, h) = device_size(scale);
        let size = D2D_SIZE_U {
            width: w,
            height: h,
        };
        let mut props = Painter::target_props(scale, false);
        props.bitmapOptions = D2D1_BITMAP_OPTIONS_TARGET;
        let target = p.ctx.CreateBitmap(size, None, 0, &props)?;
        p.ctx.SetTarget(&target);
        // SetTarget keeps the old DPI: draw in DIPs at this monitor's scale.
        p.ctx.SetDpi(96.0 * scale, 96.0 * scale);
        p.ctx.BeginDraw();
        p.ctx.Clear(Some(&rgb(bg, 1.0)));
        let level = spec
            .level
            .map(|l| (l * 100.0).round() / 100.0)
            .unwrap_or(0.0);
        let frame = match moment {
            crate::Moment::Pop(ms) => Frame::pop(ms, level),
            crate::Moment::Leave(ms) => Frame::leave(ms, level),
        };
        p.draw(&content, frame)?;
        p.ctx.EndDraw(None, None)?;
        let out = gpu::read_rgba(&p.ctx, &target, w, h, scale)?;
        Ok((w, h, out))
    }
}
