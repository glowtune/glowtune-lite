//! Runs each album art card in the real native scene, off-screen: a song
//! change, a pause and a cover-up, printing memory and CPU as it goes.
//! `cargo run --release -p native_ui --example card_live -- <art.png|jpg>`
use std::sync::Arc;
use std::time::Duration;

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
    let mut times = [FILETIME::default(); 4];
    let [a, b, k, u] = &mut times;
    unsafe {
        let _ = GetProcessTimes(GetCurrentProcess(), a, b, k, u);
    }
    let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e7;
    t(times[2]) + t(times[3])
}

fn sample(what: &str, ms: u64) {
    let c0 = cpu_secs();
    std::thread::sleep(Duration::from_millis(ms));
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
    let pct = (cpu_secs() - c0) / (ms as f64 / 1000.0) / cores * 100.0;
    println!("{what:<34} {:6.1} MB  CPU {pct:.2} %", private_mb());
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter("native_ui=warn")
        .init();
    let path = std::env::args().nth(1).expect("a cover picture");
    let art: Arc<[u8]> = Arc::from(std::fs::read(path).expect("art"));
    let state = |look: Option<ArtLook>, seq: u64, playing: bool, frozen: bool| SceneState {
        shown: true,
        frozen,
        wallpaper: SceneWallpaper::Cover,
        clock: None,
        palette: [[0xc9, 0x6a, 0x3f], [0x3f, 0x8f, 0xd6], [0xff, 0x9f, 0xc8]],
        art: Some(art.clone()),
        place: SceneBox {
            x: -32000,
            y: -32000,
            width: 2560,
            height: 1392,
            scale: 1.0,
        },
        card: look.map(|look| SceneCard {
            look,
            place: CardPlace::Left,
            title: format!("Song number {seq}"),
            artist: "The artist".into(),
            art: Some(art.clone()),
            seq,
            playing,
            at: None,
            size: 100,
        }),
    };
    assert!(set_scene(state(None, 0, true, false)));
    sample("no card", 3000);
    let looks = [
        ArtLook::Tilt,
        ArtLook::Print,
        ArtLook::Vinyl,
        ArtLook::Glow,
        ArtLook::Cassette,
        ArtLook::Cd,
        ArtLook::Polaroid,
        ArtLook::Stack,
    ];
    let mut seq = 0;
    for look in looks {
        seq += 1;
        set_scene(state(Some(look), seq, true, false));
        sample(&format!("{look:?}"), 1500);
        seq += 1;
        set_scene(state(Some(look), seq, true, false));
        sample(&format!("{look:?}: song change"), 2500);
        set_scene(state(Some(look), seq, false, false));
        sample(&format!("{look:?}: paused"), 500);
        set_scene(state(Some(look), seq, true, true));
        sample(&format!("{look:?}: covered"), 500);
    }
    // Two changes inside one swap, then the music ends.
    set_scene(state(Some(ArtLook::Cd), seq + 1, true, false));
    sample("quick change", 200);
    set_scene(state(Some(ArtLook::Cd), seq + 2, true, false));
    sample("quick change again", 2000);
    set_scene(state(None, 0, true, false));
    sample("card off", 3000);
    assert!(scene_available(), "the native scene failed");
    println!("the native scene stayed up");
}
