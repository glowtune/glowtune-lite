//! The desktop's wallpaper layer, for the scene's "As your wallpaper" mode:
//! the scene goes behind the desktop icons, above Windows' own wallpaper.
//! The icons and widgets like Rainmeter stay on top and usable; no clicks
//! reach the scene (it's moved out for a moment to be arranged, `detach`).
//!
//! ```text
//!  Windows 11 24H2 and later            older Windows (after message 0x052C)
//!  Progman (all screens)                WorkerW ── SHELLDLL_DefView (icons)
//!   ├─ SHELLDLL_DefView (icons)         WorkerW (wallpaper)  ◄── scene inside
//!   ├─ scene  ◄── goes here             Progman
//!   └─ WorkerW (Windows' wallpaper)
//! ```
//! Nothing of the user's wallpaper changes: the scene is only drawn above it,
//! so turning the mode off, closing Glowtune or a crash leaves it as it was.
//! The layout is found by its shape (a WorkerW inside Progman = the new one),
//! not by the Windows version. Only the new layout was tried live (build 26300).
//!
//! Wallpaper Engine and Lively are paused while the scene covers every screen
//! (their own documented command lines) and resumed after. Not tried live:
//! neither was installed on the test PC.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use windows::Win32::Foundation::{COLORREF, CloseHandle, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::MapWindowPoints;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, GA_PARENT, GW_HWNDPREV, GWL_EXSTYLE, GWL_STYLE,
    GetAncestor, GetClassNameW, GetParent, GetTopWindow, GetWindow, GetWindowLongPtrW,
    GetWindowRect, HWND_NOTOPMOST, HWND_TOP, IsWindow, IsWindowVisible, LWA_ALPHA, SMTO_NORMAL,
    SW_HIDE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    SendMessageTimeoutW, SetLayeredWindowAttributes, SetParent, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, WS_CHILD, WS_EX_LAYERED, WS_POPUP,
};
use windows::core::{BOOL, PCWSTR, PWSTR, w};

/// Asks the desktop to split the wallpaper from the icons (every wallpaper app sends it).
const SPAWN_WORKERW: u32 = 0x052C;

/// Original styles of the windows put in the layer, to give back on `detach`.
static STYLES: Mutex<Option<HashMap<isize, isize>>> = Mutex::new(None);

/// Where the scene goes: inside `parent`, just below `after` (or on top).
struct Host {
    parent: HWND,
    after: HWND,
}

fn class_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 64];
    // SAFETY: read-only query into a local buffer.
    let n = unsafe { GetClassNameW(hwnd, &mut buf) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..n])
}

fn child(parent: Option<HWND>, after: Option<HWND>, class: PCWSTR) -> Option<HWND> {
    // SAFETY: read-only window lookup.
    unsafe { FindWindowExW(parent, after, class, PCWSTR::null()) }.ok()
}

/// The new layout: Windows' wallpaper (a WorkerW) lives inside Progman, under the icons.
fn new_layout(progman: HWND) -> Option<Host> {
    child(Some(progman), None, w!("WorkerW"))?;
    let icons = child(Some(progman), None, w!("SHELLDLL_DefView"))?;
    Some(Host {
        parent: progman,
        after: icons,
    })
}

fn old_layout() -> Option<Host> {
    let mut icons_host = HWND::default();
    unsafe {
        let _ = EnumWindows(
            Some(find_icons),
            LPARAM(&mut icons_host as *mut HWND as isize),
        );
    }
    (!icons_host.is_invalid()).then_some(())?;
    Some(Host {
        parent: child(None, Some(icons_host), w!("WorkerW"))?,
        after: HWND_TOP,
    })
}

fn find_host(require_icons: bool) -> Option<Host> {
    // SAFETY: plain window lookups and one message to the desktop with a timeout.
    unsafe {
        let progman = FindWindowW(w!("Progman"), PCWSTR::null()).ok()?;
        if let Some(h) = new_layout(progman).or_else(old_layout) {
            return Some(h);
        }
        let _ = SendMessageTimeoutW(
            progman,
            SPAWN_WORKERW,
            WPARAM(0xD),
            LPARAM(1),
            SMTO_NORMAL,
            1000,
            None,
        );
        if let Some(h) = new_layout(progman).or_else(old_layout) {
            return Some(h);
        }
        // Last resort: inside Progman, under the icons if they're there.
        let icons = child(Some(progman), None, w!("SHELLDLL_DefView"));
        if require_icons && icons.is_none() {
            return None;
        }
        Some(Host {
            parent: progman,
            after: icons.unwrap_or(HWND_TOP),
        })
    }
}

unsafe extern "system" fn find_icons(hwnd: HWND, data: LPARAM) -> BOOL {
    if class_of(hwnd) == "WorkerW" && child(Some(hwnd), None, w!("SHELLDLL_DefView")).is_some() {
        // SAFETY: `data` points at the HWND in `find_host`, alive for the whole enumeration.
        unsafe { *(data.0 as *mut HWND) = hwnd };
        return false.into();
    }
    true.into()
}

/// Puts the window in the wallpaper layer over `rect` (screen px: left, top,
/// width, height), or moves it there if it already is. False = no desktop
/// to attach to (Explorer not running); the caller keeps it a normal window.
pub fn attach(hwnd: isize, rect: [i32; 4]) -> bool {
    let Some(host) = find_host(false) else {
        return false;
    };
    attach_to_host(HWND(hwnd as *mut _), rect, host, false, false, true)
}

/// Attaches a scene thread's own window, which is destroyed in the layer (no
/// style to give back).
pub(crate) fn attach_scene(window: HWND, rect: [i32; 4]) -> bool {
    find_host(false).is_some_and(|host| attach_to_host(window, rect, host, false, false, false))
}

/// Lets the user's own wallpaper show through a scene window in the layer
/// wherever it draws nothing ("None"; every other look draws an opaque base).
/// Windows only blends a window inside another one when it is "layered"
/// (without it the empty parts are black), and the exe's manifest must say
/// it's made for Windows 10 and 11. Call it **before the window is first
/// shown**, and leave it on: layered later, the window stays black.
pub(crate) fn see_through(window: HWND) {
    // SAFETY: an extended style of our own window.
    unsafe {
        let now = GetWindowLongPtrW(window, GWL_EXSTYLE);
        let layered = WS_EX_LAYERED.0 as isize;
        if now & layered != 0 {
            return;
        }
        SetWindowLongPtrW(window, GWL_EXSTYLE, now | layered);
        if let Err(e) = SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA) {
            tracing::warn!("wallpaper: couldn't make it see-through: {e}");
        }
    }
}

/// Stacks immediately below the desktop icons and above the scene. The lyrics
/// surface is destroyed when it returns to floating mode, so no style is saved.
pub(crate) fn place_lyrics(window: HWND, rect: [i32; 4], show: bool) -> bool {
    let attached =
        find_host(true).is_some_and(|host| attach_to_host(window, rect, host, true, show, false));
    if !attached {
        unsafe {
            let _ = ShowWindow(window, SW_HIDE);
        }
    }
    attached
}

fn attach_to_host(
    window: HWND,
    rect: [i32; 4],
    host: Host,
    lyrics: bool,
    show: bool,
    save_style: bool,
) -> bool {
    // SAFETY: style and parent changes on our own window; the docs' order:
    // WS_CHILD before SetParent.
    unsafe {
        let reparent = GetAncestor(window, GA_PARENT) != host.parent;
        if lyrics && reparent {
            let _ = ShowWindow(window, SW_HIDE);
            if SetWindowPos(
                window,
                Some(HWND_NOTOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            )
            .is_err()
            {
                return false;
            }
        }
        let style = GetWindowLongPtrW(window, GWL_STYLE);
        // The window library rewrites the style now and then (when it first
        // shows the window, for one), dropping WS_CHILD: always put it back.
        if style as u32 & WS_CHILD.0 == 0 {
            if save_style && let Ok(mut s) = STYLES.lock() {
                s.get_or_insert_with(HashMap::new)
                    .entry(window.0 as isize)
                    .or_insert(style);
            }
            let child_style = (style as u32 & !WS_POPUP.0) | WS_CHILD.0;
            SetWindowLongPtrW(window, GWL_STYLE, child_style as isize);
        }
        if reparent && SetParent(window, Some(host.parent)).is_err() {
            SetWindowLongPtrW(window, GWL_STYLE, style);
            return false;
        }
        if lyrics && !reparent && style as u32 & WS_CHILD.0 != 0 {
            let ordered = if host.after == HWND_TOP {
                GetTopWindow(Some(host.parent)).is_ok_and(|top| top == window)
            } else {
                GetWindow(window, GW_HWNDPREV).is_ok_and(|prev| prev == host.after)
            };
            let mut bounds = RECT::default();
            if ordered
                && (!show || IsWindowVisible(window).as_bool())
                && GetWindowRect(window, &mut bounds).is_ok()
                && [
                    bounds.left,
                    bounds.top,
                    bounds.right - bounds.left,
                    bounds.bottom - bounds.top,
                ] == rect
            {
                return true;
            }
        }
        // Screen to the parent's own coordinates (Progman starts at the
        // leftmost screen, which may be at a negative x).
        let mut corner = [POINT {
            x: rect[0],
            y: rect[1],
        }];
        MapWindowPoints(None, Some(host.parent), &mut corner);
        let mut flags = SWP_NOACTIVATE;
        if !lyrics || reparent || style as u32 & WS_CHILD.0 == 0 {
            flags |= SWP_FRAMECHANGED;
        }
        if show {
            flags |= SWP_SHOWWINDOW;
        }
        SetWindowPos(
            window,
            Some(host.after),
            corner[0].x,
            corner[0].y,
            rect[2],
            rect[3],
            flags,
        )
        .is_ok()
    }
}

/// In the layer, under a desktop window that still exists.
pub fn is_attached(hwnd: isize) -> bool {
    // SAFETY: read-only queries.
    unsafe {
        let window = HWND(hwnd as *mut _);
        GetWindowLongPtrW(window, GWL_STYLE) as u32 & WS_CHILD.0 != 0
            && GetParent(window).ok().is_some_and(|p| {
                IsWindow(Some(p)).as_bool() && matches!(class_of(p).as_str(), "Progman" | "WorkerW")
            })
    }
}

/// Back to a normal top-level window over `rect` (screen px), at the top of
/// the normal windows (to be arranged, or for full screen).
pub fn detach(hwnd: isize, rect: [i32; 4]) {
    let window = HWND(hwnd as *mut _);
    let style = STYLES
        .lock()
        .ok()
        .and_then(|mut s| s.as_mut()?.remove(&hwnd));
    // SAFETY: our own window; the docs' order: restore the style after SetParent(NULL).
    unsafe {
        let _ = SetParent(window, None);
        // Not a child any more, popup again if it was; everything else as it
        // is now (the saved style is from before the window was first shown:
        // putting it back whole hid the window).
        let now = GetWindowLongPtrW(window, GWL_STYLE) as u32;
        let popup = style.map_or(0, |s| s as u32 & WS_POPUP.0);
        SetWindowLongPtrW(window, GWL_STYLE, ((now & !WS_CHILD.0) | popup) as isize);
        let _ = SetWindowPos(
            window,
            Some(HWND_TOP),
            rect[0],
            rect[1],
            rect[2],
            rect[3],
            SWP_FRAMECHANGED,
        );
    }
}

/// Whether we paused Wallpaper Engine / Lively (so only we resume them).
static PAUSED: Mutex<bool> = Mutex::new(false);

/// Pauses or resumes other live wallpaper apps, in the background.
pub fn pause_others(pause: bool) {
    if PAUSED.lock().is_ok_and(|p| *p == pause) {
        return;
    }
    std::thread::spawn(move || set_others(pause));
}

/// Resumes them right away (Glowtune is quitting).
pub fn resume_others_now() {
    set_others(false);
}

fn set_others(pause: bool) {
    let Ok(mut paused) = PAUSED.lock() else {
        return;
    };
    if *paused == pause {
        return;
    }
    let mut any = false;
    for exe in running(&["wallpaper64.exe", "wallpaper32.exe", "lively.exe"]) {
        let path = Path::new(&exe);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let mut cmd = if name.starts_with("wallpaper") {
            let mut c = std::process::Command::new(path);
            c.args(["-control", if pause { "pause" } else { "play" }]);
            c
        } else {
            // Lively: its command utility next to it, else the app itself.
            let cu = path.with_file_name("livelycu.exe");
            let mut c = std::process::Command::new(if cu.exists() { cu.as_path() } else { path });
            c.args(["app", "--play", if pause { "false" } else { "true" }]);
            c
        };
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        match cmd.status() {
            Ok(_) => {
                any = true;
                tracing::info!("{} {name}", if pause { "paused" } else { "resumed" });
            }
            Err(e) => tracing::warn!("couldn't reach {name}: {e}"),
        }
    }
    // Nothing paused = nothing to resume later.
    *paused = pause && any;
}

/// Full paths of running programs with these exe names (lowercase).
fn running(names: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    // SAFETY: a process snapshot walked with a correctly sized entry; handles closed.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut entry).is_ok();
        while ok {
            let len = entry
                .szExeFile
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase();
            if names.contains(&name.as_str())
                && let Ok(process) = OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION,
                    false,
                    entry.th32ProcessID,
                )
            {
                let mut buf = [0u16; 512];
                let mut n = buf.len() as u32;
                if QueryFullProcessImageNameW(
                    process,
                    PROCESS_NAME_WIN32,
                    PWSTR(buf.as_mut_ptr()),
                    &mut n,
                )
                .is_ok()
                {
                    found.push(String::from_utf16_lossy(&buf[..n as usize]));
                }
                let _ = CloseHandle(process);
            }
            ok = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    found
}
