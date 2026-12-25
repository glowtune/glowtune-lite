//! Small pictures of the wallpapers and art cards, drawn by the real
//! renderers with the playing song's cover.

use std::sync::Arc;

use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectComposition::{DCompositionCreateDevice, IDCompositionDevice};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::core::{Interface, Result};
use windows_numerics::Matrix3x2;

use super::{Painter, card, shader};
use crate::color::Rgba;
use crate::gpu;
use crate::{ArtLook, CardPlace, SceneBox, SceneCard, SceneState, SceneWallpaper, Thumb};

pub(crate) fn render(
    art: Option<Arc<[u8]>>,
    palette: [[u8; 3]; 3],
    wanted: &[Thumb],
    size: (u32, u32),
    mut done: impl FnMut(Thumb, Vec<u8>) -> bool,
) -> Result<()> {
    let painter = Painter::software()?;
    let mut shaders: Option<(shader::Renderer, IDCompositionDevice)> = None;
    let mut cards: Option<card::Painter> = None;
    for &thumb in wanted {
        let drawn = match thumb {
            Thumb::Wallpaper(wall) => wallpaper(&painter, &mut shaders, wall, &art, palette, size),
            Thumb::Card(look) => {
                if cards.is_none() {
                    cards = Some(card::Painter::new()?);
                }
                let cards = cards.as_ref().expect("just made");
                card_picture(&painter, cards, look, &art, palette, size)
            }
        };
        match drawn {
            Ok(rgba) => {
                if !done(thumb, rgba) {
                    break;
                }
            }
            Err(err) => tracing::warn!("panel picture {thumb:?}: {err}"),
        }
    }
    Ok(())
}

/// A new target of `size`, painted by `draw`, read back as RGBA.
fn picture(
    painter: &Painter,
    (w, h): (u32, u32),
    draw: impl FnOnce(&ID2D1DeviceContext5) -> Result<()>,
) -> Result<Vec<u8>> {
    let ctx = &painter.gpu.ctx;
    unsafe {
        let mut props = gpu::target_props(1.0, false);
        props.bitmapOptions = D2D1_BITMAP_OPTIONS_TARGET;
        let target = ctx.CreateBitmap(
            D2D_SIZE_U {
                width: w,
                height: h,
            },
            None,
            0,
            &props,
        )?;
        ctx.SetTarget(&target);
        ctx.SetDpi(96.0, 96.0);
        ctx.BeginDraw();
        ctx.Clear(Some(&D2D1_COLOR_F {
            r: 0.043,
            g: 0.036,
            b: 0.086,
            a: 1.0,
        }));
        let drawn = draw(ctx);
        ctx.SetTransform(&Matrix3x2::identity());
        let ended = ctx.EndDraw(None, None);
        ctx.SetTarget(None);
        drawn?;
        ended?;
        gpu::read_rgba(ctx, &target, w, h, 1.0)
    }
}

/// The wallpaper as on a 1920 px wide screen, shrunk.
fn wallpaper(
    painter: &Painter,
    shaders: &mut Option<(shader::Renderer, IDCompositionDevice)>,
    wallpaper: SceneWallpaper,
    art: &Option<Arc<[u8]>>,
    palette: [[u8; 3]; 3],
    (w, h): (u32, u32),
) -> Result<Vec<u8>> {
    if wallpaper == SceneWallpaper::None {
        return own_desktop(painter, (w, h));
    }
    let state = SceneState {
        shown: true,
        frozen: false,
        wallpaper,
        palette,
        art: art.clone(),
        place: SceneBox {
            x: 0,
            y: 0,
            width: w,
            height: h,
            scale: w as f32 / 1920.0,
        },
        clock: None,
        card: None,
    };
    let wall = painter.wall(&state)?;
    let t = 10.0;
    // The shader layer first (it uses the drawing context itself).
    let shaded = match &wall.shader {
        Some(spec) => {
            if shaders.is_none() {
                let renderer = shader::Renderer::new(&painter.gpu.d3d)?;
                let dcomp =
                    unsafe { DCompositionCreateDevice(&painter.gpu.d3d.cast::<IDXGIDevice>()?)? };
                *shaders = Some((renderer, dcomp));
            }
            let (renderer, dcomp) = shaders.as_mut().expect("just made");
            let mut layer = shader::Layer::new(renderer, dcomp, spec.clone())?;
            layer.set_art(
                renderer,
                &painter.gpu.ctx,
                &painter.wic,
                art.as_ref(),
                false,
            )?;
            Some((
                layer.render_offscreen(renderer, &painter.gpu.ctx, t, None)?,
                spec.rect,
            ))
        }
        None => None,
    };
    picture(painter, (w, h), |ctx| {
        wall.paint(ctx, t, super::wall::cover_pulse_matrix(1.0, w, h), || {
            if let Some((tex, rect)) = &shaded {
                let _ = shader::draw_into(ctx, tex, *rect);
            }
        });
        wall.paint_layers(ctx, 0.0, None, Matrix3x2::identity());
        Ok(())
    })
}

/// "None": a plain desktop picture, standing for the user's own wallpaper
/// (Glowtune's `.wall.none`: a sky over two hills).
fn own_desktop(painter: &Painter, (w, h): (u32, u32)) -> Result<Vec<u8>> {
    let (fw, fh) = (w as f32, h as f32);
    picture(painter, (w, h), |ctx| unsafe {
        let whole = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: fw,
            bottom: fh,
        };
        let sky = super::clock::gradient(
            ctx,
            D2D_RECT_F {
                bottom: fh * 0.75,
                ..whole
            },
            false,
            Rgba::rgb([0x5b, 0x7f, 0xa3]),
            Rgba::rgb([0xc3, 0xcf, 0xd2]),
        )?;
        ctx.FillRectangle(&whole, &sky);
        // Back hill first: centre and radii as parts of the picture.
        for (x, y, rx, ry, colour) in [
            (0.95, 1.25, 0.66, 0.42, [0x6d, 0x8a, 0x78]),
            (0.20, 1.18, 0.72, 0.36, [0x4f, 0x6f, 0x63]),
        ] {
            let brush = ctx.CreateSolidColorBrush(&super::wall::d2d(Rgba::rgb(colour)), None)?;
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: windows_numerics::Vector2 {
                        X: x * fw,
                        Y: y * fh,
                    },
                    radiusX: rx * fw,
                    radiusY: ry * fh,
                },
                &brush,
            );
        }
        Ok(())
    })
}

/// The card alone in the middle of the picture, without its caption.
fn card_picture(
    painter: &Painter,
    cards: &card::Painter,
    look: ArtLook,
    art: &Option<Arc<[u8]>>,
    palette: [[u8; 3]; 3],
    (w, h): (u32, u32),
) -> Result<Vec<u8>> {
    // A screen made to give a card of the size we want.
    let side = h as f32 * 0.62;
    let place = SceneBox {
        x: 0,
        y: 0,
        width: (side / 0.15) as u32,
        height: (side * 3.0) as u32,
        scale: side / 240.0,
    };
    let card = SceneCard {
        look,
        place: CardPlace::Left,
        at: None,
        size: crate::USUAL_SIZE,
        title: " ".into(),
        artist: " ".into(),
        art: art.clone(),
        seq: 0,
        playing: false,
    };
    let baked = cards.bake(&painter.gpu, &painter.wic, &card, place, palette, &[])?;
    // Some looks reach further to one side than the card itself.
    let lean = match look {
        ArtLook::Cd => 0.18 * baked.side,
        _ => 0.0,
    };
    let shift = Matrix3x2 {
        M11: 1.0,
        M12: 0.0,
        M21: 0.0,
        M22: 1.0,
        M31: w as f32 / 2.0 - baked.centre.0 - lean,
        M32: h as f32 / 2.0 - baked.centre.1,
    };
    let [a, _, _] = palette.map(Rgba::rgb);
    picture(painter, (w, h), |ctx| unsafe {
        let ground = super::clock::gradient(
            ctx,
            D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: w as f32,
                bottom: h as f32,
            },
            false,
            a.with_alpha(0.22),
            a.with_alpha(0.02),
        )?;
        ctx.FillRectangle(
            &D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: w as f32,
                bottom: h as f32,
            },
            &ground,
        );
        let pieces = &baked.pieces[..baked.pieces.len().saturating_sub(1)];
        for piece in pieces {
            if piece.role == card::Role::Veil {
                continue;
            }
            let l = &piece.layer;
            ctx.SetTransform(&(l.motion.matrix(0.6) * shift));
            ctx.DrawBitmap(
                &l.bitmap,
                Some(&D2D_RECT_F {
                    left: 0.0,
                    top: 0.0,
                    right: l.size.0 as f32,
                    bottom: l.size.1 as f32,
                }),
                l.motion.opacity,
                D2D1_INTERPOLATION_MODE_LINEAR,
                None,
                None,
            );
        }
        Ok(())
    })
}
