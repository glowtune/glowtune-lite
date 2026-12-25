//! The scene's own window: a real app window (taskbar, Alt+Tab) that lives
//! at the bottom of the window stack like a wallpaper, and comes to the
//! front while it's the active window (same as the web scene in stage.rs).

use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PCWSTR, Result, w};

/// The scene window, while it exists (one at a time).
static HWND_NOW: AtomicIsize = AtomicIsize::new(0);

pub(crate) struct SceneWindow {
    pub hwnd: HWND,
    pub primary: bool,
    pub dcomp: IDCompositionDevice,
    _target: IDCompositionTarget,
    pub root: IDCompositionVisual,
}

impl Drop for SceneWindow {
    fn drop(&mut self) {
        if self.primary {
            HWND_NOW.store(0, Ordering::Relaxed);
        }
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn active(hwnd: HWND) -> bool {
    unsafe { GetForegroundWindow() == hwnd }
}

/// Put inside the desktop's wallpaper layer ("As your wallpaper"): the
/// layer decides the order there, so the window doesn't push itself down.
fn in_wallpaper_layer(hwnd: HWND) -> bool {
    unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_CHILD.0 != 0 }
}

/// Back behind every other window (the wallpaper spot).
pub(crate) fn to_bottom(hwnd: HWND) {
    if in_wallpaper_layer(hwnd) {
        return;
    }
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_BOTTOM),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        );
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            // Not the active window: any z-order change keeps it at the bottom.
            WM_WINDOWPOSCHANGING => {
                let pos = &mut *(lp.0 as *mut WINDOWPOS);
                if !active(hwnd) && !in_wallpaper_layer(hwnd) {
                    pos.hwndInsertAfter = HWND_BOTTOM;
                    pos.flags &= !SWP_NOZORDER;
                }
                LRESULT(0)
            }
            WM_ACTIVATE => {
                if (wp.0 & 0xffff) as u32 == WA_INACTIVE {
                    to_bottom(hwnd);
                } else {
                    // Picked (Alt+Tab, taskbar, a click): in front like an app.
                    let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                // DirectComposition draws; just validate.
                let mut ps = PAINTSTRUCT::default();
                BeginPaint(hwnd, &mut ps);
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_CLOSE => {
                // Alt+F4 / the taskbar: the app decides (it turns the scene off).
                if current() == Some(hwnd.0 as isize) {
                    super::action(crate::SceneAction::Close);
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// The app's icon (first icon resource of the exe), if it has one.
fn app_icon() -> Option<HICON> {
    unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        for id in [1u16, 32512] {
            if let Ok(h) = LoadIconW(Some(instance.into()), PCWSTR(id as usize as *const u16)) {
                return Some(h);
            }
        }
        None
    }
}

pub(crate) fn make(d3d: &ID3D11Device, primary: bool) -> Result<SceneWindow> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = w!("GlowtuneNativeScene");
        let icon = app_icon().unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: class,
            hIcon: icon,
            hIconSm: icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let dxgi: IDXGIDevice = d3d.cast()?;
        let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
        let root = dcomp.CreateVisual()?;
        let style = if primary {
            WS_EX_APPWINDOW
        } else {
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE
        };
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | style,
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
        let target = (|| -> Result<IDCompositionTarget> {
            let target = dcomp.CreateTargetForHwnd(hwnd, false)?;
            target.SetRoot(&root)?;
            dcomp.Commit()?;
            Ok(target)
        })();
        let target = match target {
            Ok(target) => target,
            Err(error) => {
                let _ = DestroyWindow(hwnd);
                return Err(error);
            }
        };
        if primary {
            HWND_NOW.store(hwnd.0 as isize, Ordering::Relaxed);
        }
        Ok(SceneWindow {
            hwnd,
            primary,
            dcomp,
            _target: target,
            root,
        })
    }
}

/// Puts the window on its screen area and shows it at the bottom, not active.
pub(crate) fn place(hwnd: HWND, x: i32, y: i32, w: u32, h: u32) {
    if in_wallpaper_layer(hwnd) {
        // Inside the wallpaper layer: same spot, in the layer's own coordinates.
        unsafe {
            let mut corner = [windows::Win32::Foundation::POINT { x, y }];
            if let Ok(parent) = GetParent(hwnd) {
                windows::Win32::Graphics::Gdi::MapWindowPoints(None, Some(parent), &mut corner);
            }
            let _ = SetWindowPos(
                hwnd,
                None,
                corner[0].x,
                corner[0].y,
                w as i32,
                h as i32,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
            );
        }
        return;
    }
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_BOTTOM),
            x,
            y,
            w as i32,
            h as i32,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

pub(crate) fn hide(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

/// The scene window's handle while it exists.
pub(crate) fn current() -> Option<isize> {
    match HWND_NOW.load(Ordering::Relaxed) {
        0 => None,
        h => Some(h),
    }
}

/// Windows itself decides whether a window inside another is blended, so this
/// is checked on real windows: the scene window inside a red one of our own,
/// read back with `PrintWindow` (our window only, never the screen).
///
/// Ignored: it opens windows, and the test exe needs `lite/app.manifest` next
/// to it (`<exe name>.manifest`), as the app has.
#[cfg(test)]
mod see_through_tests {
    use std::time::{Duration, Instant};

    use windows::Win32::Graphics::Gdi::*;

    use super::*;
    use crate::color::Rgba;
    use crate::wallpaper_layer::see_through;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn PrintWindow(hwnd: HWND, hdc: HDC, flags: u32) -> windows::core::BOOL;
    }

    extern "system" fn plain(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }

    fn pump() {
        let until = Instant::now() + Duration::from_millis(350);
        while Instant::now() < until {
            unsafe {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The colour in the middle of the red window, child and all.
    fn seen(parent: HWND) -> [u8; 3] {
        unsafe {
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, 200, 200);
            let old = SelectObject(dc, bitmap.into());
            // 2 = PW_RENDERFULLCONTENT
            assert!(PrintWindow(parent, dc, 2).as_bool());
            let c = GetPixel(dc, 100, 100).0;
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            ReleaseDC(None, screen);
            [c as u8, (c >> 8) as u8, (c >> 16) as u8]
        }
    }

    #[test]
    #[ignore = "opens windows of its own and needs a manifest next to the test exe"]
    fn a_scene_window_shows_what_is_behind_it() {
        unsafe {
            let painter = crate::scene::Painter::new().expect("painter");
            let instance = GetModuleHandleW(None).unwrap();
            let class = w!("GlowtuneSeeThroughTest");
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(plain),
                hInstance: instance.into(),
                lpszClassName: class,
                hbrBackground: CreateSolidBrush(COLORREF(0x0000_00ff)),
                ..Default::default()
            };
            RegisterClassExW(&wc);
            let parent = CreateWindowExW(
                // As the desktop (Progman) on Windows 11 24H2.
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
                class,
                w!("see-through test"),
                WS_POPUP | WS_CLIPCHILDREN,
                40,
                40,
                200,
                200,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .unwrap();
            // Behind every other window, so it is out of the way.
            let _ = SetWindowPos(
                parent,
                Some(HWND_BOTTOM),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            // Windows' wallpaper (a red WorkerW) with a wallpaper app's
            // own window inside it (blue), as Wallpaper Engine sits.
            let worker = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                class,
                w!("wallpaper"),
                WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
                0,
                0,
                200,
                200,
                Some(parent),
                None,
                Some(instance.into()),
                None,
            )
            .unwrap();
            pump();
            println!("the wallpaper alone: {:?}", seen(parent));
            let app = make(&painter.gpu.d3d, false).expect("app window");
            SetWindowLongPtrW(app.hwnd, GWL_STYLE, (WS_CHILD | WS_CLIPSIBLINGS).0 as isize);
            SetParent(app.hwnd, Some(worker)).expect("parent");
            see_through(app.hwnd);
            let _ = SetWindowPos(
                app.hwnd,
                Some(HWND_TOP),
                0,
                0,
                200,
                200,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let blue = crate::scene::wall::solid(
                &app.dcomp,
                &painter.gpu.ctx,
                Rgba::rgb([0, 0, 255]),
                200,
                200,
            )
            .expect("colour");
            app.root
                .AddVisual(&blue, true, None::<&IDCompositionVisual>)
                .unwrap();
            app.dcomp.Commit().unwrap();
            pump();
            println!("with the wallpaper app: {:?}", seen(parent));

            // As the wallpaper layer takes it: a child of another window, made
            // see-through before it is shown, then opaque and empty in turns.
            // (Layered only once it goes empty, it showed black instead.)
            let w = make(&painter.gpu.d3d, false).expect("scene window");
            SetWindowLongPtrW(w.hwnd, GWL_STYLE, WS_CHILD.0 as isize);
            SetParent(w.hwnd, Some(parent)).expect("parent");
            see_through(w.hwnd);
            let _ = SetWindowPos(
                w.hwnd,
                Some(HWND_TOP),
                0,
                0,
                200,
                200,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let green = Rgba::rgb([0, 255, 0]);
            let mut got = Vec::new();
            for colour in [green, green.with_alpha(0.0)].repeat(3) {
                let v = crate::scene::wall::solid(&w.dcomp, &painter.gpu.ctx, colour, 200, 200)
                    .expect("colour");
                w.root.RemoveAllVisuals().unwrap();
                w.root
                    .AddVisual(&v, true, None::<&IDCompositionVisual>)
                    .unwrap();
                w.dcomp.Commit().unwrap();
                pump();
                got.push(seen(parent));
            }
            drop(w);
            println!("opaque and empty in turns: {got:?}");
            let _ = DestroyWindow(parent);
            let want = [[0, 255, 0], [0, 0, 255]].repeat(3);
            assert_eq!(got, want);
        }
    }
}
