//! The clock and the album art card in the Move lyrics editor: a box over each
//! that can be dragged anywhere on its screen, or pulled by a corner to make it
//! bigger or smaller (the mouse wheel and the + and - keys do too). The place
//! and size are saved for that screen; a double click puts both back.

use std::cell::RefCell;
use std::sync::Arc;

use native_ui::SceneBox;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use crate::Lite;
use crate::lyrics_move::{self, client, fill, label, px, window_box};
use crate::settings::Settings;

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

    /// The setting holding its size.
    fn size_key(self) -> &'static str {
        match self {
            Self::Clock => "clockSize",
            Self::Card => "cardSize",
        }
    }

    fn words(self) -> &'static str {
        match self {
            Self::Clock => "Clock · drag",
            Self::Card => "Album art · drag",
        }
    }
}

/// A corner of a box: (is it on the left, is it at the top).
type Corner = (bool, bool);

/// Where a box should be: desktop px.
#[derive(Debug, Clone, PartialEq)]
struct Wanted {
    thing: Thing,
    rect: [i32; 4],
    /// The screen it lives on, and that screen's settings.
    screen: SceneBox,
    id: String,
    /// How wide it is at its usual size, to read a size off a box.
    full: i32,
}

#[derive(Clone)]
struct Handle {
    hwnd: isize,
    at: Wanted,
    /// Where a drag started.
    start: Option<[i32; 4]>,
    /// The corner being pulled.
    pull: Option<Corner>,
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

/// The box after pulling a corner to `to`: the opposite corner stays, the
/// shape stays, and it stays on its screen and within the sizes allowed.
fn pulled(
    screen: SceneBox,
    [x, y, w, h]: [i32; 4],
    (left, top): Corner,
    to: (i32, i32),
    full: i32,
) -> [i32; 4] {
    let fixed = (if left { x + w } else { x }, if top { y + h } else { y });
    let room = (
        if left {
            fixed.0 - screen.x
        } else {
            screen.x + screen.width as i32 - fixed.0
        },
        if top {
            fixed.1 - screen.y
        } else {
            screen.y + screen.height as i32 - fixed.1
        },
    );
    let want = (
        if left { fixed.0 - to.0 } else { to.0 - fixed.0 },
        if top { fixed.1 - to.1 } else { to.1 - fixed.1 },
    );
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let (least, most) = bounds(screen, (w, h), full);
    let f = ((want.0 as f32 / w + want.1 as f32 / h) / 2.0)
        .min(most.min(room.0 as f32 / w).min(room.1 as f32 / h))
        .max(least);
    let (w, h) = ((w * f).round() as i32, (h * f).round() as i32);
    [
        if left { fixed.0 - w } else { fixed.0 },
        if top { fixed.1 - h } else { fixed.1 },
        w,
        h,
    ]
}

/// How many times a box of this shape may shrink or grow.
fn bounds(screen: SceneBox, (w, h): (f32, f32), full: i32) -> (f32, f32) {
    let per = |size: u16| full.max(1) as f32 * f32::from(size) / 100.0 / w;
    let least = per(*native_ui::SIZES.start());
    // The usual size is always allowed, as it is drawn, however wide it is.
    let most = per(*native_ui::SIZES.end())
        .min(screen.width as f32 * 0.9 / w)
        .min(screen.height as f32 * 0.9 / h)
        .max(per(native_ui::USUAL_SIZE));
    (least, most.max(least))
}

/// The box `step` bigger or smaller about its middle.
fn grown(screen: SceneBox, [x, y, w, h]: [i32; 4], step: f32, full: i32) -> [i32; 4] {
    let size = (w.max(1) as f32, h.max(1) as f32);
    let (least, most) = bounds(screen, size, full);
    // A wheel step is a step of the usual size, not of the size it has now.
    let f = (1.0 + step * full.max(1) as f32 / size.0)
        .min(most)
        .max(least);
    let (nw, nh) = ((size.0 * f).round() as i32, (size.1 * f).round() as i32);
    kept_on(screen, [x + (w - nw) / 2, y + (h - nh) / 2, nw, nh])
}

/// The size a screen really draws the clock or card at when asked for `size`.
pub(crate) fn drawn_size(screen: SceneBox, wall: &Settings, key: &str, size: u16) -> u16 {
    let width = |size| {
        if key == Thing::Clock.size_key() {
            let style = crate::time::clock_style(&wall.wall_clock)?;
            Some(native_ui::clock_area(screen, style, None, size)[2])
        } else {
            let look = crate::show::art_look(&wall.art_card)?;
            let spot = crate::show::card_spot(&wall.card_place);
            Some(native_ui::card_area(screen, look, spot, None, size)[2])
        }
    };
    match (width(size), width(native_ui::USUAL_SIZE)) {
        (Some(at), Some(usual)) if size > native_ui::USUAL_SIZE => {
            size.min(percent(at.round() as i32, usual.round() as i32))
        }
        _ => size,
    }
}

/// The size to save for a box this wide, in per cent.
fn percent(width: i32, full: i32) -> u16 {
    let size = (f64::from(width) * 100.0 / f64::from(full.max(1))).round();
    (size as u16).clamp(*native_ui::SIZES.start(), *native_ui::SIZES.end())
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
    let usual = native_ui::USUAL_SIZE;
    let clock = crate::time::clock_style(&wall.wall_clock).map(|style| {
        let area = |size| native_ui::clock_area(screen, style, wall.clock_at, size);
        let size = wall.clock_size.unwrap_or(usual);
        (Thing::Clock, area(size), area(usual))
    });
    let card = crate::show::art_look(&wall.art_card).map(|look| {
        let spot = crate::show::card_spot(&wall.card_place);
        let area = |size| native_ui::card_area(screen, look, spot, wall.card_at, size);
        let size = wall.card_size.unwrap_or(usual);
        (Thing::Card, area(size), area(usual))
    });
    [clock, card]
        .into_iter()
        .flatten()
        .map(|(thing, area, full)| Wanted {
            thing,
            rect: on_desktop(screen, area),
            screen,
            id: display.id.clone(),
            full: (full[2].round() as i32).max(1),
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
                        pull: None,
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
        destroy(&handle);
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
        destroy(&handle);
    }
}

fn destroy(handle: &Handle) {
    // A box taken away while being pulled never gets to say it stopped.
    if handle.pull.is_some() {
        crate::quick::set_moving(false);
    }
    let _ = unsafe { DestroyWindow(handle_window(handle.hwnd)) };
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
            // The corners to pull.
            let grip = px(hwnd, 10).min(r.right / 3).min(r.bottom / 3);
            for (left, top) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (x, y) = (left * (r.right - grip), top * (r.bottom - grip));
                let square = RECT {
                    left: x,
                    top: y,
                    right: x + grip,
                    bottom: y + grip,
                };
                fill(hdc, square, 0xecdaff, false);
            }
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

/// Saves this screen's place or size (null: back to the usual) and moves the
/// box to where the thing now is.
fn save(lite: &Arc<Lite>, frame: HWND, handle: &Handle, fields: Vec<(&str, serde_json::Value)>) {
    let patch: serde_json::Map<String, serde_json::Value> = fields
        .into_iter()
        .map(|(key, value)| (key.to_string(), value))
        .collect();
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
    let spot = spot_at(handle.at.screen, now);
    save(&lite, frame, &handle, vec![(handle.at.thing.key(), spot)]);
}

/// The place to save for a box on the desktop.
fn spot_at(screen: SceneBox, rect: [i32; 4]) -> serde_json::Value {
    let [x, y, w, h] = kept_on(screen, rect);
    let area = [
        (x - screen.x) as f32,
        (y - screen.y) as f32,
        w as f32,
        h as f32,
    ];
    serde_json::json!(native_ui::spot_of(screen, area))
}

/// Saves the size and place a box was left with.
fn resized(lite: &Arc<Lite>, frame: HWND, handle: &Handle, rect: [i32; 4]) {
    let thing = handle.at.thing;
    let fields = vec![
        (thing.key(), spot_at(handle.at.screen, rect)),
        (
            thing.size_key(),
            serde_json::json!(percent(rect[2], handle.at.full)),
        ),
    ];
    save(lite, frame, handle, fields);
}

/// Puts a box somewhere and redraws it at that size.
fn move_box(hwnd: HWND, [x, y, w, h]: [i32; 4], thing: Thing) {
    let _ = unsafe { SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
    if let Err(error) = paint(hwnd, thing) {
        tracing::warn!("drag box: {error}");
    }
}

/// A step bigger or smaller (the wheel, or + and -).
fn step(hwnd: HWND, step: f32) {
    let Some((lite, frame, handle)) = find(hwnd) else {
        return;
    };
    let Some(now) = window_box(hwnd) else {
        return;
    };
    let next = grown(handle.at.screen, now, step, handle.at.full);
    if next != now {
        move_box(hwnd, next, handle.at.thing);
        resized(&lite, frame, &handle, next);
    }
}

/// The corner under a point of the box, if it is on one.
fn corner_at(hwnd: HWND, (x, y): (i32, i32)) -> Option<Corner> {
    let r = client(hwnd);
    let reach = px(hwnd, 18).min(r.right / 3).min(r.bottom / 3);
    let near = |at: i32, length: i32| {
        if at < reach {
            Some(true)
        } else if at >= length - reach {
            Some(false)
        } else {
            None
        }
    };
    Some((near(x, r.right)?, near(y, r.bottom)?))
}

fn pointer() -> Option<(i32, i32)> {
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p) }.ok()?;
    Some((p.x, p.y))
}

/// The pointer in the box's own coordinates.
fn pointer_in(hwnd: HWND) -> Option<(i32, i32)> {
    let (x, y) = pointer()?;
    let [left, top, ..] = window_box(hwnd)?;
    Some((x - left, y - top))
}

fn set_pull(hwnd: HWND, pull: Option<Corner>) {
    EDITING.with_borrow_mut(|editing| {
        if let Some(handle) = editing
            .as_mut()
            .and_then(|e| e.handles.iter_mut().find(|h| h.hwnd == hwnd.0 as isize))
        {
            handle.pull = pull;
        }
    });
}

/// The end of a corner pull: kept, or (the mouse taken away) undone.
fn let_go(hwnd: HWND, keep: bool) {
    let Some((lite, frame, handle)) = find(hwnd) else {
        return;
    };
    if handle.pull.is_none() {
        return;
    }
    // Cleared first: releasing the mouse calls back in here.
    set_pull(hwnd, None);
    set_start(hwnd, None);
    let _ = unsafe { ReleaseCapture() };
    crate::quick::set_moving(false);
    match window_box(hwnd) {
        Some(now) if keep && handle.start != Some(now) => resized(&lite, frame, &handle, now),
        _ => place(&handle),
    }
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
        // The corners are ours to pull; Windows drags the rest.
        WM_NCHITTEST => {
            let corner = pointer_in(hwnd).and_then(|p| corner_at(hwnd, p));
            let part = if corner.is_some() {
                HTCLIENT
            } else {
                HTCAPTION
            };
            return LRESULT(part as isize);
        }
        WM_SETCURSOR => {
            let shape = match pointer_in(hwnd).and_then(|p| corner_at(hwnd, p)) {
                Some((left, top)) if left == top => IDC_SIZENWSE,
                Some(_) => IDC_SIZENESW,
                None => IDC_SIZEALL,
            };
            if let Ok(cursor) = unsafe { LoadCursorW(None, shape) } {
                unsafe { SetCursor(Some(cursor)) };
                return LRESULT(1);
            }
        }
        WM_LBUTTONDOWN => {
            if let Some(corner) = pointer_in(hwnd).and_then(|p| corner_at(hwnd, p)) {
                set_start(hwnd, window_box(hwnd));
                set_pull(hwnd, Some(corner));
                unsafe { SetCapture(hwnd) };
                crate::quick::set_moving(true);
            }
        }
        WM_MOUSEMOVE => {
            if let Some((.., handle)) = find(hwnd)
                && let (Some(corner), Some(start), Some(to)) =
                    (handle.pull, handle.start, pointer())
            {
                let next = pulled(handle.at.screen, start, corner, to, handle.at.full);
                if window_box(hwnd) != Some(next) {
                    move_box(hwnd, next, handle.at.thing);
                }
            }
        }
        WM_LBUTTONUP => let_go(hwnd, true),
        WM_CAPTURECHANGED => let_go(hwnd, false),
        WM_MOUSEWHEEL => {
            // The high word: up is bigger.
            let turned = (wp.0 >> 16) as u16 as i16;
            step(hwnd, 0.05 * f32::from(turned.signum()));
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
                let thing = handle.at.thing;
                let null = serde_json::Value::Null;
                save(
                    &lite,
                    frame,
                    &handle,
                    vec![(thing.key(), null.clone()), (thing.size_key(), null)],
                );
            }
        }
        WM_KEYDOWN => {
            // While a corner is held, Escape gives the pull up and no other
            // key does anything.
            if find(hwnd).is_some_and(|(.., handle)| handle.pull.is_some()) {
                if wp.0 == 0x1B {
                    let_go(hwnd, false);
                }
                return LRESULT(0);
            }
            let frame = find(hwnd).map(|(_, frame, _)| frame);
            match (wp.0, frame) {
                // Enter and Escape close the editor, keeping what was placed.
                (0x0D | 0x1B, Some(frame)) => lyrics_move::finish(frame, true),
                (0x09, _) => crate::quick::focus(),
                (0x25, _) => nudge(hwnd, -1, 0),
                (0x26, _) => nudge(hwnd, 0, -1),
                (0x27, _) => nudge(hwnd, 1, 0),
                (0x28, _) => nudge(hwnd, 0, 1),
                // + and -, on the main keys or the number pad.
                (0xBB | 0x6B, _) => step(hwnd, 0.05),
                (0xBD | 0x6D, _) => step(hwnd, -0.05),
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

    #[test]
    fn a_corner_pull_keeps_the_shape_and_the_other_corner() {
        let screen = SceneBox {
            x: -1920,
            y: 0,
            width: 1920,
            height: 1080,
            scale: 1.0,
        };
        let start = [-1800, 100, 300, 200];
        // Bottom right, to half as big again.
        let bigger = pulled(screen, start, (false, false), (-1350, 400), 300);
        assert_eq!(bigger, [-1800, 100, 450, 300]);
        assert_eq!(percent(bigger[2], 300), 150);
        // Top left: the bottom right corner stays at (-1500, 300).
        let smaller = pulled(screen, start, (true, true), (-1650, 200), 300);
        assert_eq!(smaller, [-1650, 200, 150, 100]);
        // Never under half, over three times, or past the screen.
        assert_eq!(
            pulled(screen, start, (false, false), (-1800, 100), 300)[2],
            150
        );
        assert_eq!(
            pulled(screen, start, (false, false), (5000, 5000), 100)[2],
            300
        );
        let edge = pulled(screen, start, (true, false), (-9000, 5000), 300);
        assert_eq!(edge, [-1920, 100, 420, 280]);
        // A thing already wider than 90 % of its screen never shrinks on +.
        let wide = [-1900, 100, 1800, 200];
        assert_eq!(grown(screen, wide, 0.05, 1800), wide);
        assert!(grown(screen, wide, -0.05, 1800)[2] < 1800);
        // A wheel step is 5 % of the usual size, about the middle.
        assert_eq!(grown(screen, start, 0.05, 300), [-1807, 95, 315, 210]);
        assert_eq!(grown(screen, start, -9.0, 300)[2], 150);
    }
}
