//! Draws desktop-lyrics frames to PNGs for the side-by-side check.
//! `cargo run -p native_ui --example lyrics_png -- <dir> [scale]`
use native_ui::{LyricsAlign, LyricsLook, LyricsMoment, LyricsStyle, render_lyrics_rgba};

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = std::path::PathBuf::from(args.next().unwrap_or_else(|| "lyrics-check".into()));
    let scale: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(1.0);
    std::fs::create_dir_all(&dir).unwrap();
    let look = |style| LyricsLook {
        style,
        align: LyricsAlign::Bottom,
        font: "Bricolage Grotesque".into(),
        size: 50.0,
        next_ratio: 0.56,
        colors: [[0xc9, 0xa7, 0xff], [0x7f, 0xd6, 0xff]],
        accent: [0x7f, 0xd6, 0xff],
    };
    // Keep in step with tools/lyrics-ref.cjs.
    let cases: &[(&str, &str, Option<&str>, LyricsStyle, LyricsMoment)] = &[
        (
            "stars-form",
            "Clouds carry moonlight past the hills",
            None,
            LyricsStyle::Stars,
            LyricsMoment::Enter(230.0),
        ),
        (
            "stars-thread",
            "Clouds carry moonlight past the hills",
            None,
            LyricsStyle::Stars,
            LyricsMoment::Stars {
                elapsed_ms: 830.0,
                duration_ms: 4000.0,
            },
        ),
        (
            "stars-rest",
            "Clouds carry moonlight past the hills",
            None,
            LyricsStyle::Stars,
            LyricsMoment::Stars {
                elapsed_ms: 3500.0,
                duration_ms: 4000.0,
            },
        ),
        (
            "stars-drift",
            "Clouds carry moonlight past the hills",
            None,
            LyricsStyle::Stars,
            LyricsMoment::Leave(260.0),
        ),
        (
            "stars-gap",
            "",
            None,
            LyricsStyle::Stars,
            LyricsMoment::Stars {
                elapsed_ms: 1800.0,
                duration_ms: 4000.0,
            },
        ),
        (
            "rain-drop",
            "Clouds carry moonlight past the hills",
            Some("Every light a little heartbeat"),
            LyricsStyle::Rain,
            LyricsMoment::Enter(460.0),
        ),
        (
            "shards-assemble",
            "Clouds carry moonlight past the hills",
            Some("Every light a little heartbeat"),
            LyricsStyle::Shards,
            LyricsMoment::Enter(540.0),
        ),
        (
            "code-decode",
            "Clouds carry moonlight past the hills",
            Some("Every light a little heartbeat"),
            LyricsStyle::Code,
            LyricsMoment::Enter(510.0),
        ),
        (
            "melt-brush",
            "Clouds carry moonlight past the hills",
            Some("Every light a little heartbeat"),
            LyricsStyle::Melt,
            LyricsMoment::Enter(455.0),
        ),
        (
            "bold-rise",
            "I can feel the city breathing in the dark",
            Some("Every light a little heartbeat"),
            LyricsStyle::Bold,
            LyricsMoment::Enter(230.0),
        ),
        (
            "outline-hollow",
            "Clouds carry moonlight past the hills",
            Some("Every light a little heartbeat"),
            LyricsStyle::Outline,
            LyricsMoment::Enter(800.0),
        ),
        (
            "sticker-stack",
            "Clouds carry moonlight past the hills",
            Some("Every light a little heartbeat"),
            LyricsStyle::Sticker,
            LyricsMoment::Enter(800.0),
        ),
        (
            "rise-rest",
            "I can feel the city breathing in the dark",
            Some("every light a little heartbeat"),
            LyricsStyle::Rise,
            LyricsMoment::Enter(1000.0),
        ),
        (
            "rise-enter200",
            "I can feel the city breathing in the dark",
            Some("every light a little heartbeat"),
            LyricsStyle::Rise,
            LyricsMoment::Enter(200.0),
        ),
        (
            "rise-leave150",
            "I can feel the city breathing in the dark",
            Some("every light a little heartbeat"),
            LyricsStyle::Rise,
            LyricsMoment::Leave(150.0),
        ),
        (
            "wrap",
            "We were running through the summer rain and nobody could ever tell us where to go tonight",
            Some("oh oh"),
            LyricsStyle::Rise,
            LyricsMoment::Enter(1000.0),
        ),
        (
            "gurmukhi",
            "ਤੇਰੇ ਬਿਨਾ ਦਿਲ ਨਹੀਂ ਲੱਗਦਾ",
            Some("ਸੋਹਣਿਆ ਵੇ"),
            LyricsStyle::Rise,
            LyricsMoment::Enter(1000.0),
        ),
        (
            "gap",
            "",
            Some("next one"),
            LyricsStyle::Rise,
            LyricsMoment::Enter(1000.0),
        ),
        (
            "karaoke30",
            "I can feel the city breathing in the dark",
            Some("every light a little heartbeat"),
            LyricsStyle::Karaoke,
            LyricsMoment::Fill(0.3),
        ),
        (
            "karaoke70",
            "I can feel the city breathing in the dark",
            None,
            LyricsStyle::Karaoke,
            LyricsMoment::Fill(0.7),
        ),
    ];
    for (name, now, next, style, moment) in cases {
        let (w, h, px) = render_lyrics_rgba(
            now,
            *next,
            &look(*style),
            (1200.0, 260.0),
            scale,
            *moment,
            [0x05, 0x04, 0x0a],
        )
        .unwrap();
        image::save_buffer(
            dir.join(format!("{name}.png")),
            &px,
            w,
            h,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    println!("{} frames -> {}", cases.len(), dir.display());
}
