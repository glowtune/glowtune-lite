//! Renders every shader wallpaper to PNGs (a still moment and a kick), for
//! checking the ports by eye.
//! `cargo run -p native_ui --example scene_looks -- <dir> [art.png|jpg] [width height scale]`
//! `cargo run -p native_ui --example scene_looks -- --clocks <dir> [width height scale]`
//! `cargo run -p native_ui --example scene_looks -- --sizes <dir> [width height scale]`
//! draws every clock and art card at the smallest, usual and biggest size.
//! Without an art file it makes a test cover (colour blocks, a face-like
//! circle and fine stripes: easy to spot a flipped or stretched picture).
use std::sync::Arc;

use native_ui::{
    ClockStyle, SceneBox, SceneClock, SceneState, SceneWallpaper, render_scene_rgba,
    render_scene_rgba_kick,
};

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
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.first().is_some_and(|arg| arg == "--clocks") {
        render_clocks(&a[1..]);
        return;
    }
    if a.first().is_some_and(|arg| arg == "--sizes") {
        render_sizes(&a[1..]);
        return;
    }
    let dir = std::path::PathBuf::from(&a[0]);
    let art: Arc<[u8]> = match a.get(1).filter(|p| !p.is_empty() && *p != "-") {
        Some(p) => Arc::from(std::fs::read(p).expect("art")),
        None => Arc::from(test_cover()),
    };
    let w: u32 = a.get(2).and_then(|v| v.parse().ok()).unwrap_or(1600);
    let h: u32 = a.get(3).and_then(|v| v.parse().ok()).unwrap_or(900);
    let scale: f32 = a.get(4).and_then(|v| v.parse().ok()).unwrap_or(1.0);
    std::fs::create_dir_all(&dir).unwrap();
    let t0 = std::time::Instant::now();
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
    let mut n = 0;
    for (name, wall) in looks {
        let s = SceneState {
            shown: true,
            frozen: false,
            wallpaper: wall,
            card: None,
            clock: None,
            palette: [[0xc9, 0x6a, 0x3f], [0x3f, 0x8f, 0xd6], [0xff, 0x9f, 0xc8]],
            art: Some(art.clone()),
            place: SceneBox {
                x: 0,
                y: 0,
                width: w,
                height: h,
                scale,
            },
        };
        for (moment, kick) in [("t10", None), ("kick", Some(0.25f32))] {
            let r = match kick {
                None => render_scene_rgba(&s, 10.0),
                Some(k) => render_scene_rgba_kick(&s, 10.0, k),
            };
            let (pw, ph, px) = match r {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("{name}: {e}");
                    continue;
                }
            };
            image::save_buffer(
                dir.join(format!("{name}-{moment}.png")),
                &px,
                pw,
                ph,
                image::ColorType::Rgba8,
            )
            .unwrap();
            n += 1;
        }
    }
    println!(
        "{n} frames in {} ms -> {}",
        t0.elapsed().as_millis(),
        dir.display()
    );
}

/// One sheet for the clocks and one for the cards: a row each, small to big.
fn render_sizes(args: &[String]) {
    let dir = std::path::Path::new(args.first().expect("output directory"));
    let width = args.get(1).map_or(1920, |v| v.parse().expect("width"));
    let height = args.get(2).map_or(1080, |v| v.parse().expect("height"));
    let scale = args.get(3).map_or(1.0, |v| v.parse().expect("scale"));
    std::fs::create_dir_all(dir).expect("output directory");
    let art: Arc<[u8]> = Arc::from(test_cover());
    let state = |clock, card| SceneState {
        shown: true,
        frozen: true,
        wallpaper: SceneWallpaper::Cover,
        card,
        clock,
        palette: [[0xc9, 0x6a, 0x3f], [0x3f, 0x8f, 0xd6], [0xff, 0x9f, 0xc8]],
        art: Some(art.clone()),
        place: SceneBox {
            x: 0,
            y: 0,
            width,
            height,
            scale,
        },
    };
    let sheet = |name: &str, rows: Vec<Box<dyn Fn(u16) -> SceneState>>| {
        let (tw, th) = (width / 4, height / 4);
        let mut out = image::RgbaImage::new(tw * 3, th * rows.len() as u32);
        for (row, make) in rows.iter().enumerate() {
            for (column, size) in [50u16, 100, 300].into_iter().enumerate() {
                let (w, h, px) = render_scene_rgba(&make(size), 0.0).expect("render");
                let full = image::RgbaImage::from_raw(w, h, px).expect("pixels");
                let small = image::imageops::thumbnail(&full, tw - 4, th - 4);
                let (x, y) = (column as u32 * tw, row as u32 * th);
                image::imageops::replace(&mut out, &small, x.into(), y.into());
            }
        }
        out.save(dir.join(name)).expect("save");
    };
    let clocks = [
        ClockStyle::Outline,
        ClockStyle::Solid,
        ClockStyle::Minimal,
        ClockStyle::Flip,
        ClockStyle::Dial,
        ClockStyle::Ring,
    ];
    sheet(
        "sizes-clocks.png",
        clocks
            .into_iter()
            .map(|style| {
                let make = move |size| {
                    let clock = SceneClock {
                        style,
                        time: "10:28".into(),
                        suffix: "AM".into(),
                        date: "Sunday, December 20".into(),
                        at: None,
                        size,
                        live: native_ui::ClockLive {
                            hands: [10, 28, 42],
                            progress: 620,
                            title: "A song with a fairly long title".into(),
                        },
                    };
                    state(Some(clock), None)
                };
                Box::new(make) as Box<dyn Fn(u16) -> SceneState>
            })
            .collect(),
    );
    use native_ui::ArtLook as L;
    let looks = [
        L::Tilt,
        L::Print,
        L::Vinyl,
        L::Glow,
        L::Cassette,
        L::Cd,
        L::Polaroid,
        L::Stack,
    ];
    sheet(
        "sizes-cards.png",
        looks
            .into_iter()
            .map(|look| {
                let cover = art.clone();
                let make = move |size| {
                    let card = native_ui::SceneCard {
                        look,
                        place: native_ui::CardPlace::Right,
                        title: "A song with a title".into(),
                        artist: "An artist".into(),
                        art: Some(cover.clone()),
                        seq: 1,
                        playing: false,
                        at: None,
                        size,
                    };
                    state(None, Some(card))
                };
                Box::new(make) as Box<dyn Fn(u16) -> SceneState>
            })
            .collect(),
    );
    println!("size sheets -> {}", dir.display());
}

fn render_clocks(args: &[String]) {
    let dir = std::path::Path::new(args.first().expect("clock output directory"));
    let width = args.get(1).map_or(1600, |v| v.parse().expect("width"));
    let height = args.get(2).map_or(900, |v| v.parse().expect("height"));
    let scale = args.get(3).map_or(1.0, |v| v.parse().expect("scale"));
    std::fs::create_dir_all(dir).expect("clock output directory");
    let mut state = SceneState {
        shown: true,
        frozen: true,
        wallpaper: SceneWallpaper::Cover,
        card: None,
        clock: None,
        palette: [[0xc9, 0x6a, 0x3f], [0x3f, 0x8f, 0xd6], [0xff, 0x9f, 0xc8]],
        art: Some(Arc::from(test_cover())),
        place: SceneBox {
            x: 0,
            y: 0,
            width,
            height,
            scale,
        },
    };
    let (_, _, base) = render_scene_rgba(&state, 0.0).expect("wallpaper without clock");
    let mut last = None;
    for (name, style) in [
        ("outline", ClockStyle::Outline),
        ("solid", ClockStyle::Solid),
        ("minimal", ClockStyle::Minimal),
        ("flip", ClockStyle::Flip),
        ("dial", ClockStyle::Dial),
        ("ring", ClockStyle::Ring),
    ] {
        state.clock = Some(SceneClock {
            style,
            time: "10:28".into(),
            suffix: "AM".into(),
            date: "Sunday, December 20".into(),
            at: None,
            size: 100,
            live: native_ui::ClockLive {
                hands: [10, 28, 42],
                progress: 620,
                title: "A song with a fairly long title".into(),
            },
        });
        let (w, h, rgba) = render_scene_rgba(&state, 0.0).expect("clock render");
        assert_ne!(&rgba, &base, "clock {name} must change the wallpaper");
        assert_ne!(
            Some(&rgba),
            last.as_ref(),
            "clock {name} must look distinct"
        );
        image::save_buffer(
            dir.join(format!("clock-{name}.png")),
            &rgba,
            w,
            h,
            image::ColorType::Rgba8,
        )
        .expect("save clock PNG");
        last = Some(rgba);
    }
}
