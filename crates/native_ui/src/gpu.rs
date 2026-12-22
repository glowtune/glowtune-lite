//! The pieces every native window shares: the GPU device, a swap chain for a
//! DirectComposition visual, and a click-through, never-focused topmost window.

use std::mem::ManuallyDrop;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PCWSTR, Result, w};

/// D3D11 (hardware, else WARP) + a Direct2D context on it.
pub(crate) struct Gpu {
    pub d3d: ID3D11Device,
    pub factory: ID2D1Factory1,
    pub ctx: ID2D1DeviceContext5,
}

impl Gpu {
    pub fn new() -> Result<Self> {
        Self::on(D3D_DRIVER_TYPE_HARDWARE)
    }

    /// Drawn by the processor: for the odd small picture, where a graphics
    /// device would leave the driver's memory behind.
    pub fn software() -> Result<Self> {
        Self::on(D3D_DRIVER_TYPE_WARP)
    }

    fn on(driver: D3D_DRIVER_TYPE) -> Result<Self> {
        unsafe {
            let mut d3d = None;
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
            let levels = [
                D3D_FEATURE_LEVEL_11_1,
                D3D_FEATURE_LEVEL_11_0,
                D3D_FEATURE_LEVEL_10_1,
                D3D_FEATURE_LEVEL_10_0,
            ];
            let hw = D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                flags,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut d3d),
                None,
                None,
            );
            if hw.is_err() {
                // No usable GPU (remote desktop, broken driver): software.
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    HMODULE::default(),
                    flags,
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&mut d3d),
                    None,
                    None,
                )?;
            }
            let d3d = d3d.expect("device");
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dev = factory.CreateDevice(&d3d.cast::<IDXGIDevice>()?)?;
            let ctx: ID2D1DeviceContext5 = dev
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?
                .cast()?;
            // Transparent WebView2 windows draw text with grayscale AA too.
            ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            Ok(Self { d3d, factory, ctx })
        }
    }
}

/// A premultiplied BGRA bitmap at `scale` (target, or CPU-readable copy).
pub(crate) fn target_props(scale: f32, cpu: bool) -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0 * scale,
        dpiY: 96.0 * scale,
        bitmapOptions: if cpu {
            D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW
        } else {
            D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW
        },
        colorContext: ManuallyDrop::new(None),
    }
}

/// Swap chain for a DirectComposition visual.
pub(crate) fn swapchain(d3d: &ID3D11Device, w: u32, h: u32) -> Result<IDXGISwapChain1> {
    unsafe {
        let dxgi: IDXGIDevice = d3d.cast()?;
        let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: w,
            Height: h,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: 0,
        };
        factory.CreateSwapChainForComposition(d3d, &desc, None)
    }
}

/// D2D target over the swap chain's back buffer.
pub(crate) fn back_buffer(
    ctx: &ID2D1DeviceContext5,
    sc: &IDXGISwapChain1,
    scale: f32,
) -> Result<ID2D1Bitmap1> {
    unsafe {
        let surface: IDXGISurface = sc.GetBuffer(0)?;
        ctx.CreateBitmapFromDxgiSurface(&surface, Some(&target_props(scale, false)))
    }
}

/// Reads a target bitmap back as RGBA over an opaque background (the
/// background is already drawn in; alpha is forced to 255).
pub(crate) fn read_rgba(
    ctx: &ID2D1DeviceContext5,
    target: &ID2D1Bitmap1,
    w: u32,
    h: u32,
    scale: f32,
) -> Result<Vec<u8>> {
    unsafe {
        let size = D2D_SIZE_U {
            width: w,
            height: h,
        };
        let cpu = ctx.CreateBitmap(size, None, 0, &target_props(scale, true))?;
        cpu.CopyFromBitmap(None, target, None)?;
        let m = cpu.Map(D2D1_MAP_OPTIONS_READ)?;
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let row =
                std::slice::from_raw_parts(m.bits.add((y * m.pitch) as usize), (w * 4) as usize);
            for px in row.chunks_exact(4) {
                out.extend_from_slice(&[px[2], px[1], px[0], 255]);
            }
        }
        cpu.Unmap()?;
        Ok(out)
    }
}

/// A window DirectComposition draws into. Dropping it destroys the window.
pub(crate) struct Surface {
    pub hwnd: HWND,
    pub dcomp: IDCompositionDevice,
    _target: IDCompositionTarget,
    pub visual: IDCompositionVisual,
    /// The swap chain and the scale it was made for.
    pub swapchain: Option<(IDXGISwapChain1, f32, (u32, u32))>,
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

impl Surface {
    /// Drops the pictures (the window and device stay).
    pub fn clear(&mut self) {
        self.swapchain = None;
        unsafe {
            let _ = self.visual.SetContent(None);
            let _ = self.dcomp.Commit();
        }
    }

    /// A swap chain of `w` × `h` device pixels at `scale`, remade on change.
    pub fn swapchain_for(
        &mut self,
        d3d: &ID3D11Device,
        w: u32,
        h: u32,
        scale: f32,
    ) -> Result<IDXGISwapChain1> {
        let fits = self
            .swapchain
            .as_ref()
            .is_some_and(|(_, s, size)| *s == scale && *size == (w, h));
        if !fits {
            let sc = swapchain(d3d, w, h)?;
            unsafe {
                self.visual.SetContent(&sc)?;
                self.dcomp.Commit()?;
            }
            self.swapchain = Some((sc, scale, (w, h)));
        }
        Ok(self.swapchain.as_ref().expect("swapchain").0.clone())
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // Never take focus, never be clicked.
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// A click-through, never-focused, topmost tool window with no redirection
/// bitmap (DirectComposition draws it), like the edge glow's windows.
/// `class` must be a static wide string (`w!("...")`).
pub(crate) fn make_window(d3d: &ID3D11Device, class: PCWSTR) -> Result<Surface> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        };
        // Fails harmlessly when an earlier thread registered it.
        RegisterClassExW(&wc);
        let ex = WS_EX_NOREDIRECTIONBITMAP
            | WS_EX_TOPMOST
            | WS_EX_TOOLWINDOW
            | WS_EX_NOACTIVATE
            | WS_EX_TRANSPARENT
            | WS_EX_LAYERED;
        let hwnd = CreateWindowExW(
            ex,
            class,
            w!("Glowtune"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let dxgi: IDXGIDevice = d3d.cast()?;
        let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
        let target = dcomp.CreateTargetForHwnd(hwnd, true)?;
        let visual = dcomp.CreateVisual()?;
        target.SetRoot(&visual)?;
        dcomp.Commit()?;
        Ok(Surface {
            hwnd,
            dcomp,
            _target: target,
            visual,
            swapchain: None,
        })
    }
}

/// Shows a hidden window without activating it and keeps it on top.
pub(crate) fn show_topmost(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        );
    }
}

/// Windows "Show animations" off → the pages' prefers-reduced-motion.
pub(crate) fn reduce_motion() -> bool {
    let mut on = windows::core::BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut on as *mut windows::core::BOOL as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    !on.as_bool()
}
