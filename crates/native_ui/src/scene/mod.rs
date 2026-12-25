//! Native desktop scene (work in progress, slice 1: the wall in its own window).
//! Mirrors `app/src/routes/stage/+page.svelte`.

mod card;
mod card_stage;
mod clock;
mod clock_looks;
mod live;
mod shader;
mod thumbs;
mod track;
mod wall;
mod window;

pub(crate) use card::area as card_area;
pub(crate) use clock::area as clock_area;
pub(crate) use live::{action, available, hide, hide_primary, kick, on_action, set, set_secondary};
pub(crate) use thumbs::render as render_thumbs;
pub(crate) use window::current as window_handle;

use std::cell::RefCell;
use std::sync::Arc;

use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::core::Result;

use crate::color::Rgba;
use crate::gpu::{self, Gpu};
use crate::{SceneState, SceneWallpaper};

/// GPU device + image decoder for one scene thread.
pub(crate) struct Painter {
    pub gpu: Gpu,
    pub wic: IWICImagingFactory,
    clock: RefCell<Option<clock::Painter>>,
    card: RefCell<Option<card::Painter>>,
}

impl Painter {
    pub fn new() -> Result<Self> {
        Self::with(Gpu::new)
    }

    /// The same, drawn by the processor.
    pub fn software() -> Result<Self> {
        Self::with(Gpu::software)
    }

    fn with(gpu: fn() -> Result<Gpu>) -> Result<Self> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            Ok(Self {
                gpu: gpu()?,
                wic: CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?,
                clock: RefCell::new(None),
                card: RefCell::new(None),
            })
        }
    }

    /// `flip`: the time the Flip cards are turning from, and seconds since.
    pub fn clock(&self, s: &SceneState, flip: Option<(&str, f32)>) -> Result<Option<wall::Layer>> {
        let mut painter = self.clock.borrow_mut();
        let Some(clock) = s.clock.as_ref().filter(|clock| !clock.time.is_empty()) else {
            *painter = None;
            return Ok(None);
        };
        if painter.is_none() {
            *painter = Some(clock::Painter::new(&self.gpu.factory)?);
        }
        let painter = painter.as_ref().expect("clock painter initialized");
        match clock.style {
            crate::ClockStyle::Flip | crate::ClockStyle::Dial | crate::ClockStyle::Ring => {
                painter.bake_look(&self.gpu, clock, s.place, s.palette, flip)
            }
            _ => painter.bake(&self.gpu, clock, s.place, s.palette),
        }
        .map(Some)
    }

    /// The album art card's pictures. `past`: the covers before this one.
    pub fn card(&self, s: &SceneState, past: &[Arc<[u8]>]) -> Result<Option<card::Baked>> {
        let mut painter = self.card.borrow_mut();
        let Some(card) = &s.card else {
            *painter = None;
            return Ok(None);
        };
        if painter.is_none() {
            *painter = Some(card::Painter::new()?);
        }
        let painter = painter.as_ref().expect("card painter initialized");
        painter
            .bake(&self.gpu, &self.wic, card, s.place, s.palette, past)
            .map(Some)
    }

    pub fn wall(&self, s: &SceneState) -> Result<wall::Wall> {
        let p = s.place;
        let spec = wall::Spec {
            kind: match s.wallpaper {
                SceneWallpaper::None => wall::Kind::None,
                SceneWallpaper::Art => wall::Kind::Art,
                SceneWallpaper::Cover => wall::Kind::Cover,
                SceneWallpaper::Silk => wall::Kind::Shader(shader::Look::Silk),
                SceneWallpaper::Water => wall::Kind::Shader(shader::Look::Water),
                SceneWallpaper::Frost => wall::Kind::Shader(shader::Look::Frost),
                SceneWallpaper::Mosaic => wall::Kind::Shader(shader::Look::Mosaic),
                SceneWallpaper::Halftone => wall::Kind::Shader(shader::Look::Halftone),
                SceneWallpaper::Dots => wall::Kind::Shader(shader::Look::Dots),
                SceneWallpaper::Living => wall::Kind::Shader(shader::Look::Living),
                SceneWallpaper::Aurora => wall::Kind::Shader(shader::Look::Aurora),
                SceneWallpaper::Ascii => wall::Kind::Shader(shader::Look::Ascii),
                SceneWallpaper::Caustics => wall::Kind::Shader(shader::Look::Caustics),
            },
            art: s.art.as_deref(),
            palette: s.palette.map(Rgba::rgb),
            palette_u8: s.palette,
            css: (p.width as f32 / p.scale, p.height as f32 / p.scale),
            scale: p.scale,
            reduce: gpu::reduce_motion(),
        };
        wall::Wall::build(&self.gpu.ctx, &self.gpu.factory, &self.wic, &spec)
    }
}

/// The scene `t` seconds into its motion, offscreen (side-by-side check).
pub(crate) fn render_rgba(
    s: &SceneState,
    t: f64,
    kick_since: Option<f32>,
) -> Result<(u32, u32, Vec<u8>)> {
    unsafe {
        let p = Painter::new()?;
        let wall = p.wall(s)?;
        let clock = p.clock(s, None)?;
        let card = p.card(s, &[])?;
        let reduced = gpu::reduce_motion();
        let kick_since =
            if s.wallpaper == SceneWallpaper::Living && (!s.shown || s.frozen || reduced) {
                None
            } else {
                kick_since
            };
        // The shader layer first (it may use the D2D context itself).
        let shaded = match &wall.shader {
            Some(spec) => {
                let mut r = shader::Renderer::new(&p.gpu.d3d)?;
                let dcomp: windows::Win32::Graphics::DirectComposition::IDCompositionDevice =
                    windows::Win32::Graphics::DirectComposition::DCompositionCreateDevice(
                        &windows::core::Interface::cast::<
                            windows::Win32::Graphics::Dxgi::IDXGIDevice,
                        >(&p.gpu.d3d)?,
                    )?;
                let mut layer = shader::Layer::new(&mut r, &dcomp, spec.clone())?;
                layer.set_art(&r, &p.gpu.ctx, &p.wic, s.art.as_ref(), false)?;
                Some((
                    layer.render_offscreen(&mut r, &p.gpu.ctx, t, kick_since)?,
                    spec.rect,
                ))
            }
            None => None,
        };
        let (w, h) = (s.place.width, s.place.height);
        let scale = if s.wallpaper == SceneWallpaper::Living {
            shader::living_cover_scale(kick_since.map(|age| (age, shader::OFFSCREEN_KICK_STRENGTH)))
        } else {
            1.0
        };
        let mut props = gpu::target_props(1.0, false);
        props.bitmapOptions = D2D1_BITMAP_OPTIONS_TARGET;
        let ctx = &p.gpu.ctx;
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
        wall.paint(ctx, t, wall::cover_pulse_matrix(scale, w, h), || {
            if let Some((tex, rect)) = &shaded {
                let _ = shader::draw_into(ctx, tex, *rect);
            }
        });
        wall.paint_layers(
            ctx,
            0.0,
            clock.as_ref(),
            windows_numerics::Matrix3x2::identity(),
        );
        for piece in card.iter().flat_map(|c| &c.pieces) {
            if piece.role == card::Role::Veil {
                continue;
            }
            let l = &piece.layer;
            ctx.SetTransform(&l.motion.matrix(t));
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
        ctx.SetTransform(&windows_numerics::Matrix3x2::identity());
        ctx.EndDraw(None, None)?;
        ctx.SetTarget(None);
        let out = gpu::read_rgba(ctx, &target, w, h, 1.0)?;
        Ok((w, h, out))
    }
}
