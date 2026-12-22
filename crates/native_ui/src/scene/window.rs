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
