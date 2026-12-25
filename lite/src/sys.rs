//! Small Windows questions: is the full Glowtune running, how much memory
//! does Lite use, and starting with Windows.

/// What the full Glowtune holds while it runs, whatever its file is called
/// (its single-instance marker: the app identifier plus "-sim").
#[cfg(windows)]
const GLOWTUNE_MARKER: &str = "dev.preet.glowtune-sim";

/// The full Glowtune is running (Lite steps back while it is).
#[cfg(windows)]
pub fn glowtune_running() -> bool {
    marker_held(GLOWTUNE_MARKER) || glowtune_exe_running()
}

#[cfg(windows)]
fn marker_held(name: &str) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
    use windows::core::HSTRING;
    // SAFETY: only asks whether the name exists; the handle is closed at once.
    unsafe {
        OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &HSTRING::from(name))
            .map(|handle| {
                let _ = CloseHandle(handle);
            })
            .is_ok()
    }
}

/// Also by file name, for a full Glowtune that runs as administrator (its
/// marker can't be opened from here).
#[cfg(windows)]
fn glowtune_exe_running() -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    // SAFETY: a read-only process list; the snapshot handle is closed below.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return false;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = false;
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if name.eq_ignore_ascii_case("glowtune.exe") {
                    found = true;
                    break;
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        found
    }
}

#[cfg(not(windows))]
pub fn glowtune_running() -> bool {
    false
}

/// Lite's own memory in MB as Task Manager shows it (private working set).
#[cfg(windows)]
pub fn memory_mb() -> f64 {
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut counters = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        ..Default::default()
    };
    // SAFETY: fills a local struct for our own process.
    let ok = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut counters as *mut PROCESS_MEMORY_COUNTERS_EX2 as *mut PROCESS_MEMORY_COUNTERS,
            counters.cb,
        )
    };
    if ok.is_err() {
        return 0.0;
    }
    counters.PrivateWorkingSetSize as f64 / (1024.0 * 1024.0)
}

#[cfg(not(windows))]
pub fn memory_mb() -> f64 {
    0.0
}

/// "Windows 11 25H2 (build 26300)", for a feedback message.
#[cfg(windows)]
pub fn windows_version() -> String {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::{HSTRING, w};
    let read = |name: &str| -> Option<String> {
        let mut text = [0u16; 64];
        let mut bytes = std::mem::size_of_val(&text) as u32;
        // SAFETY: reads one string into our own buffer, whose size is given.
        let done = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
                &HSTRING::from(name),
                RRF_RT_REG_SZ,
                None,
                Some(text.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        };
        done.is_ok().then(|| {
            let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
            String::from_utf16_lossy(&text[..end])
        })
    };
    let build = read("CurrentBuild").unwrap_or_default();
    // ProductName says "Windows 10" on Windows 11 too: the build tells.
    let name = if build.parse().unwrap_or(0u32) >= 22000 {
        "Windows 11"
    } else {
        "Windows 10"
    };
    match read("DisplayVersion") {
        Some(version) => format!("{name} {version} (build {build})"),
        None => format!("{name} (build {build})"),
    }
}

#[cfg(not(windows))]
pub fn windows_version() -> String {
    std::env::consts::OS.to_string()
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "Glowtune Lite";

/// True when running from an MSIX package (the Microsoft Store copy).
#[cfg(windows)]
pub fn packaged() -> bool {
    use windows::Win32::Foundation::APPMODEL_ERROR_NO_PACKAGE;
    use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
    let mut len = 0u32;
    // SAFETY: a length query with no buffer; it only writes `len`.
    let rc = unsafe { GetCurrentPackageFullName(&mut len, None) };
    rc != APPMODEL_ERROR_NO_PACKAGE
}

#[cfg(not(windows))]
pub fn packaged() -> bool {
    false
}

/// The startup entry declared in the package's manifest
/// (`scripts/package-msix.ps1`).
#[cfg(windows)]
const STARTUP_TASK: &str = "GlowtuneLiteStartup";

/// A packaged app's Run key is a private copy that Windows never reads, so the
/// Store copy switches its startup task instead. Waited for off the caller's
/// thread, which may be the window thread.
#[cfg(windows)]
fn set_startup_task(on: bool) {
    std::thread::spawn(move || {
        use windows::ApplicationModel::StartupTask;
        use windows::core::HSTRING;
        let result = StartupTask::GetAsync(&HSTRING::from(STARTUP_TASK))
            .and_then(|task| task.join())
            .and_then(|task| {
                if on {
                    // Stays off if it was switched off in Task Manager.
                    let state = task.RequestEnableAsync()?.join()?;
                    tracing::info!("start with Windows: state {}", state.0);
                    Ok(())
                } else {
                    task.Disable()
                }
            });
        if let Err(e) = result {
            tracing::warn!("start with Windows: {e}");
        }
    });
}

/// Adds or removes Lite from the programs Windows starts at sign-in.
#[cfg(windows)]
pub fn set_start_with_windows(on: bool) {
    if packaged() {
        return set_startup_task(on);
    }
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW,
        RegOpenKeyExW, RegSetValueExW,
    };
    use windows::core::HSTRING;
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut key = HKEY::default();
    // SAFETY: our own value under the user's Run key; the key is closed below.
    unsafe {
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            &HSTRING::from(RUN_KEY),
            None,
            KEY_SET_VALUE,
            &mut key,
        )
        .is_err()
        {
            return;
        }
        let name = HSTRING::from(RUN_NAME);
        if on {
            let value = format!("\"{}\"\0", exe.display());
            let wide: Vec<u16> = value.encode_utf16().collect();
            let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
            let _ = RegSetValueExW(key, &name, None, REG_SZ, Some(bytes));
        } else {
            let _ = RegDeleteValueW(key, &name);
        }
        let _ = RegCloseKey(key);
    }
}

#[cfg(not(windows))]
pub fn set_start_with_windows(_on: bool) {}

/// Opens a web page in the default browser.
#[cfg(windows)]
pub fn open_url(url: &str) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, w};
    if !url.starts_with("https://") {
        return;
    }
    // SAFETY: plain shell call with owned strings.
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(url),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

#[cfg(not(windows))]
pub fn open_url(_url: &str) {}

/// Brings the window of process `pid` (the Settings process) to the front.
#[cfg(windows)]
pub fn bring_to_front(pid: u32) {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsWindowVisible, SW_RESTORE, SetForegroundWindow,
        ShowWindow,
    };
    use windows::core::BOOL;
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` points at the (pid, found) pair below for the whole enumeration.
        let (pid, found) = unsafe { &mut *(data.0 as *mut (u32, Option<HWND>)) };
        let mut owner = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut owner)) };
        if owner == *pid && unsafe { IsWindowVisible(hwnd) }.as_bool() {
            *found = Some(hwnd);
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut data: (u32, Option<HWND>) = (pid, None);
    // SAFETY: the callback only reads window facts and writes into `data`.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut data as *mut _ as isize));
        if let Some(hwnd) = data.1 {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

#[cfg(not(windows))]
pub fn bring_to_front(_pid: u32) {}

/// Whether the primary desktop should carry the lyrics. Lite and transient
/// shell windows leave the previous placement in effect while they have focus.
#[cfg(windows)]
pub fn foreground_desktop(main: [i32; 4], ours: &[u32]) -> Option<bool> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Dwm::{
        DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetDesktopWindow, GetForegroundWindow, GetShellWindow, GetWindowRect,
        GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    };

    // SAFETY: read-only queries on handles supplied by Windows.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() || hwnd == GetDesktopWindow() || hwnd == GetShellWindow() {
            return Some(true);
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == std::process::id() || ours.contains(&pid) {
            return None;
        }
        let mut class = [0u16; 64];
        let len = GetClassNameW(hwnd, &mut class);
        let class = String::from_utf16_lossy(&class[..len.max(0) as usize]);
        match class.as_str() {
            "Progman" | "WorkerW" | "SHELLDLL_DefView" => return Some(true),
            "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "#32768" => return None,
            _ => {}
        }
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return None;
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
        {
            return None;
        }
        let mut bounds = RECT::default();
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut bounds as *mut RECT).cast(),
            std::mem::size_of::<RECT>() as u32,
        )
        .is_err()
        {
            GetWindowRect(hwnd, &mut bounds).ok()?;
        }
        Some(!overlaps_main(
            main,
            [bounds.left, bounds.top, bounds.right, bounds.bottom],
        ))
    }
}

#[cfg(not(windows))]
pub fn foreground_desktop(_main: [i32; 4], _ours: &[u32]) -> Option<bool> {
    Some(true)
}

#[cfg(any(windows, test))]
fn overlaps_main([x, y, w, h]: [i32; 4], [left, top, right, bottom]: [i32; 4]) -> bool {
    right.min(x + w) > left.max(x) && bottom.min(y + h) > top.max(y)
}

/// Windows over the wallpaper hide most of it (one window covers ≥ 85 % of
/// the screen part outside the taskbar): it stands still then. `scene` = the
/// wallpaper window (behind-your-windows mode stops the scan there).
#[cfg(windows)]
pub fn desktop_covered(scene: Option<isize>, r: [i32; 4]) -> bool {
    use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
    use windows::Win32::Graphics::Dwm::{
        DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
    };
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GWL_EXSTYLE, GetClassNameW, GetWindowLongPtrW, GetWindowRect,
        GetWindowThreadProcessId, IsIconic, IsWindowVisible, WS_EX_LAYERED, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };
    use windows::core::BOOL;

    const COVERED: f64 = 0.85;
    struct Scan {
        scene: HWND,
        area: RECT,
        own_pid: u32,
        most: f64,
    }
    fn overlap(r: &RECT, area: &RECT) -> f64 {
        let w = (r.right.min(area.right) - r.left.max(area.left)).max(0) as f64;
        let h = (r.bottom.min(area.bottom) - r.top.max(area.top)).max(0) as f64;
        let total = ((area.right - area.left) as f64 * (area.bottom - area.top) as f64).max(1.0);
        w * h / total
    }
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the `Scan` below, alive for the whole enumeration.
        let scan = unsafe { &mut *(data.0 as *mut Scan) };
        if hwnd == scan.scene {
            return false.into(); // everything after is below the wallpaper
        }
        // SAFETY: read-only Win32 queries on a handle given by EnumWindows.
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                return true.into();
            }
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            if ex & WS_EX_TRANSPARENT.0 != 0 {
                return true.into();
            }
            if ex & WS_EX_LAYERED.0 != 0 && ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0 {
                return true.into();
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == scan.own_pid {
                return true.into(); // our own glow and lyrics
            }
            let mut class = [0u16; 64];
            let n = GetClassNameW(hwnd, &mut class).max(0) as usize;
            let class = String::from_utf16_lossy(&class[..n]);
            if matches!(
                class.as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            ) {
                return true.into();
            }
            let mut cloaked = 0u32;
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                &mut cloaked as *mut u32 as *mut _,
                std::mem::size_of::<u32>() as u32,
            )
            .is_ok()
                && cloaked != 0
            {
                return true.into();
            }
            let mut wr = RECT::default();
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                &mut wr as *mut RECT as *mut _,
                std::mem::size_of::<RECT>() as u32,
            )
            .is_err()
                && GetWindowRect(hwnd, &mut wr).is_err()
            {
                return true.into();
            }
            scan.most = scan.most.max(overlap(&wr, &scan.area));
            if scan.most >= COVERED {
                return false.into();
            }
        }
        true.into()
    }

    let mut area = RECT {
        left: r[0],
        top: r[1],
        right: r[0] + r[2],
        bottom: r[1] + r[3],
    };
    // Only the part outside the taskbar counts (a maximised window leaves
    // the taskbar's strip uncovered).
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let centre = POINT {
        x: r[0] + r[2] / 2,
        y: r[1] + r[3] / 2,
    };
    // SAFETY: plain Win32 queries.
    if unsafe {
        GetMonitorInfoW(
            MonitorFromPoint(centre, MONITOR_DEFAULTTONEAREST),
            &mut info,
        )
    }
    .as_bool()
    {
        let work = info.rcWork;
        let clipped = RECT {
            left: area.left.max(work.left),
            top: area.top.max(work.top),
            right: area.right.min(work.right),
            bottom: area.bottom.min(work.bottom),
        };
        if clipped.right > clipped.left && clipped.bottom > clipped.top {
            area = clipped;
        }
    }
    let mut scan = Scan {
        scene: HWND(scene.unwrap_or(0) as *mut _),
        area,
        own_pid: std::process::id(),
        most: 0.0,
    };
    // SAFETY: the callback only runs during this call; `scan` outlives it.
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&mut scan as *mut Scan as isize)) };
    scan.most >= COVERED
}

#[cfg(not(windows))]
pub fn desktop_covered(_scene: Option<isize>, _r: [i32; 4]) -> bool {
    false
}

#[cfg(test)]
mod foreground_tests {
    use super::overlaps_main;

    #[test]
    fn primary_overlap_distinguishes_adjacent_and_spanning_windows() {
        let primary = [0, 0, 1920, 1080];
        assert!(overlaps_main(primary, [0, 0, 1920, 1080]));
        assert!(overlaps_main(primary, [-100, 20, 300, 400]));
        assert!(!overlaps_main(primary, [-1920, 0, 0, 1080]));
        assert!(!overlaps_main(primary, [1920, 0, 3840, 1080]));
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_marker_is_seen_only_while_it_is_held() {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::CreateMutexW;
        use windows::core::HSTRING;
        let name = format!("glowtune-lite-test-{}", std::process::id());
        assert!(!marker_held(&name));
        let held = unsafe { CreateMutexW(None, false, &HSTRING::from(name.as_str())) }.unwrap();
        assert!(marker_held(&name));
        unsafe { CloseHandle(held) }.unwrap();
        assert!(!marker_held(&name));
    }
}
