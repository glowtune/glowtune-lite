//! Lite's settings: one JSON file in the app's config folder.
//!
//! Field names travel to the Settings page in camelCase. Unknown or broken
//! values fall back to the defaults (`sanitized`), so an old or hand-edited
//! file never stops Lite from starting.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Lyric looks drawn natively so far.
pub const FLOAT_STYLES: [&str; 6] = ["simple", "stars", "rain", "shards", "code", "melt"];
pub const WALL_STYLES: [&str; 20] = [
    "simple", "stars", "rain", "shards", "code", "melt", "bold", "outline", "sticker", "flow",
    "depth", "orbit", "tags", "garden", "stack", "lens", "focus", "poster", "messages", "spark",
];
pub const CLOCKS: [&str; 7] = [
    "none", "outline", "solid", "minimal", "flip", "dial", "ring",
];
/// Wallpapers drawn natively so far. "none": nothing of ours behind the words,
/// so the user's own Windows wallpaper shows. Like the clock's "none", it is
/// never one of Shuffle's looks.
pub const BACKGROUNDS: [&str; 13] = [
    "none", "art", "cover", "silk", "water", "frost", "mosaic", "halftone", "dots", "living",
    "aurora", "ascii", "caustics",
];

pub const GLOW_SHAPES: [&str; 13] = [
    "ambient",
    "still",
    "pulse",
    "orbit",
    "distortion",
    "lava",
    "comet",
    "aurora",
    "bars",
    "neon",
    "tide",
    "infinity",
    "flames",
];
/// The album art card over the wallpaper.
pub const ART_CARDS: [&str; 9] = [
    "none", "tilt", "print", "vinyl", "glow", "cassette", "cd", "polaroid", "stack",
];
pub const CARD_PLACES: [&str; 4] = ["left", "right", "bottom-left", "bottom-right"];
const MY_COLOURS: [&str; 3] = ["#e9b6dd", "#6fb8ff", "#ffb86b"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct LyricsLayout {
    style: String,
    motion: String,
    anchor: String,
    placement: Option<[i32; 4]>,
    size: f32,
}

impl LyricsLayout {
    fn wallpaper() -> Self {
        Self {
            style: "simple".into(),
            motion: "rise".into(),
            anchor: "middle".into(),
            placement: None,
            size: 100.0,
        }
    }

    fn sanitize(&mut self, place: &str) {
        sanitize_lyrics_layout(
            &mut self.style,
            &mut self.motion,
            &mut self.anchor,
            &mut self.size,
            place,
        );
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DisplayOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    wall_on: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lyrics_on: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    wall_background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    wall_clock: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    art_card: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lyrics_style: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lyrics_motion: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lyrics_where: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lyrics_size: Option<f32>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "read_display_box"
    )]
    lyrics_box: Option<Option<[i32; 4]>>,
    /// Where the clock and the art card were put by hand on this screen (see
    /// `native_ui::spot_of`).
    #[serde(skip_serializing_if = "Option::is_none")]
    clock_at: Option<[u16; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    card_at: Option<[u16; 2]>,
    /// How big they are drawn there, in per cent of the usual size.
    #[serde(skip_serializing_if = "Option::is_none")]
    clock_size: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    card_size: Option<u16>,
}

fn read_display_box<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<[i32; 4]>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

impl DisplayOverrides {
    fn sanitize(&mut self) {
        for (value, choices, fallback) in [
            (&mut self.wall_background, BACKGROUNDS.as_slice(), "art"),
            (&mut self.wall_clock, &CLOCKS[..], "none"),
            (&mut self.art_card, &ART_CARDS[..], "none"),
            (&mut self.lyrics_style, WALL_STYLES.as_slice(), "simple"),
            (
                &mut self.lyrics_motion,
                &["rise", "still", "karaoke"][..],
                "rise",
            ),
            (
                &mut self.lyrics_where,
                &["top", "middle", "bottom"][..],
                "middle",
            ),
        ] {
            if let Some(value) = value {
                pick(value, choices, fallback);
            }
        }
        for at in [&mut self.clock_at, &mut self.card_at]
            .into_iter()
            .flatten()
        {
            *at = at.map(|v| v.min(native_ui::WHOLE));
        }
        for size in [&mut self.clock_size, &mut self.card_size]
            .into_iter()
            .flatten()
        {
            *size = (*size).clamp(*native_ui::SIZES.start(), *native_ui::SIZES.end());
        }
        if let Some(size) = &mut self.lyrics_size {
            clamp(size, 70.0, 160.0, 100.0);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Synced lyrics on screen.
    pub lyrics_on: bool,
    /// Layout selected in Settings and the position editor ("float" or "wall").
    pub lyrics_place: String,
    /// Lyric look of the current layout.
    pub lyrics_style: String,
    /// The simple look's motion: "rise", "still" or "karaoke".
    pub lyrics_motion: String,
    /// "top", "middle" or "bottom" of the main screen.
    pub lyrics_where: String,
    pub lyrics_box: Option<[i32; 4]>,
    /// Text size in percent of the normal size (70..160).
    pub lyrics_size: f32,
    pub(crate) other_lyrics_layout: LyricsLayout,
    /// Legacy field retained for settings and preset compatibility.
    pub lyrics_over_fullscreen: bool,
    /// Hide explicit words ("f***").
    pub hide_explicit: bool,

    /// Edge glow on.
    pub glow_on: bool,
    /// Glow shape: ambient, still, pulse, orbit, distortion, lava, comet,
    /// aurora, bars, neon, tide, infinity, flames.
    pub glow_shape: String,
    /// Particles: none, dots, stars, dust, embers, snow, fireflies, bubbles,
    /// rain, petals.
    pub glow_particles: String,
    /// How deep the glow reaches in from the edges, logical px (20..120).
    pub glow_size: f32,
    /// Brightness in percent (0..150).
    pub glow_brightness: f32,
    /// Particle size in percent (50..300).
    pub particle_size: f32,
    /// How many particles, in percent (10..100).
    pub particle_amount: f32,
    /// How much the glow follows the beat, 0 (calm) ..100 (punchy).
    pub glow_beat: f32,
    /// Hide the glow while a full-screen game or video is in front.
    pub glow_hide_fullscreen: bool,

    /// The music wallpaper on.
    pub wall_on: bool,
    /// Background: "art" (the cover, moving), "cover" (still), or one of the
    /// moving looks (silk, water, frost, mosaic, halftone, dots, living,
    /// aurora, ascii).
    pub wall_background: String,
    pub wall_clock: String,
    /// The album art card: "none" or one of its eight looks.
    pub art_card: String,
    pub card_place: String,
    /// Set only in one screen's view (`wall_settings`): the places chosen by
    /// hand. Saved with that screen's own choices.
    #[serde(skip)]
    pub(crate) clock_at: Option<[u16; 2]>,
    #[serde(skip)]
    pub(crate) card_at: Option<[u16; 2]>,
    /// The same for their sizes.
    #[serde(skip)]
    pub(crate) clock_size: Option<u16>,
    #[serde(skip)]
    pub(crate) card_size: Option<u16>,
    pub(crate) display_overrides: BTreeMap<String, DisplayOverrides>,

    /// "album" (the cover's colours) or "mine".
    pub colour_mode: String,
    /// The three "mine" colours, as #rrggbb.
    pub my_colours: [String; 3],
    /// Sections that pick a new look on every new song, on the main screen
    /// (the glow's is for every screen).
    pub shuffle: crate::shuffle::Shuffle,
    /// The same for each other screen, by its display id.
    pub screen_shuffle: BTreeMap<String, crate::shuffle::Shuffle>,

    /// Start Lite when Windows starts.
    pub start_with_windows: bool,
    /// Ask NetEase and KuGou too when LRCLIB has no synced lyrics. Off to
    /// begin with in the Microsoft Store copy.
    pub more_lyrics_sources: bool,
    pub hotkeys: bool,
    pub hotkey_extras: crate::hotkeys::Extras,
    /// "Don't show this again" on the support card.
    pub support_off: bool,
    /// Look for new versions (installed copies).
    pub update_check: bool,
    /// "Skip this version" on the update pop-up.
    pub skipped_update: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            lyrics_on: true,
            lyrics_place: "float".into(),
            lyrics_style: "simple".into(),
            lyrics_motion: "rise".into(),
            lyrics_where: "bottom".into(),
            lyrics_box: None,
            lyrics_size: 75.0,
            other_lyrics_layout: LyricsLayout::wallpaper(),
            lyrics_over_fullscreen: true,
            hide_explicit: false,
            glow_on: true,
            glow_shape: "ambient".into(),
            glow_particles: "dots".into(),
            glow_size: 56.0,
            glow_brightness: 100.0,
            particle_size: 100.0,
            particle_amount: 35.0,
            glow_beat: 70.0,
            glow_hide_fullscreen: true,
            wall_on: true,
            wall_background: "art".into(),
            wall_clock: "none".into(),
            art_card: "none".into(),
            card_place: "left".into(),
            clock_at: None,
            card_at: None,
            clock_size: None,
            card_size: None,
            display_overrides: BTreeMap::new(),
            colour_mode: "album".into(),
            my_colours: MY_COLOURS.map(String::from),
            shuffle: Default::default(),
            screen_shuffle: BTreeMap::new(),
            start_with_windows: false,
            more_lyrics_sources: !crate::sys::packaged(),
            hotkeys: true,
            hotkey_extras: Default::default(),
            support_off: false,
            update_check: true,
            skipped_update: String::new(),
        }
    }
}

/// "#rrggbb" as red, green and blue.
pub(crate) fn rgb(text: &str) -> Option<[u8; 3]> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

impl Settings {
    /// The colours everything is drawn in: the cover's, or our own.
    pub(crate) fn palette<'a>(&self, album: &'a [[u8; 3]]) -> Cow<'a, [[u8; 3]]> {
        if self.colour_mode == "mine" {
            Cow::Owned(self.my_colours.iter().filter_map(|c| rgb(c)).collect())
        } else {
            Cow::Borrowed(album)
        }
    }

    /// One screen's Shuffle.
    pub(crate) fn shuffle_of(&self, id: &str, primary: bool) -> &crate::shuffle::Shuffle {
        if primary {
            &self.shuffle
        } else {
            self.screen_shuffle.get(id).unwrap_or(&crate::shuffle::OFF)
        }
    }

    pub(crate) fn shuffle_of_mut(
        &mut self,
        id: &str,
        primary: bool,
    ) -> &mut crate::shuffle::Shuffle {
        if primary {
            &mut self.shuffle
        } else {
            self.screen_shuffle.entry(id.into()).or_default()
        }
    }

    /// Switching the clock or the art card off, or the wallpaper to "none", on
    /// a screen (`other`: its id; None is the main one) also stops that
    /// screen's Shuffle of it, or the next song would bring it back.
    pub(crate) fn off_stops_shuffle(&mut self, other: Option<&str>, patch: &serde_json::Value) {
        let shuffle = match other {
            Some(id) => match self.screen_shuffle.get_mut(id) {
                Some(shuffle) => shuffle,
                None => return,
            },
            None => &mut self.shuffle,
        };
        if patch["artCard"] == "none" {
            shuffle.art.on = false;
        }
        if patch["wallClock"] == "none" {
            shuffle.clock.on = false;
        }
        if patch["wallBackground"] == "none" {
            shuffle.wallpaper.on = false;
        }
    }

    /// Choosing one of the card's four places is for every screen: a place set
    /// by hand would hide the choice.
    pub(crate) fn clear_card_spots(&mut self) {
        for display in self.display_overrides.values_mut() {
            display.card_at = None;
        }
    }

    /// A change made to the shared settings also reaches the main screen,
    /// which may have its own choice saved from the quick panel.
    pub(crate) fn follow_on_screen(&mut self, id: &str, patch: &serde_json::Value) {
        let Some(display) = self.display_overrides.get_mut(id) else {
            return;
        };
        let has = |key: &str| patch.get(key).is_some();
        if has("wallBackground") {
            display.wall_background = None;
        }
        if has("wallClock") {
            display.wall_clock = None;
        }
        if has("artCard") {
            display.art_card = None;
        }
        if has("wallOn") {
            display.wall_on = None;
        }
        if has("lyricsOn") {
            display.lyrics_on = None;
        }
    }
}

fn sanitize_lyrics_layout(
    style: &mut String,
    motion: &mut String,
    anchor: &mut String,
    size: &mut f32,
    place: &str,
) {
    pick(
        style,
        if place == "wall" {
            &WALL_STYLES
        } else {
            &FLOAT_STYLES
        },
        "simple",
    );
    pick(motion, &["rise", "still", "karaoke"], "rise");
    let (default_anchor, default_size) = if place == "wall" {
        ("middle", 100.0)
    } else {
        ("bottom", 75.0)
    };
    pick(anchor, &["top", "middle", "bottom"], default_anchor);
    clamp(size, 70.0, 160.0, default_size);
}

fn pick(value: &mut String, allowed: &[&str], fallback: &str) {
    if !allowed.contains(&value.as_str()) {
        *value = fallback.into();
    }
}

fn clamp(value: &mut f32, lo: f32, hi: f32, fallback: f32) {
    *value = if value.is_finite() {
        value.clamp(lo, hi)
    } else {
        fallback
    };
}

impl Settings {
    pub(crate) fn apply_lyrics_layout_patch(
        &mut self,
        primary: Option<&str>,
        patch: &serde_json::Value,
    ) -> Result<(), String> {
        let fields = patch.as_object().ok_or("Expected lyric settings")?;
        if fields.is_empty()
            || fields.iter().any(|(key, value)| match key.as_str() {
                "lyricsStyle" | "lyricsMotion" | "lyricsWhere" => !value.is_string(),
                "lyricsSize" => !value.is_number(),
                "lyricsBox" => !value.is_null(),
                _ => true,
            })
        {
            return Err("Invalid lyric settings".into());
        }
        if self.lyrics_place == "wall"
            && let Some(id) = primary
        {
            return self.apply_display_patch(id, patch);
        }
        self.apply_patch(patch)?;
        if fields.contains_key("lyricsBox") {
            self.lyrics_box = None;
        }
        Ok(())
    }

    pub fn apply_patch(&mut self, patch: &serde_json::Value) -> Result<(), String> {
        let patch = patch.as_object().ok_or("Expected a settings patch")?;
        let mut next = self.clone();
        if let Some(place) = patch.get("lyricsPlace") {
            next.set_lyrics_place(place.as_str().ok_or("Expected a lyrics placement")?);
        }
        let mut merged = serde_json::to_value(next).map_err(|e| e.to_string())?;
        let fields = merged.as_object_mut().expect("settings object");
        for (key, value) in patch {
            if !matches!(
                key.as_str(),
                "hotkeyExtras"
                    | "lyricsBox"
                    | "lyricsPlace"
                    | "otherLyricsLayout"
                    | "displayOverrides"
            ) && fields.contains_key(key)
            {
                fields.insert(key.clone(), value.clone());
            }
        }
        if patch.contains_key("lyricsWhere") {
            fields.insert("lyricsBox".into(), serde_json::Value::Null);
        }
        *self = serde_json::from_value(merged).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn set_lyrics_place(&mut self, place: &str) {
        if !matches!(place, "float" | "wall") {
            return;
        }
        if place != self.lyrics_place {
            let other = &mut self.other_lyrics_layout;
            std::mem::swap(&mut self.lyrics_style, &mut other.style);
            std::mem::swap(&mut self.lyrics_motion, &mut other.motion);
            std::mem::swap(&mut self.lyrics_where, &mut other.anchor);
            std::mem::swap(&mut self.lyrics_box, &mut other.placement);
            std::mem::swap(&mut self.lyrics_size, &mut other.size);
            self.lyrics_place = place.into();
        }
    }

    pub(crate) fn with_lyrics_layout(&self, place: &str) -> std::borrow::Cow<'_, Self> {
        if self.lyrics_place == place {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut view = self.clone();
        view.set_lyrics_place(place);
        std::borrow::Cow::Owned(view)
    }

    pub(crate) fn wall_settings(&self, id: &str) -> Cow<'_, Self> {
        let mut wall = self.with_lyrics_layout("wall");
        if let Some(display) = self.display_overrides.get(id) {
            let wall = wall.to_mut();
            wall.wall_on = display.wall_on.unwrap_or(wall.wall_on);
            wall.lyrics_on = display.lyrics_on.unwrap_or(wall.lyrics_on);
            wall.lyrics_size = display.lyrics_size.unwrap_or(wall.lyrics_size);
            wall.clock_at = display.clock_at;
            wall.card_at = display.card_at;
            wall.clock_size = display.clock_size;
            wall.card_size = display.card_size;
            if let Some(placement) = display.lyrics_box {
                wall.lyrics_box = placement;
            }
            if let Some(value) = &display.wall_background {
                wall.wall_background.clone_from(value);
            }
            if let Some(value) = &display.wall_clock {
                wall.wall_clock.clone_from(value);
            }
            if let Some(value) = &display.art_card {
                wall.art_card.clone_from(value);
            }
            if let Some(value) = &display.lyrics_style {
                wall.lyrics_style.clone_from(value);
            }
            if let Some(value) = &display.lyrics_motion {
                wall.lyrics_motion.clone_from(value);
            }
            if let Some(value) = &display.lyrics_where {
                wall.lyrics_where.clone_from(value);
            }
        }
        wall
    }

    pub(crate) fn wallpaper_enabled(&self, id: &str, primary: bool) -> bool {
        self.wall_on
            && self
                .display_overrides
                .get(id)
                .and_then(|d| d.wall_on)
                .unwrap_or(primary)
    }

    pub(crate) fn has_display_lyrics_box(&self, id: &str) -> bool {
        self.display_overrides
            .get(id)
            .is_some_and(|d| d.lyrics_box.flatten().is_some())
    }

    pub(crate) fn apply_display_patch(
        &mut self,
        id: &str,
        patch: &serde_json::Value,
    ) -> Result<(), String> {
        let patch = patch.as_object().ok_or("Expected display settings")?;
        if id.is_empty()
            || patch.is_empty()
            || patch
                .iter()
                // Null puts a thing back where it usually is.
                .any(|(key, value)| {
                    !matches!(
                        key.as_str(),
                        "lyricsBox" | "clockAt" | "cardAt" | "clockSize" | "cardSize"
                    ) && value.is_null()
                })
        {
            return Err("Invalid display settings".into());
        }
        let mut merged =
            serde_json::to_value(self.display_overrides.get(id).cloned().unwrap_or_default())
                .map_err(|e| e.to_string())?;
        let fields = merged.as_object_mut().expect("display overrides object");
        if patch.contains_key("lyricsWhere") && !patch.contains_key("lyricsBox") {
            fields.insert("lyricsBox".into(), serde_json::Value::Null);
        }
        fields.extend(patch.clone());
        let display: DisplayOverrides =
            serde_json::from_value(merged).map_err(|e| e.to_string())?;
        let mut validated = display.clone();
        validated.sanitize();
        if display != validated
            || display
                .lyrics_box
                .flatten()
                .is_some_and(|[_, _, w, h]| w <= 0 || h <= 0)
        {
            return Err("Invalid wallpaper or lyric value".into());
        }
        self.display_overrides.insert(id.into(), display);
        Ok(())
    }

    /// Every value in range; anything Lite can't draw yet falls back.
    pub fn sanitized(mut self) -> Self {
        let d = Self::default();
        crate::hotkeys::sanitize_extras(&mut self.hotkey_extras);
        pick(&mut self.wall_clock, &CLOCKS, &d.wall_clock);
        pick(&mut self.art_card, &ART_CARDS, &d.art_card);
        pick(&mut self.card_place, &CARD_PLACES, &d.card_place);
        pick(&mut self.lyrics_place, &["float", "wall"], &d.lyrics_place);
        sanitize_lyrics_layout(
            &mut self.lyrics_style,
            &mut self.lyrics_motion,
            &mut self.lyrics_where,
            &mut self.lyrics_size,
            &self.lyrics_place,
        );
        let other_place = if self.lyrics_place == "wall" {
            "float"
        } else {
            "wall"
        };
        self.other_lyrics_layout.sanitize(other_place);
        pick(&mut self.glow_shape, &GLOW_SHAPES, &d.glow_shape);
        pick(&mut self.colour_mode, &["album", "mine"], &d.colour_mode);
        for (colour, fallback) in self.my_colours.iter_mut().zip(MY_COLOURS) {
            if rgb(colour).is_none() {
                *colour = fallback.into();
            }
        }
        self.shuffle.sanitize();
        for shuffle in self.screen_shuffle.values_mut() {
            shuffle.sanitize();
        }
        pick(
            &mut self.glow_particles,
            &[
                "none",
                "dots",
                "stars",
                "dust",
                "embers",
                "snow",
                "fireflies",
                "bubbles",
                "rain",
                "petals",
            ],
            &d.glow_particles,
        );
        clamp(&mut self.glow_brightness, 0.0, 150.0, d.glow_brightness);
        clamp(&mut self.glow_size, 20.0, 120.0, d.glow_size);
        clamp(&mut self.particle_size, 50.0, 300.0, d.particle_size);
        clamp(&mut self.particle_amount, 10.0, 100.0, d.particle_amount);
        clamp(&mut self.glow_beat, 0.0, 100.0, d.glow_beat);
        pick(&mut self.wall_background, &BACKGROUNDS, &d.wall_background);
        for display in self.display_overrides.values_mut() {
            display.sanitize();
        }
        self
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Self>(&text).ok())
            .unwrap_or_default()
            .sanitized()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        // Write next to it, then swap: a crash mid-write keeps the old file.
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)
    }

    /// The glow as the overlay wants it. `active` = Lite isn't stepping back.
    pub fn overlay_config(&self, active: bool) -> overlay::OverlayConfig {
        use overlay::{GlowEffect as E, ParticleStyle as P};
        overlay::OverlayConfig {
            enabled: self.glow_on && active,
            thickness: self.glow_size,
            intensity: self.glow_brightness / 100.0,
            particle_size: self.particle_size / 100.0,
            particle_density: self.particle_amount / 100.0,
            beat_reactivity: self.glow_beat / 100.0,
            effect: match self.glow_shape.as_str() {
                "still" => E::Still,
                "pulse" => E::Pulse,
                "orbit" => E::Orbit,
                "distortion" => E::Distortion,
                "lava" => E::LavaLamp,
                "comet" => E::Comet,
                "aurora" => E::Aurora,
                "bars" => E::Bars,
                "neon" => E::Neon,
                "tide" => E::Tide,
                "infinity" => E::Infinity,
                "flames" => E::Flames,
                _ => E::Ambient,
            },
            particles: match self.glow_particles.as_str() {
                "dots" => P::Dots,
                "stars" => P::Stars,
                "dust" => P::Dust,
                "embers" => P::Embers,
                "snow" => P::Snow,
                "fireflies" => P::Fireflies,
                "bubbles" => P::Bubbles,
                "rain" => P::Rain,
                "petals" => P::Petals,
                _ => P::Off,
            },
            hide_on_fullscreen: self.glow_hide_fullscreen,
            ..overlay::OverlayConfig::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyrics_tab_patch_updates_effective_primary_wallpaper() {
        let mut settings = Settings::default();
        settings
            .apply_display_patch(
                "main",
                &serde_json::json!({
                    "lyricsStyle": "stars", "lyricsBox": [12, 40, 500, 160], "wallClock": "solid"
                }),
            )
            .unwrap();
        settings
            .apply_display_patch("other", &serde_json::json!({"lyricsStyle": "rain"}))
            .unwrap();
        settings.set_lyrics_place("wall");
        settings
            .apply_lyrics_layout_patch(
                Some("main"),
                &serde_json::json!({
                    "lyricsStyle": "outline", "lyricsWhere": "top", "lyricsSize": 120
                }),
            )
            .unwrap();
        let wall = settings.wall_settings("main");
        assert_eq!(wall.lyrics_style, "outline");
        assert_eq!(wall.lyrics_where, "top");
        assert_eq!(wall.lyrics_size, 120.0);
        assert_eq!(wall.wall_clock, "solid");
        assert_eq!(wall.lyrics_box, None);
        assert_eq!(settings.wall_settings("other").lyrics_style, "rain");
        settings.set_lyrics_place("float");
        settings
            .apply_lyrics_layout_patch(Some("main"), &serde_json::json!({"lyricsStyle":"shards"}))
            .unwrap();
        assert_eq!(settings.lyrics_style, "shards");
        assert_eq!(settings.wall_settings("main").lyrics_style, "outline");
    }

    #[test]
    fn settings_patch_preserves_native_changes() {
        let mut s: Settings = serde_json::from_str("{}").unwrap();
        assert!(s.hotkeys);
        assert!(s.hotkey_extras.is_empty());
        assert_eq!(s.lyrics_box, None);
        s.lyrics_box = Some([-50, 12, 600, 200]);
        s.hotkeys = false;
        s.apply_patch(&serde_json::json!({"glowOn": false}))
            .unwrap();
        assert!(!s.glow_on);
        assert!(!s.hotkeys);
        assert_eq!(s.lyrics_box, Some([-50, 12, 600, 200]));
        assert_eq!(
            serde_json::from_value::<Settings>(serde_json::to_value(&s).unwrap()).unwrap(),
            s
        );
        assert!(
            s.apply_patch(&serde_json::json!({"hotkeys": "yes"}))
                .is_err()
        );
        assert!(!s.hotkeys);
        s.apply_patch(&serde_json::json!({"lyricsWhere": "bottom"}))
            .unwrap();
        assert_eq!(s.lyrics_box, None);
    }

    #[test]
    fn lyric_placement_keeps_two_layouts() {
        let mut s: Settings = serde_json::from_str(
            r#"{"lyricsSize":90,"lyricsWhere":"top","lyricsStyle":"stars","lyricsMotion":"still","lyricsBox":[-50,12,600,200],"wallOn":false}"#,
        ).unwrap();
        let original = s.clone();
        s.apply_patch(&serde_json::json!({"lyricsPlace": "wall", "otherLyricsLayout": null}))
            .unwrap();
        assert_eq!(
            (s.lyrics_where.as_str(), s.lyrics_size, s.lyrics_box),
            ("middle", 100.0, None)
        );
        assert!(!s.wall_on);

        s.apply_patch(&serde_json::json!({"lyricsSize":155,"lyricsWhere":"bottom","lyricsMotion":"karaoke","wallOn":false})).unwrap();
        s.lyrics_box = Some([45, 60, 400, 130]);
        let mut s: Settings = serde_json::from_value(serde_json::to_value(s).unwrap()).unwrap();
        assert!(!s.wall_on);
        s.set_lyrics_place("float");
        assert_eq!(
            s,
            Settings {
                other_lyrics_layout: s.other_lyrics_layout.clone(),
                ..original
            }
        );
        s.set_lyrics_place("wall");
        assert_eq!(
            (s.lyrics_where.as_str(), s.lyrics_size, s.lyrics_box),
            ("bottom", 155.0, Some([45, 60, 400, 130]))
        );
        assert_eq!(s.lyrics_motion, "karaoke");
        assert!(!s.wall_on);
    }

    #[test]
    fn render_layout_preserves_editor_selection_and_wallpaper_switch() {
        let s: Settings = serde_json::from_str(r#"{"lyricsSize":90,"wallOn":false}"#).unwrap();
        let rendered = s.with_lyrics_layout("wall");
        assert_eq!(rendered.lyrics_size, 100.0);
        assert!(!rendered.wall_on);
        assert_eq!(s.lyrics_place, "float");
        assert_eq!(s.lyrics_size, 90.0);
    }

    #[test]
    fn display_override_inherits_until_explicitly_changed() {
        let mut settings = Settings::default();
        settings.set_lyrics_place("wall");
        settings.lyrics_box = Some([100, 200, 500, 150]);
        assert!(settings.wallpaper_enabled("main", true));
        assert!(!settings.wallpaper_enabled("side", false));
        settings
            .apply_display_patch(
                "side",
                &serde_json::json!({"wallOn": true, "lyricsWhere": "top", "lyricsStyle": "code"}),
            )
            .unwrap();
        settings
            .apply_display_patch(
                "main",
                &serde_json::json!({"wallClock": "outline", "lyricsStyle": "melt"}),
            )
            .unwrap();
        assert!(settings.wallpaper_enabled("side", false));
        assert_eq!(
            settings.wall_settings("main").lyrics_box,
            settings.lyrics_box
        );
        assert_eq!(settings.wall_settings("side").lyrics_box, None);
        assert_eq!(settings.with_lyrics_layout("float").lyrics_where, "bottom");
        assert!(
            settings
                .apply_display_patch("side", &serde_json::json!({"wallClock": "typo"}))
                .is_err()
        );
        let saved = serde_json::to_string(&settings).unwrap();
        let settings = serde_json::from_str::<Settings>(&saved)
            .unwrap()
            .sanitized();
        assert_eq!(settings.wall_settings("side").lyrics_box, None);
        assert_eq!(settings.wall_settings("side").lyrics_style, "code");
        assert_eq!(settings.wall_settings("side").wall_clock, "none");
        assert_eq!(settings.wall_settings("main").lyrics_style, "melt");
        assert_eq!(settings.wall_settings("main").wall_clock, "outline");
    }

    #[test]
    fn clock_and_stars_settings_round_trip() {
        let mut s: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(s.wall_clock, "none");
        s.apply_patch(&serde_json::json!({"wallClock": "outline", "lyricsStyle": "stars"}))
            .unwrap();
        let s: Settings = serde_json::from_value(serde_json::to_value(s).unwrap()).unwrap();
        let mut s = s.sanitized();
        assert_eq!(s.wall_clock, "outline");
        assert_eq!(s.lyrics_style, "stars");
        s.wall_clock = "unknown".into();
        assert_eq!(s.sanitized().wall_clock, "none");
    }

    #[test]
    fn legacy_wallpaper_placement_is_ignored() {
        let s: Settings = serde_json::from_str(
            r#"{"wallPlace":"behind","wallOn":false,"wallBackground":"silk","lyricsSize":130}"#,
        )
        .unwrap();
        let s = s.sanitized();
        assert!(!s.wall_on);
        assert_eq!(s.wall_background, "silk");
        assert_eq!(s.lyrics_size, 130.0);
        assert!(serde_json::to_value(&s).unwrap().get("wallPlace").is_none());
    }

    #[test]
    fn my_colours_replace_the_covers_and_bad_ones_fall_back() {
        let album = [[1, 2, 3]];
        let mut s = Settings::default();
        assert_eq!(s.palette(&album).as_ref(), &album);
        s.colour_mode = "mine".into();
        s.my_colours[1] = "blue".into();
        let s = s.sanitized();
        assert_eq!(s.palette(&album)[1], [0x6f, 0xb8, 0xff]);
        assert_eq!(s.palette(&[]).len(), 3);
    }

    #[test]
    fn switching_a_look_off_stops_its_shuffle() {
        let mut s = Settings::default();
        s.shuffle.art.on = true;
        s.shuffle.clock.on = true;
        s.shuffle.wallpaper.on = true;
        s.off_stops_shuffle(
            None,
            &serde_json::json!({ "artCard": "vinyl", "wallClock": "flip" }),
        );
        assert!(s.shuffle.art.on && s.shuffle.clock.on);
        s.off_stops_shuffle(None, &serde_json::json!({ "artCard": "none" }));
        assert!(!s.shuffle.art.on && s.shuffle.clock.on);
        s.off_stops_shuffle(None, &serde_json::json!({ "wallClock": "none" }));
        assert!(!s.shuffle.clock.on && s.shuffle.wallpaper.on);
        // Another screen's own switches only.
        s.shuffle.art.on = true;
        s.shuffle_of_mut("side", false).art.on = true;
        s.off_stops_shuffle(Some("side"), &serde_json::json!({ "artCard": "none" }));
        assert!(s.shuffle.art.on && !s.shuffle_of("side", false).art.on);
    }

    /// "None" (the user's own wallpaper shows) is kept, each screen has its
    /// own, it stops that screen's Shuffle and Shuffle never picks it.
    #[test]
    fn a_screen_can_have_no_wallpaper_of_ours() {
        let mut s = Settings::default();
        s.shuffle.wallpaper.on = true;
        s.shuffle.wallpaper.picks = vec!["none".into(), "silk".into()];
        let none = serde_json::json!({ "wallBackground": "none" });
        s.apply_display_patch("side", &serde_json::json!({ "wallBackground": "water" }))
            .unwrap();
        s.apply_display_patch("main", &none).unwrap();
        s.off_stops_shuffle(None, &none);
        assert!(!s.shuffle.wallpaper.on);
        s.shuffle.sanitize();
        assert_eq!(s.shuffle.wallpaper.picks, ["silk"]);
        let s = s.sanitized();
        assert_eq!(s.wall_settings("main").wall_background, "none");
        assert_eq!(s.wall_settings("side").wall_background, "water");
    }

    #[test]
    fn a_shared_change_reaches_a_screen_with_its_own_choice() {
        let mut s = Settings::default();
        let water = serde_json::json!({ "wallBackground": "water" });
        let silk = serde_json::json!({ "wallBackground": "silk", "wallClock": "flip" });
        s.apply_display_patch("main", &silk).unwrap();
        s.apply_patch(&water).unwrap();
        s.follow_on_screen("main", &water);
        assert_eq!(s.wall_settings("main").wall_background, "water");
        assert_eq!(s.wall_settings("main").wall_clock, "flip");

        // Switched off on the main screen alone: one "on" brings it back.
        s.apply_display_patch("main", &serde_json::json!({ "wallOn": false }))
            .unwrap();
        assert!(!s.wallpaper_enabled("main", true));
        let on = serde_json::json!({ "wallOn": true });
        s.apply_patch(&on).unwrap();
        s.follow_on_screen("main", &on);
        assert!(s.wallpaper_enabled("main", true));
    }

    #[test]
    fn broken_values_fall_back() {
        let s = Settings {
            lyrics_style: "garden".into(),
            lyrics_size: f32::NAN,
            glow_shape: "laser".into(),
            wall_background: "video".into(),
            glow_brightness: 900.0,
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(s.lyrics_style, "simple");
        assert_eq!(s.lyrics_size, 75.0);
        assert_eq!(s.glow_shape, "ambient");
        assert_eq!(s.wall_background, "art");
        assert_eq!(s.glow_brightness, 150.0);
    }

    #[test]
    fn a_missing_file_gives_the_defaults() {
        let s = Settings::load(Path::new("no/such/settings.json"));
        assert_eq!(s, Settings::default());
    }

    #[test]
    fn saves_and_loads() {
        let dir = std::env::temp_dir().join(format!("glowtune-lite-test-{}", std::process::id()));
        let path = dir.join("settings.json");
        let s = Settings {
            glow_shape: "comet".into(),
            lyrics_size: 130.0,
            ..Settings::default()
        };
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_dragged_clock_and_card_stay_with_their_screen() {
        let mut s = Settings::default();
        s.apply_display_patch("side", &serde_json::json!({ "clockAt": [2000, 9000] }))
            .unwrap();
        s.apply_display_patch("main", &serde_json::json!({ "cardAt": [8000, 3000] }))
            .unwrap();
        assert_eq!(s.wall_settings("side").clock_at, Some([2000, 9000]));
        assert_eq!(s.wall_settings("side").card_at, None);
        assert_eq!(s.wall_settings("main").card_at, Some([8000, 3000]));
        assert_eq!(s.wall_settings("main").clock_at, None);
        // Saved and read back.
        let read: Settings = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
        assert_eq!(read, s);
        // Off the screen is not a place.
        assert!(
            s.apply_display_patch("side", &serde_json::json!({ "clockAt": [20000, 0] }))
                .is_err()
        );
        // Sizes are each screen's too, and only ones that can be drawn.
        s.apply_display_patch("side", &serde_json::json!({ "clockSize": 180 }))
            .unwrap();
        s.apply_display_patch("main", &serde_json::json!({ "cardSize": 300 }))
            .unwrap();
        assert!(
            s.apply_display_patch("main", &serde_json::json!({ "cardSize": 9000 }))
                .is_err()
        );
        assert_eq!(s.wall_settings("side").clock_size, Some(180));
        assert_eq!(s.wall_settings("main").clock_size, None);
        assert_eq!(s.wall_settings("main").card_size, Some(300));
        let read: Settings = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
        assert_eq!(read, s);
        s.apply_display_patch("side", &serde_json::json!({ "clockSize": null }))
            .unwrap();
        assert_eq!(s.wall_settings("side").clock_size, None);
        // Null puts it back; a card place puts every card back, size and all
        // staying as it was.
        s.apply_display_patch("side", &serde_json::json!({ "clockAt": null }))
            .unwrap();
        assert_eq!(s.wall_settings("side").clock_at, None);
        s.clear_card_spots();
        assert_eq!(s.wall_settings("main").card_at, None);
    }
}
