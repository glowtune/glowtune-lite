//! Side-by-side check for the native pop-up: draws chosen moments of the
//! animation to PNGs (no window on screen).
//!
//! ```text
//! cargo run -p native_ui --example toast_png -- <out dir> [scale] [art.jpg]
//! ```
//! Each case is drawn at pop 0/60/130/260 ms and fade-out 150/300 ms, on the
//! same dark background the web reference uses.

use std::sync::Arc;

use native_ui::{Moment, ToastSpec, render_toast_rgba};

fn main() {
    let mut args = std::env::args().skip(1);
    let out = std::path::PathBuf::from(args.next().unwrap_or_else(|| "toast-out".into()));
    let scale: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let art: Option<Arc<[u8]>> = args
        .next()
        .map(|p| std::fs::read(p).expect("art file").into());
    std::fs::create_dir_all(&out).expect("out dir");

    let colors = [[0xc9, 0xa7, 0xff], [0x7f, 0xd6, 0xff]];
    let spec = |icon: &str, text: &str, level: Option<f32>, font: &str| ToastSpec {
        icon: icon.into(),
        text: text.into(),
        level,
        colors,
        art: None,
        font: font.into(),
    };
    let mut cases: Vec<(&str, ToastSpec)> = vec![
        (
            "volume",
            spec("volume", "Volume 45%", Some(0.45), "Instrument Sans"),
        ),
        (
            "lyrics",
            spec("lyrics", "Desktop lyrics on", None, "Instrument Sans"),
        ),
        (
            "long",
            spec(
                "preset",
                "Save a preset in the scene menu first, then try again",
                None,
                "Instrument Sans",
            ),
        ),
        (
            "accents",
            spec(
                "play",
                "Señorita · Dž Ōhashi — Łódź",
                None,
                "Instrument Sans",
            ),
        ),
        (
            "gurmukhi",
            spec("play", "ਤੇਰੇ ਬਿਨਾ ਦਿਲ ਨਹੀਂ", None, "Instrument Sans"),
        ),
        ("segoe", spec("sleep", "Sleep in 30 min", None, "Segoe UI")),
        (
            "georgia",
            spec("timing", "Lyrics 0.2 s earlier", None, "Georgia"),
        ),
    ];
    // Every icon the app sends, so a path D2D can't parse shows up here.
    for icon in [
        "pause", "next", "previous", "player", "scene", "card", "volume", "lyrics", "preset",
        "sleep", "timing",
    ] {
        cases.push((
            Box::leak(format!("icon-{icon}").into_boxed_str()),
            spec(icon, icon, None, "Instrument Sans"),
        ));
    }
    if let Some(a) = &art {
        cases.push((
            "art",
            ToastSpec {
                art: Some(a.clone()),
                ..spec("play", "Tere Bina", None, "Instrument Sans")
            },
        ));
    }
    let moments = [
        ("pop000", Moment::Pop(0.0)),
        ("pop060", Moment::Pop(60.0)),
        ("pop130", Moment::Pop(130.0)),
        ("pop260", Moment::Pop(260.0)),
        ("out150", Moment::Leave(150.0)),
        ("out300", Moment::Leave(300.0)),
    ];
    let t0 = std::time::Instant::now();
    for (name, s) in &cases {
        for (m, moment) in &moments {
            let (w, h, px) =
                render_toast_rgba(s, *moment, scale, [0x05, 0x04, 0x0a]).expect("render");
            let path = out.join(format!("{name}-{m}.png"));
            image::RgbaImage::from_raw(w, h, px)
                .expect("size")
                .save(&path)
                .expect("save");
        }
    }
    println!(
        "{} frames in {:.0} ms -> {}",
        cases.len() * moments.len(),
        t0.elapsed().as_secs_f64() * 1000.0,
        out.display()
    );
}
