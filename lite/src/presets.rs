use crate::settings::Settings;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

const OTHER_LAYOUT: &str = "otherLyricsLayout";
const DISPLAYS: &str = "displayOverrides";

const VISUAL_FIELDS: &[&str] = &[
    "lyricsOn",
    "lyricsPlace",
    "lyricsStyle",
    "lyricsMotion",
    "lyricsWhere",
    "lyricsBox",
    "lyricsSize",
    "lyricsOverFullscreen",
    "glowOn",
    "glowShape",
    "glowParticles",
    "glowSize",
    "glowBrightness",
    "particleSize",
    "particleAmount",
    "glowBeat",
    "glowHideFullscreen",
    "wallOn",
    "wallBackground",
    "wallClock",
    "artCard",
    "cardPlace",
];

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Preset {
    name: String,
    patch: Value,
}

#[derive(Default)]
pub struct Presets(Vec<Preset>);

impl Presets {
    pub fn read(path: &Path) -> Result<Self, String> {
        let invalid = |detail: &str| format!("Invalid presets file: {detail}");
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(format!("Could not read presets: {e}")),
        };
        let presets: Vec<Preset> =
            serde_json::from_slice(&bytes).map_err(|e| invalid(&e.to_string()))?;
        let mut names = BTreeSet::new();
        for preset in &presets {
            let name = valid_name(&preset.name).map_err(|e| invalid(&e))?;
            if name != preset.name || !names.insert(name.to_ascii_lowercase()) {
                return Err(invalid("noncanonical or duplicate preset name"));
            }
            let fields = preset
                .patch
                .as_object()
                .ok_or_else(|| invalid("expected visual settings"))?;
            if fields.len()
                != VISUAL_FIELDS.len()
                    + fields.contains_key(OTHER_LAYOUT) as usize
                    + fields.contains_key(DISPLAYS) as usize
                || !VISUAL_FIELDS.iter().all(|key| fields.contains_key(*key))
            {
                return Err(invalid("expected the complete set of visual settings"));
            }
            apply_visual_patch(&mut Settings::default(), &preset.patch).map_err(|e| invalid(&e))?;
        }
        Ok(Self(presets))
    }

    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<_> = self.0.iter().map(|p| p.name.clone()).collect();
        names.sort_by_cached_key(|name| name.to_ascii_lowercase());
        names
    }

    pub fn save(
        &mut self,
        path: &Path,
        name: &str,
        overwrite: bool,
        settings: &Settings,
    ) -> Result<Vec<String>, String> {
        let name = valid_name(name)?;
        let index = self.index(name);
        match (index, overwrite) {
            (Some(_), false) => return Err("A preset with that name already exists".into()),
            (None, true) => return Err("Preset not found".into()),
            _ => {}
        }
        let settings = serde_json::to_value(settings).map_err(|e| e.to_string())?;
        let patch = Value::Object(
            VISUAL_FIELDS
                .iter()
                .copied()
                .chain([OTHER_LAYOUT, DISPLAYS])
                .map(|key| (key.to_owned(), settings[key].clone()))
                .collect(),
        );
        if let Some(index) = index {
            self.0[index].patch = patch;
        } else {
            self.0.push(Preset {
                name: name.to_owned(),
                patch,
            });
        }
        self.write(path)
    }

    pub fn delete(&mut self, path: &Path, name: &str) -> Result<Vec<String>, String> {
        let index = self.index(valid_name(name)?).ok_or("Preset not found")?;
        self.0.remove(index);
        self.write(path)
    }

    pub fn apply(&self, name: &str, settings: &mut Settings) -> Result<(), String> {
        let index = self.index(valid_name(name)?).ok_or("Preset not found")?;
        apply_visual_patch(settings, &self.0[index].patch)
    }

    fn index(&self, name: &str) -> Option<usize> {
        self.0
            .iter()
            .position(|p| p.name.eq_ignore_ascii_case(name))
    }

    fn write(&self, path: &Path) -> Result<Vec<String>, String> {
        let bytes = serde_json::to_vec_pretty(&self.0).map_err(|e| e.to_string())?;
        write_atomic(path, &bytes).map_err(|e| format!("Could not save presets: {e}"))?;
        Ok(self.names())
    }
}

fn valid_name(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 48 || name.chars().any(char::is_control) {
        return Err("Use a preset name with 1 to 48 characters and no control characters".into());
    }
    Ok(trimmed)
}

fn apply_visual_patch(settings: &mut Settings, patch: &Value) -> Result<(), String> {
    let placement =
        serde_json::from_value(patch["lyricsBox"].clone()).map_err(|e| e.to_string())?;
    let other_layout = patch
        .get(OTHER_LAYOUT)
        .map(|layout| serde_json::from_value(layout.clone()))
        .transpose()
        .map_err(|e| e.to_string())?;
    let displays = patch
        .get(DISPLAYS)
        .map(|value| serde_json::from_value(value.clone()))
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    settings.apply_patch(patch)?;
    // A preset stores the committed box together with its anchor.
    settings.lyrics_box = placement;
    settings.display_overrides = displays;
    if let Some(other_layout) = other_layout {
        settings.other_lyrics_layout = other_layout;
    }
    Ok(())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    static NEXT_TMP: AtomicU64 = AtomicU64::new(0);
    let (tmp, mut file) = loop {
        let sequence = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_extension(format!("json.{}.{sequence}.tmp", std::process::id()));
        match File::create_new(&tmp) {
            Ok(file) => break (tmp, file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = result.and_then(|()| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_round_trip_without_changing_unrelated_settings() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "glowtune-lite-presets-{}-{now}",
            std::process::id()
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("presets.json");
        let saved = Settings {
            lyrics_on: false,
            lyrics_style: "stars".into(),
            lyrics_motion: "karaoke".into(),
            lyrics_box: Some([-500, 0, 400, 120]),
            lyrics_where: "top".into(),
            lyrics_size: 135.0,
            lyrics_over_fullscreen: true,
            glow_on: false,
            glow_shape: "orbit".into(),
            glow_particles: "snow".into(),
            glow_size: 78.0,
            glow_brightness: 999.0,
            particle_size: 170.0,
            particle_amount: 80.0,
            glow_beat: 20.0,
            glow_hide_fullscreen: false,
            wall_on: false,
            wall_background: "cover".into(),
            wall_clock: "outline".into(),
            ..Settings::default()
        };
        let mut saved = saved;
        saved.set_lyrics_place("wall");
        saved.lyrics_size = 145.0;
        saved.lyrics_box = Some([100, 150, 400, 150]);
        saved.set_lyrics_place("float");
        saved.wall_on = false;
        saved
            .apply_display_patch(
                "secondary",
                &serde_json::json!({
                    "wallOn": true, "wallBackground": "silk", "lyricsStyle": "rain",
                    "lyricsBox": [25, 30, 800, 160], "clockAt": [100, 200], "cardAt": [9000, 8000],
                    "clockSize": 150, "cardSize": 70
                }),
            )
            .unwrap();
        let mut presets = Presets::read(&path).unwrap();
        assert!(presets.names().is_empty());
        assert!(presets.save(&path, " ", false, &saved).is_err());
        assert!(presets.save(&path, &"x".repeat(49), false, &saved).is_err());
        assert!(presets.save(&path, "Line\nbreak", false, &saved).is_err());
        assert!(presets.save(&path, "Night", true, &saved).is_err());
        assert!(!path.exists());
        assert_eq!(
            presets.save(&path, " Night ", false, &saved).unwrap(),
            ["Night"]
        );
        let mut presets = Presets::read(&path).unwrap();
        assert!(presets.save(&path, "night", false, &saved).is_err());

        let mut hotkey_extras = crate::hotkeys::Extras::new();
        hotkey_extras.insert(
            "lyrics".into(),
            crate::hotkeys::KeyCombo {
                ctrl: true,
                shift: true,
                vk: u32::from(b'K'),
                ..Default::default()
            },
        );
        let mut current = Settings {
            hotkey_extras: hotkey_extras.clone(),
            hide_explicit: !saved.hide_explicit,
            hotkeys: !saved.hotkeys,
            start_with_windows: !saved.start_with_windows,
            ..Settings::default()
        };
        presets.apply("NIGHT", &mut current).unwrap();
        let expected = Settings {
            hotkey_extras,
            hide_explicit: !saved.hide_explicit,
            hotkeys: !saved.hotkeys,
            start_with_windows: !saved.start_with_windows,
            ..saved.sanitized()
        };
        assert_eq!(current.sanitized(), expected);
        let changed = Settings {
            wall_clock: "minimal".into(),
            ..expected
        };
        assert_eq!(
            presets.save(&path, "night", true, &changed).unwrap(),
            ["Night"]
        );
        let reopened = Presets::read(&path).unwrap();
        let mut reapplied = Settings::default();
        reapplied
            .apply_display_patch("disconnected", &serde_json::json!({"wallClock": "solid"}))
            .unwrap();
        reopened.apply("Night", &mut reapplied).unwrap();
        assert!(!reapplied.display_overrides.contains_key("disconnected"));
        assert!(reapplied.has_display_lyrics_box("secondary"));
        assert_eq!(reapplied.wall_settings("secondary").wall_background, "silk");
        assert_eq!(
            reapplied.wall_settings("secondary").clock_at,
            Some([100, 200])
        );
        assert_eq!(
            reapplied.wall_settings("secondary").card_at,
            Some([9000, 8000])
        );
        assert_eq!(reapplied.wall_settings("secondary").clock_size, Some(150));
        assert_eq!(reapplied.wall_settings("secondary").card_size, Some(70));
        assert_eq!(reapplied.wall_clock, "minimal");
        reapplied.set_lyrics_place("wall");
        assert_eq!(reapplied.lyrics_size, 145.0);
        assert_eq!(reapplied.lyrics_box, Some([100, 150, 400, 150]));

        let mut legacy: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let legacy_fields = legacy[0]["patch"].as_object_mut().unwrap();
        legacy_fields.remove(OTHER_LAYOUT);
        legacy_fields.remove(DISPLAYS);
        fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();
        let mut reopened = Presets::read(&path).unwrap();
        reapplied.lyrics_size = 120.0;
        reopened.apply("Night", &mut reapplied).unwrap();
        assert!(reapplied.display_overrides.is_empty());
        assert_eq!(reapplied.lyrics_place, "float");
        assert!(!reapplied.wall_on);
        assert_eq!(reapplied.lyrics_size, 135.0);
        reapplied.set_lyrics_place("wall");
        assert_eq!(reapplied.lyrics_size, 120.0);
        assert!(reopened.delete(&path, "Night").unwrap().is_empty());
        assert!(Presets::read(&path).unwrap().names().is_empty());

        fs::write(&path, br#"[{"name":"Night","patch":{}}]"#).unwrap();
        let corrupted = fs::read(&path).unwrap();
        assert!(Presets::read(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), corrupted);
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
