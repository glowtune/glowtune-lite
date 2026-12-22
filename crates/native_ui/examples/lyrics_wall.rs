//! Draws wallpaper lyrics at real screen sizes, to check the looks and
//! awkward lines.
//! `cargo run -p native_ui --example lyrics_wall -- <dir>`
use native_ui::{LyricsAlign, LyricsLook, LyricsMoment, LyricsStyle, render_lyrics_rgba};

fn main() {
    let dir = std::path::PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "lyrics-wall".into()),
    );
    std::fs::create_dir_all(&dir).unwrap();
    let line = "Clouds carry moonlight past the hills";
    let long =
        "We were running through the summer rain and nobody could ever tell us where to go tonight";
    let word = "Supercalifragilisticexpialidocioussupercalifragilistic";
    use LyricsStyle::*;
    // (name, line, style, size at 100 % x the user's setting, box)
    let cases = [
        ("bold-1440", line, Bold, 104.0, (1626.0, 705.0)),
        ("outline-1440", line, Outline, 104.0, (1626.0, 705.0)),
        ("sticker-1440", line, Sticker, 104.0, (1626.0, 705.0)),
        ("code-1440-125", line, Code, 69.6 * 1.25, (1626.0, 705.0)),
        (
            "outline-1080-145",
            line,
            Outline,
            84.5 * 1.45,
            (1872.0, 638.0),
        ),
        ("long", long, Outline, 104.0 * 1.1, (1626.0, 705.0)),
        ("one-word", word, Bold, 104.0, (1626.0, 705.0)),
        ("small-box", long, Bold, 104.0, (600.0, 200.0)),
        (
            "gurmukhi",
            "ਤੇਰੇ ਬਿਨਾ ਦਿਲ ਨਹੀਂ ਲੱਗਦਾ",
            Outline,
            104.0,
            (1626.0, 705.0),
        ),
        ("gap", "", Outline, 104.0, (1626.0, 705.0)),
        (
            "emoji",
            "Fire in the sky 🔥 tonight",
            Outline,
            104.0,
            (1626.0, 705.0),
        ),
    ];
    for (name, now, style, size, area) in cases {
        let look = LyricsLook {
            style,
            align: LyricsAlign::Center,
            font: "Bricolage Grotesque".into(),
            size,
            next_ratio: 0.36,
            colors: [[0xc9, 0xa7, 0xff], [0x7f, 0xd6, 0xff]],
            accent: [0x7f, 0xd6, 0xff],
        };
        let (w, h, px) = render_lyrics_rgba(
            now,
            Some("Every light a little heartbeat"),
            &look,
            area,
            1.0,
            LyricsMoment::Enter(2000.0),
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
        println!("{name} {w}x{h}");
    }
}
