//! Plays a made-up song through lyric styles on the wallpaper, to measure what
//! they cost. `cargo run --release -p native_ui --example lyrics_song_live --
//! <seconds each> <style>... [--paused] [--rounds N]`
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use native_ui::*;

const STYLES: [(&str, LyricsStyle, f32); 13] = {
    use LyricsStyle::*;
    [
        ("simple", Rise, 104.0),
        ("code", Code, 116.0),
        ("flow", Flow, 64.0),
        ("depth", Depth, 58.0),
        ("orbit", Orbit, 36.0),
        ("tags", Tags, 61.0),
        ("garden", Garden, 96.0),
        ("stack", Stack, 109.0),
        ("lens", Lens, 67.0),
        ("focus", Focus, 67.0),
        ("poster", Poster, 1050.0),
        ("messages", Messages, 23.0),
        ("spark", Spark, 56.0),
    ]
};

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let paused = args.iter().any(|a| a == "--paused");
    args.retain(|a| a != "--paused");
    let mut rounds = 1;
    if let Some(i) = args.iter().position(|a| a == "--rounds") {
        rounds = args[i + 1].parse().unwrap();
        args.drain(i..i + 2);
    }
    let each: u64 = args[0].parse().unwrap();
    let texts = [
        "Clouds carry moonlight past the hills",
        "Every light a little heartbeat",
        "We were running through the summer rain tonight",
        "Nobody could ever tell us where to go",
    ];
    // Three seconds a line, a word every 0.35 s, for long enough.
    let lines: Arc<[LyricLine]> = (0..120)
        .map(|i| {
            let text = texts[i % texts.len()];
            let at = i as f64 * 3000.0;
            LyricLine {
                time_ms: at,
                text: text.into(),
                words: text
                    .split_whitespace()
                    .enumerate()
                    .map(|(k, w)| LyricWord {
                        time_ms: at + 350.0 * k as f64,
                        text: w.into(),
                    })
                    .collect(),
            }
        })
        .collect();
    for round in 0..rounds {
        for name in &args[1..] {
            let &(_, style, size) = STYLES.iter().find(|s| s.0 == name).unwrap();
            println!("round {round}: {name}");
            let started = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs_f64()
                * 1000.0;
            let state = LyricsState {
                shown: true,
                editor_window: None,
                wallpaper: true,
                lines: lines.clone(),
                clock: LyricsClock {
                    position_ms: 3200.0,
                    reported_at_ms: started,
                    rate: 1.0,
                    playing: !paused,
                    duration_ms: Some(360_000.0),
                },
                title: "Night Drive".into(),
                artist: "The Examples".into(),
                look: LyricsLook {
                    style,
                    align: LyricsAlign::Center,
                    font: "Bricolage Grotesque".into(),
                    size,
                    next_ratio: 0.36,
                    colors: [[176, 82, 255], [76, 190, 240]],
                    accent: [40, 120, 90],
                },
                place: LyricsBox {
                    x: 540,
                    y: 500,
                    width: 1480.0,
                    height: 440.0,
                    scale: 1.0,
                },
            };
            let end = Instant::now() + Duration::from_secs(each);
            while Instant::now() < end {
                set_lyrics(state.clone());
                scene_kick(1.0);
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    }
    hide_lyrics();
    std::thread::sleep(Duration::from_millis(500));
}
