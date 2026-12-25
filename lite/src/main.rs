//! Glowtune Lite: synced lyrics, an edge glow and a music wallpaper for
//! whatever plays on the PC. Everything on screen is drawn natively; the
//! only web page is Settings, made when it opens and gone when it closes.
//!
//! ```text
//!  MediaWatcher ─events─► media thread ─┬─► Now (song, clock, cover, colours)
//!                                       ├─► glow colours / playing / beat
//!                                       └─► lyrics lookup ─► LyricsNow
//!  show loop (500 ms, or woken) ─► glow config · native lyrics · native wallpaper
//!       steps back while the full Glowtune runs, or for "Pause for 1 hour"
//!  tray ─► switches, Sync lyrics, Pause, Settings (its own process, see `bridge`), Quit
//! ```

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bridge;
mod card;
mod corner;
mod feedback;
mod handles;
mod hotkeys;
mod lyrics_move;
mod lyrics_now;
mod panel_view;
mod presets;
mod quick;
mod settings;
mod settings_pictures;
mod show;
mod shuffle;
mod support;
mod sys;
mod time;
mod update;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine;
use media_source::{AlbumArt, MediaEvent, MediaWatcher, PlaybackStatus, Timeline, TrackInfo};
use overlay::Overlay;
use serde::Serialize;
use serde_json::Value;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, RunEvent, State, WebviewUrl, WebviewWindowBuilder, Wry};

use crate::lyrics_now::LyricsNow;
use crate::settings::Settings;

/// What's playing, as the media thread last heard it.
#[derive(Clone, Default)]
pub struct Now {
    pub track: Option<TrackInfo>,
    pub playing: bool,
    pub stopped: bool,
    pub timeline: Option<Timeline>,
    /// Wall-clock ms when `timeline.position` was valid (fixed per report,
    /// so the lyrics clock doesn't look new on every tick).
    pub timeline_at_ms: f64,
    pub art: Option<Arc<[u8]>>,
    /// Changes with every new cover (for the Settings preview).
    pub art_id: u64,
    /// The cover's colours, most important first.
    pub palette: Vec<[u8; 3]>,
}

/// The tray items that change from elsewhere.
#[derive(Clone)]
struct TrayItems {
    song: MenuItem<Wry>,
    lyrics: CheckMenuItem<Wry>,
    glow: CheckMenuItem<Wry>,
    wall: CheckMenuItem<Wry>,
    pause: MenuItem<Wry>,
}

pub struct Lite {
    pub app: AppHandle,
    pub settings: Mutex<Settings>,
    settings_path: PathBuf,
    pub now: Mutex<Now>,
    pub lyrics: Arc<LyricsNow>,
    pub overlay: Option<Arc<Overlay>>,
    wake: Sender<()>,
    beat: Sender<bool>,
    /// "Pause for 1 hour": until when.
    pub paused_until: Mutex<Option<Instant>>,
    /// True while the full Glowtune runs (set by the show loop).
    pub stepping_back: AtomicBool,
    tray: Mutex<Option<TrayItems>>,
    /// The main screen's display id (kept by the show loop).
    pub main_display: Mutex<String>,
    _media: Mutex<Option<MediaWatcher>>,
}

impl Lite {
    /// Asks the show loop to look again now.
    pub fn wake(&self) {
        let _ = self.wake.send(());
    }

    pub fn settings(&self) -> Settings {
        self.settings.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn now(&self) -> Now {
        self.now.lock().map(|n| n.clone()).unwrap_or_default()
    }

    pub fn paused(&self) -> bool {
        self.paused_until
            .lock()
            .ok()
            .and_then(|p| *p)
            .is_some_and(|until| Instant::now() < until)
    }

    /// Edits and saves the latest settings under a single lock.
    fn change_settings(
        &self,
        edit: impl FnOnce(&mut Settings) -> Result<(), String>,
    ) -> Result<Settings, String> {
        self.change_settings_with_save(edit, false)
    }

    fn change_settings_with_save(
        &self,
        edit: impl FnOnce(&mut Settings) -> Result<(), String>,
        require_save: bool,
    ) -> Result<Settings, String> {
        let mut current = self.settings.lock().map_err(|e| e.to_string())?;
        let mut new = current.clone();
        edit(&mut new)?;
        let new = new.sanitized();
        if new == *current {
            return Ok(new);
        }
        let hotkeys_changed =
            new.hotkeys != current.hotkeys || new.hotkey_extras != current.hotkey_extras;
        if let Err(e) = new.save(&self.settings_path) {
            if require_save {
                return Err(format!("Could not save settings: {e}"));
            }
            tracing::warn!("settings not saved: {e}");
        }
        if new.start_with_windows != current.start_with_windows {
            sys::set_start_with_windows(new.start_with_windows);
        }
        if new.more_lyrics_sources != current.more_lyrics_sources {
            self.lyrics.ask_more(new.more_lyrics_sources);
        }
        *current = new.clone();
        drop(current);
        if hotkeys_changed {
            hotkeys::refresh(self);
        }
        self.sync_tray();
        self.wake();
        Ok(new)
    }

    /// Whether the main screen's wallpaper is on, its own choice included.
    pub fn wall_is_on(&self) -> bool {
        let main = self
            .main_display
            .lock()
            .map(|id| id.clone())
            .unwrap_or_default();
        self.settings().wallpaper_enabled(&main, true)
    }

    /// The tray's and the shortcut's Wallpaper switch. The main screen follows
    /// it even when the quick panel switched that one screen off.
    pub fn set_wall(&self, on: bool) {
        let primary = show::primary_display(&self.app);
        self.update(|s| {
            s.wall_on = on;
            if let Some(display) = &primary {
                s.follow_on_screen(&display.id, &serde_json::json!({ "wallOn": on }));
            }
        });
    }

    /// Changes one thing (tray, hotkeys).
    fn update(&self, f: impl FnOnce(&mut Settings)) {
        if let Err(e) = self.change_settings(|settings| {
            f(settings);
            Ok(())
        }) {
            tracing::warn!("settings not updated: {e}");
        }
    }

    /// Tray check marks and texts follow the settings and the song.
    pub fn sync_tray(&self) {
        let s = self.settings();
        let now = self.now();
        let Some(t) = self.tray.lock().ok().and_then(|tray| tray.clone()) else {
            return;
        };
        let _ = t.lyrics.set_checked(s.lyrics_on);
        let _ = t.glow.set_checked(s.glow_on);
        let _ = t.wall.set_checked(self.wall_is_on());
        let song = if self.stepping_back.load(Ordering::Relaxed) {
            "Paused while Glowtune is open".to_string()
        } else {
            match &now.track {
                Some(tr) if !now.stopped && !tr.title.is_empty() => {
                    let text = if tr.artist.is_empty() {
                        tr.title.clone()
                    } else {
                        format!("{} · {}", tr.title, tr.artist)
                    };
                    // Menus get unwieldy past this.
                    if text.chars().count() > 48 {
                        format!("{}…", text.chars().take(47).collect::<String>())
                    } else {
                        text
                    }
                }
                _ => "Nothing playing".into(),
            }
        };
        let _ = t.song.set_text(song);
        let _ = t.pause.set_text(if self.paused() {
            "Resume now"
        } else {
            "Pause for 1 hour"
        });
    }
}

pub fn wall_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

// ── Media ────────────────────────────────────────────────────────────────

fn media_loop(lite: Arc<Lite>, events: Receiver<MediaEvent>) {
    let mut art_id = 0u64;
    for event in events {
        let mut new_song: Option<TrackInfo> = None;
        let mut cleared = false;
        if let Ok(mut now) = lite.now.lock() {
            match event {
                MediaEvent::SessionChanged(None) => {
                    *now = Now::default();
                    now.stopped = true;
                    cleared = true;
                }
                MediaEvent::SessionChanged(Some(_)) | MediaEvent::ModesChanged(_) => {}
                MediaEvent::TrackChanged(info) => {
                    new_song = Some(info.clone());
                    now.track = Some(info);
                }
                MediaEvent::ArtChanged(Some(AlbumArt::Bytes { data, .. })) => {
                    // Players often send "no art" right before the real art,
                    // so only real art changes anything.
                    let palette = analysis::extract_palette(&data)
                        .map(|p| p.colors)
                        .unwrap_or_default();
                    art_id += 1;
                    now.art = Some(data);
                    now.art_id = art_id;
                    now.palette = palette;
                }
                MediaEvent::ArtChanged(_) => {}
                MediaEvent::PlaybackChanged(status) => {
                    let playing = status == PlaybackStatus::Playing;
                    // Pausing: the clock stands still where the song is now,
                    // not where it was last reported.
                    let was_playing = now.playing;
                    if was_playing != playing
                        && let Some(t) = now.timeline.as_mut()
                    {
                        if was_playing {
                            let rate = if t.rate > 0.0 { t.rate } else { 1.0 };
                            t.position += t.reported_at.elapsed().mul_f64(rate);
                        }
                        t.reported_at = Instant::now();
                        now.timeline_at_ms = wall_ms();
                    }
                    now.playing = playing;
                    now.stopped = status == PlaybackStatus::Stopped;
                    if let Some(o) = lite.overlay.as_ref() {
                        o.set_playing(playing);
                    }
                    let _ = lite.beat.send(playing);
                }
                MediaEvent::TimelineChanged(t) => {
                    now.timeline_at_ms = wall_ms() - t.reported_at.elapsed().as_secs_f64() * 1000.0;
                    now.timeline = Some(t);
                }
            }
        }
        if cleared {
            if let Some(o) = lite.overlay.as_ref() {
                o.set_playing(false);
            }
            let _ = lite.beat.send(false);
            lite.lyrics.clear();
        }
        if let Some(info) = new_song {
            lite.lyrics
                .on_track(&info.title, &info.artist, &info.album, info.duration);
        }
        lite.sync_tray();
        lite.wake();
    }
}

// ── Beat ─────────────────────────────────────────────────────────────────

/// A moving wallpaper is on screen and wants the kick drum.
pub static WALL_BEAT: AtomicBool = AtomicBool::new(false);

/// Someone shows the beat right now: the glow, or a moving wallpaper.
fn beat_wanted() -> bool {
    overlay::lit() || WALL_BEAT.load(Ordering::Relaxed)
}

/// Captures system audio only while something plays and the glow or a
/// moving wallpaper is on screen, and feeds the beat to them. Otherwise it
/// waits: no capture, no CPU.
fn beat_loop(control: Receiver<bool>, overlay: Arc<Overlay>) {
    const POLL: Duration = Duration::from_millis(16);
    const RECHECK: Duration = Duration::from_millis(500);
    /// At most ~8 kicks a second reach the wallpaper (as in Glowtune).
    const KICK_GAP: Duration = Duration::from_millis(120);
    let mut playing = false;
    let mut last_kick = Instant::now();
    loop {
        if !playing {
            match control.recv() {
                Ok(p) => playing = p,
                Err(_) => return,
            }
            continue;
        }
        if !beat_wanted() {
            match control.recv_timeout(RECHECK) {
                Ok(p) => playing = p,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
            continue;
        }
        let mut capture = match audio_capture::LoopbackCapture::start() {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!("beat off: {e}");
                playing = false;
                continue;
            }
        };
        let mut detector = analysis::BeatDetector::new(capture.sample_rate());
        let mut buf = Vec::with_capacity(16_384);
        loop {
            match control.try_recv() {
                Ok(p) => playing = p,
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => return,
            }
            if !playing || !beat_wanted() {
                overlay.set_energy(0.0);
                break;
            }
            std::thread::sleep(POLL);
            capture.read(&mut buf);
            // Every analysis in the chunk; the strongest wins, so a kick that
            // falls between two polls is never lost.
            let mut peak: Option<f32> = None;
            let mut kick: Option<f32> = None;
            for f in buf.chunks(256).filter_map(|c| detector.push(c)) {
                peak = Some(peak.map_or(f.energy, |p| p.max(f.energy)));
                if f.onset {
                    kick = Some(kick.map_or(f.energy, |k| k.max(f.energy)));
                }
            }
            if let Some(energy) = peak {
                overlay.set_energy(energy);
            }
            if let Some(k) = kick
                && WALL_BEAT.load(Ordering::Relaxed)
                && last_kick.elapsed() >= KICK_GAP
            {
                last_kick = Instant::now();
                native_ui::scene_kick(k.clamp(0.0, 1.0));
            }
        }
    }
}

// ── Settings page ────────────────────────────────────────────────────────

/// What the Settings page shows about now.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StateView {
    title: String,
    artist: String,
    source: String,
    playing: bool,
    /// Changes with every new cover: ask `get_art` again.
    art_id: u64,
    palette: Vec<String>,
    /// What the wallpapers and cards are drawn in, and the highlight colour,
    /// as in the quick panel.
    colours: [String; 3],
    accent: String,
    /// The lyric line being sung (empty when none).
    line: String,
    lyrics_status: &'static str,
    offset_ms: i64,
    glowtune_open: bool,
    paused: bool,
    memory_mb: f64,
    settings: Settings,
    lyrics_moving: bool,
}

fn friendly_source(app_id: &str) -> String {
    let base = app_id
        .rsplit(['\\', '/', '!'])
        .next()
        .unwrap_or(app_id)
        .trim_end_matches(".exe");
    let lower = base.to_ascii_lowercase();
    let known = [
        ("spotify", "Spotify"),
        ("chrome", "Chrome"),
        ("msedge", "your browser"),
        ("firefox", "Firefox"),
        ("brave", "Brave"),
        ("opera", "Opera"),
        ("zen", "Zen"),
        ("applemusic", "Apple Music"),
        ("itunes", "iTunes"),
        ("tidal", "TIDAL"),
        ("deezer", "Deezer"),
        ("foobar2000", "foobar2000"),
        ("musicbee", "MusicBee"),
        ("vlc", "VLC"),
        ("zunemusic", "Media Player"),
        ("glowtune", "Glowtune"),
    ];
    known
        .iter()
        .find(|(k, _)| lower.contains(k))
        .map(|(_, name)| (*name).to_string())
        .unwrap_or_else(|| base.to_string())
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn state_view(lite: &Lite) -> StateView {
    let now = lite.now();
    let shown = lite.lyrics.shown();
    let settings = lite.settings();
    let mut line = show::current_line(&now, &shown).unwrap_or_default();
    if settings.hide_explicit {
        line = lyrics::explicit::clean(&line);
    }
    let (title, artist, source) = match &now.track {
        Some(t) if !now.stopped => (
            t.title.clone(),
            t.artist.clone(),
            friendly_source(&t.source_app),
        ),
        _ => Default::default(),
    };
    StateView {
        title,
        artist,
        source,
        playing: now.playing,
        art_id: now.art_id,
        palette: settings
            .palette(&now.palette)
            .iter()
            .map(|c| hex(*c))
            .collect(),
        colours: {
            let [a, b] = show::colors(&settings, &now);
            [a, b, show::accent(&settings, &now)].map(hex)
        },
        accent: hex(panel_view::accent(
            settings.palette(&now.palette).first().copied(),
        )),
        line,
        lyrics_status: shown.status,
        offset_ms: shown.offset_ms,
        glowtune_open: lite.stepping_back.load(Ordering::Relaxed),
        paused: lite.paused(),
        memory_mb: (sys::memory_mb() * 10.0).round() / 10.0,
        settings,
        lyrics_moving: lyrics_move::active(),
    }
}

/// The cover as a data URL, for the Settings preview.
fn art_url(lite: &Lite) -> Option<String> {
    let art = lite.now().art?;
    let mime = if art.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else {
        "image/jpeg"
    };
    Some(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&art)
    ))
}

/// Answers the Settings page (it runs in its own process, see `bridge`).
pub fn handle(lite: &Arc<Lite>, cmd: &str, args: Value) -> Value {
    match cmd {
        "get_settings" => json(&lite.settings()),
        "display_list" => json(&show::display_profiles(&lite.app)),
        "lyrics_layout_patch" => {
            let patch = args["patch"].clone();
            on_main_thread(lite, move |lite| {
                lite.change_settings_with_save(
                    |settings| {
                        if lyrics_move::active()
                            && (patch.get("lyricsWhere").is_some()
                                || patch.get("lyricsBox").is_some())
                        {
                            return Err("Finish moving the lyrics first".into());
                        }
                        let primary = (settings.lyrics_place == "wall")
                            .then(|| show::primary_display(&lite.app))
                            .flatten();
                        settings.apply_lyrics_layout_patch(
                            primary.as_ref().map(|display| display.id.as_str()),
                            &patch,
                        )
                    },
                    true,
                )
            })
            .map(|settings| json(&settings))
            .unwrap_or_else(Value::String)
        }
        "display_patch" => {
            let result = lite.change_settings_with_save(
                |settings| {
                    let id = args["id"].as_str().ok_or("Expected a display ID")?;
                    if !show::display_profiles(&lite.app)
                        .iter()
                        .any(|profile| profile.id == id)
                    {
                        return Err("That display is no longer connected".into());
                    }
                    settings.apply_display_patch(id, &args["patch"])?;
                    let main = show::primary_display(&lite.app).is_some_and(|d| d.id == id);
                    settings.off_stops_shuffle((!main).then_some(id), &args["patch"]);
                    Ok(())
                },
                true,
            );
            result
                .map(|settings| json(&settings))
                .unwrap_or_else(Value::String)
        }
        "patch_settings"
            if ["lyricsPlace", "lyricsWhere"]
                .iter()
                .any(|key| args["patch"].get(*key).is_some()) =>
        {
            patch_lyrics_placement(lite, args["patch"].clone()).unwrap_or_else(Value::String)
        }
        "patch_settings" => {
            let primary = show::primary_display(&lite.app);
            match lite.change_settings(|s| {
                s.apply_patch(&args["patch"])?;
                s.off_stops_shuffle(None, &args["patch"]);
                if args["patch"].get("cardPlace").is_some() {
                    s.clear_card_spots();
                }
                if let Some(display) = &primary {
                    s.follow_on_screen(&display.id, &args["patch"]);
                }
                Ok(())
            }) {
                Ok(new) => json(&new),
                Err(e) => Value::String(e),
            }
        }
        "preset_list" | "preset_save" | "preset_delete" | "preset_apply" => {
            handle_preset(lite, cmd, args).unwrap_or_else(Value::String)
        }
        "hotkey_list" => hotkeys::list(lite),
        "hotkey_set" => hotkeys::set(lite, &args),
        "hotkey_hold" => {
            hotkeys::hold(args["on"].as_bool().unwrap_or(false));
            Value::Null
        }
        // The quick panel's own rules for turning a screen's wallpaper or
        // lyrics on and off. `id` is null for the main screen.
        "screen_switch" => {
            let other = args["id"].as_str().map(str::to_owned);
            let action = match args["what"].as_str() {
                Some("lyrics") => panel_view::Action::Lyrics,
                _ => panel_view::Action::Wallpaper,
            };
            quick::save_switch(lite, other, action);
            json(&lite.settings())
        }
        "lyrics_move" => {
            lyrics_move::toggle_on(lite, args["screen"].as_str().map(String::from));
            json(&lyrics_move::active())
        }
        "lyrics_reset_position" => {
            if !lyrics_move::active() {
                lite.update(|s| s.lyrics_box = None);
            }
            json(&lite.settings())
        }
        "get_state" => json(&state_view(lite)),
        "get_art" => json(&art_url(lite)),
        // Moves this song's lyrics timing; 0 = back to 0 ("Sync").
        "lyrics_timing" => {
            let delta = args["deltaMs"].as_i64().unwrap_or(0);
            let offset = if delta == 0 {
                lite.lyrics.set_offset(0)
            } else {
                lite.lyrics.nudge(delta)
            };
            json(&offset)
        }
        "pause_hour" => {
            set_paused(lite, args["on"].as_bool().unwrap_or(false));
            Value::Null
        }
        "open_link" => {
            if let Some(url) = args["to"].as_str().and_then(feedback::link) {
                sys::open_url(url);
            }
            Value::Null
        }
        "update_status" => json(&lite.app.state::<update::Updates>().view()),
        "update_check" | "update_install" => {
            let done = if cmd == "update_check" {
                update::check_now(&lite.app)
            } else {
                update::install(&lite.app)
            };
            done.map_or_else(Value::String, |()| Value::Null)
        }
        "update_skip" => {
            if let Some(version) = args["version"].as_str() {
                let version = version.to_string();
                lite.update(|s| s.skipped_update = version);
            }
            Value::Null
        }
        "support_never" => {
            lite.update(|s| s.support_off = true);
            Value::Null
        }
        "feedback_info" => {
            let now = lite.now();
            let player = now
                .track
                .as_ref()
                .filter(|_| !now.stopped)
                .map(|t| friendly_source(&t.source_app));
            let profiles = show::display_profiles(&lite.app);
            let screens: Vec<_> = profiles
                .iter()
                .map(|d| (d.id.as_str(), d.primary))
                .collect();
            json(&feedback::info(
                &lite.settings(),
                lite.app.state::<update::Updates>().view().channel,
                sys::windows_version(),
                player,
                &screens,
            ))
        }
        _ => Value::Null,
    }
}

fn patch_lyrics_placement(lite: &Arc<Lite>, patch: Value) -> Result<Value, String> {
    on_main_thread(lite, move |lite| {
        lite.change_settings(|settings| {
            if lyrics_move::active() {
                return Err("Finish moving the lyrics first".into());
            }
            settings.apply_patch(&patch)
        })
    })
    .map(|settings| json(&settings))
}

fn on_main_thread(
    lite: &Arc<Lite>,
    work: impl FnOnce(&Lite) -> Result<Settings, String> + Send + 'static,
) -> Result<Settings, String> {
    let (reply, result) = mpsc::channel();
    let lite = lite.clone();
    let app = lite.app.clone();
    app.run_on_main_thread(move || {
        let _ = reply.send(work(&lite));
    })
    .map_err(|e| e.to_string())?;
    result.recv().map_err(|e| e.to_string())?
}

fn handle_preset(lite: &Arc<Lite>, cmd: &str, args: Value) -> Result<Value, String> {
    // The bridge serves one request at a time, including read-modify-write operations.
    let path = lite.settings_path.with_file_name("presets.json");
    let mut presets = presets::Presets::read(&path)?;
    if cmd == "preset_list" {
        return Ok(json(&presets.names()));
    }
    let name = args["name"].as_str().ok_or("Expected a preset name")?;
    match cmd {
        "preset_save" => {
            let overwrite = args["overwrite"]
                .as_bool()
                .ok_or("Expected an overwrite flag")?;
            let settings = lite.settings.lock().map_err(|e| e.to_string())?;
            if lyrics_move::active() {
                return Err("Finish moving the lyrics first".into());
            }
            let snapshot = settings.clone();
            drop(settings);
            presets
                .save(&path, name, overwrite, &snapshot)
                .map(|names| json(&names))
        }
        "preset_delete" => presets.delete(&path, name).map(|names| json(&names)),
        "preset_apply" => {
            let name = name.to_owned();
            on_main_thread(lite, move |lite| {
                lite.change_settings_with_save(
                    |settings| {
                        if lyrics_move::active() {
                            return Err("Finish moving the lyrics first".into());
                        }
                        presets.apply(&name, settings)
                    },
                    true,
                )
            })
            .map(|settings| json(&settings))
        }
        _ => unreachable!("only preset commands are routed here"),
    }
}

fn json<T: Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

fn set_paused(lite: &Lite, on: bool) {
    if let Ok(mut p) = lite.paused_until.lock() {
        *p = on.then(|| Instant::now() + Duration::from_secs(3600));
    }
    lite.sync_tray();
    lite.wake();
}

/// The Settings process, while it's open.
static SETTINGS_CHILD: Mutex<Option<std::process::Child>> = Mutex::new(None);

/// Closes foreground Settings, or opens it.
pub fn toggle_settings(app: &AppHandle) {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
        };
        if let Ok(mut child) = SETTINGS_CHILD.lock()
            && let Some(child) = child.as_mut()
            && matches!(child.try_wait(), Ok(None))
        {
            let mut owner = 0;
            unsafe {
                let window = GetForegroundWindow();
                GetWindowThreadProcessId(window, Some(&mut owner));
                if owner == child.id() {
                    let _ = PostMessageW(
                        Some(window),
                        WM_CLOSE,
                        Default::default(),
                        Default::default(),
                    );
                    return;
                }
            }
        }
    }
    open_settings(app);
}

/// Opens Settings in its own process, or brings it to the front.
fn open_settings(app: &AppHandle) {
    let Some(address) = app
        .try_state::<bridge::Address>()
        .map(|a| a.inner().clone())
    else {
        return;
    };
    let Ok(mut child) = SETTINGS_CHILD.lock() else {
        return;
    };
    if let Some(c) = child.as_mut()
        && matches!(c.try_wait(), Ok(None))
    {
        sys::bring_to_front(c.id());
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    match std::process::Command::new(exe)
        .args([SETTINGS_FLAG, &address.port.to_string(), &address.secret])
        .spawn()
    {
        Ok(c) => *child = Some(c),
        Err(e) => tracing::warn!("settings: {e}"),
    }
}

/// `glowtune-lite.exe --settings <port> <secret>`: only the Settings window.
const SETTINGS_FLAG: &str = "--settings";

/// The proxy every page call goes through, in the Settings process. Runs off
/// the window's thread, so the page never freezes while the main Lite answers.
#[tauri::command]
async fn lite(
    cmd: String,
    args: Value,
    address: State<'_, bridge::Address>,
) -> Result<Value, String> {
    let address = address.inner().clone();
    tauri::async_runtime::spawn_blocking(move || bridge::ask(&address, &cmd, args))
        .await
        .map_err(|e| e.to_string())?
}

/// Runs the Settings process: one web window; closing it ends the process.
fn run_settings(port: u16, secret: String) {
    tauri::Builder::default()
        .manage(bridge::Address { port, secret })
        .invoke_handler(tauri::generate_handler![lite, settings_pictures::pictures])
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::CloseRequested { .. }) {
                let address = window.state::<bridge::Address>();
                let _ = bridge::ask(&address, "hotkey_hold", serde_json::json!({"on": false}));
            }
        })
        .setup(|app| {
            WebviewWindowBuilder::new(app, "settings", WebviewUrl::App("index.html".into()))
                .title("Glowtune Lite")
                .inner_size(960.0, 760.0)
                .min_inner_size(720.0, 560.0)
                .theme(Some(tauri::Theme::Dark))
                .background_color(tauri::window::Color(22, 19, 26, 255))
                .center()
                .focused(true)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Glowtune Lite settings could not start");
}

/// Everything Lite has on screen, before it quits or its installer replaces
/// it (the other processes run the same exe, so it can't be replaced yet).
pub(crate) fn close_windows(_app: &AppHandle) {
    if let Ok(mut child) = SETTINGS_CHILD.lock()
        && let Some(mut child) = child.take()
    {
        let _ = child.kill();
        let _ = child.wait();
    }
    corner::close_all();
    native_ui::hide_scene();
    native_ui::hide_lyrics();
}

// ── Tray ─────────────────────────────────────────────────────────────────

fn build_tray(app: &AppHandle, lite: &Arc<Lite>) -> tauri::Result<()> {
    let s = lite.settings();
    let song = MenuItem::with_id(app, "song", "Nothing playing", false, None::<&str>)?;
    let lyrics = CheckMenuItem::with_id(app, "lyrics", "Lyrics", true, s.lyrics_on, None::<&str>)?;
    let glow = CheckMenuItem::with_id(app, "glow", "Glow", true, s.glow_on, None::<&str>)?;
    let wall = CheckMenuItem::with_id(app, "wall", "Wallpaper", true, s.wall_on, None::<&str>)?;
    let sync = MenuItem::with_id(app, "sync", "Sync lyrics", true, None::<&str>)?;
    let move_lyrics = MenuItem::with_id(app, "moveLyrics", "Arrange lyrics", true, None::<&str>)?;
    let pause = MenuItem::with_id(app, "pause", "Pause for 1 hour", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "Settings", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Glowtune Lite", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &song,
            &PredefinedMenuItem::separator(app)?,
            &lyrics,
            &glow,
            &wall,
            &PredefinedMenuItem::separator(app)?,
            &sync,
            &move_lyrics,
            &pause,
            &PredefinedMenuItem::separator(app)?,
            &settings,
            &quit,
        ],
    )?;
    if let Ok(mut t) = lite.tray.lock() {
        *t = Some(TrayItems {
            song,
            lyrics: lyrics.clone(),
            glow: glow.clone(),
            wall: wall.clone(),
            pause,
        });
    }
    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or_else(|| tauri::Error::AssetNotFound("icon".into()))?;
    TrayIconBuilder::with_id("glowtune-lite")
        .icon(icon)
        .tooltip("Glowtune Lite")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| {
            let lite = app.state::<Arc<Lite>>().inner().clone();
            match event.id().as_ref() {
                "lyrics" => {
                    let on = lyrics.is_checked().unwrap_or(true);
                    lite.update(|s| s.lyrics_on = on);
                }
                "glow" => {
                    let on = glow.is_checked().unwrap_or(true);
                    lite.update(|s| s.glow_on = on);
                }
                "wall" => {
                    let on = wall.is_checked().unwrap_or(true);
                    lite.set_wall(on);
                }
                "sync" => {
                    lite.lyrics.set_offset(0);
                }
                "moveLyrics" => {
                    lyrics_move::toggle(&lite);
                }
                "pause" => {
                    let on = !lite.paused();
                    set_paused(&lite, on);
                }
                "settings" => open_settings(app),
                "quit" => {
                    close_windows(app);
                    app.exit(0);
                }
                _ => {}
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                open_settings(tray.app_handle());
            }
        })
        .build(app)?;
    lite.sync_tray();
    Ok(())
}

// ── Start ────────────────────────────────────────────────────────────────

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let [_, flag, port, secret, ..] = args.as_slice()
        && let Ok(port) = port.parse()
    {
        if flag == SETTINGS_FLAG {
            return run_settings(port, secret.clone());
        }
        if let Some(card) = corner::asked(flag) {
            return corner::run(card, port, secret.clone());
        }
    }
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,wgpu_core=warn,wgpu_hal=warn,naga=warn".into()),
        )
        .with_ansi(false)
        .init();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            open_settings(app);
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let handle = app.handle().clone();
            let config_dir = app.path().app_config_dir()?;
            let cache_dir = app.path().app_cache_dir()?.join("lyrics");
            let settings_path = config_dir.join("settings.json");
            // A new install's first start doesn't get the support card.
            let had_settings = settings_path.exists();
            let settings = Settings::load(&settings_path);
            // So that only the very first start counts as one.
            if !had_settings && let Err(e) = settings.save(&settings_path) {
                tracing::warn!("settings not saved: {e}");
            }

            let overlay = match Overlay::spawn(settings.overlay_config(true)) {
                Ok(o) => Some(Arc::new(o)),
                Err(e) => {
                    tracing::warn!("no glow on this PC: {e}");
                    None
                }
            };
            let (wake, wake_rx) = mpsc::channel();
            let (beat, beat_rx) = mpsc::channel();
            if let Some(o) = overlay.clone() {
                std::thread::Builder::new()
                    .name("lite-beat".into())
                    .spawn(move || beat_loop(beat_rx, o))?;
            }
            let lyrics_wake = wake.clone();
            let lyrics = Arc::new(LyricsNow::new(
                cache_dir,
                Box::new(move || {
                    let _ = lyrics_wake.send(());
                }),
            ));
            lyrics.ask_more(settings.more_lyrics_sources);
            let lite = Arc::new(Lite {
                app: handle.clone(),
                settings: Mutex::new(settings),
                settings_path,
                now: Mutex::new(Now {
                    stopped: true,
                    ..Now::default()
                }),
                lyrics,
                overlay,
                wake,
                beat,
                paused_until: Mutex::new(None),
                stepping_back: AtomicBool::new(sys::glowtune_running()),
                tray: Mutex::new(None),
                main_display: Mutex::new(String::new()),
                _media: Mutex::new(None),
            });
            app.manage(lite.clone());
            app.manage(update::Updates::new(&handle));
            app.manage(bridge::serve(lite.clone())?);
            build_tray(&handle, &lite)?;
            hotkeys::start(&lite);

            // The wallpaper's window was closed (Alt+F4): switch it off.
            let closer = lite.clone();
            native_ui::on_scene_action(move |action| {
                if action == native_ui::SceneAction::Close {
                    closer.set_wall(false);
                }
            });

            match MediaWatcher::start() {
                Ok((watcher, events)) => {
                    if let Ok(mut m) = lite._media.lock() {
                        *m = Some(watcher);
                    }
                    let media = lite.clone();
                    std::thread::Builder::new()
                        .name("lite-media".into())
                        .spawn(move || media_loop(media, events))?;
                }
                Err(e) => tracing::error!("can't follow the music: {e}"),
            }

            let shower = lite.clone();
            std::thread::Builder::new()
                .name("lite-show".into())
                .spawn(move || show::run(handle, shower, wake_rx))?;
            if let Some(address) = app.try_state::<bridge::Address>() {
                let address = address.inner().clone();
                support::on_start(lite.clone(), address.clone(), had_settings);
                update::start(lite.clone(), address);
            }
            // Lite has no window of its own: show a new user where it is.
            if !had_settings {
                open_settings(app.handle());
            }
            tracing::info!("Glowtune Lite {} started", env!("CARGO_PKG_VERSION"));
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Glowtune Lite could not start");

    app.run(|_app, event| {
        // Closing Settings must not end Lite: it lives in the tray.
        if let RunEvent::ExitRequested { api, code, .. } = event
            && code.is_none()
        {
            api.prevent_exit();
        }
    });
}
