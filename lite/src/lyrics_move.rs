//! On-demand native floating lyrics placement editor.

use std::cell::RefCell;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use crate::Lite;
use crate::settings::Settings;
use crate::show::EditorPlacement;

const FIT: u32 = WM_APP + 1;
const HINT: u32 = WM_APP + 2;
static PREVIEW: Mutex<(Option<Preview>, bool)> = Mutex::new((None, false));
/// The other screen being edited (None: the main one).
static TARGET: Mutex<Option<String>> = Mutex::new(None);
thread_local! {
    static EDITOR: RefCell<Option<Editor>> = const { RefCell::new(None) };
}

struct Editor {
    lite: Arc<Lite>,
    draft: bool,
    toolbar: Toolbar,
    hint: PreviewHint,
    drag_start: Option<[i32; 4]>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Preview {
    pub hwnd: isize,
    pub rect: [i32; 4],
    pub scale: f64,
}

#[derive(Clone, Copy)]
struct Toolbar {
    top: bool,
    height: i32,
    extra: i32,
}

impl Toolbar {
    fn fit(rect: [i32; 4], work: [i32; 4], scale: f64, prefer_top: bool) -> Self {
        let [_, y, _, h] = rect;
        let height = (43.0 * scale).round() as i32;
        let above = y - work[1] >= height;
        let below = work[1] + work[3] - (y + h) >= height;
        let top = if above == below { prefer_top } else { above };
        Self {
            top,
            height,
            extra: if above || below { height } else { 0 },
        }
    }

    fn window(self, [x, y, w, h]: [i32; 4]) -> [i32; 4] {
        [x, y - i32::from(self.top) * self.extra, w, h + self.extra]
    }

    fn lyrics(self, [x, y, w, h]: [i32; 4]) -> [i32; 4] {
        [x, y + i32::from(self.top) * self.extra, w, h - self.extra]
    }
}

fn hwnd() -> Option<HWND> {
    let address = PREVIEW.lock().ok()?.0?.hwnd;
    Some(HWND(address as *mut _))
}

pub(crate) fn target() -> Option<String> {
    TARGET.lock().ok().and_then(|target| target.clone())
}

fn set_target(id: Option<String>) {
    if let Ok(mut target) = TARGET.lock() {
        *target = id;
    }
}

/// The screen being edited and the looks it shows. `None` is the floating
/// layout, which only the main screen has.
pub(crate) fn edited(lite: &Lite) -> (Option<crate::show::DisplayProfile>, Settings) {
    let settings = lite.settings();
    if let Some(id) = target()
        && let Some(display) = crate::show::display_profiles(&lite.app)
            .into_iter()
            .find(|d| d.id == id && !d.primary)
    {
        let mut wall = settings.wall_settings(&display.id).into_owned();
        wall.wall_on = settings.wallpaper_enabled(&display.id, false);
        wall.lyrics_on &= settings.lyrics_on;
        return (Some(display), wall);
    }
    if settings.lyrics_place == "wall"
        && let Some(display) = crate::show::primary_display(&lite.app)
    {
        let wall = settings.wall_settings(&display.id).into_owned();
        return (Some(display), wall);
    }
    (None, settings)
}

/// The screen being edited has been unplugged.
fn lost(lite: &Lite) -> bool {
    target().is_some_and(|id| {
        !crate::show::display_profiles(&lite.app)
            .iter()
            .any(|d| d.id == id && !d.primary)
    })
}

fn placement(
    lite: &Lite,
    display: Option<&crate::show::DisplayProfile>,
    settings: &Settings,
    rect: Option<[i32; 4]>,
) -> Option<EditorPlacement> {
    match display {
        Some(display) if !display.primary => Some(display.editor_placement(settings, rect)),
        _ => crate::show::editor_box(&lite.app, settings, rect),
    }
}

/// Moves the editor to another screen (`None`: back to the main one),
/// keeping what was placed on the one it leaves.
pub(crate) fn select_screen(hwnd: HWND, id: Option<String>) {
    let Some((lite, toolbar, draft)) = EDITOR.with_borrow(|state| {
        let editor = state.as_ref()?;
        Some((editor.lite.clone(), editor.toolbar, editor.draft))
    }) else {
        return;
    };
    if blocked(&lite) || target() == id {
        return;
    }
    let Some(staged) = staged_box(hwnd, &lite, toolbar, draft) else {
        return;
    };
    let (display, _) = edited(&lite);
    if let Err(error) = lite.change_settings_with_save(
        |settings| store_editor_box(settings, display.as_ref(), staged),
        true,
    ) {
        tracing::warn!("lyrics position not saved: {error}");
        return;
    }
    set_target(id);
    fit(hwnd, Fit::Saved);
    lite.wake();
}

pub(crate) fn preview() -> Option<Preview> {
    let mut preview = PREVIEW.lock().ok()?;
    preview.1 = false;
    preview.0
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreviewHint {
    Drag,
    Waiting,
    Disabled,
    WallpaperOff,
}

pub(crate) fn show_hint(address: isize, hint: PreviewHint) {
    let hwnd = HWND(address as *mut _);
    let _ = unsafe { PostMessageW(Some(hwnd), HINT, WPARAM(hint as usize), LPARAM(0)) };
}

pub fn active() -> bool {
    hwnd().is_some()
}

pub fn cancel() {
    if let Some(hwnd) = hwnd() {
        let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

pub fn toggle(lite: &Arc<Lite>) {
    toggle_on(lite, None);
}

/// Like [`toggle`], opening on another screen when one is named.
pub(crate) fn toggle_on(lite: &Arc<Lite>, screen: Option<String>) {
    let lite = lite.clone();
    let app = lite.app.clone();
    if let Err(e) = app.run_on_main_thread(move || {
        if let Some(hwnd) = hwnd() {
            finish(hwnd, true);
        } else if !blocked(&lite)
            && let Err(e) = open(lite, screen)
        {
            tracing::warn!("lyrics placement editor: {e}");
        }
    }) {
        tracing::warn!("lyrics placement editor: {e}");
    }
}

fn blocked(lite: &Lite) -> bool {
    lite.paused() || lite.stepping_back.load(Ordering::Relaxed)
}

fn open(lite: Arc<Lite>, screen: Option<String>) -> windows::core::Result<()> {
    // `None`, or a screen that has gone, is the main one.
    set_target(screen.filter(|id| {
        crate::show::display_profiles(&lite.app)
            .iter()
            .any(|d| d.id == *id && !d.primary)
    }));
    let (display, settings) = edited(&lite);
    let requested = saved_editor_box(&settings, display.as_ref());
    let Some(EditorPlacement { rect, work, scale }) =
        placement(&lite, display.as_ref(), &settings, requested)
    else {
        return Ok(());
    };
    let toolbar = Toolbar::fit(rect, work, scale, settings.lyrics_where != "top");
    let [x, y, width, height] = toolbar.window(rect);
    let class = w!("GlowtuneLiteLyricsMove");
    let hwnd = unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let cursor = LoadCursorW(None, IDC_SIZEALL)?;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: cursor,
            lpszClassName: class,
            ..Default::default()
        });
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED,
            class,
            w!("Move lyrics"),
            WS_POPUP | WS_THICKFRAME,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(instance),
            None,
        )?
    };
    EDITOR.with_borrow_mut(|state| {
        *state = Some(Editor {
            lite: lite.clone(),
            draft: requested.is_some(),
            toolbar,
            hint: PreviewHint::Drag,
            drag_start: None,
        });
    });
    if let Err(e) = paint(hwnd) {
        finish(hwnd, false);
        return Err(e);
    }
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
    publish(hwnd);
    if let Err(error) = crate::quick::open(hwnd, lite.clone(), work, scale) {
        tracing::warn!("wallpaper look controls: {error}");
    }
    crate::handles::sync(hwnd, &lite);
    Ok(())
}

pub(crate) fn window_box(hwnd: HWND) -> Option<[i32; 4]> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r).ok()? };
    Some([r.left, r.top, r.right - r.left, r.bottom - r.top])
}

pub(crate) fn finish(hwnd: HWND, save: bool) {
    let Some(editor) = EDITOR.with_borrow_mut(Option::take) else {
        return;
    };
    if save
        && !blocked(&editor.lite)
        && let Some(placement) = staged_box(hwnd, &editor.lite, editor.toolbar, editor.draft)
    {
        let (display, _) = edited(&editor.lite);
        if let Err(error) = editor.lite.change_settings_with_save(
            |settings| store_editor_box(settings, display.as_ref(), placement),
            true,
        ) {
            tracing::warn!("lyrics position not saved: {error}");
        }
    }
    if let Ok(mut preview) = PREVIEW.lock() {
        *preview = (None, false);
    }
    set_target(None);
    crate::handles::close();
    crate::quick::close();
    let _ = unsafe { DestroyWindow(hwnd) };
    editor.lite.wake();
}

fn staged_box(hwnd: HWND, lite: &Lite, toolbar: Toolbar, draft: bool) -> Option<Option<[i32; 4]>> {
    // What was placed on an unplugged screen belongs nowhere else.
    if lost(lite) {
        return None;
    }
    if !draft {
        return Some(None);
    }
    let rect = toolbar.lyrics(window_box(hwnd)?);
    let (display, settings) = edited(lite);
    placement(lite, display.as_ref(), &settings, Some(rect)).map(|placement| Some(placement.rect))
}

fn saved_editor_box(
    settings: &crate::settings::Settings,
    display: Option<&crate::show::DisplayProfile>,
) -> Option<[i32; 4]> {
    // Another screen never takes over the main one's position.
    if display.is_some_and(|d| !d.primary && !settings.has_display_lyrics_box(&d.id)) {
        return None;
    }
    settings
        .lyrics_box
        .map(|rect| display.map_or(rect, |display| display.wall_box(settings)))
}

fn store_editor_box(
    settings: &mut crate::settings::Settings,
    display: Option<&crate::show::DisplayProfile>,
    placement: Option<[i32; 4]>,
) -> Result<(), String> {
    if let Some(display) = display.filter(|d| !d.primary || settings.lyrics_place == "wall") {
        if saved_editor_box(&settings.wall_settings(&display.id), Some(display)) != placement {
            let relative = placement.map(|rect| display.relative_box(rect));
            settings
                .apply_display_patch(&display.id, &serde_json::json!({ "lyricsBox": relative }))?;
        }
    } else {
        settings.lyrics_box = placement;
    }
    Ok(())
}

pub(crate) fn select_place(hwnd: HWND, place: &str) {
    let Some((lite, toolbar, draft)) = EDITOR.with_borrow(|state| {
        let editor = state.as_ref()?;
        Some((editor.lite.clone(), editor.toolbar, editor.draft))
    }) else {
        return;
    };
    if blocked(&lite) || lite.settings().lyrics_place == place {
        return;
    }
    let Some(staged) = staged_box(hwnd, &lite, toolbar, draft) else {
        return;
    };
    let (display, _) = edited(&lite);
    if let Err(error) = lite.change_settings_with_save(
        |settings| {
            store_editor_box(settings, display.as_ref(), staged)?;
            settings.set_lyrics_place(place);
            Ok(())
        },
        true,
    ) {
        tracing::warn!("lyrics layout not saved: {error}");
        return;
    }
    fit(hwnd, Fit::Saved);
}

pub(crate) fn reset(hwnd: HWND) {
    fit(hwnd, Fit::Default);
}

/// Puts the editor's box where the saved settings say (a preset changed them).
pub(crate) fn refit(hwnd: HWND) {
    fit(hwnd, Fit::Saved);
}

/// Saves where the box is now, without leaving the editor.
pub(crate) fn commit(hwnd: HWND) {
    let Some((lite, toolbar, draft)) = EDITOR.with_borrow(|state| {
        let editor = state.as_ref()?;
        Some((editor.lite.clone(), editor.toolbar, editor.draft))
    }) else {
        return;
    };
    let Some(staged) = staged_box(hwnd, &lite, toolbar, draft) else {
        return;
    };
    let (display, _) = edited(&lite);
    if let Err(error) = lite.change_settings_with_save(
        |settings| store_editor_box(settings, display.as_ref(), staged),
        true,
    ) {
        tracing::warn!("lyrics position not saved: {error}");
    }
}

pub(crate) fn text_size_changed(hwnd: HWND) {
    if EDITOR.with_borrow(|state| state.as_ref().is_some_and(|editor| !editor.draft)) {
        fit(hwnd, Fit::Default);
    }
}

#[derive(Clone, Copy)]
enum Fit {
    Current,
    Default,
    Saved,
}

fn fit(hwnd: HWND, source: Fit) {
    let Some((lite, old_toolbar)) = EDITOR.with_borrow(|state| {
        let editor = state.as_ref()?;
        Some((editor.lite.clone(), editor.toolbar))
    }) else {
        return;
    };
    let mut source = source;
    if lost(&lite) {
        set_target(None);
        source = Fit::Saved;
    }
    let current = window_box(hwnd);
    let (display, settings) = edited(&lite);
    let settings = &settings;
    let requested = match source {
        Fit::Current => current.map(|r| old_toolbar.lyrics(r)),
        Fit::Default => None,
        Fit::Saved => saved_editor_box(settings, display.as_ref()),
    };
    let Some(EditorPlacement { rect, work, scale }) =
        placement(&lite, display.as_ref(), settings, requested)
    else {
        return;
    };
    let toolbar = Toolbar::fit(rect, work, scale, settings.lyrics_where != "top");
    EDITOR.with_borrow_mut(|state| {
        if let Some(editor) = state {
            editor.toolbar = toolbar;
            if !matches!(source, Fit::Current) {
                editor.draft = requested.is_some();
            }
        }
    });
    let target = toolbar.window(rect);
    if Some(target) != current {
        let [x, y, width, height] = target;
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
    }
    publish(hwnd);
    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
}

pub(crate) fn px(hwnd: HWND, logical: i32) -> i32 {
    (f64::from(logical) * window_scale(hwnd)).round() as i32
}

pub(crate) fn window_scale(hwnd: HWND) -> f64 {
    match unsafe { GetDpiForWindow(hwnd) } {
        0 => 1.0,
        dpi => f64::from(dpi) / 96.0,
    }
}

fn publish(hwnd: HWND) {
    let Some(window) = window_box(hwnd) else {
        return;
    };
    EDITOR.with_borrow(|editor| {
        let Some(editor) = editor else { return };
        let Ok(mut preview) = PREVIEW.lock() else {
            return;
        };
        let next = Preview {
            hwnd: hwnd.0 as isize,
            rect: editor.toolbar.lyrics(window),
            scale: window_scale(hwnd),
        };
        if preview.0 != Some(next) {
            preview.0 = Some(next);
            if !preview.1 {
                preview.1 = true;
                editor.lite.wake();
            }
        }
    });
}

pub(crate) fn cursor_point(param: LPARAM) -> POINT {
    POINT {
        x: param.0 as i16 as i32,
        y: (param.0 >> 16) as i16 as i32,
    }
}

pub(crate) fn client(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut rect) };
    rect
}

fn buttons(hwnd: HWND) -> (RECT, RECT) {
    let r = toolbar_rect(hwnd);
    let right = r.right - px(hwnd, 3);
    let y = r.top + (r.bottom - r.top - px(hwnd, 27)) / 2;
    let w = px(hwnd, 57);
    let done = RECT {
        left: right - w,
        top: y,
        right,
        bottom: y + px(hwnd, 27),
    };
    let reset_right = done.left - px(hwnd, 5);
    (
        RECT {
            left: reset_right - w,
            right: reset_right,
            ..done
        },
        done,
    )
}

fn toolbar_rect(hwnd: HWND) -> RECT {
    let r = client(hwnd);
    let margin = px(hwnd, 5);
    let (top, height) = EDITOR.with_borrow(|editor| {
        editor
            .as_ref()
            .map_or((false, px(hwnd, 43)), |e| (e.toolbar.top, e.toolbar.height))
    });
    let start = if top {
        margin
    } else {
        r.bottom - height + margin
    };
    RECT {
        left: margin,
        top: start,
        right: r.right - margin,
        bottom: start + height - 2 * margin,
    }
}

pub(crate) fn contains(r: RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

fn hit(hwnd: HWND, screen: POINT) -> u32 {
    let p = window_box(hwnd).map_or(screen, |[x, y, _, _]| POINT {
        x: screen.x - x,
        y: screen.y - y,
    });
    let r = client(hwnd);
    let grip = px(hwnd, 14);
    match (
        p.x < grip,
        p.x >= r.right - grip,
        p.y < grip,
        p.y >= r.bottom - grip,
    ) {
        (true, _, true, _) => HTTOPLEFT,
        (_, true, true, _) => HTTOPRIGHT,
        (true, _, _, true) => HTBOTTOMLEFT,
        (_, true, _, true) => HTBOTTOMRIGHT,
        _ => {
            let (reset, done) = buttons(hwnd);
            if contains(reset, p) || contains(done, p) {
                HTCLIENT
            } else {
                HTCAPTION
            }
        }
    }
}

fn nudge(hwnd: HWND, dx: i32, dy: i32) {
    let Some([x, y, width, height]) = window_box(hwnd) else {
        return;
    };
    let delta = px(hwnd, 8);
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            None,
            x + dx * delta,
            y + dy * delta,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE,
        )
    };
    mark_moved();
    fit(hwnd, Fit::Current);
}

fn set_moving(hwnd: HWND, moving: bool) {
    let bounds = window_box(hwnd);
    EDITOR.with_borrow_mut(|state| {
        if let Some(editor) = state {
            if moving {
                editor.drag_start = bounds;
            } else {
                editor.draft |= editor
                    .drag_start
                    .take()
                    .is_some_and(|start| Some(start) != bounds);
            }
        }
    });
    crate::quick::set_moving(moving);
    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
}

fn mark_moved() {
    EDITOR.with_borrow_mut(|state| {
        if let Some(editor) = state {
            editor.draft = true;
        }
    });
}

pub(crate) fn fill(hdc: HDC, rect: RECT, color: u32, border: bool) {
    unsafe {
        let brush = CreateSolidBrush(COLORREF(color));
        if border {
            FrameRect(hdc, &rect, brush);
        } else {
            FillRect(hdc, &rect, brush);
        }
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}

pub(crate) fn label(
    hdc: HDC,
    words: &mut [u16],
    mut r: RECT,
    flags: DRAW_TEXT_FORMAT,
    size: i32,
    weight: i32,
) {
    // As in the quick panel: DrawTextW can't take an empty buffer.
    if words.is_empty() {
        return;
    }
    unsafe {
        let font = CreateFontW(
            -size.max(1),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            w!("Segoe UI"),
        );
        let old = SelectObject(hdc, HGDIOBJ(font.0));
        DrawTextW(hdc, words, &mut r, flags | DT_END_ELLIPSIS | DT_NOPREFIX);
        SelectObject(hdc, old);
        let _ = DeleteObject(HGDIOBJ(font.0));
    }
}

fn paint(hwnd: HWND) -> windows::core::Result<()> {
    let r = client(hwnd);
    if r.right <= 0 || r.bottom <= 0 {
        return Ok(());
    }
    // A nonzero tint keeps the whole box available for mouse hit testing.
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
            let grip = px(hwnd, 8);
            for (x, y) in [
                (0, 0),
                (r.right - grip, 0),
                (0, r.bottom - grip),
                (r.right - grip, r.bottom - grip),
            ] {
                fill(
                    hdc,
                    RECT {
                        left: x,
                        top: y,
                        right: x + grip,
                        bottom: y + grip,
                    },
                    0xecdaff,
                    false,
                );
            }
            let (reset, done) = buttons(hwnd);
            fill(hdc, toolbar_rect(hwnd), 0x2c1f21, false);
            fill(hdc, reset, 0x4d4149, false);
            fill(hdc, done, 0xe4cdf1, false);
            SetBkMode(hdc, TRANSPARENT);
            let center = DT_CENTER | DT_SINGLELINE | DT_VCENTER;
            for (title, button, color) in [("Reset", reset, 0xffffff), ("Done", done, 0x251b20)] {
                SetTextColor(hdc, COLORREF(color));
                label(
                    hdc,
                    &mut title.encode_utf16().collect::<Vec<_>>(),
                    button,
                    center,
                    px(hwnd, 13),
                    600,
                );
            }
            let (hint, moving) = EDITOR.with_borrow(|state| {
                state.as_ref().map_or((PreviewHint::Drag, false), |editor| {
                    (editor.hint, editor.drag_start.is_some())
                })
            });
            let words = match hint {
                PreviewHint::Drag => "Drag to place · Esc saves",
                PreviewHint::Waiting => "Play a song with synced lyrics to preview",
                PreviewHint::Disabled => "Turn on lyrics to preview",
                PreviewHint::WallpaperOff => "Turn on wallpaper to preview",
            };
            SetTextColor(hdc, COLORREF(0xddd4ea));
            label(
                hdc,
                &mut words.encode_utf16().collect::<Vec<_>>(),
                RECT {
                    left: px(hwnd, 12),
                    right: reset.left - px(hwnd, 5),
                    ..reset
                },
                DT_SINGLELINE | DT_VCENTER,
                px(hwnd, 12),
                400,
            );
            let _ = GdiFlush();
            let toolbar = toolbar_rect(hwnd);
            let pixels = std::slice::from_raw_parts_mut(
                bits.cast::<u32>(),
                r.right as usize * r.bottom as usize,
            );
            for (y, row) in pixels.chunks_exact_mut(r.right as usize).enumerate() {
                for (x, pixel) in row.iter_mut().enumerate() {
                    *pixel = if *pixel & 0x00ffffff == TINT {
                        0x14141414
                    } else if moving
                        && contains(
                            toolbar,
                            POINT {
                                x: x as i32,
                                y: y as i32,
                            },
                        )
                    {
                        let dim = |shift: u32| ((*pixel >> shift) & 0xff) * 31 / 255;
                        0x1f000000 | (dim(16) << 16) | (dim(8) << 8) | dim(0)
                    } else {
                        *pixel | 0xff000000
                    };
                }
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

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCCALCSIZE | WM_NCPAINT => {}
        WM_NCHITTEST => return LRESULT(hit(hwnd, cursor_point(lp)) as isize),
        WM_SETCURSOR => {
            let cursor = match lp.0 as u16 as u32 {
                HTTOPLEFT | HTBOTTOMRIGHT => IDC_SIZENWSE,
                HTTOPRIGHT | HTBOTTOMLEFT => IDC_SIZENESW,
                HTCLIENT => IDC_HAND,
                _ => IDC_SIZEALL,
            };
            if let Ok(cursor) = unsafe { LoadCursorW(None, cursor) } {
                unsafe { SetCursor(Some(cursor)) };
                return LRESULT(1);
            }
        }
        WM_GETMINMAXINFO => {
            let info = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
            let extra = EDITOR.with_borrow(|state| state.as_ref().map_or(0, |e| e.toolbar.extra));
            info.ptMinTrackSize = POINT {
                x: px(hwnd, 320),
                y: px(hwnd, 120) + extra,
            };
        }
        WM_ENTERSIZEMOVE => set_moving(hwnd, true),
        WM_EXITSIZEMOVE => {
            set_moving(hwnd, false);
            fit(hwnd, Fit::Current);
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            let _ = unsafe { PostMessageW(Some(hwnd), FIT, WPARAM(0), LPARAM(0)) };
        }
        FIT => fit(hwnd, Fit::Current),
        WM_MOVE => publish(hwnd),
        WM_SIZE => {
            publish(hwnd);
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        }
        HINT => {
            let changed = EDITOR.with_borrow_mut(|state| {
                state.as_mut().is_some_and(|editor| {
                    let hint = match wp.0 {
                        x if x == PreviewHint::Waiting as usize => PreviewHint::Waiting,
                        x if x == PreviewHint::Disabled as usize => PreviewHint::Disabled,
                        x if x == PreviewHint::WallpaperOff as usize => PreviewHint::WallpaperOff,
                        _ => PreviewHint::Drag,
                    };
                    std::mem::replace(&mut editor.hint, hint) != hint
                })
            });
            if changed {
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
        }
        WM_LBUTTONUP => {
            let (reset_button, done) = buttons(hwnd);
            let p = cursor_point(lp);
            if contains(done, p) {
                finish(hwnd, true);
            } else if contains(reset_button, p) {
                reset(hwnd);
            }
        }
        WM_KEYDOWN => match wp.0 {
            0x09 => crate::quick::focus(),
            0x0D => finish(hwnd, true), // Enter
            0x1B => finish(hwnd, true), // Escape: keep what was placed
            0x25 => nudge(hwnd, -1, 0),
            0x26 => nudge(hwnd, 0, -1),
            0x27 => nudge(hwnd, 1, 0),
            0x28 => nudge(hwnd, 0, 1),
            0x52 => reset(hwnd), // R
            _ => {}
        },
        WM_CLOSE => finish(hwnd, false),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                BeginPaint(hwnd, &mut ps);
                let _ = EndPaint(hwnd, &ps);
            }
            if active()
                && let Err(e) = paint(hwnd)
            {
                tracing::warn!("lyrics placement editor paint: {e}");
            }
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::Toolbar;

    #[test]
    fn toolbar_uses_free_space_and_keeps_the_saved_lyric_bounds() {
        let work = [-1200, 40, 1200, 860];
        let top = [-1100, 60, 1000, 200];
        let bottom = [-1100, 680, 1000, 200];
        let below = Toolbar::fit(top, work, 1.25, true);
        let above = Toolbar::fit(bottom, work, 1.25, false);
        assert_eq!(below.window(top), [-1100, 60, 1000, 254]);
        assert_eq!(above.window(bottom), [-1100, 626, 1000, 254]);
        assert_eq!(below.lyrics(below.window(top)), top);
        assert_eq!(above.lyrics(above.window(bottom)), bottom);
    }

    #[test]
    fn full_height_box_keeps_the_toolbar_on_the_preferred_edge() {
        let work = [0, 0, 480, 320];
        for prefer_top in [false, true] {
            let toolbar = Toolbar::fit(work, work, 1.0, prefer_top);
            assert_eq!(toolbar.top, prefer_top);
            assert_eq!(toolbar.window(work), work);
        }
    }
}
