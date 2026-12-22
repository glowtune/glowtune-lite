//! Runs the real native scene window (off-screen unless SCENE_X/SCENE_Y are
//! set) and prints memory + CPU in Task Manager terms while the wall moves.
//! `cargo run --release -p native_ui --example scene_live -- <art.jpg> [art2.jpg]`
use std::sync::Arc;
use std::time::{Duration, Instant};

use native_ui::*;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

fn private_mb() -> f64 {
    let mut c = PROCESS_MEMORY_COUNTERS_EX2::default();
    unsafe {
        let _ = GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        );
    }
    c.PrivateWorkingSetSize as f64 / 1_048_576.0
}

fn cpu_secs() -> f64 {
    let (mut a, mut b, mut k, mut u) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    unsafe {
        let _ = GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut k, &mut u);
    }
    let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e7;
    t(k) + t(u)
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter("native_ui=debug")
        .init();
    let a: Vec<String> = std::env::args().skip(1).collect();
    let art1: Arc<[u8]> = Arc::from(std::fs::read(&a[0]).unwrap());
    let art2: Arc<[u8]> = a
        .get(1)
        .map(|p| Arc::from(std::fs::read(p).unwrap()))
        .unwrap_or(art1.clone());
    let pos = |k: &str| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(-32000)
    };
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1) as f64;
    let state = |art: &Arc<[u8]>, frozen| SceneState {
        shown: true,
        frozen,
        wallpaper: SceneWallpaper::Art,
        card: None,
        clock: None,
        palette: [[0xc9, 0xa7, 0xff], [0x7f, 0xd6, 0xff], [0xff, 0x9f, 0xc8]],
        art: Some(art.clone()),
        place: SceneBox {
            x: pos("SCENE_X"),
            y: pos("SCENE_Y"),
            width: 2560,
            height: 1392,
            scale: 1.0,
        },
    };
    let t0 = Instant::now();
    let say = |what: &str| {
        println!(
            "[{:6.2} s] {what:<40} {:6.1} MB",
            t0.elapsed().as_secs_f64(),
            private_mb()
        )
    };
    let sample = |what: &str, secs: u64| {
        let c0 = cpu_secs();
        std::thread::sleep(Duration::from_secs(secs));
        let pct = (cpu_secs() - c0) / secs as f64 / cores * 100.0;
        println!(
            "[{:6.2} s] {what:<40} {:6.1} MB  CPU {pct:.2} %",
            t0.elapsed().as_secs_f64(),
            private_mb()
        );
    };
    say("before");
    assert!(set_scene(state(&art1, false)));
    std::thread::sleep(Duration::from_millis(800));
    say("scene up (2560 x 1392)");
    sample("moving, 10 s", 10);
    assert!(set_scene(state(&art2, false)));
    sample("song change (cross-fade), 3 s", 3);
    set_scene(state(&art2, true));
    sample("frozen (covered), 5 s", 5);
    set_scene(state(&art2, false));
    sample("moving again, 5 s", 5);
    hide_scene();
    std::thread::sleep(Duration::from_millis(500));
    say("hidden");
    std::thread::sleep(Duration::from_secs(31));
    say("31 s hidden: released");
}
