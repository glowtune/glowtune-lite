//! Runs every shader wallpaper in the real (off-screen) scene window and
//! prints CPU and memory in Task Manager terms: moving with a kick every
//! half second, then frozen.
//! `cargo run --release -p native_ui --example scene_looks_live`
//! Add `-- --clock` to include an Outline clock and update its time and style while frozen.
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

fn test_cover() -> Vec<u8> {
    let (w, h) = (600u32, 600u32);
    let mut img = image::RgbaImage::new(w, h);
    for (x, y, p) in img.enumerate_pixels_mut() {
        let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
        // Warm top-left, cool bottom-right.
        let mut c = [
            (230.0 * (1.0 - fy) + 30.0 * fy) as u8,
            (90.0 + 80.0 * fx) as u8,
            (60.0 * (1.0 - fx) + 210.0 * fy) as u8,
        ];
        // A bright circle up and left of the middle (an "F" would be
        // better, but a circle off-centre already shows any flip).
        let d = ((fx - 0.35).powi(2) + (fy - 0.3).powi(2)).sqrt();
        if d < 0.16 {
            c = [250, 235, 120];
        }
        // Dark stripes along the bottom.
        if fy > 0.8 && (x / 12) % 2 == 0 {
            c = [20, 20, 30];
        }
        *p = image::Rgba([c[0], c[1], c[2], 255]);
    }
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter("native_ui=warn")
        .init();
    let art: Arc<[u8]> = Arc::from(test_cover());
    if std::env::args().any(|arg| arg == "--multiscreen") {
        multiscreen(art);
        return;
    }
    let with_clock = std::env::args().any(|arg| arg == "--clock");
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1) as f64;
    let looks = [
        ("silk", SceneWallpaper::Silk),
        ("water", SceneWallpaper::Water),
        ("frost", SceneWallpaper::Frost),
        ("mosaic", SceneWallpaper::Mosaic),
        ("halftone", SceneWallpaper::Halftone),
        ("dots", SceneWallpaper::Dots),
        ("living", SceneWallpaper::Living),
        ("aurora", SceneWallpaper::Aurora),
        ("ascii", SceneWallpaper::Ascii),
        ("caustics", SceneWallpaper::Caustics),
    ];
    for (name, wall) in looks {
        let state = |frozen| SceneState {
            shown: true,
            frozen,
            wallpaper: wall,
            card: None,
            clock: with_clock.then(|| SceneClock {
                style: ClockStyle::Outline,
                time: "10:28".into(),
                suffix: "AM".into(),
                date: "Sunday, December 20".into(),
                live: Default::default(),
                at: None,
                size: 100,
            }),
            palette: [[0xc9, 0x6a, 0x3f], [0x3f, 0x8f, 0xd6], [0xff, 0x9f, 0xc8]],
            art: Some(art.clone()),
            place: SceneBox {
                x: -32000,
                y: -32000,
                width: 1920,
                height: 1080,
                scale: 1.0,
            },
        };
        set_scene(state(false));
        std::thread::sleep(Duration::from_millis(1500));
        let (c0, t0) = (cpu_secs(), Instant::now());
        for _ in 0..8 {
            scene_kick(0.8);
            std::thread::sleep(Duration::from_millis(500));
        }
        let moving = (cpu_secs() - c0) / t0.elapsed().as_secs_f64() / cores * 100.0;
        let mut still = state(true);
        assert!(set_scene(still.clone()));
        std::thread::sleep(Duration::from_millis(500));
        let (c0, t0) = (cpu_secs(), Instant::now());
        std::thread::sleep(Duration::from_secs(3));
        let frozen = (cpu_secs() - c0) / t0.elapsed().as_secs_f64() / cores * 100.0;
        println!(
            "{name:<9} moving {moving:5.2} %   frozen {frozen:5.2} %   {:6.1} MB",
            private_mb()
        );
        if let Some(clock) = &mut still.clock {
            clock.time = "10:29".into();
            assert!(set_scene(still.clone()));
            std::thread::sleep(Duration::from_millis(500));
            still.clock.as_mut().expect("clock enabled").style = ClockStyle::Solid;
            assert!(set_scene(still));
            std::thread::sleep(Duration::from_millis(500));
            assert!(scene_available());
        }
    }
    hide_scene();
}

fn multiscreen(art: Arc<[u8]>) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GetWindowThreadProcessId, IsWindowVisible,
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

    fn wallpaper_windows(class: PCWSTR) -> usize {
        windows(None, w!("Progman"))
            .chain(windows(None, w!("WorkerW")))
            .flat_map(|parent| windows(Some(parent), class))
            .filter(|hwnd| unsafe {
                let mut pid = 0;
                GetWindowThreadProcessId(*hwnd, Some(&mut pid));
                pid == std::process::id() && IsWindowVisible(*hwnd).as_bool()
            })
            .count()
    }

    let states = |scene_count| {
        (0..scene_count)
            .map(|i| {
                (
                    i.to_string(),
                    SceneState {
                        shown: true,
                        frozen: false,
                        wallpaper: [SceneWallpaper::Silk, SceneWallpaper::Living][i],
                        card: None,
                        palette: [[150, 100, 170], [100, 123, 190], [225, 177, 225]],
                        art: Some(art.clone()),
                        clock: Some(SceneClock {
                            style: [ClockStyle::Outline, ClockStyle::Minimal][i],
                            time: "10:28".into(),
                            suffix: "AM".into(),
                            date: "Sunday, December 20".into(),
                            live: Default::default(),
                            at: None,
                            size: 100,
                        }),
                        place: SceneBox {
                            x: -32000 + 1920 * i as i32,
                            y: -32000,
                            width: 1920,
                            height: 1080,
                            scale: 1.0,
                        },
                    },
                )
            })
            .collect()
    };
    let wait = |count| {
        let end = Instant::now() + Duration::from_secs(8);
        while wallpaper_windows(w!("GlowtuneNativeScene")) != count {
            assert!(
                Instant::now() < end,
                "expected {count} secondary wallpaper surfaces"
            );
            std::thread::sleep(Duration::from_millis(30));
        }
    };
    set_secondary_scenes(states(2));
    wait(2);
    let c0 = cpu_secs();
    let t0 = Instant::now();
    for _ in 0..8 {
        scene_kick(0.8);
        std::thread::sleep(Duration::from_millis(500));
    }
    let cpus = std::thread::available_parallelism().map_or(1, |v| v.get()) as f64;
    println!(
        "Two 1080p scenes: {:.2}% CPU, {:.1} MiB private working set",
        (cpu_secs() - c0) / t0.elapsed().as_secs_f64() / cpus * 100.0,
        private_mb()
    );
    set_secondary_scenes(states(1));
    wait(1);
    hide_scene();
    wait(0);
    println!("Verified independent wallpaper workers and removal.");
}
