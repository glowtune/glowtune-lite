//! The album art card on the wallpaper: the main app's eight looks (`ArtLook.svelte`
//! and the stage's card), drawn once per song into a few small pictures. What
//! turns (record, disc, tape reels) is its own picture, so the compositor spins
//! it and the app draws nothing. Sizes are in the page's units: `u` = card / 30.

use std::sync::Arc;

use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Imaging::IWICImagingFactory;
use windows::core::{Interface, Result, w};
use windows_numerics::{Matrix3x2, Matrix4x4, Vector2};

use super::clock::{gradient, shadow};
use super::track::Track;
use super::wall::{Layer, Motion, cover_bitmap, d2d};
use crate::color::Rgba;
use crate::fonts::{Fonts, UiFont};
use crate::gpu::{self, Gpu};
use crate::{ArtLook, CardPlace, SceneBox, SceneCard, spot};

/// What a picture of the card does when the song changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    Still,
    /// The CD, which goes back into its case.
    Disc,
    /// The blank paper over a new photo while it develops (swaps only).
    Veil,
    /// The stack's top page, which flips away.
    Top,
}

pub(crate) struct Piece {
    pub layer: Layer,
    pub role: Role,
}

pub(crate) struct Baked {
    pub look: ArtLook,
    /// The card's unit, device px (the swaps move by it).
    pub u: f32,
    /// The top edge of the stack's top page, which it flips about.
    pub hinge: f32,
    /// The card's middle and side, device px.
    pub centre: (f32, f32),
    pub side: f32,
    /// Back to front; the caption is last.
    pub pieces: Vec<Piece>,
}

/// Where the card sits, device px.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Frame {
    x: f32,
    y: f32,
    side: f32,
    /// From the card's bottom to its caption.
    gap: f32,
    title: f32,
    artist: f32,
}

fn frame(
    place: SceneBox,
    look: ArtLook,
    spot: CardPlace,
    at: Option<[u16; 2]>,
    size: u16,
) -> Frame {
    laid(place, look, spot, at, size).0
}

/// The part of the screen the card and its caption are seen in, device px.
pub(crate) fn area(
    place: SceneBox,
    look: ArtLook,
    spot: CardPlace,
    at: Option<[u16; 2]>,
    size: u16,
) -> [f32; 4] {
    laid(place, look, spot, at, size).1
}

fn laid(
    place: SceneBox,
    look: ArtLook,
    spot: CardPlace,
    at: Option<[u16; 2]>,
    size: u16,
) -> (Frame, [f32; 4]) {
    let usual = laid_at(place, look, spot, at, 1.0);
    let [_, _, w, h] = usual.1;
    let k = spot::factor(place, (w, h), size);
    if k == 1.0 {
        usual
    } else {
        laid_at(place, look, spot, at, k)
    }
}

/// The card `grow` times its usual size.
fn laid_at(
    place: SceneBox,
    look: ArtLook,
    spot: CardPlace,
    at: Option<[u16; 2]>,
    grow: f32,
) -> (Frame, [f32; 4]) {
    let k = place.scale;
    let (w, h) = (place.width as f32, place.height as f32);
    let side = ((w * 0.15).clamp(180.0 * k, 300.0 * k).min(h * 0.4) * grow).round();
    let u = side / 30.0;
    let title = grow * (w * 0.01).clamp(14.0 * k, 19.0 * k);
    let artist = grow * (w * 0.0085).clamp(12.0 * k, 16.0 * k);
    let k = k * grow;
    let gap = match look {
        ArtLook::Tilt => side * 0.3,
        ArtLook::Cassette | ArtLook::Stack => 30.0 * k,
        ArtLook::Cd => 26.0 * k,
        ArtLook::Polaroid => 46.0 * k,
        ArtLook::Print | ArtLook::Vinyl | ArtLook::Glow => 22.0 * k,
    };
    let total = side + gap + (title + artist) * 1.45;
    let margin = (w * 0.045).round();
    // The tape is wider than the card and the CD slides out to the right.
    let (left, right) = match look {
        ArtLook::Cassette => (5.0 * u, 5.0 * u),
        ArtLook::Cd => (0.0, 11.0 * u),
        _ => (0.0, 0.0),
    };
    let x = match spot {
        CardPlace::Left | CardPlace::BottomLeft => margin + left,
        CardPlace::Right | CardPlace::BottomRight => w - margin - right - side,
    };
    let y = match spot {
        CardPlace::Left | CardPlace::Right => (h - total) / 2.0,
        CardPlace::BottomLeft | CardPlace::BottomRight => h - total - h * 0.1,
    };
    let (x, y) = (x.max(left), y.max(0.0));
    // Put by hand: the same card, with what it reaches out kept on screen.
    let across = left + side + right;
    let (x, y) = at.map_or((x, y), |at| {
        let (x, y) = spot::placed(place, (across, total), at);
        (x + left, y)
    });
    let (x, y) = (x.round(), y.round());
    let frame = Frame {
        x,
        y,
        side,
        gap,
        title,
        artist,
    };
    (frame, [x - left, y, across, total])
}

pub(crate) struct Painter {
    dw: IDWriteFactory5,
    labels: UiFont,
    _fonts: Fonts,
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: rect(x, y, w, h),
        radiusX: r,
        radiusY: r,
    }
}

fn circle(x: f32, y: f32, r: f32) -> D2D1_ELLIPSE {
    D2D1_ELLIPSE {
        point: Vector2 { X: x, Y: y },
        radiusX: r,
        radiusY: r,
    }
}

fn hex(rgb: u32) -> Rgba {
    Rgba::rgb([(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8])
}

fn black(a: f32) -> Rgba {
    Rgba::rgb([0, 0, 0]).with_alpha(a)
}

fn white(a: f32) -> Rgba {
    Rgba::white().with_alpha(a)
}

fn turned(degrees: f32, cx: f32, cy: f32) -> Matrix3x2 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    Matrix3x2 {
        M11: cos,
        M12: sin,
        M21: -sin,
        M22: cos,
        M31: cx - cx * cos + cy * sin,
        M32: cy - cx * sin - cy * cos,
    }
}

fn moved(x: f32, y: f32) -> Matrix3x2 {
    Matrix3x2 {
        M11: 1.0,
        M12: 0.0,
        M21: 0.0,
        M22: 1.0,
        M31: x,
        M32: y,
    }
}

/// A new picture of `w` × `h` px drawn by `draw`.
fn picture(
    ctx: &ID2D1DeviceContext5,
    w: f32,
    h: f32,
    draw: impl FnOnce() -> Result<()>,
) -> Result<(ID2D1Bitmap1, (u32, u32))> {
    let size = (w.ceil().max(1.0) as u32, h.ceil().max(1.0) as u32);
    unsafe {
        let mut props = gpu::target_props(1.0, false);
        props.bitmapOptions = D2D1_BITMAP_OPTIONS_TARGET;
        let out = ctx.CreateBitmap(
            D2D_SIZE_U {
                width: size.0,
                height: size.1,
            },
            None,
            0,
            &props,
        )?;
        ctx.SetTarget(&out);
        ctx.SetDpi(96.0, 96.0);
        ctx.BeginDraw();
        ctx.SetTransform(&moved(0.0, 0.0));
        ctx.Clear(Some(&D2D1_COLOR_F::default()));
        let drawn = draw();
        ctx.SetTransform(&moved(0.0, 0.0));
        let ended = ctx.EndDraw(None, None);
        ctx.SetTarget(None);
        drawn?;
        ended?;
        Ok((out, size))
    }
}

fn still(bitmap: ID2D1Bitmap1, size: (u32, u32), x: f32, y: f32) -> Piece {
    Piece {
        layer: Layer {
            bitmap,
            motion: Motion::fixed((0.0, 0.0), (x, y), 1.0, 1.0),
            size,
        },
        role: Role::Still,
    }
}

/// A picture that turns about its middle, once every `secs`.
fn spinning(
    bitmap: ID2D1Bitmap1,
    size: (u32, u32),
    centre: (f32, f32),
    secs: f64,
    role: Role,
) -> Piece {
    let middle = (size.0 as f32 / 2.0, size.1 as f32 / 2.0);
    let mut motion = Motion::fixed(middle, centre, 1.0, 1.0);
    motion.rot = Track::new(secs, false, &[(0.0, 0.0), (1.0, 360.0)]);
    Piece {
        layer: Layer {
            bitmap,
            motion,
            size,
        },
        role,
    }
}

/// What the cards are painted with.
struct Tools<'a> {
    ctx: &'a ID2D1DeviceContext5,
    factory: &'a ID2D1Factory1,
}

impl Tools<'_> {
    fn solid(&self, c: Rgba) -> Result<ID2D1SolidColorBrush> {
        unsafe { self.ctx.CreateSolidColorBrush(&d2d(c), None) }
    }

    fn fill(&self, r: D2D1_ROUNDED_RECT, c: Rgba) -> Result<()> {
        let brush = self.solid(c)?;
        unsafe { self.ctx.FillRoundedRectangle(&r, &brush) };
        Ok(())
    }

    fn disc(&self, e: D2D1_ELLIPSE, c: Rgba) -> Result<()> {
        let brush = self.solid(c)?;
        unsafe { self.ctx.FillEllipse(&e, &brush) };
        Ok(())
    }

    fn ring(&self, e: D2D1_ELLIPSE, c: Rgba, width: f32) -> Result<()> {
        let brush = self.solid(c)?;
        unsafe { self.ctx.DrawEllipse(&e, &brush, width, None) };
        Ok(())
    }

    fn outline(&self, r: D2D1_ROUNDED_RECT, c: Rgba, width: f32) -> Result<()> {
        let brush = self.solid(c)?;
        unsafe { self.ctx.DrawRoundedRectangle(&r, &brush, width, None) };
        Ok(())
    }

    /// A soft shadow (or glow) of a rounded shape, `dy` below it. Draw it
    /// before the shape itself.
    fn shadow(&self, r: D2D1_ROUNDED_RECT, blur: f32, dy: f32, c: Rgba) -> Result<()> {
        unsafe {
            let ctx = self.ctx;
            let target = ctx.GetTarget()?;
            let mut transform = moved(0.0, 0.0);
            ctx.GetTransform(&mut transform);
            // The shape is recorded on its own, so this draw is interrupted.
            ctx.EndDraw(None, None)?;
            let shape = ctx.CreateCommandList()?;
            ctx.SetTarget(&shape);
            ctx.BeginDraw();
            ctx.SetTransform(&moved(0.0, 0.0));
            self.fill(r, black(1.0))?;
            ctx.EndDraw(None, None)?;
            shape.Close()?;
            ctx.SetTarget(&target);
            ctx.BeginDraw();
            ctx.SetTransform(&(moved(0.0, dy) * transform));
            let image = shadow(ctx, &shape, blur, c)?;
            ctx.DrawImage(
                &image,
                None,
                None,
                D2D1_INTERPOLATION_MODE_LINEAR,
                D2D1_COMPOSITE_MODE_SOURCE_OVER,
            );
            ctx.SetTransform(&transform);
        }
        Ok(())
    }

    /// `img` (already the right size) filling a rounded rectangle.
    fn image(&self, img: &ID2D1Bitmap1, r: D2D1_ROUNDED_RECT) -> Result<()> {
        unsafe {
            let brush = self.ctx.CreateBitmapBrush(img, None, None)?;
            brush.SetTransform(&moved(r.rect.left, r.rect.top));
            self.ctx.FillRoundedRectangle(&r, &brush);
        }
        Ok(())
    }

    fn gradient(&self, r: D2D1_ROUNDED_RECT, diagonal: bool, a: Rgba, b: Rgba) -> Result<()> {
        let brush = gradient(self.ctx, r.rect, diagonal, a, b)?;
        unsafe { self.ctx.FillRoundedRectangle(&r, &brush) };
        Ok(())
    }

    /// A straight-edged shape through `points`.
    fn polygon(&self, points: &[(f32, f32)], c: Rgba) -> Result<()> {
        let brush = self.solid(c)?;
        unsafe {
            let path = self.factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            let at = |p: (f32, f32)| Vector2 { X: p.0, Y: p.1 };
            sink.BeginFigure(at(points[0]), D2D1_FIGURE_BEGIN_FILLED);
            for &p in &points[1..] {
                sink.AddLine(at(p));
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            self.ctx.FillGeometry(&path, &brush, None);
        }
        Ok(())
    }

    /// Pie slices around a circle: the light on a disc, the teeth of a reel.
    /// Each is (from, to) in turns, clockwise from the top.
    fn wedges(&self, centre: (f32, f32), r: f32, slices: &[(f32, f32, Rgba)]) -> Result<()> {
        for &(from, to, colour) in slices {
            let steps = (((to - from) * 48.0).ceil() as usize).max(1);
            let mut points = vec![centre];
            for i in 0..=steps {
                let turn = from + (to - from) * i as f32 / steps as f32;
                let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
                points.push((centre.0 + r * sin, centre.1 - r * cos));
            }
            self.polygon(&points, colour)?;
        }
        Ok(())
    }
}

/// Colours spread smoothly around a disc (CSS `conic-gradient`).
fn around(colours: &[u32]) -> Vec<(f32, f32, Rgba)> {
    const STEPS: usize = 72;
    let span = colours.len() - 1;
    (0..STEPS)
        .map(|i| {
            let f = i as f32 / STEPS as f32 * span as f32;
            let n = (f as usize).min(span - 1);
            let (a, b) = (hex(colours[n]), hex(colours[n + 1]));
            let k = f - n as f32;
            let colour = Rgba {
                r: a.r + (b.r - a.r) * k,
                g: a.g + (b.g - a.g) * k,
                b: a.b + (b.b - a.b) * k,
                a: 1.0,
            };
            // A hair of overlap hides the seams.
            let from = i as f32 / STEPS as f32;
            (from, from + 1.25 / STEPS as f32, colour)
        })
        .collect()
}

impl Painter {
    pub fn new() -> Result<Self> {
        unsafe {
            let dw = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut fonts = Fonts::new(&dw)?;
            let labels = fonts.ui_font("Instrument Sans")?;
            Ok(Self {
                dw,
                labels,
                _fonts: fonts,
            })
        }
    }

    /// One line of text in a box, cut with "…" when too long. `family`: a
    /// system font instead of the bundled one.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &self,
        tools: &Tools,
        words: &str,
        r: D2D_RECT_F,
        size: f32,
        weight: i32,
        colour: Rgba,
        centred: bool,
        family: Option<&str>,
    ) -> Result<()> {
        let wide: Vec<u16> = words.encode_utf16().collect();
        let width = (r.right - r.left).max(1.0);
        unsafe {
            let system = family.map(windows::core::HSTRING::from);
            let (name, collection) = match &system {
                Some(name) => (name, None),
                None => (&self.labels.family, self.labels.collection.as_ref()),
            };
            let format = self.dw.CreateTextFormat(
                name,
                collection,
                DWRITE_FONT_WEIGHT(weight),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!(""),
            )?;
            if centred {
                format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            }
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            if system.is_none()
                && let Some(fallback) = &self.labels.fallback
            {
                format
                    .cast::<IDWriteTextFormat1>()?
                    .SetFontFallback(fallback)?;
            }
            let dots = self.dw.CreateEllipsisTrimmingSign(&format)?;
            format.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                },
                &dots,
            )?;
            let layout = self
                .dw
                .CreateTextLayout(&wide, &format, width, size * 1.8)?;
            let brush = tools.solid(colour)?;
            ID2D1RenderTarget::DrawTextLayout(
                tools.ctx,
                Vector2 {
                    X: r.left,
                    Y: r.top,
                },
                &layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        Ok(())
    }

    /// The title and artist under the card.
    fn caption(&self, tools: &Tools, card: &SceneCard, f: Frame) -> Result<Piece> {
        let pad = f.title * 0.8;
        let height = (f.title + f.artist) * 1.45 + pad;
        let (bitmap, size) = picture(tools.ctx, f.side + 2.0 * pad, height, || {
            let line = |top: f32, size: f32, weight: i32, words: &str, alpha: f32| -> Result<()> {
                let r = rect(pad, top, f.side - 4.0, size * 1.45);
                // A soft shadow keeps it readable on any picture.
                for (dx, dy) in [(-1.0, 1.0), (1.0, 1.0), (0.0, 2.0)] {
                    let under = rect(r.left + dx, r.top + dy, f.side - 4.0, size * 1.45);
                    self.text(tools, words, under, size, weight, black(0.22), false, None)?;
                }
                self.text(tools, words, r, size, weight, white(alpha), false, None)
            };
            line(0.0, f.title, 650, &card.title, 1.0)?;
            line(f.title * 1.4, f.artist, 400, &card.artist, 0.65)
        })?;
        Ok(still(
            bitmap,
            size,
            f.x - pad + 4.0 * (f.side / 300.0),
            f.y + f.side + f.gap,
        ))
    }

    /// Bakes the card. `past`: the covers before this one, newest first (the
    /// stack shows them).
    #[allow(clippy::too_many_arguments)]
    pub fn bake(
        &self,
        gpu: &Gpu,
        wic: &IWICImagingFactory,
        card: &SceneCard,
        place: SceneBox,
        palette: [[u8; 3]; 3],
        past: &[Arc<[u8]>],
    ) -> Result<Baked> {
        let f = frame(place, card.look, card.place, card.at, card.size);
        let tools = Tools {
            ctx: &gpu.ctx,
            factory: &gpu.factory,
        };
        let colours = palette.map(Rgba::rgb);
        let cover = Cover {
            tools: &tools,
            wic,
            art: card.art.as_deref(),
            colours,
        };
        let mut pieces = match card.look {
            ArtLook::Tilt => tilt(&tools, &cover, f, colours)?,
            ArtLook::Print => print(&tools, &cover, f)?,
            ArtLook::Vinyl => vinyl(&tools, &cover, f, colours)?,
            ArtLook::Glow => glow(&tools, &cover, f)?,
            ArtLook::Cassette => self.cassette(&tools, &cover, card, f)?,
            ArtLook::Cd => cd(&tools, &cover, f)?,
            ArtLook::Polaroid => self.polaroid(&tools, &cover, card, f)?,
            ArtLook::Stack => stack(&tools, &cover, past, f)?,
        };
        pieces.push(self.caption(&tools, card, f)?);
        Ok(Baked {
            look: card.look,
            u: f.side / 30.0,
            hinge: f.y + 2.9 * f.side / 30.0,
            centre: (f.x + f.side / 2.0, f.y + f.side / 2.0),
            side: f.side,
            pieces,
        })
    }

    fn cassette(
        &self,
        tools: &Tools,
        cover: &Cover,
        card: &SceneCard,
        f: Frame,
    ) -> Result<Vec<Piece>> {
        let u = f.side / 30.0;
        let (w, h) = (40.0 * u, 25.3 * u);
        let pad = 8.0 * u;
        let label = cover.sized(34.0 * u, 13.0 * u)?;
        let (body, size) = picture(tools.ctx, w + 2.0 * pad, h + 2.0 * pad, || {
            let outer = rounded(pad, pad, w, h, 1.8 * u);
            tools.shadow(
                rounded(pad + 2.0 * u, pad + 2.0 * u, w - 4.0 * u, h - 4.0 * u, u),
                2.6 * u,
                3.0 * u,
                black(0.75),
            )?;
            tools.gradient(outer, true, hex(0x2a2633), hex(0x17141d))?;
            tools.outline(outer, white(0.12), 0.15 * u)?;
            for (x, y) in [(1.75, 1.75), (38.25, 1.75), (1.75, 23.55), (38.25, 23.55)] {
                tools.disc(circle(pad + x * u, pad + y * u, 0.55 * u), hex(0x6a6478))?;
            }
            // The paper label: the cover, with the song written on it.
            let paper = rounded(pad + 3.0 * u, pad + 2.6 * u, 34.0 * u, 13.0 * u, 0.9 * u);
            tools.image(&label, paper)?;
            tools.gradient(paper, false, white(0.14), black(0.25))?;
            tools.outline(paper, black(0.4), 0.15 * u)?;
            let name = rect(pad + 4.6 * u, pad + 3.5 * u, 30.0 * u, 2.6 * u);
            let under = rect(name.left, name.top + 1.0, 30.0 * u, 2.6 * u);
            self.text(
                tools,
                &card.title,
                under,
                1.7 * u,
                700,
                black(0.6),
                false,
                None,
            )?;
            self.text(
                tools,
                &card.title,
                name,
                1.7 * u,
                700,
                white(1.0),
                false,
                None,
            )?;
            // The window the reels show through.
            let window = rounded(pad + 11.0 * u, pad + 8.2 * u, 18.0 * u, 5.6 * u, 2.8 * u);
            tools.fill(window, hex(0x0c0a10))?;
            tools.outline(window, white(0.18), 0.2 * u)?;
            let foot = pad + h - 6.2 * u;
            tools.polygon(
                &[
                    (pad + 9.4 * u, foot),
                    (pad + 30.6 * u, foot),
                    (pad + 32.0 * u, pad + h),
                    (pad + 8.0 * u, pad + h),
                ],
                hex(0x121017),
            )?;
            for x in [13.5, 26.5] {
                let hole = circle(pad + x * u, foot + 3.2 * u, 0.85 * u);
                tools.disc(hole, hex(0x05040a))?;
                tools.ring(hole, white(0.18), 0.2 * u)?;
            }
            Ok(())
        })?;
        let left = f.x - 5.0 * u;
        let top = f.y + 3.0 * u;
        let mut pieces = vec![still(body, size, left - pad, top - pad)];
        let d = 4.6 * u;
        for x in [11.9 * u, w - 11.9 * u - d] {
            let (reel, size) = picture(tools.ctx, d, d, || {
                let r = d / 2.0;
                let teeth: Vec<_> = (0..8)
                    .map(|i| {
                        let from = i as f32 / 8.0;
                        let colour = if i % 2 == 0 {
                            hex(0xe9e5ef)
                        } else {
                            hex(0x5d576a)
                        };
                        (from, from + 0.125, colour)
                    })
                    .collect();
                tools.wedges((r, r), r - 0.5, &teeth)?;
                tools.disc(circle(r, r, r * 0.42), hex(0x0c0a10))
            })?;
            let centre = (left + x + d / 2.0, top + 8.7 * u + d / 2.0);
            pieces.push(spinning(reel, size, centre, 2.4, Role::Still));
        }
        Ok(pieces)
    }

    fn polaroid(
        &self,
        tools: &Tools,
        cover: &Cover,
        card: &SceneCard,
        f: Frame,
    ) -> Result<Vec<Piece>> {
        let u = f.side / 30.0;
        let (w, h) = (27.0 * u, 32.6 * u);
        let pad = 9.0 * u;
        let photo = cover.sized(23.0 * u, 23.0 * u)?;
        let tilt = turned(-4.0, pad + w / 2.0, pad + h / 2.0);
        let window = rect(pad + 2.0 * u, pad + 2.0 * u, 23.0 * u, 23.0 * u);
        let (paper, size) = picture(tools.ctx, w + 2.0 * pad, h + 2.0 * pad, || {
            unsafe { tools.ctx.SetTransform(&tilt) };
            tools.shadow(
                rounded(pad + 1.6 * u, pad + 1.6 * u, w - 3.2 * u, h - 3.2 * u, u),
                2.3 * u,
                2.6 * u,
                black(0.7),
            )?;
            let sheet = rounded(pad, pad, w, h, 0.4 * u);
            tools.gradient(sheet, true, hex(0xfbf9f4), hex(0xebe7df))?;
            let hole = D2D1_ROUNDED_RECT {
                rect: window,
                radiusX: 0.0,
                radiusY: 0.0,
            };
            tools.image(&photo, hole)?;
            tools.outline(hole, black(0.25), 0.3 * u)?;
            let hand = rect(pad + 2.0 * u, pad + h - 5.6 * u, 23.0 * u, 3.8 * u);
            self.text(
                tools,
                &card.title,
                hand,
                2.1 * u,
                400,
                hex(0x2b2733),
                true,
                Some("Segoe Print"),
            )?;
            // A strip of tape over the top edge.
            let tape = turned(2.0, pad + w / 2.0, pad) * tilt;
            unsafe { tools.ctx.SetTransform(&tape) };
            tools.fill(
                rounded(
                    pad + w / 2.0 - 4.5 * u,
                    pad - 1.6 * u,
                    9.0 * u,
                    3.0 * u,
                    0.0,
                ),
                white(0.34),
            )
        })?;
        let (x, y) = (f.x + 2.0 * u - pad, f.y - pad);
        // Blank paper over the photo, faded away while a new one develops.
        let (veil, veil_size) = picture(tools.ctx, w + 2.0 * pad, h + 2.0 * pad, || {
            unsafe { tools.ctx.SetTransform(&tilt) };
            let blank = D2D1_ROUNDED_RECT {
                rect: window,
                radiusX: 0.0,
                radiusY: 0.0,
            };
            tools.fill(blank, hex(0xcdd0c3))
        })?;
        let mut veil = still(veil, veil_size, x, y);
        veil.role = Role::Veil;
        Ok(vec![still(paper, size, x, y), veil])
    }
}

/// The cover at whatever size a card needs; the song's colours when there is
/// none (or it won't open).
struct Cover<'a> {
    tools: &'a Tools<'a>,
    wic: &'a IWICImagingFactory,
    art: Option<&'a [u8]>,
    colours: [Rgba; 3],
}

impl Cover<'_> {
    fn sized(&self, w: f32, h: f32) -> Result<ID2D1Bitmap1> {
        self.of(self.art, w, h)
    }

    /// Must be called outside another picture's drawing.
    fn of(&self, art: Option<&[u8]>, w: f32, h: f32) -> Result<ID2D1Bitmap1> {
        let (pw, ph) = (w.round().max(1.0) as u32, h.round().max(1.0) as u32);
        if let Some(bytes) = art
            && let Ok(bitmap) = cover_bitmap(self.wic, self.tools.ctx, bytes, pw, ph)
        {
            return Ok(bitmap);
        }
        let all = D2D1_ROUNDED_RECT {
            rect: rect(0.0, 0.0, pw as f32, ph as f32),
            radiusX: 0.0,
            radiusY: 0.0,
        };
        let [a, b, _] = self.colours;
        Ok(picture(self.tools.ctx, w, h, || {
            self.tools.gradient(all, true, a, b)
        })?
        .0)
    }
}

/// Turned a little away from us, with a faint reflection below.
fn tilt(tools: &Tools, cover: &Cover, f: Frame, colours: [Rgba; 3]) -> Result<Vec<Piece>> {
    let s = f.side;
    let k = s / 300.0;
    let art = cover.sized(s, s)?;
    let (flat, _) = picture(tools.ctx, s, s, || {
        let all = rounded(0.0, 0.0, s, s, 20.0 * k);
        tools.image(&art, all)?;
        tools.gradient(all, true, white(0.12), white(0.0))
    })?;
    let pad = (80.0 * k).ceil();
    let (w, h) = (s + 2.0 * pad, s * 1.34 + 2.0 * pad);
    // CSS: perspective(1400px) rotateY(14deg) rotateX(3deg) about 60% 50%.
    let origin = (s * 0.6, s * 0.5);
    let (sy, cy) = 14f32.to_radians().sin_cos();
    let (sx, cx) = 3f32.to_radians().sin_cos();
    let matrix = |m: [[f32; 4]; 4]| Matrix4x4 {
        M11: m[0][0],
        M12: m[0][1],
        M13: m[0][2],
        M14: m[0][3],
        M21: m[1][0],
        M22: m[1][1],
        M23: m[1][2],
        M24: m[1][3],
        M31: m[2][0],
        M32: m[2][1],
        M33: m[2][2],
        M34: m[2][3],
        M41: m[3][0],
        M42: m[3][1],
        M43: m[3][2],
        M44: m[3][3],
    };
    let shift = |x: f32, y: f32| {
        matrix([
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [x, y, 0.0, 1.0],
        ])
    };
    let about_x = matrix([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, cx, sx, 0.0],
        [0.0, -sx, cx, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]);
    let about_y = matrix([
        [cy, 0.0, -sy, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [sy, 0.0, cy, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]);
    let depth = matrix([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, -1.0 / (1400.0 * k)],
        [0.0, 0.0, 0.0, 1.0],
    ]);
    let place = shift(-origin.0, -origin.1)
        * about_x
        * about_y
        * depth
        * shift(origin.0 + pad, origin.1 + pad);
    // Mirrored under the card, fading out quickly.
    let (mirror, _) = picture(tools.ctx, s, s * 0.34, || unsafe {
        let brush = tools.ctx.CreateBitmapBrush(&flat, None, None)?;
        brush.SetTransform(&Matrix3x2 {
            M11: 1.0,
            M12: 0.0,
            M21: 0.0,
            M22: -1.0,
            M31: 0.0,
            M32: s,
        });
        let fade = gradient(
            tools.ctx,
            rect(0.0, 0.0, s, s * 0.32),
            false,
            white(0.2),
            white(0.0),
        )?;
        let area = tools
            .factory
            .CreateRectangleGeometry(&rect(0.0, 0.0, s, s * 0.34))?;
        tools.ctx.FillGeometry(&area, &brush, &fade);
        Ok(())
    })?;
    let (out, size) = picture(tools.ctx, w, h, || {
        let under = rounded(
            pad + 18.0 * k,
            pad + 18.0 * k,
            s - 36.0 * k,
            s - 36.0 * k,
            20.0 * k,
        );
        tools.shadow(under, 30.0 * k, 30.0 * k, black(0.7))?;
        tools.shadow(under, 32.0 * k, 0.0, colours[0].with_alpha(0.55))?;
        unsafe {
            tools.ctx.DrawBitmap(
                &flat,
                Some(&rect(0.0, 0.0, s, s)),
                1.0,
                D2D1_INTERPOLATION_MODE_LINEAR,
                None,
                Some(&place),
            );
            tools.ctx.DrawBitmap(
                &mirror,
                Some(&rect(0.0, s + 10.0 * k, s, s * 0.34)),
                1.0,
                D2D1_INTERPOLATION_MODE_LINEAR,
                None,
                Some(&place),
            );
        }
        Ok(())
    })?;
    Ok(vec![still(out, size, f.x - pad, f.y - pad)])
}

/// The cover on a thick white mat, like a photo print.
fn print(tools: &Tools, cover: &Cover, f: Frame) -> Result<Vec<Piece>> {
    let s = f.side;
    let k = s / 300.0;
    let pad = (70.0 * k).ceil();
    let art = cover.sized(s * 0.82, s * 0.82)?;
    let (out, size) = picture(tools.ctx, s + 2.0 * pad, s + 2.0 * pad, || {
        let under = rounded(
            pad + 22.0 * k,
            pad + 22.0 * k,
            s - 44.0 * k,
            s - 44.0 * k,
            18.0 * k,
        );
        tools.shadow(under, 30.0 * k, 30.0 * k, black(0.78))?;
        tools.gradient(
            rounded(pad, pad, s, s, 18.0 * k),
            true,
            hex(0xfbfaf6),
            hex(0xe6e3dc),
        )?;
        let photo = rounded(pad + s * 0.09, pad + s * 0.09, s * 0.82, s * 0.82, 5.0 * k);
        tools.image(&art, photo)?;
        tools.outline(photo, black(0.18), k.max(1.0))
    })?;
    Ok(vec![still(out, size, f.x - pad, f.y - pad)])
}

/// The cover is the record: it turns under grooves, with a reflection that
/// stays still.
fn vinyl(tools: &Tools, cover: &Cover, f: Frame, colours: [Rgba; 3]) -> Result<Vec<Piece>> {
    let s = f.side;
    let k = s / 300.0;
    let r = s / 2.0;
    let pad = (70.0 * k).ceil();
    let (under, under_size) = picture(tools.ctx, s + 2.0 * pad, s + 2.0 * pad, || {
        let shape = rounded(
            pad + 20.0 * k,
            pad + 20.0 * k,
            s - 40.0 * k,
            s - 40.0 * k,
            r,
        );
        tools.shadow(shape, 28.0 * k, 28.0 * k, black(0.85))?;
        tools.shadow(shape, 30.0 * k, 0.0, colours[0].with_alpha(0.5))?;
        tools.disc(circle(pad + r, pad + r, r + 1.0), white(0.08))
    })?;
    let art = cover.sized(s, s)?;
    let (record, record_size) = picture(tools.ctx, s, s, || {
        tools.image(&art, rounded(0.0, 0.0, s, s, r))?;
        let step = (3.0 * k).max(2.0);
        let mut groove = r * 0.3;
        while groove < r - 1.0 {
            tools.ring(circle(r, r, groove), black(0.14), 1.0)?;
            groove += step;
        }
        // Darker toward the rim, then the label's ring.
        for i in 0..24 {
            let at = 0.55 + 0.45 * (i as f32 + 0.5) / 24.0;
            let ring = circle(r, r, r * at);
            tools.ring(ring, black(0.38 * (i as f32 + 0.5) / 24.0), r * 0.45 / 24.0)?;
        }
        tools.ring(circle(r, r, r * 0.316), black(0.35), r * 0.018)
    })?;
    let (shine, shine_size) = picture(tools.ctx, s, s, || {
        // Two soft wedges of light, built from thin slices so they have no edges.
        let mut slices = Vec::new();
        for (centre, peak) in [(0.703, 0.14), (0.153, 0.09)] {
            for i in 0..16 {
                let from = centre - 0.08 + 0.01 * i as f32;
                let near = 1.0 - ((i as f32 + 0.5) / 8.0 - 1.0).abs();
                slices.push((from, from + 0.01, white(peak * near)));
            }
        }
        tools.wedges((r, r), r - 0.5, &slices)?;
        let hole = circle(r, r, s * 0.0275);
        tools.disc(hole, hex(0x08070c))?;
        tools.ring(hole, white(0.18), 2.0 * k)
    })?;
    Ok(vec![
        still(under, under_size, f.x - pad, f.y - pad),
        spinning(record, record_size, (f.x + r, f.y + r), 7.0, Role::Still),
        still(shine, shine_size, f.x, f.y),
    ])
}

/// The cover floating over a soft light made of itself.
fn glow(tools: &Tools, cover: &Cover, f: Frame) -> Result<Vec<Piece>> {
    let s = f.side;
    let k = s / 300.0;
    let halo = s * 1.12;
    let pad = (130.0 * k).ceil();
    let small = cover.sized(halo, halo)?;
    let (sharp, _) = picture(tools.ctx, halo, halo, || {
        tools.image(&small, rounded(0.0, 0.0, halo, halo, halo * 0.3))
    })?;
    let (light, light_size) = picture(tools.ctx, halo + 2.0 * pad, halo + 2.0 * pad, || unsafe {
        let blur = tools.ctx.CreateEffect(&CLSID_D2D1GaussianBlur)?;
        blur.SetInput(0, &sharp, true);
        blur.SetValue(
            D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
            D2D1_PROPERTY_TYPE_FLOAT,
            &(40.0 * k).to_le_bytes(),
        )?;
        // CSS saturate(1.6) brightness(1.1).
        let rich = tools.ctx.CreateEffect(&CLSID_D2D1ColorMatrix)?;
        let blurred: ID2D1Image = blur.GetOutput()?;
        rich.SetInput(0, &blurred, true);
        let grey = [0.213f32, 0.715, 0.072];
        let mut matrix = [0.0f32; 20];
        for (from, weight) in grey.iter().enumerate() {
            for to in 0..3 {
                let own = if from == to { 1.6 } else { 0.0 };
                matrix[from * 4 + to] = (weight * (1.0 - 1.6) + own) * 1.1;
            }
        }
        matrix[15] = 1.0;
        let bytes: Vec<u8> = matrix.iter().flat_map(|v| v.to_le_bytes()).collect();
        rich.SetValue(
            D2D1_COLORMATRIX_PROP_COLOR_MATRIX.0 as u32,
            D2D1_PROPERTY_TYPE_MATRIX_5X4,
            &bytes,
        )?;
        let out: ID2D1Image = rich.GetOutput()?;
        tools.ctx.DrawImage(
            &out,
            Some(&Vector2 { X: pad, Y: pad }),
            None,
            D2D1_INTERPOLATION_MODE_LINEAR,
            D2D1_COMPOSITE_MODE_SOURCE_OVER,
        );
        Ok(())
    })?;
    let art = cover.sized(s, s)?;
    let front = (50.0 * k).ceil();
    let (card, card_size) = picture(tools.ctx, s + 2.0 * front, s + 2.0 * front, || {
        let under = rounded(
            front + 16.0 * k,
            front + 16.0 * k,
            s - 32.0 * k,
            s - 32.0 * k,
            14.0 * k,
        );
        tools.shadow(under, 22.0 * k, 18.0 * k, black(0.6))?;
        tools.image(&art, rounded(front, front, s, s, 14.0 * k))
    })?;
    let grow = (halo - s) / 2.0;
    let mut light = still(light, light_size, f.x - grow - pad, f.y - grow - pad);
    light.layer.motion.opacity = 0.65;
    Ok(vec![
        light,
        still(card, card_size, f.x - front, f.y - front),
    ])
}

/// A CD case with the disc sliding out of it.
fn cd(tools: &Tools, cover: &Cover, f: Frame) -> Result<Vec<Piece>> {
    let s = f.side;
    let u = s / 30.0;
    let d = 26.8 * u;
    let r = d / 2.0;
    let (disc, disc_size) = picture(tools.ctx, d, d, || {
        tools.wedges(
            (r, r),
            r - 0.5,
            &around(&[
                0xe9e6f0, 0x9d8fd0, 0x8fe0d6, 0xf0e4a8, 0xe9e6f0, 0xd9a0c9, 0x9fc6f0, 0xe9e6f0,
            ]),
        )?;
        tools.ring(circle(r, r, r * 0.167), white(0.5), r * 0.012)?;
        unsafe {
            // The hole goes right through.
            tools.ctx.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
        }
        tools.disc(circle(r, r, r * 0.155), black(0.0))?;
        unsafe {
            tools
                .ctx
                .SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER)
        };
        tools.disc(circle(r, r, r * 0.07), hex(0x0c0a10))
    })?;
    let pad = (7.0 * u).ceil();
    let art = cover.sized(25.8 * u, 27.6 * u)?;
    let (case, case_size) = picture(tools.ctx, s + 2.0 * pad, s + 2.0 * pad, || {
        let under = rounded(pad + 2.0 * u, pad + 2.0 * u, s - 4.0 * u, s - 4.0 * u, u);
        tools.shadow(under, 2.3 * u, 2.6 * u, black(0.7))?;
        let shell = rounded(pad, pad, s, s, 0.7 * u);
        tools.fill(shell, hex(0x16131c).with_alpha(0.86))?;
        tools.fill(shell, white(0.07))?;
        tools.gradient(
            rounded(pad, pad, 2.6 * u, s, 0.0),
            true,
            black(0.45),
            white(0.08),
        )?;
        let sleeve = rounded(pad + 3.0 * u, pad + 1.2 * u, 25.8 * u, 27.6 * u, 0.0);
        tools.image(&art, sleeve)?;
        tools.outline(sleeve, black(0.5), 0.1 * u)?;
        for (from, to, alpha) in [(0.0, 0.28, 0.2), (0.45, 0.6, 0.09)] {
            tools.polygon(
                &[
                    (pad + s * from, pad),
                    (pad + s * to, pad),
                    (
                        pad + s * (to - 0.28).max(0.0),
                        pad + s * (to / 0.53).min(1.0),
                    ),
                    (
                        pad + s * (from - 0.28).max(0.0),
                        pad + s * (from / 0.53).min(1.0),
                    ),
                ],
                white(alpha),
            )?;
        }
        tools.outline(shell, white(0.4), 0.15 * u)
    })?;
    let centre = (f.x + 14.0 * u + r, f.y + 1.6 * u + r);
    Ok(vec![
        spinning(disc, disc_size, centre, 5.0, Role::Disc),
        still(case, case_size, f.x - pad, f.y - pad),
    ])
}

/// This cover on top of the last three.
fn stack(tools: &Tools, cover: &Cover, past: &[Arc<[u8]>], f: Frame) -> Result<Vec<Piece>> {
    let u = f.side / 30.0;
    let s = 27.0 * u;
    let pad = (8.0 * u).ceil();
    // Back to front: (shift x, shift y, turn, size, brightness).
    let pages: [(f32, f32, f32, f32, f32); 4] = [
        (-3.6, -0.4, -13.0, 0.9, 0.62),
        (3.4, -0.8, 10.0, 0.93, 0.72),
        (-1.0, 0.8, -4.0, 0.96, 0.85),
        (0.5, 1.4, 1.5, 1.0, 1.0),
    ];
    let mut pieces = Vec::new();
    for (n, (dx, dy, turn, size, light)) in pages.into_iter().enumerate() {
        let top = n == 3;
        let art = if top {
            cover.sized(s, s)?
        } else {
            cover.of(past.get(2 - n).map(|a| &a[..]), s, s)?
        };
        let (page, page_size) = picture(tools.ctx, s + 2.0 * pad, s + 2.0 * pad, || {
            let side = s * size;
            let at = pad + (s - side) / 2.0;
            let turn = turned(turn, pad + s / 2.0, pad + s / 2.0);
            unsafe { tools.ctx.SetTransform(&turn) };
            let shape = rounded(at, at, side, side, 1.8 * u);
            tools.shadow(
                rounded(
                    at + 1.6 * u,
                    at + 1.6 * u,
                    side - 3.2 * u,
                    side - 3.2 * u,
                    u,
                ),
                1.8 * u,
                2.0 * u,
                black(0.7),
            )?;
            unsafe {
                let brush = tools.ctx.CreateBitmapBrush(&art, None, None)?;
                brush.SetTransform(&Matrix3x2 {
                    M11: size,
                    M12: 0.0,
                    M21: 0.0,
                    M22: size,
                    M31: at,
                    M32: at,
                });
                tools.ctx.FillRoundedRectangle(&shape, &brush);
            }
            if light < 1.0 {
                tools.fill(shape, black(1.0 - light))?;
            } else {
                tools.gradient(shape, true, white(0.2), white(0.0))?;
            }
            Ok(())
        })?;
        let mut piece = still(
            page,
            page_size,
            f.x + 1.5 * u + dx * u - pad,
            f.y + 1.5 * u + dy * u - pad,
        );
        if top {
            piece.role = Role::Top;
        }
        pieces.push(piece);
    }
    Ok(pieces)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOKS: [ArtLook; 8] = [
        ArtLook::Tilt,
        ArtLook::Print,
        ArtLook::Vinyl,
        ArtLook::Glow,
        ArtLook::Cassette,
        ArtLook::Cd,
        ArtLook::Polaroid,
        ArtLook::Stack,
    ];
    const PLACES: [CardPlace; 4] = [
        CardPlace::Left,
        CardPlace::Right,
        CardPlace::BottomLeft,
        CardPlace::BottomRight,
    ];

    #[test]
    fn every_card_stays_on_screen() {
        for (width, height, scale) in [
            (2560, 1440, 1.0),
            (1920, 1080, 1.25),
            (1366, 768, 1.0),
            (1080, 1920, 1.5),
        ] {
            let place = SceneBox {
                x: 0,
                y: 0,
                width,
                height,
                scale,
            };
            for look in LOOKS {
                for at in PLACES {
                    let f = frame(place, look, at, None, 100);
                    let bottom = f.y + f.side + f.gap + (f.title + f.artist) * 1.45;
                    assert!(f.x >= 0.0 && f.x + f.side <= width as f32);
                    assert!(
                        f.y >= 0.0 && bottom <= height as f32,
                        "{look:?} {width}x{height}"
                    );
                }
            }
        }
    }

    #[test]
    fn turning_keeps_the_middle_still() {
        let m = turned(33.0, 10.0, 20.0);
        let x = 10.0 * m.M11 + 20.0 * m.M21 + m.M31;
        let y = 10.0 * m.M12 + 20.0 * m.M22 + m.M32;
        assert!((x - 10.0).abs() < 0.001 && (y - 20.0).abs() < 0.001);
    }
}
