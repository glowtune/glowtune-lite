//! Draws the song-wide lyric styles at a few moments of a made-up song, over
//! a box like the wallpaper's on a 2560×1440 screen.
//! `cargo run --release -p native_ui --example lyrics_song -- <dir> [style]`
use native_ui::{LyricLine, LyricsAlign, LyricsLook, LyricsStyle, render_song_rgba};

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = std::path::PathBuf::from(args.next().unwrap_or_else(|| "lyrics-song".into()));
    let only = args.next();
    std::fs::create_dir_all(&dir).unwrap();
    let text = [
        (1.0, "Clouds carry moonlight past the hills"),
        (5.0, "Every light a little heartbeat"),
        (9.0, "We were running through the summer rain tonight"),
        (13.0, ""),
        (24.0, "Nobody could ever tell us where to go"),
        (28.0, "ਤੇਰੇ ਬਿਨਾ ਦਿਲ ਨਹੀਂ ਲੱਗਦਾ"),
        (32.0, "Supercalifragilisticexpialidocious"),
        (35.0, "أغنية جميلة في الليل"),
        (38.0, "夜の街を歩きながら君を思い出していた"),
        (42.0, "Go"),
        (43.0, "go go now"),
        (44.0, "Fire in the sky tonight"),
    ];
    let lines: Vec<LyricLine> = text
        .iter()
        .map(|&(at, text)| LyricLine {
            time_ms: at * 1000.0,
            text: text.into(),
            words: Vec::new(),
        })
        .collect();
    use LyricsStyle::*;
    // (name, style, main size on this screen, how far the style reaches past
    // the box: sides, above, below)
    let styles = [
        ("flow", Flow, 64.0, (0.0, 0.30, 0.30)),
        ("depth", Depth, 58.0, (0.06, 0.15, 0.15)),
        ("orbit", Orbit, 36.0, (0.05, 0.20, 0.20)),
        ("tags", Tags, 60.9, (0.05, 0.30, 0.25)),
        ("garden", Garden, 96.0, (0.08, 0.22, 0.22)),
        ("stack", Stack, 108.8, (0.12, 0.55, 0.25)),
        ("lens", Lens, 66.6, (0.06, 0.40, 0.40)),
        ("focus", Focus, 66.6, (0.06, 0.40, 0.40)),
        ("poster", Poster, 1050.0, (0.0, 0.25, 0.25)),
        ("messages", Messages, 23.0, (0.0, 0.45, 0.10)),
        ("spark", Spark, 56.0, (0.31, 0.83, 0.83)),
    ];
    // (name, song time, box)
    let moments = [
        ("a", 2.4, (1500.0, 440.0)),
        ("b", 11.3, (1500.0, 440.0)),
        ("c", 25.9, (1500.0, 440.0)),
        ("pa", 29.9, (1500.0, 440.0)),
        ("long", 33.6, (1500.0, 440.0)),
        ("rtl", 36.9, (1500.0, 440.0)),
        ("cjk", 40.0, (1500.0, 440.0)),
        ("fast", 43.6, (1500.0, 440.0)),
        ("small", 11.3, (600.0, 240.0)),
    ];
    if std::env::var_os("SIZES").is_some() {
        // The app's own sizes at 160 % on a 2560x1440 screen and 145 % on
        // 1920x1080, with the window reaching past the box but not the screen.
        let screens = [
            (
                "big",
                (2560.0_f32, 1440.0_f32),
                1.6,
                [196.0_f32, 309.0, 2302.0, 1014.0],
            ),
            (
                "other",
                (1920.0, 1080.0),
                1.45,
                [24.0, 221.0, 1872.0, 638.0],
            ),
        ];
        for (name, style, _, (side, above, below)) in styles {
            if only.as_deref().is_some_and(|o| o != name) {
                continue;
            }
            for (screen, (vw, vh), k, [x, y, w, h]) in screens {
                let area = (vh * 0.46_f32).clamp(260.0, 580.0);
                let wide = vw * 0.5;
                let size = k * match name {
                    "flow" => (vw * 0.029).clamp(30.0, 64.0),
                    "depth" => (area * 0.10).min(wide * 0.072).clamp(26.0, 92.0),
                    "orbit" => area * 0.062,
                    "tags" => (area * 0.105).min(wide * 0.076).clamp(30.0, 104.0),
                    "garden" => (wide * 0.075).clamp(26.0, 96.0),
                    "stack" => (wide * 0.085).min(area * 0.3).clamp(40.0, 150.0),
                    "lens" | "focus" => (wide * 0.052).min(area * 0.22).clamp(26.0, 78.0),
                    "poster" => (wide * 0.82).min(area * 1.9).min(1100.0),
                    "messages" => (vw * 0.015).clamp(17.0, 23.0),
                    _ => (wide * 0.05).clamp(22.0, 56.0),
                };
                let left = if name == "spark" {
                    0.0
                } else {
                    (x - w * side).max(0.0)
                };
                let top = if name == "spark" {
                    0.0
                } else {
                    (y - h * above).max(0.0)
                };
                let right = if name == "spark" {
                    vw
                } else {
                    (x + w + w * side).min(vw)
                };
                let bottom = if name == "spark" {
                    vh
                } else {
                    (y + h + h * below).min(vh)
                };
                for (moment, t, _) in moments.into_iter().filter(|m| m.0 != "small") {
                    let look = LyricsLook {
                        style,
                        align: LyricsAlign::Center,
                        font: "Bricolage Grotesque".into(),
                        size,
                        next_ratio: 0.36,
                        colors: [[0xc9, 0x7b, 0xff], [0x4f, 0xc6, 0xff]],
                        accent: [0x3c, 0xb8, 0x6a],
                    };
                    let (pw, ph, px) = render_song_rgba(
                        &lines,
                        &look,
                        ("Night Drive", "The Examples"),
                        (right - left, bottom - top),
                        [x - left, y - top, w, h],
                        1.0,
                        t,
                        [0x0b, 0x09, 0x16],
                    )
                    .unwrap_or_else(|e| panic!("{name} {moment}: {e}"));
                    image::save_buffer(
                        dir.join(format!("{screen}-{name}-{moment}.png")),
                        &px,
                        pw,
                        ph,
                        image::ColorType::Rgba8,
                    )
                    .unwrap();
                }
            }
        }
        return;
    }
    for (name, style, size, (side, above, below)) in styles {
        if only.as_deref().is_some_and(|o| o != name) {
            continue;
        }
        for (moment, t, (w, h)) in moments {
            let look = LyricsLook {
                style,
                align: LyricsAlign::Center,
                font: "Bricolage Grotesque".into(),
                size: if w < 1000.0 { size * 0.45 } else { size },
                next_ratio: 0.36,
                colors: [[0xc9, 0x7b, 0xff], [0x4f, 0xc6, 0xff]],
                accent: [0x3c, 0xb8, 0x6a],
            };
            let surface = (w * (1.0 + 2.0 * side), h * (1.0 + above + below));
            let started = std::time::Instant::now();
            let (pw, ph, px) = render_song_rgba(
                &lines,
                &look,
                ("Night Drive", "The Examples"),
                surface,
                [w * side, h * above, w, h],
                1.0,
                t,
                [0x0b, 0x09, 0x16],
            )
            .unwrap_or_else(|e| panic!("{name} {moment}: {e}"));
            image::save_buffer(
                dir.join(format!("{name}-{moment}.png")),
                &px,
                pw,
                ph,
                image::ColorType::Rgba8,
            )
            .unwrap();
            println!("{name}-{moment} {pw}x{ph} {:?}", started.elapsed());
        }
    }
}
