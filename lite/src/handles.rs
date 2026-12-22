//! The clock and the album art card in the Move lyrics editor: a box over each
//! that can be dragged anywhere on its screen. Dropping it saves the place on
//! that screen; a double click puts the thing back where it usually is.

use std::cell::RefCell;
use std::sync::Arc;

use native_ui::SceneBox;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use crate::Lite;
use crate::lyrics_move::{self, client, fill, label, px, window_box};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Thing {
    Clock,
    Card,
}

impl Thing {
    /// The setting holding its place.
    fn key(self) -> &'static str {
        match self {
            Self::Clock => "clockAt",
            Self::Card => "cardAt",
        }
    }

    fn words(self) -> &'static str {
        match self {
            Self::Clock => "Clock · drag",
            Self::Card => "Album art · drag",
        }
    }
}

/// Where a box should be: desktop px.
#[derive(Debug, Clone, PartialEq)]
struct Wanted {
    thing: Thing,
    rect: [i32; 4],
    /// The screen it lives on, and that screen's settings.
    screen: SceneBox,
    id: String,
}

#[derive(Clone)]
struct Handle {
    hwnd: isize,
    at: Wanted,
    /// Where a drag started.
    start: Option<[i32; 4]>,
}

struct Editing {
    lite: Arc<Lite>,
    frame: isize,
    handles: Vec<Handle>,
}

thread_local! {
    static EDITING: RefCell<Option<Editing>> = const { RefCell::new(None) };
}

fn handle_window(address: isize) -> HWND {
    HWND(address as *mut _)
}

/// A thing's box on the desktop, from the part of its screen it is seen in.
fn on_desktop(screen: SceneBox, [x, y, w, h]: [f32; 4]) -> [i32; 4] {
    [
        screen.x + x.round() as i32,
        screen.y + y.round() as i32,
        (w.round() as i32).max(1),
        (h.round() as i32).max(1),
    ]
}

/// A box pushed back onto its screen.
fn kept_on(screen: SceneBox, [x, y, w, h]: [i32; 4]) -> [i32; 4] {
    let right = screen.x + screen.width as i32 - w;
    let bottom = screen.y + screen.height as i32 - h;
    [
        x.min(right).max(screen.x),
        y.min(bottom).max(screen.y),
        w,
        h,
    ]
}

/// The boxes the screen being edited should have now.
fn wanted(lite: &Lite) -> Vec<Wanted> {
    let target = lyrics_move::target();
    let Some(display) =
        crate::show::display_profiles(&lite.app)
            .into_iter()
            .find(|d| match &target {
                Some(id) => &d.id == id,
                None => d.primary,
            })
    else {
        return Vec::new();
    };
    let settings = lite.settings();
    if !settings.wallpaper_enabled(&display.id, display.primary) {
        return Vec::new();
    }
    let wall = settings.wall_settings(&display.id);
    let screen = display.scene_box();
    let clock = crate::time::clock_style(&wall.wall_clock).map(|style| {
        let area = native_ui::clock_area(screen, style, wall.clock_at);
        (Thing::Clock, area)
    });
    let card = crate::show::art_look(&wall.art_card).map(|look| {
        let spot = crate::show::card_spot(&wall.card_place);
        let area = native_ui::card_area(screen, look, spot, wall.card_at);
        (Thing::Card, area)
    });
    [clock, card]
        .into_iter()
        .flatten()
        .map(|(thing, area)| Wanted {
            thing,
            rect: on_desktop(screen, area),
            screen,
            id: display.id.clone(),
        })
        .collect()
}

/// Makes the boxes match what is on the edited screen. Cheap when nothing
/// changed; called while the editor is open.
pub(crate) fn sync(frame: HWND, lite: &Arc<Lite>) {
    let next = wanted(lite);
    let mut old = EDITING.with_borrow_mut(|editing| {
        editing
            .take()
            .map(|editing| editing.handles)
            .unwrap_or_default()
    });
    // No borrow is held over these calls: they send messages back to us.
    let mut handles = Vec::new();
    let mut fresh = Vec::new();
    for at in next {
        match old.iter().position(|h| h.at.thing == at.thing) {
            Some(i) => {
                let mut handle = old.remove(i);
                if handle.at != at {
                    handle.at = at;
                    fresh.push(handle.clone());
                }
                handles.push(handle);
            }
            None => match create(frame, &at) {
                Ok(hwnd) => {
                    let handle = Handle {
                        hwnd: hwnd.0 as isize,
                        at,
                        start: None,
                    };
                    fresh.push(handle.clone());
                    handles.push(handle);
                }
                Err(error) => tracing::warn!("drag box: {error}"),
            },
        }
    }
    EDITING.with_borrow_mut(|editing| {
        *editing = Some(Editing {
            lite: lite.clone(),
            frame: frame.0 as isize,
            handles,
        });
    });
    for handle in old {
        let _ = unsafe { DestroyWindow(handle_window(handle.hwnd)) };
    }
    for handle in fresh {
        place(&handle);
    }
}

pub(crate) fn close() {
    let Some(editing) = EDITING.with_borrow_mut(Option::take) else {
        return;
    };
    for handle in editing.handles {
        let _ = unsafe { DestroyWindow(handle_window(handle.hwnd)) };
    }
}

fn create(frame: HWND, at: &Wanted) -> windows::core::Result<HWND> {
    let class = w!("GlowtuneLiteItemMove");
    let [x, y, width, height] = at.rect;
    unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_SIZEALL)?,
            lpszClassName: class,
            ..Default::default()
        });
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            class,
            w!("Move"),
            WS_POPUP,
            x,
            y,
            width,
            height,
            // Owned: always above the lyrics box, which may cover the screen.
            Some(frame),
            None,
            Some(instance),
            None,
        )
    }
}

/// Moves a box to where it belongs, draws it and shows it.
fn place(handle: &Handle) {
    let hwnd = handle_window(handle.hwnd);
    let [x, y, width, height] = handle.at.rect;
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            None,
            x,
            y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
    if let Err(error) = paint(hwnd, handle.at.thing) {
        tracing::warn!("drag box: {error}");
    }
    let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
}

/// A see-through box with a light edge and its name, in the lyrics box's look.
fn paint(hwnd: HWND, thing: Thing) -> windows::core::Result<()> {
    let r = client(hwnd);
    if r.right <= 0 || r.bottom <= 0 {
        return Ok(());
    }
    // A nonzero tint keeps the whole box available for the mouse.
    const TINT: u32 = 0xfafafa;
    unsafe {
        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            return Err(windows::core::Error::from_thread());
        }
        let result = (|| {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: r.right,
                    biHeight: -r.bottom,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(hdc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let old = SelectObject(hdc, HGDIOBJ(bitmap.0));
            fill(hdc, r, TINT, false);
            fill(hdc, r, 0xecdaff, true);
            let chip = px(hwnd, 128).min(r.right);
            let chip = RECT {
                left: (r.right - chip) / 2,
                top: 0,
                right: (r.right + chip) / 2,
                bottom: px(hwnd, 24).min(r.bottom),
            };
            fill(hdc, chip, 0x2c1f21, false);
            SetBkMode(hdc, TRANSPARENT);
            SetTextColor(hdc, COLORREF(0xddd4ea));
            label(
                hdc,
                &mut thing.words().encode_utf16().collect::<Vec<_>>(),
                chip,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER,
                px(hwnd, 12),
                600,
            );
            let _ = GdiFlush();
            let pixels = std::slice::from_raw_parts_mut(
                bits.cast::<u32>(),
                r.right as usize * r.bottom as usize,
            );
            for pixel in pixels {
                *pixel = if *pixel & 0x00ffffff == TINT {
                    0x14141414
                } else {
                    *pixel | 0xff000000
                };
            }
            let size = SIZE {
                cx: r.right,
                cy: r.bottom,
            };
            let origin = POINT::default();
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let result = UpdateLayeredWindow(
                hwnd,
                None,
                None,
                Some(&size),
                Some(hdc),
                Some(&origin),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            SelectObject(hdc, old);
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
            result
        })();
        let _ = DeleteDC(hdc);
        result
    }
}

/// One box, copied out so no borrow is held while we act on it.
fn find(hwnd: HWND) -> Option<(Arc<Lite>, HWND, Handle)> {
    EDITING.with_borrow(|editing| {
        let editing = editing.as_ref()?;
        let handle = editing.handles.iter().find(|h| h.hwnd == hwnd.0 as isize)?;
        Some((
            editing.lite.clone(),
            handle_window(editing.frame),
            handle.clone(),
        ))
    })
}

fn set_start(hwnd: HWND, start: Option<[i32; 4]>) {
    EDITING.with_borrow_mut(|editing| {
        if let Some(handle) = editing
            .as_mut()
            .and_then(|e| e.handles.iter_mut().find(|h| h.hwnd == hwnd.0 as isize))
        {
            handle.start = start;
        }
    });
}

/// Saves a place for this screen (`None`: back to the usual one) and moves
/// the box to where the thing now is.
fn save(lite: &Arc<Lite>, frame: HWND, handle: &Handle, spot: Option<[u16; 2]>) {
    let mut patch = serde_json::Map::new();
    patch.insert(handle.at.thing.key().into(), serde_json::json!(spot));
    let patch = serde_json::Value::Object(patch);
    if let Err(error) = lite.change_settings_with_save(
        |settings| settings.apply_display_patch(&handle.at.id, &patch),
        true,
    ) {
        tracing::warn!("place not saved: {error}");
    }
    lite.wake();
    sync(frame, lite);
    // A drag that changed nothing still has to snap back.
    if let Some((.., now)) = find(handle_window(handle.hwnd)) {
        place(&now);
    }
}

/// Saves where a box was dropped.
fn dropped(hwnd: HWND) {
    let Some((lite, frame, handle)) = find(hwnd) else {
        return;
    };
    let Some(now) = window_box(hwnd) else {
        return;
    };
    set_start(hwnd, None);
    // A click, or a drag given up with Escape: nothing to save.
    if handle.start.is_none_or(|start| start == now) {
        return;
    }
    let screen = handle.at.screen;
    let [x, y, w, h] = kept_on(screen, now);
    let area = [
        (x - screen.x) as f32,
        (y - screen.y) as f32,
        w as f32,
        h as f32,
    ];
    save(
        &lite,
        frame,
        &handle,
        Some(native_ui::spot_of(screen, area)),
    );
}

/// An arrow key: a few pixels that way.
fn nudge(hwnd: HWND, dx: i32, dy: i32) {
    let Some([x, y, w, h]) = window_box(hwnd) else {
        return;
    };
    let step = px(hwnd, 8);
    set_start(hwnd, Some([x, y, w, h]));
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            None,
            x + dx * step,
            y + dy * step,
            0,
            0,
            SWP_NOZORDER | SWP_NOSIZE | SWP_NOACTIVATE,
        )
    };
    dropped(hwnd);
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => return LRESULT(HTCAPTION as isize),
        WM_SETCURSOR => {
            if let Ok(cursor) = unsafe { LoadCursorW(None, IDC_SIZEALL) } {
                unsafe { SetCursor(Some(cursor)) };
                return LRESULT(1);
            }
        }
        WM_ENTERSIZEMOVE => {
            set_start(hwnd, window_box(hwnd));
            crate::quick::set_moving(true);
        }
        // The box stays on its own screen.
        WM_MOVING => {
            if let Some((.., handle)) = find(hwnd) {
                let r = unsafe { &mut *(lp.0 as *mut RECT) };
                let [x, y, w, h] = kept_on(
                    handle.at.screen,
                    [r.left, r.top, r.right - r.left, r.bottom - r.top],
                );
                *r = RECT {
                    left: x,
                    top: y,
                    right: x + w,
                    bottom: y + h,
                };
                return LRESULT(1);
            }
        }
        WM_EXITSIZEMOVE => {
            crate::quick::set_moving(false);
            dropped(hwnd);
        }
        WM_NCLBUTTONDBLCLK => {
            if let Some((lite, frame, handle)) = find(hwnd) {
                save(&lite, frame, &handle, None);
            }
        }
        WM_KEYDOWN => {
            let frame = find(hwnd).map(|(_, frame, _)| frame);
            match (wp.0, frame) {
                // Enter and Escape close the editor, keeping what was placed.
                (0x0D | 0x1B, Some(frame)) => lyrics_move::finish(frame, true),
                (0x09, _) => crate::quick::focus(),
                (0x25, _) => nudge(hwnd, -1, 0),
                (0x26, _) => nudge(hwnd, 0, -1),
                (0x27, _) => nudge(hwnd, 1, 0),
                (0x28, _) => nudge(hwnd, 0, 1),
                _ => {}
            }
        }
        WM_CLOSE => {
            if let Some((_, frame, _)) = find(hwnd) {
                lyrics_move::finish(frame, false);
            }
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_sit_on_their_own_screen() {
        // A screen left of the main one.
        let screen = SceneBox {
            x: -1920,
            y: 0,
            width: 1920,
            height: 1080,
            scale: 1.0,
        };
        assert_eq!(
            on_desktop(screen, [10.4, 20.6, 300.0, 200.0]),
            [-1910, 21, 300, 200]
        );
        assert_eq!(
            kept_on(screen, [-2500, -40, 300, 200]),
            [-1920, 0, 300, 200]
        );
        assert_eq!(kept_on(screen, [50, 2000, 300, 200]), [-300, 880, 300, 200]);
    }
}
