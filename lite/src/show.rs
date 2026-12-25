//! The show loop: decides what's on screen, twice a second or when woken.
//!
//! ```text
//!  active = full Glowtune not running && not "Pause for 1 hour"
//!  glow      = glow on && active                       (overlay hides itself when idle
//!                                                       and, if asked, over full screen)
//!  lyrics    = lyrics on && active && playing && synced lines
//!  wallpaper = wallpaper on && active && a song (playing or paused)
//!              draws beneath the desktop icons
//! ```
//! Sending the same state again is free on the native side, so every tick
//! simply sends everything.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use native_ui::{LyricLine, LyricsAlign, LyricsBox, LyricsClock, LyricsLook, LyricsStyle};
use serde::Serialize;
use tauri::AppHandle;

use crate::card::{CardState, Playing};
use crate::lyrics_move::PreviewHint;
use crate::lyrics_now::Shown;
use crate::settings::Settings;
use crate::{Lite, Now};

const TICK: Duration = Duration::from_millis(500);
/// How often to look for the full Glowtune and re-read the screens.
const SLOW_TICK: Duration = Duration::from_secs(2);
/// The floating lyrics box at 100 %, logical px (same as Glowtune's).
const LYRICS_BOX: (f32, f32) = (1200.0, 260.0);
const WALL_LYRICS_BOX: (f32, f32) = (1500.0, 440.0);
/// The lyric text size at 100 % (Glowtune's default theme).
const LYRICS_SIZE: f32 = 50.0;
const DEFAULT_COLORS: [[u8; 3]; 2] = [[0x8b, 0x7c, 0xff], [0x5c, 0xa0, 0xff]];

/// The main screen: whole area and work area (physical px) and scale.
#[derive(Clone, Copy, PartialEq)]
struct Screen {
    full: [i32; 4],
    work: [i32; 4],
    scale: f64,
}

impl Screen {
    /// The wallpaper's box on this screen.
    fn scene_box(self) -> native_ui::SceneBox {
        let [x, y, width, height] = self.full;
        native_ui::SceneBox {
            x,
            y,
            width: width as u32,
            height: height as u32,
            scale: self.scale as f32,
        }
    }
}

#[derive(Serialize)]
pub(crate) struct DisplayProfile {
    pub id: String,
    pub name: String,
    pub primary: bool,
    /// Where it is on the desktop: left, top, width, height (device px).
    pub area: [i32; 4],
    #[serde(skip)]
    screen: Screen,
}

impl DisplayProfile {
    pub(crate) fn scene_box(&self) -> native_ui::SceneBox {
        self.screen.scene_box()
    }

    /// Where the screen starts on the desktop, left to right.
    pub(crate) fn left(&self) -> i32 {
        self.screen.full[0]
    }

    /// Where the Move lyrics editor sits on this screen's wallpaper.
    pub(crate) fn editor_placement(
        &self,
        settings: &Settings,
        rect: Option<[i32; 4]>,
    ) -> EditorPlacement {
        let rect = rect.unwrap_or_else(|| default_box(settings, self.screen));
        EditorPlacement::new(
            clamp_box(rect, self.screen.work, self.screen.scale),
            self.screen,
        )
    }

    pub(crate) fn wall_box(&self, settings: &Settings) -> [i32; 4] {
        let wall = settings.wall_settings(&self.id);
        wall_lyrics_box(settings, &wall, &self.id, self.screen, self.primary)
    }

    pub(crate) fn relative_box(&self, [x, y, w, h]: [i32; 4]) -> [i32; 4] {
        [
            x.saturating_sub(self.screen.work[0]),
            y.saturating_sub(self.screen.work[1]),
            w,
            h,
        ]
    }
}

pub(crate) fn display_profiles(app: &AppHandle) -> Vec<DisplayProfile> {
    let primary = main_screen(app);
    let mut profiles = app
        .available_monitors()
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .filter_map(|(index, monitor)| {
            let device = monitor.name()?.clone();
            let screen = screen_of(monitor);
            let (id, name) = display_identity(&device)
                .unwrap_or_else(|| (device, format!("Display {}", index + 1)));
            Some(DisplayProfile {
                id,
                name: format!("{} · {} × {}", name, screen.full[2], screen.full[3]),
                primary: primary == Some(screen),
                area: screen.full,
                screen,
            })
        })
        .collect::<Vec<_>>();
    profiles.sort_by_key(|display| !display.primary);
    profiles
}

pub(crate) fn primary_display(app: &AppHandle) -> Option<DisplayProfile> {
    display_profiles(app)
        .into_iter()
        .find(|display| display.primary)
}

#[cfg(windows)]
fn display_identity(device: &str) -> Option<(String, String)> {
    use windows::Win32::Graphics::Gdi::{DISPLAY_DEVICEW, EnumDisplayDevicesW};
    use windows::core::PCWSTR;

    // Ask Windows for the monitor interface path, which survives changes to the desktop origin.
    const GET_DEVICE_INTERFACE_NAME: u32 = 1;
    let device: Vec<_> = device.encode_utf16().chain(Some(0)).collect();
    let mut target = DISPLAY_DEVICEW {
        cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    if !unsafe {
        EnumDisplayDevicesW(
            PCWSTR(device.as_ptr()),
            0,
            &mut target,
            GET_DEVICE_INTERFACE_NAME,
        )
    }
    .as_bool()
    {
        return None;
    }
    let decode = |text: &[u16]| {
        String::from_utf16_lossy(&text[..text.iter().position(|&c| c == 0).unwrap_or(text.len())])
    };
    let id = decode(&target.DeviceID);
    let name = decode(&target.DeviceString);
    (!id.is_empty()).then_some((id, name))
}

#[cfg(not(windows))]
fn display_identity(_device: &str) -> Option<(String, String)> {
    None
}

fn screen_of(m: tauri::Monitor) -> Screen {
    let (p, s) = (m.position(), m.size());
    let w = m.work_area();
    Screen {
        full: [p.x, p.y, s.width as i32, s.height as i32],
        work: [
            w.position.x,
            w.position.y,
            w.size.width as i32,
            w.size.height as i32,
        ],
        scale: m.scale_factor(),
    }
}

fn main_screen(app: &AppHandle) -> Option<Screen> {
    app.primary_monitor().ok()?.map(screen_of)
}

fn screen_distance(rect: [i32; 4], screen: Screen) -> i64 {
    let [x, y, w, h] = rect.map(i64::from);
    let [sx, sy, sw, sh] = screen.full.map(i64::from);
    let dx = (sx - x - w / 2).max(x + w / 2 - sx - sw).max(0);
    let dy = (sy - y - h / 2).max(y + h / 2 - sy - sh).max(0);
    dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy))
}

fn clamp_box(rect: [i32; 4], work: [i32; 4], scale: f64) -> [i32; 4] {
    let [x, y, w, h] = rect;
    let [left, top, width, height] = work;
    let w = w.clamp(((320.0 * scale) as i32).min(width), width);
    let h = h.clamp(((120.0 * scale) as i32).min(height), height);
    [
        x.clamp(left, left + width - w),
        y.clamp(top, top + height - h),
        w,
        h,
    ]
}

fn placed_box(rect: [i32; 4], screens: &[Screen], primary: Screen) -> ([i32; 4], Screen) {
    let screen = screens
        .iter()
        .copied()
        .min_by_key(|s| screen_distance(rect, *s))
        .unwrap_or(primary);
    (clamp_box(rect, screen.work, screen.scale), screen)
}

pub(crate) fn editor_box(
    app: &AppHandle,
    settings: &Settings,
    rect: Option<[i32; 4]>,
) -> Option<EditorPlacement> {
    let primary = main_screen(app)?;
    let Some(rect) = rect else {
        return Some(EditorPlacement::new(
            default_box(settings, primary),
            primary,
        ));
    };
    if settings.lyrics_place == "wall" {
        return Some(EditorPlacement::new(
            clamp_box(rect, primary.work, primary.scale),
            primary,
        ));
    }
    let screens = app
        .available_monitors()
        .unwrap_or_default()
        .into_iter()
        .map(screen_of)
        .collect::<Vec<_>>();
    let (rect, screen) = placed_box(rect, &screens, primary);
    Some(EditorPlacement::new(rect, screen))
}

pub(crate) struct EditorPlacement {
    pub rect: [i32; 4],
    pub work: [i32; 4],
    pub scale: f64,
}

impl EditorPlacement {
    fn new(rect: [i32; 4], screen: Screen) -> Self {
        Self {
            rect,
            work: screen.work,
            scale: screen.scale,
        }
    }
}

struct LyricPlacement {
    rect: [i32; 4],
    screen: Screen,
    editor_window: Option<isize>,
}

/// A screen's art card, and the last wallpaper drawn with it: kept through
/// the short gap between songs.
#[derive(Default)]
struct CardHold {
    state: CardState,
    scene: Option<native_ui::SceneState>,
}

/// Lines as drawn: explicit words hidden if asked. Cached per song.
struct CleanLines {
    from: Option<Arc<[LyricLine]>>,
    hide: bool,
    out: Arc<[LyricLine]>,
}

impl CleanLines {
    fn get(&mut self, lines: &Arc<[LyricLine]>, hide: bool) -> Arc<[LyricLine]> {
        let same = self.from.as_ref().is_some_and(|f| Arc::ptr_eq(f, lines)) && self.hide == hide;
        if !same {
            self.out = if hide {
                lines
                    .iter()
                    .map(|l| LyricLine {
                        time_ms: l.time_ms,
                        text: lyrics::explicit::clean(&l.text),
                        words: l
                            .words
                            .iter()
                            .map(|word| native_ui::LyricWord {
                                time_ms: word.time_ms,
                                text: lyrics::explicit::clean(&word.text),
                            })
                            .collect(),
                    })
                    .collect::<Vec<_>>()
                    .into()
            } else {
                lines.clone()
            };
            self.from = Some(lines.clone());
            self.hide = hide;
        }
        self.out.clone()
    }
}

pub fn run(app: AppHandle, lite: Arc<Lite>, wake: Receiver<()>) {
    let mut last_glow: Option<overlay::OverlayConfig> = None;
    let mut glowtune = false;
    let mut screen: Option<Screen> = None;
    let mut displays = Vec::new();
    let mut screens = Vec::new();
    let mut desktop = true;
    let mut last_wall = None;
    let mut slow_at: Option<Instant> = None;
    let mut last_hint = None;
    let mut clean = CleanLines {
        from: None,
        hide: false,
        out: Arc::from(Vec::new()),
    };
    let mut wall_clock = crate::time::WallClock::default();
    let mut secondary_clocks = std::collections::BTreeMap::<String, crate::time::WallClock>::new();
    let mut wall_card = CardHold::default();
    let mut secondary_cards = std::collections::BTreeMap::<String, CardHold>::new();
    let started = Instant::now();
    let mut was_stepping_back = lite.stepping_back.load(Ordering::Relaxed);
    let mut songs = crate::shuffle::Watch::default();
    let mut last_palette = Vec::new();
    let mut was_mine = false;
    loop {
        match wake.recv_timeout(TICK) {
            Ok(()) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        while wake.try_recv().is_ok() {}

        let poll_screens = slow_at.is_none_or(|t| t.elapsed() >= SLOW_TICK);
        if poll_screens {
            glowtune = crate::sys::glowtune_running();
            screen = main_screen(&app).or(screen);
            displays = display_profiles(&app);
            if let Some(main) = displays.iter().find(|d| d.primary)
                && let Ok(mut id) = lite.main_display.lock()
                && *id != main.id
            {
                id.clone_from(&main.id);
                drop(id);
                lite.sync_tray();
            }
            secondary_clocks.retain(|id, _| displays.iter().any(|display| &display.id == id));
            secondary_cards.retain(|id, _| displays.iter().any(|display| &display.id == id));
            slow_at = Some(Instant::now());
        }
        lite.stepping_back.store(glowtune, Ordering::Relaxed);
        if glowtune != was_stepping_back {
            crate::hotkeys::refresh(&lite);
            tracing::info!(
                "{}",
                if glowtune {
                    "Glowtune is open: Lite steps back"
                } else {
                    "Glowtune closed: Lite is back"
                }
            );
            was_stepping_back = glowtune;
            lite.sync_tray();
        }
        let paused = lite.paused();
        if !paused
            && let Ok(mut p) = lite.paused_until.lock()
            && p.is_some()
        {
            // The hour is over.
            *p = None;
            drop(p);
            lite.sync_tray();
        }
        let active = !glowtune && !paused;
        if !active && crate::lyrics_move::active() {
            crate::lyrics_move::cancel();
        }
        let mut s = lite.settings();
        let now = lite.now();

        // A new song: the sections on Shuffle pick their next look. Not while
        // something is being dragged in the editor.
        if let Some(track) = now.track.as_ref().filter(|_| now.playing && active)
            && songs.new_song(
                &track.source_app,
                &track.title,
                &track.artist,
                Instant::now(),
            )
            && !crate::quick::dragging()
            && !displays.is_empty()
        {
            let screens: Vec<(&str, bool)> = displays
                .iter()
                .map(|d| (d.id.as_str(), d.primary))
                .collect();
            lite.update(|s| crate::shuffle::roll(s, &screens, crate::shuffle::random));
            s = lite.settings();
        }

        // The glow takes the same colours as everything else.
        let mine = s.colour_mode == "mine";
        let mut palette = s.palette(&now.palette);
        // Back from our colours with no cover to take them from.
        if palette.is_empty() && was_mine && !mine {
            palette = std::borrow::Cow::Borrowed(&DEFAULT_COLORS);
        }
        if !palette.is_empty()
            && *last_palette != *palette
            && let Some(o) = lite.overlay.as_ref()
        {
            o.set_palette(&palette);
            last_palette = palette.to_vec();
            was_mine = mine;
        }

        // Glow: the overlay fades in and out with the music by itself.
        let glow = s.overlay_config(active);
        if last_glow.as_ref() != Some(&glow) {
            if let Some(o) = lite.overlay.as_ref() {
                o.set_config(glow.clone());
            }
            last_glow = Some(glow);
        }

        let Some(scr) = screen else {
            continue;
        };
        let primary_id = displays
            .iter()
            .find(|d| d.primary)
            .map_or("", |d| d.id.as_str());
        let mut primary_wall = s.wall_settings(primary_id).into_owned();
        primary_wall.wall_on = s.wallpaper_enabled(primary_id, true);
        primary_wall.lyrics_on &= s.lyrics_on;
        let ms = started.elapsed().as_millis() as u64;
        let (primary_scene, mut wants_beat) = wallpaper_state(
            &primary_wall,
            &now,
            active,
            scr,
            &mut wall_clock,
            (&mut wall_card, ms),
        );
        let wall_covered = now.playing && primary_scene.as_ref().is_some_and(|s| s.frozen);
        if let Some(scene) = primary_scene {
            native_ui::set_scene(scene);
        } else {
            native_ui::hide_primary_scene();
        }
        let shown = lite.lyrics.shown();
        let lines = clean.get(&shown.lines, s.hide_explicit);
        let mut secondary_scenes = Vec::new();
        let mut secondary_lyrics = Vec::new();
        // The Move lyrics editor previews on one screen: the main one, or
        // (when the panel picked it) another.
        let preview = crate::lyrics_move::preview().filter(|_| active);
        let edited = crate::lyrics_move::target();
        let (preview, other_preview) = match edited {
            Some(_) => (None, preview),
            None => (preview, None),
        };
        for display in displays.iter().filter(|display| !display.primary) {
            let mut wall = s.wall_settings(&display.id).into_owned();
            wall.wall_on = s.wallpaper_enabled(&display.id, false);
            wall.lyrics_on &= s.lyrics_on;
            // Its own, so the art card knows whether a new look is coming.
            wall.shuffle = s.shuffle_of(&display.id, false).clone();
            let clock = secondary_clocks.entry(display.id.clone()).or_default();
            let card = secondary_cards.entry(display.id.clone()).or_default();
            if let (Some(scene), beat) =
                wallpaper_state(&wall, &now, active, display.screen, clock, (card, ms))
            {
                wants_beat |= beat;
                let previewed = other_preview.filter(|_| edited.as_ref() == Some(&display.id));
                // Words being placed show even over a covered desktop.
                let lyrics_active = previewed.is_some() || !scene.frozen;
                secondary_scenes.push((display.id.clone(), scene));
                let rect = previewed.map_or_else(
                    || wall_lyrics_box(&s, &wall, &display.id, display.screen, false),
                    |p| clamp_box(p.rect, display.screen.work, display.screen.scale),
                );
                secondary_lyrics.push((
                    display.id.clone(),
                    lyrics_state(
                        &wall,
                        &now,
                        &shown,
                        lines.clone(),
                        lyrics_active,
                        LyricPlacement {
                            rect,
                            screen: display.screen,
                            editor_window: previewed.map(|p| p.hwnd),
                        },
                    ),
                ));
            }
        }
        if let (Some(preview), Some(id)) = (other_preview, &edited) {
            let drawn = secondary_lyrics
                .iter()
                .any(|(other, state)| other == id && state.shown);
            let hint = (
                preview.hwnd,
                if !s.lyrics_on {
                    PreviewHint::Disabled
                } else if !secondary_scenes.iter().any(|(other, _)| other == id) {
                    PreviewHint::WallpaperOff
                } else if drawn {
                    PreviewHint::Drag
                } else {
                    PreviewHint::Waiting
                },
            );
            if last_hint != Some(hint) {
                crate::lyrics_move::show_hint(hint.0, hint.1);
                last_hint = Some(hint);
            }
        }
        native_ui::set_secondary_scenes(secondary_scenes);
        native_ui::set_secondary_lyrics(secondary_lyrics);
        crate::WALL_BEAT.store(wants_beat, Ordering::Relaxed);
        let mut ours = crate::corner::pids();
        ours.extend(
            crate::SETTINGS_CHILD
                .lock()
                .ok()
                .and_then(|child| child.as_ref().map(std::process::Child::id)),
        );
        desktop = crate::sys::foreground_desktop(scr.full, &ours).unwrap_or(desktop);
        let place = if preview.is_some() {
            s.lyrics_place.as_str()
        } else if primary_wall.wall_on && desktop {
            "wall"
        } else {
            "float"
        };
        let selected = s.with_lyrics_layout(place);
        let lyric_settings = if place == "wall" {
            &primary_wall
        } else {
            selected.as_ref()
        };
        let wall = lyric_settings.lyrics_place == "wall";
        if lyric_settings.lyrics_box.is_some() && !wall {
            if (poll_screens || screens.is_empty())
                && let Ok(monitors) = app.available_monitors()
            {
                screens = monitors.into_iter().map(screen_of).collect();
            }
        } else {
            screens.clear();
        }
        if preview.is_none() && last_wall != Some(wall) {
            tracing::debug!(wallpaper = wall, "Automatic lyrics placement changed");
            last_wall = Some(wall);
        }
        let wall_on = lyric_settings.wall_on && now.track.is_some() && !now.stopped;
        // Wallpaper words under other windows rest, as on the other displays.
        let wall_shown = wall_on && !wall_covered;
        if let Some(preview) = preview {
            let drawn = show_lyrics(
                lyric_settings,
                &now,
                &shown,
                lines,
                active && (!wall || wall_on),
                LyricPlacement {
                    rect: if wall {
                        clamp_box(preview.rect, scr.work, scr.scale)
                    } else {
                        preview.rect
                    },
                    screen: Screen {
                        scale: if wall { scr.scale } else { preview.scale },
                        ..scr
                    },
                    editor_window: Some(preview.hwnd),
                },
            );
            let hint = (
                preview.hwnd,
                if !s.lyrics_on {
                    PreviewHint::Disabled
                } else if wall && !s.wall_on {
                    PreviewHint::WallpaperOff
                } else if drawn {
                    PreviewHint::Drag
                } else {
                    PreviewHint::Waiting
                },
            );
            if last_hint != Some(hint) {
                crate::lyrics_move::show_hint(hint.0, hint.1);
                last_hint = Some(hint);
            }
        } else {
            if other_preview.is_none() {
                last_hint = None;
            }
            let (rect, lyr_screen) = if wall {
                (
                    wall_lyrics_box(&s, lyric_settings, primary_id, scr, true),
                    scr,
                )
            } else {
                lyric_settings.lyrics_box.map_or_else(
                    || (default_box(lyric_settings, scr), scr),
                    |r| placed_box(r, &screens, scr),
                )
            };
            show_lyrics(
                lyric_settings,
                &now,
                &shown,
                lines,
                active && (!wall || wall_shown),
                LyricPlacement {
                    rect,
                    screen: lyr_screen,
                    editor_window: None,
                },
            );
        }
    }
}

pub(crate) fn colors(s: &Settings, now: &Now) -> [[u8; 3]; 2] {
    match s.palette(&now.palette).as_ref() {
        [] => DEFAULT_COLORS,
        [one] => [*one, *one],
        [a, b, ..] => [*a, *b],
    }
}

/// The third colour, or the second when there are only two.
pub(crate) fn accent(s: &Settings, now: &Now) -> [u8; 3] {
    let second = colors(s, now)[1];
    s.palette(&now.palette).get(2).copied().unwrap_or(second)
}

/// The song clock for the lyrics (with this song's timing added).
fn clock(now: &Now, offset_ms: i64) -> LyricsClock {
    let duration_ms = now
        .track
        .as_ref()
        .and_then(|t| t.duration)
        .or_else(|| now.timeline.as_ref().and_then(|t| t.duration))
        .map(|d| d.as_secs_f64() * 1000.0);
    match &now.timeline {
        Some(t) => LyricsClock {
            position_ms: t.position.as_secs_f64() * 1000.0 + offset_ms as f64,
            reported_at_ms: now.timeline_at_ms,
            rate: if t.rate > 0.0 { t.rate } else { 1.0 },
            playing: now.playing,
            duration_ms,
        },
        None => LyricsClock {
            position_ms: offset_ms as f64,
            reported_at_ms: crate::wall_ms(),
            rate: 1.0,
            playing: false,
            duration_ms,
        },
    }
}

/// The title and how far through the song is (0..1), in whole seconds.
fn song_progress(now: &Now) -> (&str, f64) {
    let title = now.track.as_ref().map_or("", |t| t.title.as_str());
    let c = clock(now, 0);
    let mut position = c.position_ms;
    if c.playing {
        position += (crate::wall_ms() - c.reported_at_ms).max(0.0) * c.rate;
    }
    let done = match c.duration_ms {
        Some(duration) if duration > 0.0 => (position / 1000.0).floor() * 1000.0 / duration,
        _ => 0.0,
    };
    (title, done.clamp(0.0, 1.0))
}

/// The line being sung now, for the Settings preview.
pub fn current_line(now: &Now, shown: &Shown) -> Option<String> {
    if shown.status != "synced" {
        return None;
    }
    let c = clock(now, shown.offset_ms);
    let mut pos = c.position_ms;
    if c.playing {
        pos += (crate::wall_ms() - c.reported_at_ms).max(0.0) * c.rate;
    }
    let n = shown.lines.partition_point(|l| l.time_ms <= pos);
    shown.lines.get(n.checked_sub(1)?).map(|l| l.text.clone())
}

fn show_lyrics(
    s: &Settings,
    now: &Now,
    shown: &Shown,
    lines: Arc<[LyricLine]>,
    active: bool,
    placement: LyricPlacement,
) -> bool {
    let state = lyrics_state(s, now, shown, lines, active, placement);
    let shown = state.shown;
    native_ui::set_lyrics(state) && shown
}

fn lyrics_state(
    s: &Settings,
    now: &Now,
    shown: &Shown,
    lines: Arc<[LyricLine]>,
    active: bool,
    LyricPlacement {
        rect,
        screen: scr,
        editor_window,
    }: LyricPlacement,
) -> native_ui::LyricsState {
    let wallpaper = s.lyrics_place == "wall";
    let on = active && now.playing && shown.status == "synced" && !lines.is_empty() && s.lyrics_on;

    let k = s.lyrics_size / 100.0;
    let scale = scr.scale as f32;
    let [x, y, w, h] = rect;
    let (width, height) = (w as f32 / scale, h as f32 / scale);
    // On the wallpaper the words are as big as Glowtune's: sized from the
    // screen. Stars sizes its own words from the box, like the floating look.
    let (lyric_size, next_ratio) = if wallpaper && s.lyrics_style != "stars" {
        let screen = (scr.full[2] as f32 / scale, scr.full[3] as f32 / scale);
        (wall_lyric_size(&s.lyrics_style, screen) * k, 0.36)
    } else {
        (LYRICS_SIZE * k, 0.56)
    };
    native_ui::LyricsState {
        shown: on,
        editor_window,
        wallpaper,
        lines,
        clock: clock(now, shown.offset_ms),
        look: LyricsLook {
            style: match (s.lyrics_style.as_str(), s.lyrics_motion.as_str()) {
                ("stars", _) => LyricsStyle::Stars,
                ("rain", _) => LyricsStyle::Rain,
                ("shards", _) => LyricsStyle::Shards,
                ("code", _) => LyricsStyle::Code,
                ("melt", _) => LyricsStyle::Melt,
                ("bold", _) => LyricsStyle::Bold,
                ("outline", _) => LyricsStyle::Outline,
                ("sticker", _) => LyricsStyle::Sticker,
                ("flow", _) => LyricsStyle::Flow,
                ("depth", _) => LyricsStyle::Depth,
                ("orbit", _) => LyricsStyle::Orbit,
                ("tags", _) => LyricsStyle::Tags,
                ("garden", _) => LyricsStyle::Garden,
                ("stack", _) => LyricsStyle::Stack,
                ("lens", _) => LyricsStyle::Lens,
                ("focus", _) => LyricsStyle::Focus,
                ("poster", _) => LyricsStyle::Poster,
                ("messages", _) => LyricsStyle::Messages,
                ("spark", _) => LyricsStyle::Spark,
                (_, "still") => LyricsStyle::Static,
                (_, "karaoke") => LyricsStyle::Karaoke,
                _ => LyricsStyle::Rise,
            },
            align: match s.lyrics_where.as_str() {
                "top" => LyricsAlign::Top,
                "middle" => LyricsAlign::Center,
                _ => LyricsAlign::Bottom,
            },
            font: "Bricolage Grotesque".into(),
            size: lyric_size,
            next_ratio,
            colors: colors(s, now),
            accent: accent(s, now),
        },
        title: now.track.as_ref().map_or("", |t| t.title.as_str()).into(),
        artist: now.track.as_ref().map_or("", |t| t.artist.as_str()).into(),
        place: LyricsBox {
            x,
            y,
            width,
            height,
            scale,
        },
    }
}

/// Glowtune's wallpaper lyric size at 100 % on a `vw` x `vh` screen.
fn wall_lyric_size(style: &str, (vw, vh): (f32, f32)) -> f32 {
    // The height Glowtune gives the word-by-word styles, and its width.
    let area = (vh * 0.46).clamp(260.0, 580.0);
    let wide = vw * 0.5;
    match style {
        // The song-wide styles: the size of their main words (Poster: how
        // wide its block is).
        "flow" => (vw * 0.029).clamp(30.0, 64.0),
        "depth" => (area * 0.10).min(wide * 0.072).clamp(26.0, 92.0),
        "orbit" => area * 0.062,
        "tags" => (area * 0.105).min(wide * 0.076).clamp(30.0, 104.0),
        "garden" => (wide * 0.075).clamp(26.0, 96.0),
        "stack" => (wide * 0.085).min(area * 0.3).clamp(40.0, 150.0),
        "lens" | "focus" => (wide * 0.052).min(area * 0.22).clamp(26.0, 78.0),
        "poster" => (wide * 0.82).min(area * 1.9).min(1100.0),
        "messages" => (vw * 0.015).clamp(17.0, 23.0),
        "spark" => (wide * 0.05).clamp(22.0, 56.0),
        "rain" => (area * 0.10).clamp(28.0, 88.0),
        "shards" => (area * 0.13).clamp(34.0, 124.0),
        "code" | "melt" => (area * 0.12).clamp(32.0, 116.0),
        _ => (vw * 0.044).clamp(38.0, 104.0),
    }
}

fn wall_lyrics_box(
    settings: &Settings,
    wall: &Settings,
    id: &str,
    screen: Screen,
    primary: bool,
) -> [i32; 4] {
    let relative = settings.has_display_lyrics_box(id);
    match wall.lyrics_box {
        Some([x, y, w, h]) if relative => clamp_box(
            [
                x.saturating_add(screen.work[0]),
                y.saturating_add(screen.work[1]),
                w,
                h,
            ],
            screen.work,
            screen.scale,
        ),
        Some(rect) if primary => clamp_box(rect, screen.work, screen.scale),
        _ => default_box(wall, screen),
    }
}

fn default_box(s: &Settings, scr: Screen) -> [i32; 4] {
    let k = s.lyrics_size / 100.0;
    let scale = scr.scale as f32;
    let margin = (24.0 * scale) as i32;
    let box_size = if s.lyrics_place == "wall" {
        WALL_LYRICS_BOX
    } else {
        LYRICS_BOX
    };
    let width = ((box_size.0 * k * scale) as i32).min((scr.work[2] - 2 * margin).max(1));
    let height = ((box_size.1 * k * scale) as i32).min(scr.work[3]);
    let free = scr.work[3] - height;
    let x = scr.work[0] + (scr.work[2] - width) / 2;
    let y = scr.work[1]
        + match s.lyrics_where.as_str() {
            "top" => margin.min(free),
            "middle" => free / 2,
            _ => (free - margin).max(0),
        };
    [x, y, width, height]
}

/// The wallpaper setting as the native scene names it.
pub(crate) fn wallpaper_of(name: &str) -> native_ui::SceneWallpaper {
    use native_ui::SceneWallpaper as W;
    match name {
        "none" => W::None,
        "cover" => W::Cover,
        "silk" => W::Silk,
        "water" => W::Water,
        "frost" => W::Frost,
        "mosaic" => W::Mosaic,
        "halftone" => W::Halftone,
        "dots" => W::Dots,
        "living" => W::Living,
        "aurora" => W::Aurora,
        "ascii" => W::Ascii,
        "caustics" => W::Caustics,
        _ => W::Art,
    }
}

fn wallpaper_state(
    s: &Settings,
    now: &Now,
    active: bool,
    scr: Screen,
    clock: &mut crate::time::WallClock,
    (hold, ms): (&mut CardHold, u64),
) -> (Option<native_ui::SceneState>, bool) {
    let on = s.wall_on && active && now.track.is_some() && !now.stopped;
    if !on {
        // Between two songs the player can report nothing for a moment.
        if s.wall_on
            && active
            && hold.state.update(ms, None, false, 0).is_some()
            && let Some(mut scene) = hold.scene.clone()
        {
            scene.frozen = true;
            if let Some(card) = &mut scene.card {
                card.playing = false;
            }
            return (Some(scene), false);
        }
        clock.clear();
        *hold = CardHold::default();
        return (None, false);
    }
    let r = scr.full;
    let two = colors(s, now);
    let third = accent(s, now);
    // Covered by windows: it stands still (no frames, no beat).
    let covered = crate::sys::desktop_covered(native_ui::scene_window(), r);
    let frozen = !now.playing || covered;
    let wallpaper = wallpaper_of(&s.wall_background);
    let moves = !matches!(
        wallpaper,
        native_ui::SceneWallpaper::None
            | native_ui::SceneWallpaper::Art
            | native_ui::SceneWallpaper::Cover
    );
    let state = native_ui::SceneState {
        shown: true,
        frozen,
        wallpaper,
        clock: clock
            .scene(&s.wall_clock, song_progress(now), covered)
            .map(|mut scene| {
                scene.at = s.clock_at;
                scene.size = s.clock_size.unwrap_or(native_ui::USUAL_SIZE);
                scene
            }),
        palette: [two[0], two[1], third],
        art: now.art.clone(),
        card: scene_card(s, now, &mut hold.state, ms, !frozen),
        place: scr.scene_box(),
    };
    hold.scene = state.card.is_some().then(|| state.clone());
    (Some(state), moves && !frozen)
}

pub(crate) fn art_look(id: &str) -> Option<native_ui::ArtLook> {
    use native_ui::ArtLook as L;
    Some(match id {
        "tilt" => L::Tilt,
        "print" => L::Print,
        "vinyl" => L::Vinyl,
        "glow" => L::Glow,
        "cassette" => L::Cassette,
        "cd" => L::Cd,
        "polaroid" => L::Polaroid,
        "stack" => L::Stack,
        _ => return None,
    })
}

pub(crate) fn card_spot(id: &str) -> native_ui::CardPlace {
    match id {
        "right" => native_ui::CardPlace::Right,
        "bottom-left" => native_ui::CardPlace::BottomLeft,
        "bottom-right" => native_ui::CardPlace::BottomRight,
        _ => native_ui::CardPlace::Left,
    }
}

/// The album art card, when this screen has one switched on. With `animate`
/// off (paused, covered) a new song's card is simply there.
fn scene_card(
    s: &Settings,
    now: &Now,
    card: &mut CardState,
    ms: u64,
    animate: bool,
) -> Option<native_ui::SceneCard> {
    let Some(look) = art_look(&s.art_card) else {
        card.clear();
        return None;
    };
    let playing = now.track.as_ref().map(|track| Playing {
        title: &track.title,
        artist: &track.artist,
        art: now.art.as_ref(),
    });
    // With Shuffle on, wait for the new look so both change together.
    let settle = if s.shuffle.art.on {
        crate::shuffle::SETTLE.as_millis() as u64
    } else {
        0
    };
    let shown = card.update(ms, playing, animate, settle)?;
    Some(native_ui::SceneCard {
        look,
        place: card_spot(&s.card_place),
        at: s.card_at,
        size: s.card_size.unwrap_or(native_ui::USUAL_SIZE),
        title: shown.title.clone(),
        artist: shown.artist.clone(),
        art: shown.art.clone(),
        seq: u64::from(shown.seq),
        playing: now.playing,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_wallpaper_lyrics_are_larger_and_centered_on_the_main_screen() {
        let screen = Screen {
            full: [-1920, 0, 1920, 1080],
            work: [-1920, 0, 1920, 1040],
            scale: 1.0,
        };
        let mut settings = Settings::default();
        let [_, float_y, float_w, float_h] = default_box(&settings, screen);
        settings.set_lyrics_place("wall");
        let [wall_x, wall_y, wall_w, wall_h] = default_box(&settings, screen);
        assert!(wall_y < float_y && wall_w > float_w && wall_h > float_h);
        assert_eq!(wall_x + wall_w / 2, -960);
        assert_eq!(wall_y + wall_h / 2, 520);
    }

    #[test]
    fn clean_lines_preserve_raw_lyrics_and_word_times() {
        let cue = |time_ms, text: &str| native_ui::LyricWord {
            time_ms,
            text: text.into(),
        };
        let raw = Arc::<[LyricLine]>::from([
            LyricLine {
                time_ms: 2000.0,
                text: "shit again".into(),
                words: vec![cue(2000.0, "shit"), cue(2500.0, "again")],
            },
            LyricLine {
                time_ms: 4000.0,
                text: "shit".into(),
                words: vec![cue(4000.0, "sh"), cue(4250.0, "it")],
            },
        ]);
        let mut cache = CleanLines {
            from: None,
            hide: false,
            out: Arc::from([]),
        };
        let cleaned = cache.get(&raw, true);
        assert_eq!(cleaned[0].text, "s*** again");
        assert_eq!(cleaned[0].words[0].text, "s***");
        assert_eq!(cleaned[0].words[1].text, "again");
        assert_eq!(cleaned[0].time_ms, 2000.0);
        assert_eq!(cleaned[0].words[1].time_ms, 2500.0);
        assert_eq!(raw[0].text, "shit again");
        assert_eq!(raw[0].words[0].text, "shit");

        // Split syllables can differ from the cleaned line, so Stars uses the cleaned line.
        assert_eq!(cleaned[1].text, "s***");
        assert_eq!(cleaned[1].words[0].text, "sh");
        assert_eq!(cleaned[1].words[1].text, "it");
        assert_ne!(
            cleaned[1].text,
            cleaned[1]
                .words
                .iter()
                .map(|word| word.text.as_str())
                .collect::<String>()
        );
        assert!(Arc::ptr_eq(&cache.get(&raw, false), &raw));
    }

    #[test]
    fn saved_box_uses_the_secondary_monitor_work_area() {
        let primary = Screen {
            full: [0, 0, 1920, 1080],
            work: [0, 0, 1920, 1040],
            scale: 1.0,
        };
        let left = Screen {
            full: [-1280, 0, 1280, 1024],
            work: [-1280, 40, 1280, 984],
            scale: 1.25,
        };
        let (rect, chosen) = placed_box([-900, 10, 700, 200], &[primary, left], primary);
        assert!(chosen == left);
        assert_eq!(rect, [-900, 40, 700, 200]);
    }

    #[test]
    fn saved_box_recovers_from_malformed_size_and_unplugged_monitor() {
        let work = [0, 0, 1920, 1040];
        assert_eq!(
            clamp_box([i32::MIN, i32::MAX, -5, i32::MAX], work, 1.25),
            [0, 0, 400, 1040],
        );
        assert_eq!(
            clamp_box([0, 0, 9, 9], [0, 0, 100, 80], 2.0),
            [0, 0, 100, 80]
        );
    }
}
