//! Shuffle: on every new song, each section you switched on picks one of its
//! ticked looks at random (never the same one twice in a row when two or more
//! are ticked). Each screen has its own switches and ticks. Only those are
//! saved. Nothing is remembered per song.
//!
//! Glowtune's own rules (`shuffle.rs` in the main app), for Lite's sections.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::settings::{ART_CARDS, BACKGROUNDS, CLOCKS, GLOW_SHAPES, Settings, WALL_STYLES};

/// One section's shuffle: whether it rolls on a new song, and its rotation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Section {
    pub on: bool,
    pub picks: Vec<String>,
}

/// The sections that can shuffle.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Shuffle {
    pub lyrics: Section,
    pub wallpaper: Section,
    pub light: Section,
    pub clock: Section,
    pub art: Section,
}

const MOTIONS: [&str; 3] = ["rise", "still", "karaoke"];

/// The lyric looks as the pickers name them: the plain look counts once for
/// each of its three motions.
fn lyric_look_ok(v: &str) -> bool {
    MOTIONS.contains(&v) || (v != "simple" && WALL_STYLES.contains(&v))
}

/// A screen that has never had Shuffle touched.
pub static OFF: Shuffle = {
    const OFF: Section = Section {
        on: false,
        picks: Vec::new(),
    };
    Shuffle {
        lyrics: OFF,
        wallpaper: OFF,
        light: OFF,
        clock: OFF,
        art: OFF,
    }
};

impl Shuffle {
    /// Drops unknown or repeated looks, so a bad file can't break a roll.
    pub fn sanitize(&mut self) {
        fn clean(s: &mut Section, ok: impl Fn(&str) -> bool) {
            let mut seen = Vec::<String>::new();
            for p in s.picks.drain(..) {
                if ok(&p) && !seen.contains(&p) {
                    seen.push(p);
                }
            }
            s.picks = seen;
        }
        clean(&mut self.lyrics, lyric_look_ok);
        clean(&mut self.wallpaper, |v| {
            v != "none" && BACKGROUNDS.contains(&v)
        });
        clean(&mut self.light, |v| GLOW_SHAPES.contains(&v));
        clean(&mut self.clock, |v| v != "none" && CLOCKS.contains(&v));
        clean(&mut self.art, |v| v != "none" && ART_CARDS.contains(&v));
    }

    fn any(&self) -> bool {
        self.lyrics.on || self.wallpaper.on || self.light.on || self.clock.on || self.art.on
    }
}

/// A cheap random number (nothing here needs to be unpredictable).
pub fn random() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0x9E37_79B9_7F4A_7C15);
    let n = COUNTER.fetch_add(0xA076_1D64_78BD_642F, Ordering::Relaxed);
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(1);
    let mut x = n ^ t.rotate_left(17) ^ 0xD6E8_FEB8_6659_FD93;
    x ^= x >> 33;
    x = x.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    x ^= x >> 33;
    x = x.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    x ^ (x >> 33)
}

/// One of `picks`, but not `current` when there is a choice. None when
/// nothing is ticked.
pub fn choose<'a>(picks: &'a [String], current: &str, r: u64) -> Option<&'a str> {
    let others = picks.iter().filter(|p| p.as_str() != current).count();
    if others == 0 {
        return picks.first().map(String::as_str);
    }
    picks
        .iter()
        .filter(|p| p.as_str() != current)
        .nth((r % others as u64) as usize)
        .map(String::as_str)
}

/// Gives every section that is switched on its next look, on each connected
/// screen (`screens`: its display id, and whether it is the main one). Each
/// screen picks for itself. The glow is one for all of them.
pub fn roll(settings: &mut Settings, screens: &[(&str, bool)], mut random: impl FnMut() -> u64) {
    for &(id, primary) in screens {
        roll_screen(settings, id, primary, &mut random);
    }
    if settings.shuffle.light.on
        && let Some(look) = choose(
            &settings.shuffle.light.picks,
            &settings.glow_shape,
            random(),
        )
    {
        settings.glow_shape = look.into();
    }
}

fn roll_screen(settings: &mut Settings, id: &str, primary: bool, random: &mut impl FnMut() -> u64) {
    let shuffle = settings.shuffle_of(id, primary);
    if id.is_empty() || !shuffle.any() {
        return;
    }
    let shuffle = shuffle.clone();
    let now = settings.wall_settings(id).into_owned();
    let mut patch = serde_json::Map::new();
    if shuffle.lyrics.on {
        let current = if now.lyrics_style == "simple" {
            &now.lyrics_motion
        } else {
            &now.lyrics_style
        };
        if let Some(look) = choose(&shuffle.lyrics.picks, current, random()) {
            if MOTIONS.contains(&look) {
                patch.insert("lyricsStyle".into(), "simple".into());
                patch.insert("lyricsMotion".into(), look.into());
            } else {
                patch.insert("lyricsStyle".into(), look.into());
            }
        }
    }
    if shuffle.wallpaper.on
        && let Some(look) = choose(&shuffle.wallpaper.picks, &now.wall_background, random())
    {
        patch.insert("wallBackground".into(), look.into());
    }
    if shuffle.clock.on
        && let Some(look) = choose(&shuffle.clock.picks, &now.wall_clock, random())
    {
        patch.insert("wallClock".into(), look.into());
    }
    if shuffle.art.on
        && let Some(look) = choose(&shuffle.art.picks, &now.art_card, random())
    {
        patch.insert("artCard".into(), look.into());
    }
    if !patch.is_empty()
        && let Err(error) = settings.apply_display_patch(id, &patch.into())
    {
        tracing::warn!("shuffle: {error}");
    }
}

/// Players often send a title first and the artist a moment later.
pub const SETTLE: Duration = Duration::from_millis(900);

/// Notices a new song once: not on pause and resume, not when late details
/// arrive, and not on the way back from another app's sound.
#[derive(Default)]
pub struct Watch {
    pending: Option<(String, String, String, Instant)>,
    /// The last song seen from each app.
    seen: BTreeMap<String, (String, String)>,
}

impl Watch {
    pub fn new_song(&mut self, app: &str, title: &str, artist: &str, now: Instant) -> bool {
        if title.is_empty() {
            self.pending = None;
            return false;
        }
        let since = match &self.pending {
            Some((a, t, r, since)) if a == app && t == title && r == artist => *since,
            _ => {
                self.pending = Some((app.into(), title.into(), artist.into(), now));
                now
            }
        };
        if now.duration_since(since) < SETTLE {
            return false;
        }
        if self
            .seen
            .get(app)
            .is_some_and(|(t, r)| t == title && r == artist)
        {
            return false;
        }
        self.seen.insert(app.into(), (title.into(), artist.into()));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn never_repeats_with_two_or_more() {
        let picks = v(&["a", "b", "c"]);
        for r in 0..200u64 {
            assert_ne!(choose(&picks, "b", r), Some("b"));
        }
        assert_eq!(choose(&v(&["x", "y"]), "x", 7), Some("y"));
        assert_eq!(choose(&v(&["a"]), "a", 7), Some("a"));
        assert_eq!(choose(&[], "a", 7), None);
    }

    #[test]
    fn sanitize_drops_unknown_and_repeats() {
        let mut s = Shuffle::default();
        s.lyrics.picks = v(&["bold", "bold", "nope", "simple", "karaoke"]);
        s.clock.picks = v(&["none", "flip"]);
        s.sanitize();
        assert_eq!(s.lyrics.picks, v(&["bold", "karaoke"]));
        assert_eq!(s.clock.picks, v(&["flip"]));
    }

    #[test]
    fn a_roll_without_ticks_on_a_screen_leaves_it_alone() {
        let mut settings = Settings {
            wall_background: "water".into(),
            ..Settings::default()
        };
        settings.shuffle.wallpaper = Section {
            on: true,
            picks: v(&["silk", "water"]),
        };
        settings.shuffle.lyrics = Section {
            on: true,
            picks: v(&["karaoke"]),
        };
        roll(&mut settings, &[("main", true), ("side", false)], || 0);
        let main = settings.wall_settings("main");
        assert_eq!(main.wall_background, "silk");
        assert_eq!(main.lyrics_style, "simple");
        assert_eq!(main.lyrics_motion, "karaoke");
        assert_eq!(settings.wall_settings("side").wall_background, "water");
        assert_eq!(settings.glow_shape, Settings::default().glow_shape);
    }

    #[test]
    fn each_screen_rolls_from_its_own_ticks() {
        let mut settings = Settings {
            wall_background: "water".into(),
            ..Settings::default()
        };
        settings.shuffle.wallpaper = Section {
            on: true,
            picks: v(&["silk"]),
        };
        settings.shuffle.light = Section {
            on: true,
            picks: v(&["neon"]),
        };
        let side = settings.shuffle_of_mut("side", false);
        side.clock = Section {
            on: true,
            picks: v(&["flip"]),
        };
        // The glow is one for every screen: a screen's own is never used.
        side.light = Section {
            on: true,
            picks: v(&["comet"]),
        };
        roll(&mut settings, &[("main", true), ("side", false)], || 0);
        assert_eq!(settings.wall_settings("main").wall_background, "silk");
        assert_eq!(settings.wall_settings("main").wall_clock, "none");
        assert_eq!(settings.wall_settings("side").wall_background, "water");
        assert_eq!(settings.wall_settings("side").wall_clock, "flip");
        assert_eq!(settings.glow_shape, "neon");
        // Saved and read back.
        let read: Settings =
            serde_json::from_value(serde_json::to_value(&settings).unwrap()).unwrap();
        assert_eq!(read.sanitized().screen_shuffle, settings.screen_shuffle);
    }

    #[test]
    fn a_song_counts_once() {
        let mut watch = Watch::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        assert!(!watch.new_song("player", "One", "", at(0)));
        // The artist arrives late: the wait starts again.
        assert!(!watch.new_song("player", "One", "A", at(500)));
        assert!(!watch.new_song("player", "One", "A", at(1000)));
        assert!(watch.new_song("player", "One", "A", at(1500)));
        assert!(!watch.new_song("player", "One", "A", at(5000)));
        // A video in another app, then back to the same song.
        watch.new_song("browser", "Clip", "B", at(6000));
        assert!(watch.new_song("browser", "Clip", "B", at(7000)));
        watch.new_song("player", "One", "A", at(8000));
        assert!(!watch.new_song("player", "One", "A", at(9000)));
        watch.new_song("player", "Two", "A", at(10000));
        assert!(watch.new_song("player", "Two", "A", at(11000)));
    }
}
