//! Shows native lyrics off-screen, then hides them two ways and reports
//! whether the window is visible. `cargo run -p native_ui --example lyrics_hide`
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use native_ui::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GWL_EXSTYLE, GWL_STYLE, GetWindowLongPtrW, GetWindowThreadProcessId,
    IsWindowVisible, WS_CHILD, WS_EX_TOPMOST,
};
use windows::core::{PCWSTR, w};

fn windows(parent: Option<HWND>, class: PCWSTR) -> impl Iterator<Item = HWND> {
    let mut after = None;
    std::iter::from_fn(move || {
        let hwnd = unsafe { FindWindowExW(parent, after, class, PCWSTR::null()) }.ok()?;
        after = Some(hwnd);
        Some(hwnd)
    })
}

fn visible_windows() -> impl Iterator<Item = HWND> {
    let class = w!("GlowtuneNativeLyrics");
    let desktop_windows = windows(None, w!("Progman")).chain(windows(None, w!("WorkerW")));
    windows(None, class)
        .chain(desktop_windows.flat_map(move |parent| windows(Some(parent), class)))
        .filter(|hwnd| unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(*hwnd, Some(&mut pid));
            pid == std::process::id() && IsWindowVisible(*hwnd).as_bool()
        })
}

fn visible_window() -> Option<HWND> {
    visible_windows().next()
}

fn visible() -> bool {
    visible_window().is_some()
}

fn wait_for(mut ready: impl FnMut() -> bool, expectation: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ready() {
        assert!(Instant::now() < deadline, "{expectation}");
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn wall_check(mut state: LyricsState) {
    let wall = |hwnd: HWND| wallpaper_layer::is_attached(hwnd.0 as isize);
    let topmost =
        |hwnd| unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 };
    let floating = |hwnd| unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_CHILD.0 == 0 } && topmost(hwnd);
    let on_wall = |hwnd| {
        assert!(!topmost(hwnd), "wallpaper lyrics became topmost");
        assert!(wall(hwnd), "visible wallpaper lyrics escaped the desktop");
        true
    };
    state.wallpaper = true;
    assert!(set_lyrics(state.clone()));
    wait_for(
        || visible_window().is_some_and(on_wall),
        "wallpaper lyrics did not attach",
    );
    hide_lyrics();
    wait_for(|| !visible(), "wallpaper lyrics did not hide");
    assert!(set_lyrics(state.clone()));
    wait_for(
        || visible_window().is_some_and(on_wall),
        "wallpaper lyrics did not return to the desktop",
    );
    state.wallpaper = false;
    assert!(set_lyrics(state.clone()));
    wait_for(
        || visible_window().is_some_and(floating),
        "floating lyrics did not return to the top-level window",
    );
    hide_lyrics();
    wait_for(|| !visible(), "floating lyrics did not hide");
    assert!(set_lyrics(state));
    wait_for(
        || visible_window().is_some_and(floating),
        "floating lyrics did not reshow",
    );
    hide_lyrics();
    wait_for(
        || !visible(),
        "floating lyrics did not hide after the check",
    );
    println!(
        "Wallpaper lyrics stayed below the desktop icons and floating lyrics returned to top level."
    );
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter("native_ui=trace,lyrics_hide=info")
        .init();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs_f64()
        * 1000.0;
    let stars = std::env::args().any(|arg| arg == "--stars");
    let sample = "Clouds carry moonlight past the hills";
    let words = sample
        .split_whitespace()
        .enumerate()
        .map(|(i, text)| LyricWord {
            time_ms: 650.0 * i as f64,
            text: text.into(),
        })
        .collect::<Vec<_>>();
    let state = |shown| LyricsState {
        shown,
        editor_window: None,
        wallpaper: false,
        lines: Arc::from(vec![
            LyricLine {
                time_ms: 0.0,
                text: if stars { sample } else { "one" }.into(),
                words: if stars { words.clone() } else { Vec::new() },
            },
            LyricLine {
                time_ms: 60_000.0,
                text: "two".into(),
                words: Vec::new(),
            },
        ]),
        clock: LyricsClock {
            position_ms: if stars { 0.0 } else { 1000.0 },
            reported_at_ms: now,
            rate: 1.0,
            playing: true,
            duration_ms: None,
        },
        title: "Song".into(),
        artist: "Artist".into(),
        look: LyricsLook {
            style: if stars {
                LyricsStyle::Stars
            } else {
                LyricsStyle::Rise
            },
            align: LyricsAlign::Bottom,
            font: "Bricolage Grotesque".into(),
            size: 50.0,
            next_ratio: 0.56,
            colors: [[200, 160, 255], [120, 210, 255]],
            accent: [0x7f, 0xd6, 0xff],
        },
        place: LyricsBox {
            x: -32000,
            y: 0,
            width: 1200.0,
            height: 260.0,
            scale: 1.0,
        },
    };
    if std::env::args().any(|arg| arg == "--wall-check") {
        wall_check(state(true));
        return;
    }
    if std::env::args().any(|arg| arg == "--secondary-check") {
        let mut rain = state(true);
        rain.wallpaper = true;
        rain.look.style = LyricsStyle::Rain;
        let mut shards = rain.clone();
        shards.look.style = LyricsStyle::Shards;
        shards.place.x += 1920;
        set_secondary_lyrics(vec![("one".into(), rain.clone()), ("two".into(), shards)]);
        wait_for(
            || visible_windows().count() == 2,
            "two wallpaper lyric windows did not open",
        );
        assert!(visible_windows().all(|hwnd| wallpaper_layer::is_attached(hwnd.0 as isize)));
        set_secondary_lyrics(vec![("one".into(), rain)]);
        wait_for(
            || visible_windows().count() == 1,
            "removed display stayed visible",
        );
        set_secondary_lyrics(vec![]);
        wait_for(|| !visible(), "wallpaper lyrics did not close");
        println!("Verified independent wallpaper lyric windows and removal.");
        return;
    }
    let sleep = |ms| std::thread::sleep(Duration::from_millis(ms));
    set_lyrics(state(true));
    sleep(500);
    println!("shown:                 visible = {}", visible());
    hide_lyrics();
    sleep(300);
    println!("after hide_lyrics():   visible = {}", visible());
    set_lyrics(state(true));
    sleep(300);
    println!("shown again:           visible = {}", visible());
    set_lyrics(state(false));
    sleep(300);
    println!("after shown = false:   visible = {}", visible());
    // Same state many times (the gate does this every 500 ms): no frames.
    let s = state(true);
    set_lyrics(s.clone());
    sleep(if stars { 6000 } else { 1500 });
    tracing::info!("RESEND START");
    for _ in 0..40 {
        set_lyrics(s.clone());
        sleep(25);
    }
    tracing::info!("RESEND END");
    sleep(300);
    println!("re-sent the same state 40 times (see frame count in the log)");
}
