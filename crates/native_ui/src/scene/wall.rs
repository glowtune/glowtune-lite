//! The scene's wall (`.wall` in `app/src/routes/stage/+page.svelte`):
//!
//! ```text
//!  base colour  color-mix(oklab, c1 16%, #06050b)
//!  drift        the cover, 18vw wide, blurred 9 px, ×7.2, swinging 70 s
//!  swirl        4 blurred round copies of the cover, each on its own loop
//!  fields       two big radial glows in c1 / c2, drifting (mix-blend screen)
//!  veil         dark vignette + top-to-bottom shade + fine grain
//! ```
//! Cover wallpaper: the cover itself, centred, on the dark wall.
//!
//! Every layer is rasterised once per song (or palette) into a
//! DirectComposition surface; the motion is a compositor animation, so the
//! app draws nothing while the wall moves. All sizes are CSS px of the
//! screen's work area, times `scale` for device pixels.

use std::mem::ManuallyDrop;

use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::Win32::Graphics::Imaging::*;
use windows::core::{Interface, Result};
use windows_numerics::{Matrix3x2, Vector2};

use super::shader::{self, Look};
use super::track::Track;
use crate::color::{Rgba, mix};
use crate::gpu;

/// Where one layer's picture sits and how it moves (device px, degrees).
#[derive(Clone)]
pub(crate) struct Motion {
    /// Point of the picture that the transforms turn around (its centre).
    pub anchor: (f32, f32),
    /// Where that point sits on screen before the animated offset.
    pub at: (f32, f32),
    pub dx: Track,
    pub dy: Track,
    pub rot: Track,
    pub scale: Track,
    pub opacity: f32,
}

impl Motion {
    pub(super) fn fixed(anchor: (f32, f32), at: (f32, f32), scale: f32, opacity: f32) -> Self {
        Self {
            anchor,
            at,
            dx: Track::still(0.0),
            dy: Track::still(0.0),
            rot: Track::still(0.0),
            scale: Track::still(scale),
            opacity,
        }
    }

    /// The layer's matrix `t` seconds in (for offscreen renders).
    pub fn matrix(&self, t: f64) -> Matrix3x2 {
        let s = self.scale.at(t);
        let r = self.rot.at(t).to_radians();
        let (sin, cos) = r.sin_cos();
        let (ax, ay) = self.anchor;
        let tx = self.at.0 + self.dx.at(t);
        let ty = self.at.1 + self.dy.at(t);
        // p' = T(at + d) · R · S · (p − anchor)
        let m11 = s * cos;
        let m12 = s * sin;
        let m21 = -s * sin;
        let m22 = s * cos;
        Matrix3x2 {
            M11: m11,
            M12: m12,
            M21: m21,
            M22: m22,
            M31: tx - (ax * m11 + ay * m21),
            M32: ty - (ax * m12 + ay * m22),
        }
    }
}

/// One picture on the wall.
pub(crate) struct Layer {
    /// The baked picture (device px, premultiplied).
    pub bitmap: ID2D1Bitmap1,
    pub motion: Motion,
    /// Picture size in device px (the visual's own size).
    pub size: (u32, u32),
}

/// Which wallpaper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// No wall at all: fully see-through.
    None,
    /// Album art, moving (the default "art" wall).
    Art,
    /// The cover, still, centred.
    Cover,
    /// A shader wallpaper (`shader.rs`).
    Shader(Look),
}

impl Kind {
    /// The page's `.watery` wall: no wash, swirl or fields; a lighter veil.
    fn watery(self) -> bool {
        !matches!(self, Kind::Art | Kind::Shader(Look::Silk))
    }
}

/// What the wall is made of, for one song / palette / screen.
pub(crate) struct Wall {
    pub base: Rgba,
    /// Per song: drift + swirl (art) or the cover; cross-faded on change.
    pub art: Vec<Layer>,
    /// Per palette: the two glows (art only).
    pub fields: Vec<Layer>,
    /// Above the shader layer (none for Silk).
    pub veil: Option<Layer>,
    /// The shader layer, between the art and the fields.
    pub shader: Option<shader::Spec>,
}

/// The inputs a wall is built from.
pub(crate) struct Spec<'a> {
    pub kind: Kind,
    pub art: Option<&'a [u8]>,
    pub palette: [Rgba; 3],
    /// The same palette as bytes (the shaders' colours).
    pub palette_u8: [[u8; 3]; 3],
    /// Work area in CSS px.
    pub css: (f32, f32),
    pub scale: f32,
    /// `prefers-reduced-motion`: the swirl stands still.
    pub reduce: bool,
}

fn mat_scale(s: f32) -> Matrix3x2 {
    Matrix3x2 {
        M11: s,
        M12: 0.0,
        M21: 0.0,
        M22: s,
        M31: 0.0,
        M32: 0.0,
    }
}

pub(super) fn cover_pulse_matrix(scale: f32, w: u32, h: u32) -> Matrix3x2 {
    Matrix3x2 {
        M31: (1.0 - scale) * w as f32 / 2.0,
        M32: (1.0 - scale) * h as f32 / 2.0,
        ..mat_scale(scale)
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

pub(super) fn d2d(c: Rgba) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c.r,
        g: c.g,
        b: c.b,
        a: c.a,
    }
}

/// Decodes `bytes` and crops it like `object-fit: cover` to `w` × `h`
/// device px.
pub(crate) fn cover_bitmap(
    wic: &IWICImagingFactory,
    ctx: &ID2D1DeviceContext5,
    bytes: &[u8],
    w: u32,
    h: u32,
) -> Result<ID2D1Bitmap1> {
    unsafe {
        let stream = wic.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let decoder =
            wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        let (mut iw, mut ih) = (0u32, 0u32);
        frame.GetSize(&mut iw, &mut ih)?;
        let (w, h) = (w.max(1), h.max(1));
        let k = (w as f32 / iw.max(1) as f32).max(h as f32 / ih.max(1) as f32);
        let (sw, sh) = (
            ((iw as f32 * k).round() as u32).max(w),
            ((ih as f32 * k).round() as u32).max(h),
        );
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(&frame, sw, sh, WICBitmapInterpolationModeHighQualityCubic)?;
        let clipper = wic.CreateBitmapClipper()?;
        let crop = WICRect {
            X: ((sw - w) / 2) as i32,
            Y: ((sh - h) / 2) as i32,
            Width: w as i32,
            Height: h as i32,
        };
        clipper.Initialize(&scaler, &crop)?;
        let conv = wic.CreateFormatConverter()?;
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
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
            colorContext: ManuallyDrop::new(None),
        };
        ctx.CreateBitmapFromWicBitmap(&conv, Some(&props))
    }
}

/// A GPU target bitmap of `w` × `h` device px (96 DPI: we draw in pixels).
fn target(ctx: &ID2D1DeviceContext5, w: u32, h: u32) -> Result<ID2D1Bitmap1> {
    unsafe {
        let mut props = gpu::target_props(1.0, false);
        props.bitmapOptions = D2D1_BITMAP_OPTIONS_TARGET;
        ctx.CreateBitmap(
            D2D_SIZE_U {
                width: w.max(1),
                height: h.max(1),
            },
            None,
            0,
            &props,
        )
    }
}

fn set_f32(fx: &ID2D1Effect, prop: u32, v: f32) -> Result<()> {
    unsafe { fx.SetValue(prop, D2D1_PROPERTY_TYPE_FLOAT, &v.to_le_bytes()) }
}

/// A CSS colour-matrix filter step (`saturate()` / `brightness()`), clamped
/// after itself like the browser's per-filter steps.
fn color_matrix(
    ctx: &ID2D1DeviceContext5,
    input: &ID2D1Image,
    m: [f32; 20],
) -> Result<ID2D1Effect> {
    unsafe {
        let fx = ctx.CreateEffect(&CLSID_D2D1ColorMatrix)?;
        fx.SetInput(0, input, true);
        let mut bytes = Vec::with_capacity(80);
        for v in m {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        fx.SetValue(
            D2D1_COLORMATRIX_PROP_COLOR_MATRIX.0 as u32,
            D2D1_PROPERTY_TYPE_MATRIX_5X4,
            &bytes,
        )?;
        fx.SetValue(
            D2D1_COLORMATRIX_PROP_CLAMP_OUTPUT.0 as u32,
            D2D1_PROPERTY_TYPE_BOOL,
            &1u32.to_le_bytes(),
        )?;
        Ok(fx)
    }
}

/// `saturate(s)` (Filter Effects spec matrix), row-major 5×4 for D2D
/// (D2D multiplies a row vector: out = [r g b a 1] · M).
fn saturate(s: f32) -> [f32; 20] {
    let m = [
        [0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s],
        [0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s],
        [0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s],
    ];
    // Column-major for D2D: element (in i → out j) = m[j][i].
    let mut out = [0.0; 20];
    for i in 0..3 {
        for j in 0..3 {
            out[i * 4 + j] = m[j][i];
        }
    }
    out[15] = 1.0; // alpha passes through
    out
}

fn brightness(b: f32) -> [f32; 20] {
    let mut out = [0.0; 20];
    out[0] = b;
    out[5] = b;
    out[10] = b;
    out[15] = 1.0;
    out
}

/// Draws `img` blurred (σ = `blur` device px), then saturated and darkened,
/// into a fresh bitmap with room for the blur. Returns it and the offset of
/// the original picture's top-left inside it.
fn filtered(
    ctx: &ID2D1DeviceContext5,
    img: &ID2D1Bitmap1,
    size: (u32, u32),
    blur: f32,
    sat: f32,
    bright: f32,
) -> Result<(ID2D1Bitmap1, f32)> {
    unsafe {
        let margin = (blur * 3.0).ceil();
        let (w, h) = (size.0 + 2 * margin as u32, size.1 + 2 * margin as u32);
        let out = target(ctx, w, h)?;
        let fx = ctx.CreateEffect(&CLSID_D2D1GaussianBlur)?;
        fx.SetInput(0, img, true);
        set_f32(
            &fx,
            D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
            blur,
        )?;
        fx.SetValue(
            D2D1_GAUSSIANBLUR_PROP_OPTIMIZATION.0 as u32,
            D2D1_PROPERTY_TYPE_ENUM,
            &(D2D1_GAUSSIANBLUR_OPTIMIZATION_QUALITY.0 as u32).to_le_bytes(),
        )?;
        let blurred: ID2D1Image = fx.GetOutput()?;
        let s = color_matrix(ctx, &blurred, saturate(sat))?;
        let s_out: ID2D1Image = s.GetOutput()?;
        let b = color_matrix(ctx, &s_out, brightness(bright))?;
        let b_out: ID2D1Image = b.GetOutput()?;
        ctx.SetTarget(&out);
        ctx.SetDpi(96.0, 96.0);
        ctx.BeginDraw();
        ctx.Clear(Some(&D2D1_COLOR_F::default()));
        ctx.DrawImage(
            &b_out,
            Some(&Vector2 {
                X: margin,
                Y: margin,
            }),
            None,
            D2D1_INTERPOLATION_MODE_LINEAR,
            D2D1_COMPOSITE_MODE_SOURCE_OVER,
        );
        ctx.EndDraw(None, None)?;
        ctx.SetTarget(None);
        Ok((out, margin))
    }
}

/// The cover clipped to a circle of `d` device px (`border-radius: 50%`).
fn round_cover(
    wic: &IWICImagingFactory,
    ctx: &ID2D1DeviceContext5,
    factory: &ID2D1Factory1,
    bytes: &[u8],
    d: u32,
) -> Result<ID2D1Bitmap1> {
    unsafe {
        let art = cover_bitmap(wic, ctx, bytes, d, d)?;
        let out = target(ctx, d, d)?;
        let brush = ctx.CreateBitmapBrush(&art, None, None)?;
        let r = d as f32 / 2.0;
        let circle = D2D1_ELLIPSE {
            point: Vector2 { X: r, Y: r },
            radiusX: r,
            radiusY: r,
        };
        let _ = factory;
        ctx.SetTarget(&out);
        ctx.SetDpi(96.0, 96.0);
        ctx.BeginDraw();
        ctx.Clear(Some(&D2D1_COLOR_F::default()));
        ctx.FillEllipse(&circle, &brush);
        ctx.EndDraw(None, None)?;
        ctx.SetTarget(None);
        Ok(out)
    }
}

/// Appends one straight-alpha pixel as premultiplied BGRA bytes.
fn push_px(out: &mut Vec<u8>, r: f32, g: f32, b: f32, a: f32) {
    let a = a.clamp(0.0, 1.0);
    let q = |v: f32| ((v.clamp(0.0, 1.0) * a) * 255.0 + 0.5) as u8;
    out.extend_from_slice(&[q(b), q(g), q(r), (a * 255.0 + 0.5) as u8]);
}

/// A bitmap from premultiplied BGRA rows.
fn from_pixels(ctx: &ID2D1DeviceContext5, w: u32, h: u32, bgra: &[u8]) -> Result<ID2D1Bitmap1> {
    unsafe {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
            colorContext: ManuallyDrop::new(None),
        };
        ctx.CreateBitmap(
            D2D_SIZE_U {
                width: w,
                height: h,
            },
            Some(bgra.as_ptr().cast()),
            w * 4,
            &props,
        )
    }
}

/// `radial-gradient(closest-side, color-mix(c k%, transparent), transparent)`
/// on a `d` px circle box, drawn with `mix-blend-mode: screen` at `opacity`.
/// Screen over a dark wall is nearly "add": the glow is stored as its
/// screen contribution (premultiplied colour = coverage × colour) with the
/// mean of that as alpha, which matches screen within a few levels there.
fn field(ctx: &ID2D1DeviceContext5, c: Rgba, k: f32, opacity: f32, d: u32) -> Result<ID2D1Bitmap1> {
    let r = d as f32 / 2.0;
    let mut px: Vec<u8> = Vec::with_capacity((d * d * 4) as usize);
    for y in 0..d {
        for x in 0..d {
            let (fx, fy) = (x as f32 + 0.5 - r, y as f32 + 0.5 - r);
            let t = ((fx * fx + fy * fy).sqrt() / r).min(1.0);
            let cov = k * (1.0 - t) * opacity;
            // Premultiplied screen contribution per channel.
            let (pr, pg, pb) = (c.r * cov, c.g * cov, c.b * cov);
            let a = ((pr + pg + pb) / 3.0).max(1e-6);
            push_px(&mut px, pr / a, pg / a, pb / a, a);
        }
    }
    from_pixels(ctx, d, d, &px)
}

/// Small deterministic noise (xorshift), for the grain.
struct Noise(u32);
impl Noise {
    fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }
}

/// One gradient of a veil (CSS `radial-gradient` / `linear-gradient` with
/// one ink colour), sizes as fractions of the screen.
#[derive(Clone, Copy)]
enum Grad {
    /// Centre y, radii (of width / height), inner stop, alpha in, alpha out.
    Radial {
        cy: f32,
        rx: f32,
        ry: f32,
        inner: f32,
        a_in: f32,
        a_out: f32,
        ink: [u8; 3],
    },
    /// Alpha at the top and at the bottom.
    Linear { top: f32, bottom: f32, ink: [u8; 3] },
}

const VEIL_INK: [u8; 3] = [3, 2, 8];

/// `.veil` of the page: radial over linear (`watery`: the Cover / Water one).
fn veil_grads(watery: bool) -> [Grad; 2] {
    let (cy, rx, ry, inner, a_in, a_out, top, bottom) = if watery {
        (0.45, 1.3, 1.0, 0.30, 0.12, 0.6, 0.25, 0.45)
    } else {
        (0.40, 1.2, 0.9, 0.40, 0.0, 0.62, 0.18, 0.5)
    };
    [
        Grad::Linear {
            top,
            bottom,
            ink: VEIL_INK,
        },
        Grad::Radial {
            cy,
            rx,
            ry,
            inner,
            a_in,
            a_out,
            ink: VEIL_INK,
        },
    ]
}

/// Gradients (bottom to top) + the page's fine grain on top, baked.
fn veil(
    ctx: &ID2D1DeviceContext5,
    w: u32,
    h: u32,
    scale: f32,
    grads: &[Grad],
) -> Result<ID2D1Bitmap1> {
    let (fw, fh) = (w as f32, h as f32);
    let mut noise = Noise(0x9e37_79b9);
    let tile = (160.0 * scale).round().max(1.0) as usize;
    let grain: Vec<f32> = (0..tile * tile).map(|_| noise.next()).collect();
    let inks: Vec<[f32; 3]> = grads
        .iter()
        .map(|g| match *g {
            Grad::Radial { ink, .. } | Grad::Linear { ink, .. } => ink.map(|v| v as f32 / 255.0),
        })
        .collect();
    let mut px: Vec<u8> = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let fy = (y as f32 + 0.5) / fh;
        for x in 0..w {
            let fx = (x as f32 + 0.5) / fw;
            // Premultiplied, source-over from the bottom up.
            let (mut c, mut a) = ([0.0f32; 3], 0.0f32);
            for (g, ink) in grads.iter().zip(&inks) {
                let ga = match *g {
                    Grad::Radial {
                        cy,
                        rx,
                        ry,
                        inner,
                        a_in,
                        a_out,
                        ..
                    } => {
                        let dx = (fx - 0.5) / rx;
                        let dy = (fy - cy) / ry;
                        let t = (dx * dx + dy * dy).sqrt();
                        if t <= inner {
                            a_in
                        } else {
                            a_in + (a_out - a_in) * ((t - inner) / (1.0 - inner)).min(1.0)
                        }
                    }
                    Grad::Linear { top, bottom, .. } => top + (bottom - top) * fy,
                };
                for i in 0..3 {
                    c[i] = ink[i] * ga + c[i] * (1.0 - ga);
                }
                a = ga + a * (1.0 - ga);
            }
            // Grain on top: grey noise at 7 % (feTurbulence's alpha ~0.5).
            let g = grain[(y as usize % tile) * tile + (x as usize % tile)];
            let ga = 0.07 * 0.5;
            let out_a = ga + a * (1.0 - ga);
            let mixc = |v: f32| (g * ga + v * (1.0 - ga)) / out_a;
            push_px(&mut px, mixc(c[0]), mixc(c[1]), mixc(c[2]), out_a);
        }
    }
    from_pixels(ctx, w, h, &px)
}

/// The size a cover image says it has.
fn image_size(wic: &IWICImagingFactory, bytes: &[u8]) -> Result<(u32, u32)> {
    unsafe {
        let stream = wic.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let decoder =
            wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let (mut w, mut h) = (0u32, 0u32);
        decoder.GetFrame(0)?.GetSize(&mut w, &mut h)?;
        Ok((w.max(1), h.max(1)))
    }
}

/// `FittedCover.svelte`: the whole cover at the screen's height (as wide, on
/// a tall screen), its left and right edges fading into a soft, blurred,
/// darker copy that fills the rest. `dim` = the sharp cover's brightness.
/// Returns [fill, fit], centred on the screen (`sw` × `sh` device px).
fn fitted(
    ctx: &ID2D1DeviceContext5,
    wic: &IWICImagingFactory,
    bytes: &[u8],
    sw: u32,
    sh: u32,
    dim: f32,
) -> Result<Vec<Layer>> {
    unsafe {
        // The soft copy: the middle of the cover at 128 px, blur 2.4,
        // saturate 1.25, brightness .55, inner 96 px kept, stretched to cover.
        let small = cover_bitmap(wic, ctx, bytes, 128, 128)?;
        let (soft, m) = filtered(ctx, &small, (128, 128), 2.4, 1.25, 0.55)?;
        let fill = target(ctx, 96, 96)?;
        ctx.SetTarget(&fill);
        ctx.SetDpi(96.0, 96.0);
        ctx.BeginDraw();
        ctx.Clear(Some(&D2D1_COLOR_F::default()));
        ctx.DrawImage(
            &soft,
            Some(&Vector2 {
                X: -(m + 16.0),
                Y: -(m + 16.0),
            }),
            None,
            D2D1_INTERPOLATION_MODE_LINEAR,
            D2D1_COMPOSITE_MODE_SOURCE_OVER,
        );
        ctx.EndDraw(None, None)?;
        ctx.SetTarget(None);
        let (fw, fh) = (sw as f32, sh as f32);
        let mut out = vec![Layer {
            bitmap: fill,
            size: (96, 96),
            motion: Motion::fixed((48.0, 48.0), (fw / 2.0, fh / 2.0), fw.max(fh) / 96.0, 1.0),
        }];

        // The sharp cover: as tall as the screen (or as wide, if that's less),
        // its sides fading out (0 → 14 % → 86 % → 100 %).
        let (iw, ih) = image_size(wic, bytes)?;
        let s = (fh / ih as f32).min(fw / iw as f32);
        let (dw, dh) = (
            ((iw as f32 * s).round() as u32).max(1),
            ((ih as f32 * s).round() as u32).max(1),
        );
        let img = cover_bitmap(wic, ctx, bytes, dw, dh)?;
        let bright = color_matrix(ctx, &img.cast::<ID2D1Image>()?, brightness(dim))?;
        let bright: ID2D1Image = bright.GetOutput()?;
        let fit = target(ctx, dw, dh)?;
        let stops = [(0.0, 0.0), (0.14, 1.0), (0.86, 1.0), (1.0, 0.0)].map(|(position, a)| {
            D2D1_GRADIENT_STOP {
                position,
                color: D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a,
                },
            }
        });
        let rt: ID2D1RenderTarget = ctx.cast()?;
        let coll =
            rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
        let mask = rt.CreateLinearGradientBrush(
            &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 { X: 0.0, Y: 0.0 },
                endPoint: Vector2 {
                    X: dw as f32,
                    Y: 0.0,
                },
            },
            None,
            &coll,
        )?;
        ctx.SetTarget(&fit);
        ctx.SetDpi(96.0, 96.0);
        ctx.BeginDraw();
        ctx.Clear(Some(&D2D1_COLOR_F::default()));
        let params = D2D1_LAYER_PARAMETERS1 {
            contentBounds: rect(0.0, 0.0, dw as f32, dh as f32),
            geometricMask: ManuallyDrop::new(None),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: 1.0,
            opacityBrush: ManuallyDrop::new(Some(mask.cast()?)),
            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
        };
        ctx.PushLayer(&params, None);
        ctx.DrawImage(
            &bright,
            None,
            None,
            D2D1_INTERPOLATION_MODE_LINEAR,
            D2D1_COMPOSITE_MODE_SOURCE_OVER,
        );
        ctx.PopLayer();
        ManuallyDrop::into_inner(params.opacityBrush);
        ctx.EndDraw(None, None)?;
        ctx.SetTarget(None);
        out.push(Layer {
            bitmap: fit,
            size: (dw, dh),
            motion: Motion::fixed(
                (dw as f32 / 2.0, dh as f32 / 2.0),
                (fw / 2.0, fh / 2.0),
                1.0,
                1.0,
            ),
        });
        Ok(out)
    }
}

impl Wall {
    /// Builds every picture of the wall.
    pub fn build(
        ctx: &ID2D1DeviceContext5,
        factory: &ID2D1Factory1,
        wic: &IWICImagingFactory,
        spec: &Spec,
    ) -> Result<Self> {
        let k = spec.scale;
        let (cw, ch) = spec.css;
        let (vw, vh) = (cw / 100.0, ch / 100.0);
        let vmax = vw.max(vh);
        let vmin = vw.min(vh);
        let [c1, c2, _] = spec.palette;
        let base = mix(c1, 0.16, Rgba::rgb([6, 5, 11]));
        if spec.kind == Kind::None {
            return Ok(Self {
                base: base.with_alpha(0.0),
                art: Vec::new(),
                fields: Vec::new(),
                veil: None,
                shader: None,
            });
        }
        let dev = |v: f32| (v * k).round().max(1.0) as u32;
        let (sw, sh) = (dev(cw), dev(ch));

        let mut art = Vec::new();
        let mut fields = Vec::new();
        match (spec.kind, spec.art) {
            (Kind::Art, Some(bytes)) => {
                // .drift > .wash: 18vw × 11.25vw, blur 9, saturate 1.5,
                // brightness .78, ×7.2, opacity .85; the drift box (inset
                // −12 %) swings 70 s: translate(−2.5 %, −1.5 %) rotate(−2°)
                // scale(1.02) ↔ translate(2.5 %, 2 %) rotate(2.5°) scale(1.1).
                let (ww, wh) = (dev(18.0 * vw), dev(18.0 * vw * 10.0 / 16.0));
                let img = cover_bitmap(wic, ctx, bytes, ww, wh)?;
                let (bmp, m) = filtered(ctx, &img, (ww, wh), 9.0 * k, 1.5, 0.78)?;
                let (bw, bh) = (ww + 2 * m as u32, wh + 2 * m as u32);
                let box_w = 1.24 * cw * k;
                let box_h = 1.24 * ch * k;
                art.push(Layer {
                    bitmap: bmp,
                    size: (bw, bh),
                    motion: Motion {
                        anchor: (bw as f32 / 2.0, bh as f32 / 2.0),
                        at: (cw * k / 2.0, ch * k / 2.0),
                        dx: Track::swing(70.0, -0.025 * box_w, 0.025 * box_w),
                        dy: Track::swing(70.0, -0.015 * box_h, 0.02 * box_h),
                        rot: Track::swing(70.0, -2.0, 2.5),
                        scale: Track::swing(70.0, 1.02 * 7.2, 1.1 * 7.2),
                        opacity: 0.85,
                    },
                });
                // .swirl > .blob ×4: 20vmax circles, blur 13, saturate 1.7,
                // brightness .9, opacity .78. In the page, `.swirl > .blob`
                // (inset: auto; opacity) out-ranks `.b1`…`.b4`, so their
                // left/top and b4's .6 never apply: all four turn around the
                // top-left corner. That is the look people know; kept.
                let d = dev(20.0 * vmax);
                let round = round_cover(wic, ctx, factory, bytes, d)?;
                let (blob, m) = filtered(ctx, &round, (d, d), 13.0 * k, 1.7, 0.9)?;
                let bs = d + 2 * m as u32;
                let v = vmax * k;
                // (left %, top %, period, opacity, keyframes: (dx, dy, rot, scale) in vmax)
                type Key = (f32, f32, f32, f32);
                let blobs: [(f32, f32, f64, f32, [Key; 5]); 4] = [
                    (
                        0.28,
                        0.32,
                        84.0,
                        0.78,
                        [
                            (0.0, 0.0, 0.0, 3.4),
                            (9.0, 5.0, 90.0, 3.8),
                            (4.0, 12.0, 180.0, 3.3),
                            (-6.0, 6.0, 270.0, 3.7),
                            (0.0, 0.0, 360.0, 3.4),
                        ],
                    ),
                    (
                        0.74,
                        0.30,
                        102.0,
                        0.78,
                        [
                            (0.0, 0.0, 0.0, 3.6),
                            (-10.0, 6.0, -90.0, 3.2),
                            (-14.0, -2.0, -180.0, 3.9),
                            (-4.0, -7.0, -270.0, 3.4),
                            (0.0, 0.0, -360.0, 3.6),
                        ],
                    ),
                    (
                        0.38,
                        0.78,
                        96.0,
                        0.78,
                        [
                            (0.0, 0.0, 40.0, 3.3),
                            (12.0, -6.0, 130.0, 3.7),
                            (20.0, 2.0, 220.0, 3.2),
                            (8.0, 6.0, 310.0, 3.6),
                            (0.0, 0.0, 400.0, 3.3),
                        ],
                    ),
                    (
                        0.70,
                        0.74,
                        120.0,
                        0.6,
                        [
                            (0.0, 0.0, 0.0, 3.2),
                            (-8.0, -10.0, -90.0, 3.6),
                            (-18.0, -4.0, -180.0, 3.1),
                            (-6.0, 4.0, -270.0, 3.5),
                            (0.0, 0.0, -360.0, 3.2),
                        ],
                    ),
                ];
                for (_left, _top, period, _opacity, keys) in blobs {
                    let track = |f: &dyn Fn(&Key) -> f32| {
                        let pts: Vec<(f64, f32)> = keys
                            .iter()
                            .enumerate()
                            .map(|(i, key)| (i as f64 / 4.0, f(key)))
                            .collect();
                        if spec.reduce {
                            Track::still(pts[0].1)
                        } else {
                            Track::new(period, false, &pts)
                        }
                    };
                    art.push(Layer {
                        bitmap: blob.clone(),
                        size: (bs, bs),
                        motion: Motion {
                            anchor: (bs as f32 / 2.0, bs as f32 / 2.0),
                            at: (0.0, 0.0),
                            dx: track(&|key| key.0 * v),
                            dy: track(&|key| key.1 * v),
                            rot: track(&|key| key.2),
                            scale: track(&|key| key.3),
                            opacity: 0.78,
                        },
                    });
                }
            }
            (Kind::Cover, Some(bytes)) => {
                // .plain-cover: min(78vh, 62vw) square, radius 6, shadow
                // 0 40px 120px −30px rgba(0,0,0,.9).
                let side_css = (78.0 * vh).min(62.0 * vw);
                let side = dev(side_css);
                let img = cover_bitmap(wic, ctx, bytes, side, side)?;
                let (bmp, pad) = shadowed_card(ctx, factory, &img, side, k)?;
                let s = (side + 2 * pad) as f32;
                art.push(Layer {
                    bitmap: bmp,
                    size: (side + 2 * pad, side + 2 * pad),
                    motion: Motion::fixed(
                        (s / 2.0, s / 2.0),
                        (cw * k / 2.0, ch * k / 2.0),
                        1.0,
                        1.0,
                    ),
                });
            }
            (Kind::Shader(look), Some(bytes)) if look.is_art() => {
                // ArtWall's box: min(78vh, 62vw) square in the middle, with
                // the cover's card and shadow; the shader draws over it.
                let side = dev((78.0 * vh).min(62.0 * vw));
                let img = cover_bitmap(wic, ctx, bytes, side, side)?;
                let (bmp, pad) = shadowed_card(ctx, factory, &img, side, k)?;
                let s = (side + 2 * pad) as f32;
                art.push(Layer {
                    bitmap: bmp,
                    size: (side + 2 * pad, side + 2 * pad),
                    motion: Motion::fixed(
                        (s / 2.0, s / 2.0),
                        (cw * k / 2.0, ch * k / 2.0),
                        1.0,
                        1.0,
                    ),
                });
            }
            // The shader covers the whole screen.
            (Kind::Shader(Look::Ascii | Look::Caustics), Some(_)) => {}
            (Kind::Shader(look), Some(bytes)) => {
                let dim = match look {
                    Look::Silk => 0.82,
                    Look::Dots => 0.85,
                    _ => 1.0,
                };
                let mut layers = fitted(ctx, wic, bytes, sw, sh, dim)?;
                if look == Look::Living && !spec.reduce {
                    // The drift: scale(s) translate(x %, y %), 60 s each way.
                    // keys: (offset, scale, x %, y %)
                    let keys = [
                        (0.0, 1.0, -1.2, 0.8),
                        (0.35, 1.03, 1.0, -0.4),
                        (0.70, 1.05, -0.3, -0.8),
                        (1.0, 1.02, 1.2, 0.5),
                    ];
                    let (fw, fh) = (sw as f32, sh as f32);
                    for l in &mut layers {
                        let base = l.motion.scale.at(0.0);
                        let track = |f: &dyn Fn(f32, f32, f32) -> f32| {
                            let pts: Vec<(f64, f32)> =
                                keys.iter().map(|&(o, s, x, y)| (o, f(s, x, y))).collect();
                            Track::new(60.0, true, &pts)
                        };
                        l.motion.scale = track(&|s, _, _| base * s);
                        l.motion.dx = track(&|s, x, _| s * x / 100.0 * fw);
                        l.motion.dy = track(&|s, _, y| s * y / 100.0 * fh);
                    }
                } else if look == Look::Living {
                    for l in &mut layers {
                        let base = l.motion.scale.at(0.0);
                        l.motion.scale = Track::still(base * 1.02);
                    }
                }
                art.extend(layers);
            }
            (Kind::None, _) | (_, None) => {}
        }
        let _ = vmin;
        if spec.kind == Kind::Art {
            // .field: 70vmax circles, opacity .5, screen; drawn at half
            // size (smooth glows) and scaled ×2 by the compositor.
            let d_full = 70.0 * vmax * k;
            let d = (d_full / 2.0).round().max(1.0) as u32;
            let half = d as f32 / 2.0;
            let v = vmax * k;
            let f1 = field(ctx, c1, 0.8, 0.5, d)?;
            fields.push(Layer {
                bitmap: f1,
                size: (d, d),
                motion: Motion {
                    anchor: (half, half),
                    // left −18vmax, top −24vmax → centre (17, 11) vmax
                    at: (17.0 * v, 11.0 * v),
                    dx: Track::swing(48.0, 0.0, 22.0 * v),
                    dy: Track::swing(48.0, 0.0, 14.0 * v),
                    rot: Track::still(0.0),
                    scale: Track::still(d_full / d as f32),
                    opacity: 1.0,
                },
            });
            let f2 = field(ctx, c2, 0.75, 0.5, d)?;
            fields.push(Layer {
                bitmap: f2,
                size: (d, d),
                motion: Motion {
                    anchor: (half, half),
                    // right −22vmax, bottom −30vmax → centre (W − 13, H − 5) vmax
                    at: (cw * k - 13.0 * v, ch * k - 5.0 * v),
                    dx: Track::swing(56.0, 0.0, -26.0 * v),
                    dy: Track::swing(56.0, 0.0, -12.0 * v),
                    rot: Track::still(0.0),
                    scale: Track::still(d_full / d as f32),
                    opacity: 1.0,
                },
            });
        }
        let watery = spec.kind.watery();
        let mut grads: Vec<Grad> = Vec::new();
        match spec.kind {
            // Aurora's own `.shade`, under the wall's veil.
            Kind::Shader(Look::Aurora) => grads.push(Grad::Radial {
                cy: 0.45,
                rx: 1.3,
                ry: 1.0,
                inner: 0.35,
                a_in: 0.05,
                a_out: 0.5,
                ink: VEIL_INK,
            }),
            // Dots' `.vignette`: ellipse at center (farthest corner).
            Kind::Shader(Look::Dots) => grads.push(Grad::Radial {
                cy: 0.5,
                rx: std::f32::consts::FRAC_1_SQRT_2,
                ry: std::f32::consts::FRAC_1_SQRT_2,
                inner: 0.55,
                a_in: 0.0,
                a_out: 0.4,
                ink: [5, 6, 8],
            }),
            _ => {}
        }
        grads.extend(veil_grads(watery));
        // Silk: `.silky > .veil { display: none }`.
        let veil = if spec.kind == Kind::Shader(Look::Silk) {
            None
        } else {
            Some(Layer {
                bitmap: veil(ctx, sw, sh, k, &grads)?,
                size: (sw, sh),
                motion: Motion::fixed((0.0, 0.0), (0.0, 0.0), 1.0, 1.0),
            })
        };
        // The shader layer: where it sits and its drawing size (the page's
        // canvas: CSS px × the page's own factor).
        let shader = match spec.kind {
            Kind::Shader(look) => {
                let (rect, css_res) = if look.is_art() {
                    let side_css = (78.0 * vh).min(62.0 * vw);
                    let side = side_css * k;
                    let factor = match look {
                        Look::Water => 0.7,
                        Look::Frost => 0.6,
                        Look::Mosaic => 0.9,
                        _ => 0.85,
                    };
                    (
                        ((cw * k - side) / 2.0, (ch * k - side) / 2.0, side, side),
                        (side_css * factor, side_css * factor),
                    )
                } else {
                    let factor = match look {
                        Look::Silk => 0.45,
                        Look::Aurora | Look::Caustics => 0.5,
                        Look::Living => 1.0 / 3.0,
                        Look::Ascii => k.min(2.0),
                        _ => k.min(1.5),
                    };
                    ((0.0, 0.0, sw as f32, sh as f32), (cw * factor, ch * factor))
                };
                Some(shader::Spec {
                    look,
                    rect,
                    res: (
                        (css_res.0.round() as u32).max(64),
                        (css_res.1.round() as u32).max(64),
                    ),
                    colors: shader::colors_for(look, spec.palette_u8),
                    scale: k,
                })
            }
            _ => None,
        };
        // Silk, Aurora, Living and Dots sit on FittedCover's dark ground.
        let base = match spec.kind {
            Kind::Shader(Look::Silk | Look::Aurora | Look::Living | Look::Dots) => {
                Rgba::rgb([5, 4, 7])
            }
            _ => base,
        };
        Ok(Self {
            base,
            art,
            fields,
            veil,
            shader,
        })
    }

    /// Paints the wall as it looks `t` seconds into its motion (offscreen
    /// check renders; the live window uses compositor animations instead).
    pub fn paint(
        &self,
        ctx: &ID2D1DeviceContext5,
        t: f64,
        pulse: Matrix3x2,
        between: impl FnOnce(),
    ) {
        unsafe {
            ctx.Clear(Some(&d2d(self.base)));
            self.paint_layers(ctx, t, &self.art, pulse);
            ctx.SetTransform(&mat_scale(1.0));
            between();
            let above: Vec<&Layer> = self.fields.iter().chain(self.veil.as_ref()).collect();
            self.paint_layers(ctx, t, above, mat_scale(1.0));
        }
    }

    pub(super) fn paint_layers<'a>(
        &self,
        ctx: &ID2D1DeviceContext5,
        t: f64,
        layers: impl IntoIterator<Item = &'a Layer>,
        parent: Matrix3x2,
    ) {
        unsafe {
            for l in layers {
                ctx.SetTransform(&(l.motion.matrix(t) * parent));
                ctx.DrawBitmap(
                    &l.bitmap,
                    Some(&rect(0.0, 0.0, l.size.0 as f32, l.size.1 as f32)),
                    l.motion.opacity,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    None,
                    None,
                );
            }
            ctx.SetTransform(&mat_scale(1.0));
        }
    }
}

/// The cover with radius 6 and its big soft shadow (`.plain-cover`).
fn shadowed_card(
    ctx: &ID2D1DeviceContext5,
    factory: &ID2D1Factory1,
    img: &ID2D1Bitmap1,
    side: u32,
    k: f32,
) -> Result<(ID2D1Bitmap1, u32)> {
    unsafe {
        // box-shadow 0 40px 120px −30px: offset 40, σ 60, spread −30.
        let (dy, sigma, spread) = (40.0 * k, 60.0 * k, -30.0 * k);
        let pad = (sigma * 3.0 + dy).ceil() as u32;
        let size = side + 2 * pad;
        let out = target(ctx, size, size)?;
        let s = side as f32;
        let p = pad as f32;
        let radius = 6.0 * k;
        // The shadow's shape: the card grown by the (negative) spread.
        let shape = ctx.CreateCommandList()?;
        ctx.SetTarget(&shape);
        ctx.BeginDraw();
        let black = ctx.CreateSolidColorBrush(
            &D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 1.0,
            },
            None,
        )?;
        ctx.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: rect(
                    p - spread,
                    p - spread + dy,
                    s + 2.0 * spread,
                    s + 2.0 * spread,
                ),
                radiusX: (radius + spread).max(0.0),
                radiusY: (radius + spread).max(0.0),
            },
            &black,
        );
        ctx.EndDraw(None, None)?;
        shape.Close()?;
        let fx = ctx.CreateEffect(&CLSID_D2D1Shadow)?;
        fx.SetInput(0, &shape, true);
        set_f32(
            &fx,
            D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION.0 as u32,
            sigma,
        )?;
        let mut col = Vec::new();
        for v in [0.0f32, 0.0, 0.0, 0.9] {
            col.extend_from_slice(&v.to_le_bytes());
        }
        fx.SetValue(
            D2D1_SHADOW_PROP_COLOR.0 as u32,
            D2D1_PROPERTY_TYPE_VECTOR4,
            &col,
        )?;
        let shadow: ID2D1Image = fx.GetOutput()?;
        let card = factory.CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT {
            rect: rect(p, p, s, s),
            radiusX: radius,
            radiusY: radius,
        })?;
        let brush = ctx.CreateBitmapBrush(img, None, None)?;
        brush.SetTransform(&Matrix3x2 {
            M11: 1.0,
            M12: 0.0,
            M21: 0.0,
            M22: 1.0,
            M31: p,
            M32: p,
        });
        ctx.SetTarget(&out);
        ctx.SetDpi(96.0, 96.0);
        ctx.BeginDraw();
        ctx.Clear(Some(&D2D1_COLOR_F::default()));
        ctx.DrawImage(
            &shadow,
            None,
            None,
            D2D1_INTERPOLATION_MODE_LINEAR,
            D2D1_COMPOSITE_MODE_SOURCE_OVER,
        );
        ctx.FillGeometry(&card, &brush, None);
        ctx.EndDraw(None, None)?;
        ctx.SetTarget(None);
        Ok((out, pad))
    }
}

/// A DirectComposition visual showing `l`, moving by its tracks (`elapsed`
/// seconds already done; `frozen` = stand still at that moment).
pub(crate) fn visual(
    dcomp: &IDCompositionDevice,
    ctx: &ID2D1DeviceContext5,
    l: &Layer,
    elapsed: f64,
    frozen: bool,
) -> Result<IDCompositionVisual> {
    unsafe {
        let (w, h) = l.size;
        let surface = dcomp.CreateSurface(
            w,
            h,
            DXGI_FORMAT_B8G8R8A8_UNORM,
            DXGI_ALPHA_MODE_PREMULTIPLIED,
        )?;
        let mut offset = POINT::default();
        let dxgi: IDXGISurface = surface.BeginDraw(None, &mut offset)?;
        let target =
            ctx.CreateBitmapFromDxgiSurface(&dxgi, Some(&gpu::target_props(1.0, false)))?;
        ctx.SetTarget(&target);
        ctx.SetDpi(96.0, 96.0);
        ctx.BeginDraw();
        let (ox, oy) = (offset.x as f32, offset.y as f32);
        ctx.PushAxisAlignedClip(
            &rect(ox, oy, w as f32, h as f32),
            D2D1_ANTIALIAS_MODE_ALIASED,
        );
        ctx.Clear(Some(&D2D1_COLOR_F::default()));
        ctx.DrawBitmap(
            &l.bitmap,
            Some(&rect(ox, oy, w as f32, h as f32)),
            1.0,
            D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
            None,
            None,
        );
        ctx.PopAxisAlignedClip();
        ctx.EndDraw(None, None)?;
        ctx.SetTarget(None);
        surface.EndDraw()?;

        let v = dcomp.CreateVisual()?;
        v.SetContent(&surface)?;
        v.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
        let m = &l.motion;
        let anchor = dcomp.CreateTranslateTransform()?;
        anchor.SetOffsetX2(-m.anchor.0)?;
        anchor.SetOffsetY2(-m.anchor.1)?;
        let scale = dcomp.CreateScaleTransform()?;
        let rot = dcomp.CreateRotateTransform()?;
        let pos = dcomp.CreateTranslateTransform()?;
        let at = |t: &Track, base: f32| -> Result<Option<IDCompositionAnimation>> {
            if frozen || t.is_still() {
                Ok(None)
            } else {
                let _ = base;
                t.animation(dcomp, elapsed).map(Some)
            }
        };
        match at(&m.scale, 0.0)? {
            Some(a) => {
                scale.SetScaleX(&a)?;
                scale.SetScaleY(&a)?;
            }
            None => {
                let s = m.scale.at(elapsed);
                scale.SetScaleX2(s)?;
                scale.SetScaleY2(s)?;
            }
        }
        match at(&m.rot, 0.0)? {
            Some(a) => rot.SetAngle(&a)?,
            None => rot.SetAngle2(m.rot.at(elapsed))?,
        }
        // Position = fixed spot + animated offset: two translates.
        let spot = dcomp.CreateTranslateTransform()?;
        spot.SetOffsetX2(m.at.0)?;
        spot.SetOffsetY2(m.at.1)?;
        match at(&m.dx, 0.0)? {
            Some(a) => pos.SetOffsetX(&a)?,
            None => pos.SetOffsetX2(m.dx.at(elapsed))?,
        }
        match at(&m.dy, 0.0)? {
            Some(a) => pos.SetOffsetY(&a)?,
            None => pos.SetOffsetY2(m.dy.at(elapsed))?,
        }
        let group = dcomp.CreateTransformGroup(&[
            Some(anchor.cast()?),
            Some(scale.cast()?),
            Some(rot.cast()?),
            Some(pos.cast()?),
            Some(spot.cast()?),
        ])?;
        v.SetTransform(&group)?;
        // Opacity (and fades) are set by the caller: set_opacity.
        Ok(v)
    }
}

/// A full-screen solid colour (`--base`) as a visual: one pixel, stretched.
pub(crate) fn solid(
    dcomp: &IDCompositionDevice,
    ctx: &ID2D1DeviceContext5,
    c: Rgba,
    w: u32,
    h: u32,
) -> Result<IDCompositionVisual> {
    unsafe {
        let surface = dcomp.CreateSurface(
            1,
            1,
            DXGI_FORMAT_B8G8R8A8_UNORM,
            DXGI_ALPHA_MODE_PREMULTIPLIED,
        )?;
        let mut offset = POINT::default();
        let dxgi: IDXGISurface = surface.BeginDraw(None, &mut offset)?;
        let target =
            ctx.CreateBitmapFromDxgiSurface(&dxgi, Some(&gpu::target_props(1.0, false)))?;
        ctx.SetTarget(&target);
        ctx.SetDpi(96.0, 96.0);
        ctx.BeginDraw();
        ctx.PushAxisAlignedClip(
            &rect(offset.x as f32, offset.y as f32, 1.0, 1.0),
            D2D1_ANTIALIAS_MODE_ALIASED,
        );
        ctx.Clear(Some(&d2d(c)));
        ctx.PopAxisAlignedClip();
        ctx.EndDraw(None, None)?;
        ctx.SetTarget(None);
        surface.EndDraw()?;
        let v = dcomp.CreateVisual()?;
        v.SetContent(&surface)?;
        v.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR)?;
        v.SetTransform2(&Matrix3x2 {
            M11: w as f32,
            M12: 0.0,
            M21: 0.0,
            M22: h as f32,
            M31: 0.0,
            M32: 0.0,
        })?;
        Ok(v)
    }
}

/// An opacity animation from `from` to `to` over `secs` (`ease` when asked,
/// else linear like svelte's `fade`), then holding `to`.
pub(crate) fn fade(
    dcomp: &IDCompositionDevice,
    from: f32,
    to: f32,
    secs: f64,
    ease: bool,
) -> Result<IDCompositionAnimation> {
    unsafe {
        let a = dcomp.CreateAnimation()?;
        if ease {
            // CSS `ease` sampled into 8 linear pieces (close enough for a fade).
            let n = 8;
            for i in 0..n {
                let (t0, t1) = (i as f64 / n as f64, (i + 1) as f64 / n as f64);
                let (e0, e1) = (
                    crate::motion::EASE.at(t0 as f32),
                    crate::motion::EASE.at(t1 as f32),
                );
                let v0 = from + (to - from) * e0;
                let v1 = from + (to - from) * e1;
                a.AddCubic(
                    t0 * secs,
                    v0,
                    (v1 - v0) / ((t1 - t0) * secs) as f32,
                    0.0,
                    0.0,
                )?;
            }
        } else {
            a.AddCubic(0.0, from, (to - from) / secs as f32, 0.0, 0.0)?;
        }
        a.End(secs, to)?;
        Ok(a)
    }
}

/// Sets a visual's opacity, fading from `from` (None = no fade).
pub(crate) fn set_opacity(
    dcomp: &IDCompositionDevice,
    v: &IDCompositionVisual,
    to: f32,
    from: Option<(f32, f64, bool)>,
) -> Result<()> {
    unsafe {
        let fx = dcomp.CreateEffectGroup()?;
        match from {
            Some((f, secs, ease)) if secs > 0.0 => {
                fx.SetOpacity(&fade(dcomp, f, to, secs, ease)?)?
            }
            _ => fx.SetOpacity2(to)?,
        }
        v.SetEffect(&fx)
    }
}
