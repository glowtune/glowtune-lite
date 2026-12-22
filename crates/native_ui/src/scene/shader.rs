//! The wallpapers the page drew with WebGL (Silk, Aurora, Living cover, the
//! cover looks Water / Frost / Mosaic / Halftone, ASCII cover) and Dots, drawn
//! by Direct3D 11 pixel shaders on the scene's own GPU device.
//!
//! ```text
//!  shaders/*.hlsl ─► compiled once per look (d3dcompiler, part of Windows)
//!  one layer = a small swap chain (the page's canvas size, often ½ or ⅓
//!              of the screen) in a DirectComposition visual, stretched to
//!              its spot by the compositor
//!  frames    = ≤ 30 a second while it moves (playing, not covered);
//!              one still frame otherwise
//! ```
//!
//! The ported shaders keep the page's coordinates (y from the bottom) so
//! their maths stays line for line the same; see `shaders/common.hlsl`.

use std::collections::{HashMap, VecDeque};
use std::mem::ManuallyDrop;
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::Fxc::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::core::{HSTRING, Interface, PCSTR, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use crate::gpu;

/// One frame every this long while moving (~30 a second, like the page).
pub(crate) const FRAME: Duration = Duration::from_millis(33);
/// A new cover fades in over the old one this long (ArtWall's `uMix`).
const MIX_SECS: f32 = 1.2;
/// ASCII: a new cover types itself in over this long.
const SWAP_SECS: f32 = 1.6;
/// Pointer trail points kept (ArtWall's TRAIL).
const TRAIL: usize = 40;
/// Dots: waves alive at once, how long one rolls, its speed and wavelength.
const MAX_WAVES: usize = 7;
const WAVE_LIFE: f32 = 3.6;
const WAVE_SPEED: f32 = 0.32;
const WAVELENGTH: f32 = 0.085;

/// Which shader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Look {
    Silk,
    Aurora,
    Living,
    Water,
    Frost,
    Mosaic,
    Halftone,
    Ascii,
    Dots,
    Caustics,
}

impl Look {
    fn source(self) -> String {
        let common = include_str!("shaders/common.hlsl");
        let head = include_str!("shaders/art_head.hlsl");
        let (art, body) = match self {
            Look::Silk => (false, include_str!("shaders/silk.hlsl")),
            Look::Aurora => (false, include_str!("shaders/aurora.hlsl")),
            Look::Living => (false, include_str!("shaders/living.hlsl")),
            Look::Water => (true, include_str!("shaders/water.hlsl")),
            Look::Frost => (true, include_str!("shaders/frost.hlsl")),
            Look::Mosaic => (true, include_str!("shaders/mosaic.hlsl")),
            Look::Halftone => (true, include_str!("shaders/halftone.hlsl")),
            Look::Ascii => (false, include_str!("shaders/ascii.hlsl")),
            Look::Dots => (false, include_str!("shaders/dots.hlsl")),
            Look::Caustics => (false, include_str!("shaders/caustics.hlsl")),
        };
        let mut s = String::from(common);
        if art {
            s.push_str(head);
        }
        s.push_str(body);
        s
    }

    /// The cover looks of ArtWall (they play with the pointer).
    pub fn is_art(self) -> bool {
        matches!(
            self,
            Look::Water | Look::Frost | Look::Mosaic | Look::Halftone
        )
    }

    /// ArtWall: seconds until a wiped spot is covered again.
    fn refill(self) -> f32 {
        match self {
            Look::Water => 2.8,
            Look::Frost => 4.5,
            Look::Mosaic => 1.6,
            _ => 2.2,
        }
    }
}

/// What the wall asks of its shader layer (from `wall::Wall::build`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Spec {
    pub look: Look,
    /// Where it sits in the window, device px: x, y, w, h.
    pub rect: (f32, f32, f32, f32),
    /// Its drawing size (the page's canvas), px.
    pub res: (u32, u32),
    /// Target colours (linear 0..1 sRGB values, per look).
    pub colors: [[f32; 3]; 2],
    /// Device px per CSS px (ASCII's text size, Dots' glow).
    pub scale: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Uniforms {
    res: [f32; 2],
    time: f32,
    kick: f32,
    c1: [f32; 3],
    mix: f32,
    c2: [f32; 3],
    refill: f32,
    fit_a: [f32; 2],
    fit_b: [f32; 2],
    lv_a: [f32; 2],
    lv_b: [f32; 2],
    cell: [f32; 2],
    n_glyph: f32,
    calm: f32,
    swap: f32,
    kick_t: f32,
    holes: f32,
    trail_n: f32,
    grid: [f32; 2],
    spacing: f32,
    dot_scale: f32,
    hole: [[f32; 4]; 4],
    trail: [[f32; 4]; TRAIL],
}

impl Uniforms {
    fn zeroed() -> Self {
        // SAFETY: plain f32 arrays; all-zero bits are 0.0.
        unsafe { std::mem::zeroed() }
    }
}

/// A texture the shaders read.
#[derive(Clone)]
pub(crate) struct Tex {
    pub tex: ID3D11Texture2D,
    pub srv: ID3D11ShaderResourceView,
    pub size: (u32, u32),
}

/// The compiled shaders and fixed GPU state, one per scene thread.
pub(crate) struct Renderer {
    dev: ID3D11Device,
    cx: ID3D11DeviceContext,
    vs: ID3D11VertexShader,
    programs: HashMap<Look, ID3D11PixelShader>,
    cb: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    /// Caustics mirrors its cover past the edges, as the page does.
    mirror: ID3D11SamplerState,
    blank: Tex,
    /// WARP (no usable GPU): draw still frames only.
    pub software: bool,
}

fn compile(src: &str, entry: PCSTR, target: PCSTR, name: &str) -> Result<Vec<u8>> {
    unsafe {
        let mut code: Option<ID3DBlob> = None;
        let mut errors: Option<ID3DBlob> = None;
        let name = std::ffi::CString::new(name).unwrap_or_default();
        let r = D3DCompile(
            src.as_ptr().cast(),
            src.len(),
            PCSTR(name.as_ptr().cast()),
            None,
            None,
            entry,
            target,
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            Some(&mut errors),
        );
        if let Err(e) = r {
            if let Some(err) = errors {
                let msg = std::slice::from_raw_parts(
                    err.GetBufferPointer() as *const u8,
                    err.GetBufferSize(),
                );
                tracing::warn!(
                    "wallpaper shader {name:?}: {}",
                    String::from_utf8_lossy(msg).trim()
                );
            }
            return Err(e);
        }
        let code = code.expect("shader code");
        Ok(
            std::slice::from_raw_parts(code.GetBufferPointer() as *const u8, code.GetBufferSize())
                .to_vec(),
        )
    }
}

impl Renderer {
    pub fn new(dev: &ID3D11Device) -> Result<Self> {
        unsafe {
            let cx = dev.GetImmediateContext()?;
            let vs_code = compile(
                include_str!("shaders/common.hlsl"),
                PCSTR(c"vs".as_ptr().cast()),
                PCSTR(c"vs_4_0".as_ptr().cast()),
                "common",
            )?;
            let mut vs = None;
            dev.CreateVertexShader(&vs_code, None, Some(&mut vs))?;
            let mut cb = None;
            dev.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: std::mem::size_of::<Uniforms>() as u32,
                    Usage: D3D11_USAGE_DYNAMIC,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut cb),
            )?;
            let mut sampler = None;
            dev.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            let mut mirror = None;
            dev.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_MIRROR,
                    AddressV: D3D11_TEXTURE_ADDRESS_MIRROR,
                    AddressW: D3D11_TEXTURE_ADDRESS_MIRROR,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                },
                Some(&mut mirror),
            )?;
            let software = dev
                .cast::<IDXGIDevice>()
                .and_then(|d| d.GetAdapter())
                .and_then(|a| a.GetDesc())
                // WARP: "Microsoft Basic Render Driver", vendor 0x1414 device 0x8c.
                .map(|d| d.VendorId == 0x1414 && d.DeviceId == 0x8c)
                .unwrap_or(false);
            let blank = texture(dev, 1, 1, &[12, 8, 8, 255], false)?;
            Ok(Self {
                dev: dev.clone(),
                cx,
                vs: vs.expect("vertex shader"),
                programs: HashMap::new(),
                cb: cb.expect("constant buffer"),
                sampler: sampler.expect("sampler"),
                mirror: mirror.expect("sampler"),
                blank,
                software,
            })
        }
    }

    fn program(&mut self, look: Look) -> Result<ID3D11PixelShader> {
        if let Some(p) = self.programs.get(&look) {
            return Ok(p.clone());
        }
        let started = Instant::now();
        let code = compile(
            &look.source(),
            PCSTR(c"ps".as_ptr().cast()),
            PCSTR(c"ps_4_0".as_ptr().cast()),
            &format!("{look:?}"),
        )?;
        let mut ps = None;
        unsafe { self.dev.CreatePixelShader(&code, None, Some(&mut ps))? };
        let ps = ps.expect("pixel shader");
        tracing::debug!(
            "wallpaper shader {look:?} ready in {:.0} ms",
            started.elapsed().as_secs_f64() * 1000.0
        );
        self.programs.insert(look, ps.clone());
        Ok(ps)
    }

    /// One pass of `look` into `rtv` (`w` × `h`), cleared first.
    fn draw(
        &mut self,
        look: Look,
        rtv: &ID3D11RenderTargetView,
        (w, h): (u32, u32),
        u: &Uniforms,
        textures: [Option<ID3D11ShaderResourceView>; 4],
    ) -> Result<()> {
        let ps = self.program(look)?;
        unsafe {
            let cx = &self.cx;
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            cx.Map(&self.cb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m))?;
            std::ptr::copy_nonoverlapping(
                (u as *const Uniforms).cast::<u8>(),
                m.pData.cast::<u8>(),
                std::mem::size_of::<Uniforms>(),
            );
            cx.Unmap(&self.cb, 0);
            cx.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
            cx.RSSetViewports(Some(&[D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: w as f32,
                Height: h as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            }]));
            cx.ClearRenderTargetView(rtv, &[0.0; 4]);
            cx.IASetInputLayout(None);
            cx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            cx.VSSetShader(&self.vs, None);
            cx.PSSetShader(&ps, None);
            cx.PSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            let blank = Some(self.blank.srv.clone());
            let srvs: [Option<ID3D11ShaderResourceView>; 4] =
                textures.map(|t| t.or_else(|| blank.clone()));
            cx.PSSetShaderResources(0, Some(&srvs));
            let sampler = if look == Look::Caustics {
                &self.mirror
            } else {
                &self.sampler
            };
            cx.PSSetSamplers(0, Some(&[Some(sampler.clone())]));
            cx.Draw(3, 0);
            // Unbind, so the textures can be drawn into (D2D) later.
            cx.PSSetShaderResources(0, Some(&[None, None, None, None]));
            cx.OMSetRenderTargets(None, None);
        }
        Ok(())
    }
}

/// A texture from premultiplied BGRA rows. `target`: D2D may draw into it.
pub(crate) fn texture(
    dev: &ID3D11Device,
    w: u32,
    h: u32,
    bgra: &[u8],
    target: bool,
) -> Result<Tex> {
    unsafe {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w.max(1),
            Height: h.max(1),
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0
                | if target {
                    D3D11_BIND_RENDER_TARGET.0
                } else {
                    0
                }) as u32,
            ..Default::default()
        };
        let data = D3D11_SUBRESOURCE_DATA {
            pSysMem: bgra.as_ptr().cast(),
            SysMemPitch: w * 4,
            SysMemSlicePitch: 0,
        };
        let mut tex = None;
        dev.CreateTexture2D(
            &desc,
            (!bgra.is_empty()).then_some(&data as *const _),
            Some(&mut tex),
        )?;
        let tex = tex.expect("texture");
        let mut srv = None;
        dev.CreateShaderResourceView(&tex, None, Some(&mut srv))?;
        Ok(Tex {
            tex,
            srv: srv.expect("srv"),
            size: (w, h),
        })
    }
}

/// Caustics: how much a dark cover needs opening up (0..1), from the average
/// brightness of a small copy.
fn cover_lift(px: &[u8]) -> f32 {
    let sum: f32 = px
        .chunks_exact(4)
        .map(|p| 0.0722 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.2126 * p[2] as f32)
        .sum();
    let brightness = sum / (px.len() / 4).max(1) as f32 / 255.0;
    let t = ((brightness - 0.18) / (0.52 - 0.18)).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// A cover with its mipmaps, so the shader can sample it softly.
fn mipped_texture(r: &Renderer, w: u32, h: u32, bgra: &[u8]) -> Result<Tex> {
    unsafe {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w.max(1),
            Height: h.max(1),
            MipLevels: 0,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
            MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
            ..Default::default()
        };
        let mut tex = None;
        r.dev.CreateTexture2D(&desc, None, Some(&mut tex))?;
        let tex = tex.expect("texture");
        r.cx.UpdateSubresource(&tex, 0, None, bgra.as_ptr().cast(), w * 4, 0);
        let mut srv = None;
        r.dev.CreateShaderResourceView(&tex, None, Some(&mut srv))?;
        let srv = srv.expect("srv");
        r.cx.GenerateMips(&srv);
        Ok(Tex {
            tex,
            srv,
            size: (w, h),
        })
    }
}

/// A float texture for the dots (x, y, radius, alpha per dot), rewritten
/// every frame.
fn dot_texture(dev: &ID3D11Device, w: u32, h: u32) -> Result<Tex> {
    unsafe {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w.max(1),
            Height: h.max(1),
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            ..Default::default()
        };
        let mut tex = None;
        dev.CreateTexture2D(&desc, None, Some(&mut tex))?;
        let tex = tex.expect("texture");
        let mut srv = None;
        dev.CreateShaderResourceView(&tex, None, Some(&mut srv))?;
        Ok(Tex {
            tex,
            srv: srv.expect("srv"),
            size: (w, h),
        })
    }
}

/// A render target texture `w` × `h` (offscreen check renders).
fn target_texture(dev: &ID3D11Device, w: u32, h: u32) -> Result<(Tex, ID3D11RenderTargetView)> {
    let t = texture(dev, w, h, &[], true)?;
    unsafe {
        let mut rtv = None;
        dev.CreateRenderTargetView(&t.tex, None, Some(&mut rtv))?;
        Ok((t, rtv.expect("rtv")))
    }
}

/// D2D draws into a texture made with `target: true`.
fn d2d_target(ctx: &ID2D1DeviceContext5, t: &Tex) -> Result<ID2D1Bitmap1> {
    unsafe {
        let surface: IDXGISurface = t.tex.cast()?;
        let mut props = gpu::target_props(1.0, false);
        props.bitmapOptions = D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
        ctx.CreateBitmapFromDxgiSurface(&surface, Some(&props))
    }
}

/// Decodes a cover into premultiplied BGRA, scaled to fit `max` px
/// (`stretch`: exactly `max` × `max`, like `drawImage(img, 0, 0, w, h)`).
pub(crate) fn decode(
    wic: &IWICImagingFactory,
    bytes: &[u8],
    max: u32,
    stretch: bool,
) -> Result<(u32, u32, Vec<u8>)> {
    unsafe {
        let stream = wic.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let decoder =
            wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        let (mut iw, mut ih) = (0u32, 0u32);
        frame.GetSize(&mut iw, &mut ih)?;
        let (w, h) = if stretch {
            (max, max)
        } else {
            let k = (max as f32 / iw.max(ih).max(1) as f32).min(1.0);
            (
                ((iw as f32 * k).round() as u32).max(1),
                ((ih as f32 * k).round() as u32).max(1),
            )
        };
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(&frame, w, h, WICBitmapInterpolationModeHighQualityCubic)?;
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let mut px = vec![0u8; (w * h * 4) as usize];
        conv.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
        Ok((w, h, px))
    }
}

/// Cover-fit of a `w` × `h` picture in a box of aspect `box_aspect`
/// (ArtWall's `fitOf`).
fn fit_of(w: u32, h: u32, box_aspect: f32) -> [f32; 2] {
    let ia = w as f32 / h.max(1) as f32;
    if box_aspect > ia {
        [1.0, ia / box_aspect]
    } else {
        [box_aspect / ia, 1.0]
    }
}

/// ASCII: the cover as tall as the screen (its `scale`).
fn ascii_scale(res: (u32, u32), aspect: f32) -> [f32; 2] {
    let a = res.0 as f32 / res.1.max(1) as f32 / aspect.max(0.01);
    if a > 1.0 { [a, 1.0] } else { [1.0, 1.0 / a] }
}

/// ASCII: the cover's own dark and light points (`levels`).
fn levels(px32: &[u8]) -> [f32; 2] {
    let mut l: Vec<f32> = px32
        .chunks_exact(4)
        .map(|p| {
            let (b, g, r) = (p[0] as f32, p[1] as f32, p[2] as f32);
            (0.4 * (0.3 * r + 0.59 * g + 0.11 * b) + 0.6 * r.max(g).max(b)) / 255.0
        })
        .collect();
    if l.is_empty() {
        return [0.0, 1.0];
    }
    l.sort_by(|a, b| a.total_cmp(b));
    let n = l.len();
    let lo = l[(n as f32 * 0.04) as usize];
    let hi = l[((n as f32 * 0.97) as usize).min(n - 1)];
    [lo.min(0.25), hi.max(lo + 0.25)]
}

/// The marks of the ASCII cover, light to heavy (index 0 leaves dark empty).
const RAMP: &str = " .,:;-~=+*ixo%#@";

/// A dot wave (Dots).
struct Wave {
    x: f32,
    y: f32,
    born: f32,
    amp: f32,
}

/// The shader layer that lives in the scene's layer tree.
pub(crate) struct Layer {
    pub spec: Spec,
    pub visual: IDCompositionVisual,
    swapchain: IDXGISwapChain1,
    rtv: ID3D11RenderTargetView,
    /// Old (A) and new (B) cover, as the shader needs them.
    tex: [Option<Tex>; 2],
    fit: [[f32; 2]; 2],
    lv: [[f32; 2]; 2],
    aspect: [f32; 2],
    art: Option<Arc<[u8]>>,
    /// When the new cover started fading / typing in.
    changed_at: Option<Instant>,
    glyphs: Option<(Tex, [f32; 2])>,
    colors: [[f32; 3]; 2],
    eased_at: Option<Instant>,
    kick: Option<(f32, Instant)>,
    trail: VecDeque<(f32, f32, Instant)>,
    dots: Option<Tex>,
    waves: Vec<Wave>,
    energy: f32,
    seed: u32,
    last_frame: Option<Instant>,
    /// Frames drawn (logged now and then, to see the rate in the field).
    frames: u64,
}

impl Layer {
    pub fn new(r: &mut Renderer, dcomp: &IDCompositionDevice, spec: Spec) -> Result<Self> {
        let swapchain = gpu::swapchain(&r.dev, spec.res.0.max(1), spec.res.1.max(1))?;
        let rtv = rtv_of(&r.dev, &swapchain)?;
        let visual = unsafe {
            let v = dcomp.CreateVisual()?;
            v.SetContent(&swapchain)?;
            v.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
            v
        };
        let colors = spec.colors;
        let l = Self {
            spec: spec.clone(),
            visual,
            swapchain,
            rtv,
            tex: [None, None],
            fit: [[1.0, 1.0]; 2],
            lv: [[0.0, 1.0]; 2],
            aspect: [1.0; 2],
            art: None,
            changed_at: None,
            glyphs: None,
            colors,
            eased_at: None,
            kick: None,
            trail: VecDeque::new(),
            dots: None,
            waves: Vec::new(),
            energy: 0.0,
            seed: 0x2545_f491,
            last_frame: None,
            frames: 0,
        };
        l.place()?;
        Ok(l)
    }

    fn place(&self) -> Result<()> {
        let (x, y, w, h) = self.spec.rect;
        let (rw, rh) = self.spec.res;
        unsafe {
            self.visual.SetTransform2(&Matrix3x2 {
                M11: w / rw.max(1) as f32,
                M12: 0.0,
                M21: 0.0,
                M22: h / rh.max(1) as f32,
                M31: x,
                M32: y,
            })
        }
    }

    /// A new spec (look, place or colours): keeps the covers and the motion.
    pub fn respec(&mut self, r: &mut Renderer, spec: Spec) -> Result<()> {
        if spec.res != self.spec.res {
            self.swapchain = gpu::swapchain(&r.dev, spec.res.0.max(1), spec.res.1.max(1))?;
            self.rtv = rtv_of(&r.dev, &self.swapchain)?;
            unsafe { self.visual.SetContent(&self.swapchain)? };
            self.dots = None;
        }
        let look_changed = spec.look != self.spec.look;
        let scale_changed = spec.scale != self.spec.scale;
        self.spec = spec;
        if look_changed || scale_changed {
            self.glyphs = None;
        }
        if look_changed {
            // The covers are prepared per look (ASCII has its own sheet):
            // the next `set_art` loads them again.
            self.art = None;
            self.tex = [None, None];
            self.colors = self.spec.colors;
            self.kick = None;
            self.trail.clear();
            self.waves.clear();
        }
        self.place()
    }

    /// The song's cover: the old one stays as A, the new one fades in as B.
    pub fn set_art(
        &mut self,
        r: &Renderer,
        ctx: &ID2D1DeviceContext5,
        wic: &IWICImagingFactory,
        art: Option<&Arc<[u8]>>,
        animate: bool,
    ) -> Result<()> {
        let same = match (&self.art, art) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a[..] == b[..],
            (None, None) => true,
            _ => false,
        };
        if same && self.tex[1].is_some() {
            return Ok(());
        }
        self.art = art.cloned();
        let Some(bytes) = art else {
            return Ok(());
        };
        let look = self.spec.look;
        if !(look.is_art() || matches!(look, Look::Ascii | Look::Caustics)) {
            return Ok(());
        }
        let (tex, fit, lv, aspect) = if look == Look::Caustics {
            let (w, h, px) = decode(wic, bytes, 1024, false)?;
            let t = mipped_texture(r, w, h, &px)?;
            let (_, _, small) = decode(wic, bytes, 24, true)?;
            let aspect = (w as f32 / h.max(1) as f32).max(0.3);
            (t, [aspect, 0.0], [cover_lift(&small), 0.0], aspect)
        } else if look == Look::Ascii {
            let (t, lv, aspect) = ascii_sheet(&r.dev, ctx, wic, bytes)?;
            (t, ascii_scale(self.spec.res, aspect), lv, aspect)
        } else {
            let (w, h, px) = decode(wic, bytes, 1024, false)?;
            let t = texture(&r.dev, w, h, &px, false)?;
            let box_aspect = self.spec.res.0 as f32 / self.spec.res.1.max(1) as f32;
            (t, fit_of(w, h, box_aspect), [0.0, 1.0], w as f32 / h as f32)
        };
        let first = self.tex[1].is_none();
        self.tex[0] = self.tex[1].take().or_else(|| Some(tex.clone()));
        self.fit[0] = if first { fit } else { self.fit[1] };
        self.lv[0] = if first { lv } else { self.lv[1] };
        self.aspect[0] = if first { aspect } else { self.aspect[1] };
        self.tex[1] = Some(tex);
        self.fit[1] = fit;
        self.lv[1] = lv;
        self.aspect[1] = aspect;
        self.changed_at = (!first && animate).then(Instant::now);
        Ok(())
    }

    pub fn kick(&mut self, strength: f32) {
        let strength = strength.clamp(0.0, 1.0);
        let now = Instant::now();
        match self.spec.look {
            Look::Dots => {
                let s = strength.max(0.35);
                self.energy = (self.energy + s * 0.3).min(1.0);
                let t = self.wave_clock(now);
                let (x, y) = (0.1 + self.rand() * 0.8, 0.12 + self.rand() * 0.76);
                self.waves.push(Wave {
                    x,
                    y,
                    born: t,
                    amp: 0.5 + s * 0.5,
                });
                if self.waves.len() > MAX_WAVES {
                    self.waves.remove(0);
                }
            }
            Look::Ascii => self.kick = Some((strength.max(0.4), now)),
            _ => self.kick = Some((strength.max(0.35), now)),
        }
    }

    pub fn clear_living_kick(&mut self) {
        if self.spec.look == Look::Living {
            self.kick = None;
        }
    }

    pub fn living_cover_scale(&self, now: Instant) -> f32 {
        living_cover_scale(
            self.kick
                .map(|(strength, at)| (now.duration_since(at).as_secs_f32(), strength)),
        )
    }

    fn rand(&mut self) -> f32 {
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }

    /// The dots' own clock (they keep rolling out after a pause).
    fn wave_clock(&self, now: Instant) -> f32 {
        // Real seconds since the layer started: waves age in real time.
        let _ = now;
        self.started().elapsed().as_secs_f32()
    }

    fn started(&self) -> Instant {
        *START.get_or_init(Instant::now)
    }

    /// A pointer position on the layer (0..1 of its box, from the top-left).
    pub fn pointer(&mut self, x: f32, y: f32) {
        if !self.spec.look.is_art() || !(-0.2..=1.2).contains(&x) || !(-0.2..=1.2).contains(&y) {
            return;
        }
        let now = Instant::now();
        let (w, h) = (self.spec.rect.2, self.spec.rect.3);
        if let Some(&(px, py, t)) = self.trail.back()
            && ((x - px) * w).hypot((y - py) * h) < 14.0 * self.spec.scale
            && now.duration_since(t) < Duration::from_millis(50)
        {
            return;
        }
        self.trail.push_back((x, y, now));
        if self.trail.len() > TRAIL {
            self.trail.pop_front();
        }
    }

    /// Frames are needed even while it stands: a cover fading or typing in,
    /// a wipe healing, a kick or dot waves dying out.
    pub fn busy(&self, now: Instant) -> bool {
        let since = |t: Instant| now.duration_since(t).as_secs_f32();
        self.changed_at
            .is_some_and(|t| since(t) < MIX_SECS.max(SWAP_SECS) + 0.1)
            || self
                .trail
                .back()
                .is_some_and(|&(_, _, t)| since(t) < self.spec.look.refill())
            || self.kick.is_some_and(|(_, t)| since(t) < 1.6)
            || !self.waves.is_empty()
    }

    /// When the next frame is due (None = it can stand still).
    pub fn next_frame(&self, moving: bool, now: Instant) -> Option<Instant> {
        if !(moving || self.busy(now)) {
            return None;
        }
        Some(self.last_frame.map_or(now, |t| t + FRAME))
    }

    /// Draws one frame and shows it. `t` = wallpaper seconds, `calm` = motion on.
    pub fn frame(
        &mut self,
        r: &mut Renderer,
        ctx: &ID2D1DeviceContext5,
        t: f64,
        calm: bool,
        beat: bool,
    ) -> Result<()> {
        let now = Instant::now();
        let dt = self
            .last_frame
            .map_or(0.0, |l| now.duration_since(l).as_secs_f32().min(0.1));
        self.last_frame = Some(now);
        self.frames += 1;
        if self.frames % 900 == 1 {
            tracing::debug!("wallpaper {:?}: frame {}", self.spec.look, self.frames);
        }
        let u = self.uniforms(r, ctx, t, calm, beat, now, dt)?;
        let textures = self.textures();
        let rtv = self.rtv.clone();
        r.draw(self.spec.look, &rtv, self.spec.res, &u, textures)?;
        unsafe {
            self.swapchain.Present(0, DXGI_PRESENT(0)).ok()?;
        }
        Ok(())
    }

    /// Draws one frame into a texture (offscreen check renders).
    pub fn render_offscreen(
        &mut self,
        r: &mut Renderer,
        ctx: &ID2D1DeviceContext5,
        t: f64,
        kick_since: Option<f32>,
    ) -> Result<Tex> {
        let (w, h) = self.spec.res;
        let (out, rtv) = target_texture(&r.dev, w, h)?;
        if let Some(s) = kick_since {
            let at = Instant::now()
                .checked_sub(Duration::from_secs_f32(s))
                .unwrap_or_else(Instant::now);
            self.kick = Some((OFFSCREEN_KICK_STRENGTH, at));
        }
        self.changed_at = None;
        let u = self.uniforms(r, ctx, t, true, true, Instant::now(), 0.0)?;
        let textures = self.textures();
        r.draw(self.spec.look, &rtv, (w, h), &u, textures)?;
        Ok(out)
    }

    fn textures(&self) -> [Option<ID3D11ShaderResourceView>; 4] {
        [
            self.tex[0].as_ref().map(|t| t.srv.clone()),
            self.tex[1].as_ref().map(|t| t.srv.clone()),
            self.glyphs.as_ref().map(|g| g.0.srv.clone()),
            self.dots.as_ref().map(|d| d.srv.clone()),
        ]
    }

    #[allow(clippy::too_many_arguments)]
    fn uniforms(
        &mut self,
        r: &mut Renderer,
        ctx: &ID2D1DeviceContext5,
        t: f64,
        calm: bool,
        beat: bool,
        now: Instant,
        dt: f32,
    ) -> Result<Uniforms> {
        let look = self.spec.look;
        let mut u = Uniforms::zeroed();
        u.res = [self.spec.res.0 as f32, self.spec.res.1 as f32];
        // Keep the time small: the noise loses precision on big numbers.
        u.time = (t % 3600.0) as f32;
        u.calm = if calm { 1.0 } else { 0.0 };
        // Colours ease over to the new song's (0.6 s), like the page.
        let k = if dt > 0.0 {
            1.0 - (-dt / 0.6).exp()
        } else {
            1.0
        };
        let k = if self.eased_at.is_none() { 1.0 } else { k };
        self.eased_at = Some(now);
        for i in 0..2 {
            for j in 0..3 {
                self.colors[i][j] += (self.spec.colors[i][j] - self.colors[i][j]) * k;
            }
        }
        u.c1 = self.colors[0];
        u.c2 = self.colors[1];
        let since_change = self
            .changed_at
            .map_or(f32::MAX, |c| now.duration_since(c).as_secs_f32());
        u.mix = (since_change / MIX_SECS).min(1.0);
        u.swap = if calm {
            (since_change / SWAP_SECS).min(1.2)
        } else {
            1.2
        };
        u.fit_a = self.fit[0];
        u.fit_b = self.fit[1];
        u.lv_a = self.lv[0];
        u.lv_b = self.lv[1];
        // Kicks: each look's own envelope.
        let since_kick = self
            .kick
            .map_or(f32::MAX, |(_, at)| now.duration_since(at).as_secs_f32());
        let pow = self.kick.map_or(0.0, |(p, _)| p);
        if beat {
            match look {
                Look::Aurora | Look::Living | Look::Caustics => {
                    u.kick = kick_envelope(since_kick, pow)
                }
                Look::Ascii => {
                    u.kick = if calm {
                        (1.0 - since_kick / 0.9).max(0.0) * pow
                    } else {
                        0.0
                    }
                }
                _ if look.is_art() => {
                    u.kick = if since_kick < 1.6 { pow } else { 0.0 };
                    u.kick_t = since_kick.min(100.0);
                }
                _ => {}
            }
        }
        if look == Look::Silk {
            // The native wallpaper has no lyrics or clock (yet): one hole in
            // the middle, like the page when it measures nothing.
            u.holes = 1.0;
            u.hole[0] = [0.3, 0.3, 0.4, 0.4];
        }
        if look.is_art() {
            u.refill = look.refill();
            while self
                .trail
                .front()
                .is_some_and(|&(_, _, at)| now.duration_since(at).as_secs_f32() > u.refill)
            {
                self.trail.pop_front();
            }
            for (i, &(x, y, at)) in self.trail.iter().enumerate() {
                u.trail[i] = [x, y, now.duration_since(at).as_secs_f32(), 0.0];
            }
            u.trail_n = self.trail.len() as f32;
        }
        if look == Look::Ascii {
            if self.glyphs.is_none() {
                self.glyphs = Some(atlas(&r.dev, ctx, self.spec.scale.min(2.0))?);
            }
            let (_, cell) = self.glyphs.as_ref().expect("atlas");
            u.cell = *cell;
            u.n_glyph = RAMP.chars().count() as f32;
            u.fit_a = ascii_scale(self.spec.res, self.aspect[0]);
            u.fit_b = ascii_scale(self.spec.res, self.aspect[1]);
        }
        if look == Look::Dots {
            self.dot_frame(r, &mut u, t as f32, now, dt)?;
        }
        Ok(u)
    }

    /// Dots: where every dot is this frame (DotWall's `draw`), into the
    /// dot texture.
    fn dot_frame(
        &mut self,
        r: &Renderer,
        u: &mut Uniforms,
        clock: f32,
        now: Instant,
        dt: f32,
    ) -> Result<()> {
        let (w, h) = (self.spec.res.0 as f32, self.spec.res.1 as f32);
        let scale = w / 1920.0;
        let spacing = 27.0 * scale;
        let aspect = w / h;
        let lift = 12.0 * scale;
        let rows = (h / spacing + 1.0).ceil() as i32 + 1; // -1 ..< h/spacing + 1
        let cols = (w / spacing + 1.0).floor() as i32 + 2; // -1 ..= w/spacing + 1
        let (gw, gh) = (cols.max(1) as u32, rows.max(1) as u32);
        if self.dots.as_ref().is_none_or(|d| d.size != (gw, gh)) {
            self.dots = Some(dot_texture(&r.dev, gw, gh)?);
        }
        let wave_now = self.wave_clock(now);
        self.energy *= (-dt / 2.4).exp();
        self.waves.retain(|wv| wave_now - wv.born < WAVE_LIFE);
        let energy = self.energy;
        let height = |nx: f32, ny: f32| -> f32 {
            let swell = ((nx * 5.2 + ny * 2.1 + clock * 0.9).sin() * 0.6
                + (nx * -2.7 + ny * 6.3 + clock * 0.63).sin() * 0.4)
                * (0.15 + energy * 0.7);
            let mut hh = swell;
            for wv in &self.waves {
                let age = wave_now - wv.born;
                let d = ((nx - wv.x) * aspect).hypot(ny - wv.y);
                let x = d - age * WAVE_SPEED;
                if x > 0.05 {
                    continue;
                }
                let envelope = (-(x * x) / if x < 0.0 { 0.03 } else { 0.0012 }).exp();
                let fade = (-age * 1.05).exp() / (1.0 + d * 2.2);
                hh +=
                    (x / WAVELENGTH * std::f32::consts::TAU).sin() * envelope * fade * wv.amp * 2.1;
            }
            hh
        };
        let mut data = vec![0f32; (gw * gh * 4) as usize];
        for ri in 0..gh as i32 {
            let row = ri - 1;
            let y = row as f32 * spacing;
            for ci in 0..gw as i32 {
                let col = ci - 1;
                let x = (col as f32 + (row % 2) as f32 * 0.5) * spacing;
                let (nx, ny) = (x / w, y / h);
                let hh = height(nx, ny);
                let tint = ((nx * 6.1 - ny * 4.3 + clock * 0.2).sin() + 1.0) / 2.0;
                let vignette = 1.0 - (((nx - 0.5).hypot(ny - 0.5)) * 0.5).min(0.55);
                let alpha = ((0.5 + hh * 0.45) * vignette).clamp(0.1, 1.0);
                let radius = ((1.8 + hh * 1.6) * scale).max(0.5);
                let i = ((ri as u32 * gw + ci as u32) * 4) as usize;
                data[i] = x;
                data[i + 1] = y - hh * lift;
                data[i + 2] = radius;
                data[i + 3] = if tint + hh * 0.25 > 0.5 {
                    alpha
                } else {
                    -alpha
                };
            }
        }
        let tex = self.dots.as_ref().expect("dots");
        unsafe {
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            r.cx.Map(&tex.tex, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m))?;
            for row in 0..gh as usize {
                let src = &data[row * gw as usize * 4..(row + 1) * gw as usize * 4];
                std::ptr::copy_nonoverlapping(
                    src.as_ptr().cast::<u8>(),
                    m.pData.cast::<u8>().add(row * m.RowPitch as usize),
                    src.len() * 4,
                );
            }
            r.cx.Unmap(&tex.tex, 0);
        }
        u.grid = [gw as f32, gh as f32];
        u.spacing = spacing;
        u.dot_scale = self.spec.res.0 as f32 / (self.spec.rect.2 / self.spec.scale).max(1.0);
        Ok(())
    }
}

static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// `kickEnvelope` from lyricKit.ts.
fn kick_envelope(since: f32, strength: f32) -> f32 {
    if since < 0.0 {
        0.0
    } else if since < 0.05 {
        strength * (since / 0.05 * std::f32::consts::FRAC_PI_2).sin()
    } else {
        strength * (1.0 - (since - 0.05) / 0.45).max(0.0).powi(3)
    }
}

pub(super) const OFFSCREEN_KICK_STRENGTH: f32 = 0.9;

pub(super) fn living_cover_scale(kick: Option<(f32, f32)>) -> f32 {
    1.0 + 0.012 * kick.map_or(0.0, |(age, strength)| kick_envelope(age, strength))
}

#[cfg(test)]
#[test]
fn living_cover_pulse_returns_to_rest() {
    assert_eq!(living_cover_scale(Some((0.0, 1.0))), 1.0);
    assert_eq!(living_cover_scale(Some((0.05, 1.0))), 1.012);
    assert!(living_cover_scale(Some((0.1, 1.0))) < 1.012);
    assert_eq!(living_cover_scale(Some((0.5, 1.0))), 1.0);
    assert_eq!(living_cover_scale(None), 1.0);
}

fn rtv_of(dev: &ID3D11Device, sc: &IDXGISwapChain1) -> Result<ID3D11RenderTargetView> {
    unsafe {
        let back: ID3D11Texture2D = sc.GetBuffer(0)?;
        let mut rtv = None;
        dev.CreateRenderTargetView(&back, None, Some(&mut rtv))?;
        Ok(rtv.expect("rtv"))
    }
}

/// ASCII: the cover on the left half, a blurred copy on the right (the
/// page's `sheet`), plus its levels and aspect.
fn ascii_sheet(
    dev: &ID3D11Device,
    ctx: &ID2D1DeviceContext5,
    wic: &IWICImagingFactory,
    bytes: &[u8],
) -> Result<(Tex, [f32; 2], f32)> {
    let (_, _, cover) = decode(wic, bytes, 512, true)?;
    let (iw, ih, _) = decode(wic, bytes, 64, false)?;
    let (_, _, small) = decode(wic, bytes, 32, true)?;
    let lv = levels(&small);
    let sheet = texture(dev, 1024, 512, &[], true)?;
    unsafe {
        let target = d2d_target(ctx, &sheet)?;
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
        let img = ctx.CreateBitmap(
            D2D_SIZE_U {
                width: 512,
                height: 512,
            },
            Some(cover.as_ptr().cast()),
            512 * 4,
            &props,
        )?;
        // blur(40px) saturate(1.2), drawn at (432, −80) 672 × 672, right half only.
        let blur = ctx.CreateEffect(&CLSID_D2D1GaussianBlur)?;
        blur.SetInput(0, &img, true);
        blur.SetValue(
            D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
            D2D1_PROPERTY_TYPE_FLOAT,
            &(40.0f32 * 512.0 / 672.0).to_le_bytes(),
        )?;
        blur.SetValue(
            D2D1_GAUSSIANBLUR_PROP_BORDER_MODE.0 as u32,
            D2D1_PROPERTY_TYPE_ENUM,
            &(D2D1_BORDER_MODE_HARD.0 as u32).to_le_bytes(),
        )?;
        let sat = ctx.CreateEffect(&CLSID_D2D1Saturation)?;
        sat.SetInput(0, &blur.GetOutput()?, true);
        sat.SetValue(
            D2D1_SATURATION_PROP_SATURATION.0 as u32,
            D2D1_PROPERTY_TYPE_FLOAT,
            &1.2f32.to_le_bytes(),
        )?;
        let soft: ID2D1Image = sat.GetOutput()?;
        ctx.SetTarget(&target);
        ctx.SetDpi(96.0, 96.0);
        ctx.BeginDraw();
        ctx.Clear(Some(&D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        }));
        ctx.DrawBitmap(
            &img,
            Some(&D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: 512.0,
                bottom: 512.0,
            }),
            1.0,
            D2D1_INTERPOLATION_MODE_LINEAR,
            None,
            None,
        );
        ctx.PushAxisAlignedClip(
            &D2D_RECT_F {
                left: 512.0,
                top: 0.0,
                right: 1024.0,
                bottom: 512.0,
            },
            D2D1_ANTIALIAS_MODE_ALIASED,
        );
        let k = 672.0 / 512.0;
        ctx.SetTransform(&Matrix3x2 {
            M11: k,
            M12: 0.0,
            M21: 0.0,
            M22: k,
            M31: 432.0,
            M32: -80.0,
        });
        ctx.DrawImage(
            &soft,
            None,
            None,
            D2D1_INTERPOLATION_MODE_LINEAR,
            D2D1_COMPOSITE_MODE_SOURCE_OVER,
        );
        ctx.SetTransform(&Matrix3x2::identity());
        ctx.PopAxisAlignedClip();
        ctx.EndDraw(None, None)?;
        ctx.SetTarget(None);
    }
    Ok((sheet, lv, iw as f32 / ih.max(1) as f32))
}

/// ASCII: the marks in one row, white on clear (the page's `atlas`), at
/// `dpr` device px per CSS px. Returns the texture and one cell's size.
fn atlas(dev: &ID3D11Device, ctx: &ID2D1DeviceContext5, dpr: f32) -> Result<(Tex, [f32; 2])> {
    let px = 11.0 * dpr;
    unsafe {
        let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let family = mono_family(&dw);
        let format = dw.CreateTextFormat(
            &family,
            None,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            px,
            w!("en-us"),
        )?;
        format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let m: Vec<u16> = "M".encode_utf16().collect();
        let layout = dw.CreateTextLayout(&m, &format, 1000.0, 1000.0)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut metrics)?;
        let cw = metrics.widthIncludingTrailingWhitespace.ceil().max(1.0);
        let ch = (px * 1.18).ceil();
        let n = RAMP.chars().count() as u32;
        let tex = texture(dev, cw as u32 * n, ch as u32, &[], true)?;
        let target = d2d_target(ctx, &tex)?;
        ctx.SetTarget(&target);
        ctx.SetDpi(96.0, 96.0);
        let old_aa = ctx.GetTextAntialiasMode();
        ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        ctx.BeginDraw();
        ctx.Clear(Some(&D2D1_COLOR_F::default()));
        let white = ctx.CreateSolidColorBrush(
            &D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 1.0,
            },
            None,
        )?;
        let rt: ID2D1RenderTarget = ctx.cast()?;
        for (i, c) in RAMP.chars().enumerate() {
            let s: Vec<u16> = c.to_string().encode_utf16().collect();
            let x = i as f32 * cw;
            let dy = px * 0.05;
            rt.DrawText(
                &s,
                &format,
                &D2D_RECT_F {
                    left: x,
                    top: dy,
                    right: x + cw,
                    bottom: ch + dy,
                },
                &white,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        ctx.EndDraw(None, None)?;
        ctx.SetTarget(None);
        ctx.SetTextAntialiasMode(old_aa);
        Ok((tex, [cw, ch]))
    }
}

/// "Cascadia Mono", else Consolas (the page's font list).
fn mono_family(dw: &IDWriteFactory) -> HSTRING {
    unsafe {
        let mut coll = None;
        if dw.GetSystemFontCollection(&mut coll, false).is_ok()
            && let Some(coll) = coll
        {
            for name in [w!("Cascadia Mono"), w!("Consolas")] {
                let mut index = 0u32;
                let mut exists = windows::core::BOOL(0);
                if coll.FindFamilyName(name, &mut index, &mut exists).is_ok() && exists.as_bool() {
                    return HSTRING::from_wide(name.as_wide());
                }
            }
        }
        HSTRING::from("Consolas")
    }
}

/// Draws a finished offscreen frame (`tex`) into the current D2D target at
/// `rect` (device px), stretched.
pub(crate) fn draw_into(
    ctx: &ID2D1DeviceContext5,
    tex: &Tex,
    rect: (f32, f32, f32, f32),
) -> Result<()> {
    unsafe {
        let surface: IDXGISurface = tex.tex.cast()?;
        let bmp = ctx.CreateBitmapFromDxgiSurface(
            &surface,
            Some(&D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
                colorContext: ManuallyDrop::new(None),
            }),
        )?;
        let (x, y, w, h) = rect;
        ctx.DrawBitmap(
            &bmp,
            Some(&D2D_RECT_F {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            }),
            1.0,
            D2D1_INTERPOLATION_MODE_LINEAR,
            None,
            None,
        );
        let _ = Vector2::default();
        Ok(())
    }
}

/// HSL helpers for `lyric_colors` (lyricKit.ts).
fn to_hsl([r, g, b]: [f32; 3]) -> [f32; 3] {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    if max == min {
        return [0.0, 0.0, l];
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h * 60.0, s, l]
}

fn from_hsl([h, s, l]: [f32; 3]) -> [f32; 3] {
    let k = |n: f32| (n + h / 30.0) % 12.0;
    let a = s * l.min(1.0 - l);
    let f = |n: f32| l - a * (-1.0f32).max((k(n) - 3.0).min(9.0 - k(n)).min(1.0));
    // The page rounds to whole 0..255 values.
    [
        (f(0.0) * 255.0).round() / 255.0,
        (f(8.0) * 255.0).round() / 255.0,
        (f(4.0) * 255.0).round() / 255.0,
    ]
}

/// `lift(hex, minS, [lo, hi])`: at least `min_s` saturation, lightness held.
fn lift(c: [u8; 3], min_s: f32, lo: f32, hi: f32) -> [f32; 3] {
    let [h, s, l] = to_hsl(c.map(|v| v as f32 / 255.0));
    from_hsl([h, s.max(min_s), hi.min(lo.max(l))])
}

/// Toward white by `k` (0..1).
fn whiter(c: [f32; 3], k: f32) -> [f32; 3] {
    c.map(|v| v + (1.0 - v) * k)
}

/// The colours a look wants from the palette (`c1`, `c2`, `c3`).
pub(crate) fn colors_for(look: Look, p: [[u8; 3]; 3]) -> [[f32; 3]; 2] {
    let f = |c: [u8; 3]| c.map(|v| v as f32 / 255.0);
    match look {
        Look::Silk => {
            // light: mix(c1, #ebebf0, .35) × .85; shade: c2 × .22
            let a = f(p[0]);
            let light = [0.92, 0.92, 0.94];
            let l = [0, 1, 2].map(|i| (a[i] + (light[i] - a[i]) * 0.35) * 0.85);
            [l, f(p[1]).map(|v| v * 0.22)]
        }
        // the lively colour lifted 45 % toward white
        Look::Aurora => [whiter(lift(p[0], 0.55, 0.55, 0.66), 0.45), [0.0; 3]],
        // the page's main and second colours, a touch toward white
        Look::Caustics => [
            whiter(lift(p[0], 0.55, 0.55, 0.66), 0.1),
            whiter(lift(p[1], 0.5, 0.6, 0.74), 0.2),
        ],
        Look::Living => [
            whiter(lift(p[0], 0.55, 0.55, 0.66), 0.2),
            whiter(lift(p[1], 0.5, 0.6, 0.74), 0.3),
        ],
        // a quarter of the way to white
        Look::Dots => [whiter(f(p[0]), 0.25), whiter(f(p[1]), 0.25)],
        _ => [[1.0; 3], [1.0; 3]],
    }
}

/// True when a screen point is over the desktop itself (or the wallpaper
/// window): the pointer wipes the cover looks only there.
pub(crate) fn over_desktop(x: i32, y: i32, ours: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        GA_ROOT, GetAncestor, GetClassNameW, WindowFromPoint,
    };
    unsafe {
        let hwnd = WindowFromPoint(POINT { x, y });
        if hwnd.is_invalid() {
            return false;
        }
        if hwnd == ours {
            return true;
        }
        let root = GetAncestor(hwnd, GA_ROOT);
        if root == ours {
            return true;
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(root, &mut class).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..n]);
        matches!(class.as_str(), "Progman" | "WorkerW")
    }
}
