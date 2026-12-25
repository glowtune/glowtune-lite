//! Native quick controls owned by the lyrics placement window. What it shows
//! is worked out in `panel_view`; this is the window around it.

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use native_ui::panel::Painter;
use native_ui::{ArtLook, SceneWallpaper, Thumb};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use crate::Lite;
use crate::lyrics_move::{self, client, cursor_point, window_box, window_scale};
use crate::panel_view::{self, Action, CARDS, Kind, LYRICS, Layout, ScreenView, Tab, View, Zone};
use crate::settings::{BACKGROUNDS, Settings};

// The message constant lives in the Win32 Controls bindings.
const WM_MOUSELEAVE: u32 = 0x02A3;
/// The worker has drawn more small pictures.
const PICTURES: u32 = WM_APP + 1;
const ALPHA: u8 = 248;
const DIM: u8 = 30;
const FADE: usize = 1;
/// Watches for a new song or a changed setting while the panel is open.
const FOLLOW: usize = 2;
const THUMB: (u32, u32) = (256, 144);
const WHEEL: u32 = 264;

/// Something is being dragged in the editor.
static MOVING: AtomicBool = AtomicBool::new(false);
/// The latest request for small pictures; older workers stop.
static ASKED: AtomicU64 = AtomicU64::new(0);
type Drawn = (u64, String, Vec<u8>);
static DRAWN: Mutex<Vec<Drawn>> = Mutex::new(Vec::new());
/// One worker draws at a time: each makes a drawing device of its own.
static DRAWING: Mutex<()> = Mutex::new(());

thread_local! {
    static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) };
    /// Kept between openings: it holds the fonts and the small pictures.
    static PAINTER: RefCell<Option<Painter>> = const { RefCell::new(None) };
    static KEPT: RefCell<Kept> = RefCell::default();
}

/// Which small pictures are drawn, and for what song and colours. Kept while
/// the panel is shut, so opening it again draws nothing.
#[derive(Default)]
struct Kept {
    drawn_for: (u64, [[u8; 3]; 3]),
    keys: HashSet<String>,
}

impl Kept {
    /// What still has to be drawn for this song and these colours.
    fn missing(&mut self, drawn_for: (u64, [[u8; 3]; 3]), wanted: Vec<Thumb>) -> Vec<Thumb> {
        if self.drawn_for != drawn_for {
            self.drawn_for = drawn_for;
            self.keys.clear();
        }
        wanted
            .into_iter()
            .filter(|thumb| key(*thumb).is_some_and(|key| !self.keys.contains(&key)))
            .collect()
    }
}

struct Panel {
    hwnd: HWND,
    frame: HWND,
    lite: Arc<Lite>,
    tab: Tab,
    swatch: usize,
    /// In panel units.
    scroll: f32,
    hover: Option<usize>,
    focus: usize,
    /// The keyboard is in use, so its place is shown.
    keys: bool,
    moving: bool,
    alpha: u8,
    /// A colour being dragged on the wheel.
    dragging: Option<[u8; 3]>,
    /// The art card to bring back when it is switched on.
    last_card: String,
    /// Saved presets' names.
    presets: Vec<String>,
    /// What was last painted: the pointer and keys work on this, so moving
    /// the mouse reads no settings and no screens.
    layout: Option<Layout>,
    /// The cover, colours, lyric timing and settings last painted.
    seen: (u64, [[u8; 3]; 3], i64, Settings),
}

/// Everything a paint needs, read once.
struct State {
    screens: Vec<ScreenView>,
    picked: usize,
    /// The picked screen's display id, when it isn't the main one.
    screen: Option<String>,
    looks: Settings,
    lyrics: Settings,
    all: Settings,
    colours: [[u8; 3]; 3],
    accent: [u8; 3],
    art_id: u64,
    art: Option<Arc<[u8]>>,
    offset_ms: i64,
    presets: Vec<String>,
}

impl State {
    fn read(lite: &Lite) -> Self {
        let all = lite.settings();
        let now = lite.now();
        let profiles = crate::show::display_profiles(&lite.app);
        let other = lyrics_move::target();
        let picked = profiles
            .iter()
            .position(|d| Some(&d.id) == other.as_ref())
            .unwrap_or(0);
        // What each screen shows.
        let shown: Vec<Settings> = profiles
            .iter()
            .map(|d| {
                let mut shown = all.wall_settings(&d.id).into_owned();
                shown.wall_on = all.wallpaper_enabled(&d.id, d.primary);
                if d.primary {
                    shown.lyrics_on = all.lyrics_on;
                } else {
                    shown.lyrics_on &= all.lyrics_on;
                }
                shown
            })
            .collect();
        let screens = profiles
            .iter()
            .zip(&shown)
            .map(|(d, shown)| {
                // Floating lyrics are what the main screen really shows.
                let words = if d.primary && all.lyrics_place != "wall" {
                    &all
                } else {
                    shown
                };
                ScreenView {
                    left: d.left(),
                    wallpaper: shown.wall_background.clone(),
                    wall_on: shown.wall_on,
                    lyrics: if words.lyrics_style == "simple" {
                        words.lyrics_motion.clone()
                    } else {
                        words.lyrics_style.clone()
                    },
                    lyrics_on: words_shown(shown, d.primary),
                }
            })
            .collect();
        let looks = shown.get(picked).cloned().unwrap_or_else(|| all.clone());
        let screen = profiles
            .get(picked)
            .filter(|d| !d.primary)
            .map(|d| d.id.clone());
        let lyrics = if other.is_some() || all.lyrics_place == "wall" {
            looks.clone()
        } else {
            all.clone()
        };
        let [a, b] = crate::show::colors(&all, &now);
        let colours = [a, b, crate::show::accent(&all, &now)];
        let first = all.palette(&now.palette).first().copied();
        Self {
            screens,
            picked,
            screen,
            looks,
            lyrics,
            all,
            colours,
            accent: panel_view::accent(first),
            art_id: now.art_id,
            art: now.art,
            offset_ms: lite.lyrics.shown().offset_ms,
            presets: PANEL
                .with_borrow(|panel| panel.as_ref().map(|p| p.presets.clone()))
                .unwrap_or_default(),
        }
    }

    fn view(&self, tab: Tab, swatch: usize, dragging: Option<[u8; 3]>) -> View<'_> {
        View {
            tab,
            screens: &self.screens,
            picked: self.picked,
            screen: self.screen.as_deref(),
            looks: &self.looks,
            lyrics: &self.lyrics,
            all: &self.all,
            swatch,
            colours: self.colours,
            dragging,
            accent: self.accent,
            presets: &self.presets,
            offset_ms: self.offset_ms,
        }
    }
}

/// What the pointer and keys work on, copied out of the panel.
#[derive(Clone)]
struct Now {
    lite: Arc<Lite>,
    frame: HWND,
    tab: Tab,
    swatch: usize,
    scroll: f32,
    hover: Option<usize>,
    focus: usize,
    keys: bool,
    moving: bool,
    dragging: Option<[u8; 3]>,
}

fn current() -> Option<Now> {
    PANEL.with_borrow(|panel| {
        let p = panel.as_ref()?;
        Some(Now {
            lite: p.lite.clone(),
            frame: p.frame,
            tab: p.tab,
            swatch: p.swatch,
            scroll: p.scroll,
            hover: p.hover,
            focus: p.focus,
            keys: p.keys,
            moving: p.moving,
            dragging: p.dragging,
        })
    })
}

fn with(edit: impl FnOnce(&mut Panel)) {
    PANEL.with_borrow_mut(|panel| {
        if let Some(panel) = panel {
            edit(panel);
        }
    });
}

/// Device px per panel unit.
fn unit(hwnd: HWND) -> f32 {
    (client(hwnd).right as f32 / panel_view::WIDTH).max(0.1)
}

/// A mouse position in panel units.
fn units(hwnd: HWND, point: POINT) -> (f32, f32) {
    let k = unit(hwnd);
    (point.x as f32 / k, point.y as f32 / k)
}

/// Asks something of what was last painted, and where it is scrolled to.
fn painted<R>(ask: impl FnOnce(&Layout, f32) -> R) -> Option<R> {
    PANEL.with_borrow(|panel| {
        let panel = panel.as_ref()?;
        Some(ask(panel.layout.as_ref()?, panel.scroll))
    })
}

/// `screens`: how many there are; many make the head, so the panel, taller.
fn geometry(work: [i32; 4], scale: f64, position: Option<(i32, i32)>, screens: usize) -> [i32; 4] {
    let [left, top, width, height] = work;
    let px = |units: f32| (f64::from(units) * scale).round() as i32;
    let panel_width = px(panel_view::WIDTH).min(width);
    let panel_height = px(panel_view::HEIGHT + panel_view::extra(screens))
        .min(height * 92 / 100)
        .max(px(420.0).min(height));
    let margin = (f64::from(width) * 0.022).round() as i32;
    let (x, y) = position.unwrap_or((
        left + width - panel_width - margin,
        top + (height - panel_height) / 2,
    ));
    [
        x.clamp(left, left + width - panel_width),
        y.clamp(top, top + height - panel_height),
        panel_width,
        panel_height,
    ]
}

pub(crate) fn open(
    frame: HWND,
    lite: Arc<Lite>,
    work: [i32; 4],
    scale: f64,
) -> windows::core::Result<()> {
    let screens = crate::show::display_profiles(&lite.app).len();
    let [x, y, width, height] = geometry(work, scale, None, screens);
    let class = w!("GlowtuneLiteQuickLook");
    let hwnd = unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let cursor = LoadCursorW(None, IDC_ARROW)?;
        RegisterClassW(&WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: cursor,
            lpszClassName: class,
            ..Default::default()
        });
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED,
            class,
            w!("Glowtune controls"),
            WS_POPUP,
            x,
            y,
            width,
            height,
            Some(frame),
            None,
            Some(instance),
            None,
        )?
    };
    PAINTER.with_borrow_mut(|painter| {
        if painter.is_none() {
            match Painter::new() {
                Ok(made) => *painter = Some(made),
                Err(error) => tracing::warn!("quick panel drawing: {error}"),
            }
        }
        if let Some(painter) = painter {
            for (id, png) in lyric_pictures() {
                painter.set_image(&format!("l:{id}"), png, true);
            }
            painter.set_rgba("wheel", WHEEL, WHEEL, &panel_view::wheel_rgba(WHEEL));
        }
    });
    MOVING.store(false, Ordering::Relaxed);
    let state = State::read(&lite);
    let state_lite = lite.clone();
    let last_card = match state.looks.art_card.as_str() {
        "none" => "tilt".to_string(),
        card => card.to_string(),
    };
    PANEL.with_borrow_mut(|panel| {
        *panel = Some(Panel {
            hwnd,
            frame,
            lite,
            tab: Tab::Lyrics,
            swatch: 0,
            scroll: 0.0,
            hover: None,
            focus: 0,
            keys: false,
            moving: false,
            alpha: ALPHA,
            dragging: None,
            last_card,
            presets: preset_names(&state_lite),
            layout: None,
            seen: (
                state.art_id,
                state.colours,
                state.offset_ms,
                state.all.clone(),
            ),
        });
    });
    round_window(hwnd);
    unsafe {
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), ALPHA, LWA_ALPHA);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(Some(hwnd), FOLLOW, 400, None);
    }
    draw_pictures(hwnd, &state);
    Ok(())
}

pub(crate) fn close() {
    // A worker still drawing stops at its next picture.
    ASKED.fetch_add(1, Ordering::SeqCst);
    MOVING.store(false, Ordering::Relaxed);
    if let Some(panel) = PANEL.with_borrow_mut(Option::take) {
        let _ = unsafe { DestroyWindow(panel.hwnd) };
    }
    PAINTER.with_borrow_mut(|painter| {
        if let Some(painter) = painter {
            // The song's small pictures stay for next time.
            painter.keep_pictures(|key| key.starts_with("w:") || key.starts_with("c:"));
        }
    });
    if let Ok(mut drawn) = DRAWN.lock() {
        *drawn = Vec::new();
    }
}

pub(crate) fn focus() {
    if let Some(hwnd) = PANEL.with_borrow(|panel| panel.as_ref().map(|p| p.hwnd)) {
        with(|p| p.keys = true);
        let _ = unsafe { SetForegroundWindow(hwnd) };
    }
}

/// Whether something is being dragged in the editor.
pub(crate) fn dragging() -> bool {
    MOVING.load(Ordering::Relaxed)
}

/// The words of each lyric style, light on dark.
fn lyric_pictures() -> impl Iterator<Item = (&'static str, &'static [u8])> {
    macro_rules! pictures {
        ($($id:literal),*) => {
            [$(($id, include_bytes!(concat!("../ui/thumbs/l-", $id, ".png")).as_slice())),*]
        };
    }
    let all: [(&str, &[u8]); LYRICS.len()] = pictures!(
        "rise", "still", "karaoke", "stars", "rain", "shards", "code", "melt", "bold", "outline",
        "sticker", "flow", "depth", "orbit", "tags", "garden", "stack", "lens", "focus", "poster",
        "messages", "spark"
    );
    all.into_iter()
}

fn card_look(id: &str) -> Option<ArtLook> {
    crate::show::art_look(id)
}

/// The picture key of a thumbnail.
pub(crate) fn key(thumb: Thumb) -> Option<String> {
    match thumb {
        Thumb::Wallpaper(wall) => BACKGROUNDS
            .iter()
            .find(|id| crate::show::wallpaper_of(id) == wall)
            .map(|id| format!("w:{id}")),
        Thumb::Card(look) => CARDS
            .iter()
            .find(|(id, _)| card_look(id) == Some(look))
            .map(|(id, _)| format!("c:{id}")),
    }
}

/// Every wallpaper and card, the screens' own wallpapers first.
pub(crate) fn wanted(screens: &[ScreenView]) -> Vec<Thumb> {
    let mut list: Vec<SceneWallpaper> = Vec::new();
    let shown = screens.iter().map(|s| s.wallpaper.as_str());
    for id in shown.chain(BACKGROUNDS) {
        let wall = crate::show::wallpaper_of(id);
        if !list.contains(&wall) {
            list.push(wall);
        }
    }
    let cards = CARDS.iter().filter_map(|(id, _)| card_look(id));
    list.into_iter()
        .map(Thumb::Wallpaper)
        .chain(cards.map(Thumb::Card))
        .collect()
}

/// Draws the small pictures with this cover, off the UI thread.
fn draw_pictures(hwnd: HWND, state: &State) {
    // Also stops a worker still drawing for the last song.
    let ask = ASKED.fetch_add(1, Ordering::SeqCst) + 1;
    let target = hwnd.0 as isize;
    let (art, colours) = (state.art.clone(), state.colours);
    let wanted = KEPT.with_borrow_mut(|kept| {
        kept.missing((state.art_id, state.colours), wanted(&state.screens))
    });
    if wanted.is_empty() {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("panel-pictures".into())
        .spawn(move || {
            let latest = || ASKED.load(Ordering::SeqCst) == ask;
            let _one = DRAWING.lock().unwrap_or_else(PoisonError::into_inner);
            if !latest() {
                return;
            }
            let result = native_ui::render_thumbs(art, colours, &wanted, THUMB, |thumb, rgba| {
                if !latest() {
                    return false;
                }
                if let (Some(key), Ok(mut drawn)) = (key(thumb), DRAWN.lock()) {
                    drawn.push((ask, key, rgba));
                }
                let hwnd = Some(HWND(target as *mut _));
                let _ = unsafe { PostMessageW(hwnd, PICTURES, WPARAM(0), LPARAM(0)) };
                latest()
            });
            if let Err(error) = result {
                tracing::warn!("quick panel pictures: {error}");
            }
        });
    if let Err(error) = spawned {
        tracing::warn!("quick panel pictures: {error}");
    }
}

fn take_pictures(hwnd: HWND) {
    let drawn = DRAWN.lock().map(|mut d| std::mem::take(&mut *d));
    let ask = ASKED.load(Ordering::SeqCst);
    PAINTER.with_borrow_mut(|painter| {
        if let (Some(painter), Ok(drawn)) = (painter, drawn) {
            for (_, key, rgba) in drawn.into_iter().filter(|(n, ..)| *n == ask) {
                painter.set_rgba(&key, THUMB.0, THUMB.1, &rgba);
                KEPT.with_borrow_mut(|kept| kept.keys.insert(key));
            }
        }
    });
    invalidate(hwnd);
}

/// Repaints when the song or a setting changed under the panel.
fn follow(hwnd: HWND) {
    let Some(now) = current() else {
        return;
    };
    if now.moving {
        return;
    }
    crate::handles::sync(now.frame, &now.lite);
    let state = State::read(&now.lite);
    let Some((redraw, repaint)) = PANEL.with_borrow_mut(|panel| {
        let p = panel.as_mut()?;
        let redraw = p.seen.0 != state.art_id || p.seen.1 != state.colours;
        let repaint = redraw || p.seen.2 != state.offset_ms || p.seen.3 != state.all;
        p.seen = (
            state.art_id,
            state.colours,
            state.offset_ms,
            state.all.clone(),
        );
        Some((redraw, repaint))
    }) else {
        return;
    };
    if redraw {
        draw_pictures(hwnd, &state);
    }
    if repaint {
        invalidate(hwnd);
    }
}

fn invalidate(hwnd: HWND) {
    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
}

pub(crate) fn set_moving(moving: bool) {
    MOVING.store(moving, Ordering::Relaxed);
    let Some(hwnd) = PANEL.with_borrow_mut(|panel| {
        let panel = panel.as_mut()?;
        panel.moving = moving;
        panel.hover = None;
        Some(panel.hwnd)
    }) else {
        return;
    };
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let transparent = WS_EX_TRANSPARENT.0 as isize;
        SetWindowLongPtrW(
            hwnd,
            GWL_EXSTYLE,
            if moving {
                style | transparent
            } else {
                style & !transparent
            },
        );
        if SetTimer(Some(hwnd), FADE, 15, None) == 0 {
            let alpha = if moving { DIM } else { ALPHA };
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
            with(|panel| panel.alpha = alpha);
        }
    }
    invalidate(hwnd);
}

fn fade(hwnd: HWND) {
    let Some((alpha, done)) = PANEL.with_borrow_mut(|panel| {
        let panel = panel.as_mut()?;
        let target = if panel.moving { DIM } else { ALPHA };
        panel.alpha = if panel.moving {
            panel.alpha.saturating_sub(24).max(target)
        } else {
            panel.alpha.saturating_add(24).min(target)
        };
        Some((panel.alpha, panel.alpha == target))
    }) else {
        return;
    };
    unsafe {
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
        if done {
            let _ = KillTimer(Some(hwnd), FADE);
        }
    }
}

fn round_window(hwnd: HWND) {
    let r = client(hwnd);
    let diameter = (32.0 * unit(hwnd)).round() as i32;
    unsafe {
        let region = CreateRoundRectRgn(0, 0, r.right + 1, r.bottom + 1, diameter, diameter);
        if SetWindowRgn(hwnd, Some(region), true) == 0 {
            let _ = DeleteObject(HGDIOBJ(region.0));
        }
    }
}

fn reposition(hwnd: HWND, reset: bool, suggested: Option<(i32, i32)>) {
    let Some(now) = current() else {
        return;
    };
    let from = if reset { now.frame } else { hwnd };
    let monitor = unsafe { MonitorFromWindow(from, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return;
    }
    let r = info.rcWork;
    let position = if reset {
        None
    } else {
        suggested.or_else(|| window_box(hwnd).map(|r| (r[0], r[1])))
    };
    let [x, y, width, height] = geometry(
        [r.left, r.top, r.right - r.left, r.bottom - r.top],
        window_scale(hwnd),
        position,
        crate::show::display_profiles(&now.lite.app).len(),
    );
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            None,
            x,
            y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
    round_window(hwnd);
    with(|p| {
        p.scroll = 0.0;
        p.hover = None;
    });
    invalidate(hwnd);
}

/// Choosing a wallpaper look for another screen turns its wallpaper on.
fn show_wallpaper(settings: &mut Settings, id: &str) -> Result<(), String> {
    if settings.wall_on && !settings.wallpaper_enabled(id, false) {
        settings.apply_display_patch(id, &serde_json::json!({ "wallOn": true }))?;
    }
    Ok(())
}

/// Saves a change to the looks of the screen being edited.
fn save_look(lite: &Lite, patch: serde_json::Value) {
    let other = lyrics_move::target();
    let id = other
        .clone()
        .or_else(|| crate::show::primary_display(&lite.app).map(|d| d.id));
    if let Err(error) = lite.change_settings_with_save(
        |settings| {
            if let Some(id) = &other {
                show_wallpaper(settings, id)?;
            }
            settings.off_stops_shuffle(other.as_deref(), &patch);
            match &id {
                Some(id) => settings.apply_display_patch(id, &patch),
                None => settings.apply_patch(&patch),
            }
        },
        true,
    ) {
        tracing::warn!("wallpaper look not saved: {error}");
    }
}

/// Whether a screen's little picture has words. Screens other than the main
/// one have wallpaper lyrics only, so none while their wallpaper is off.
fn words_shown(shown: &Settings, primary: bool) -> bool {
    shown.lyrics_on && (primary || shown.wall_on)
}

/// The clock or card of the picked screen, a step bigger or smaller.
fn save_size(lite: &Lite, key: &str, by: i16, size: fn(&Settings) -> Option<u16>) {
    let target = lyrics_move::target();
    let Some(display) =
        crate::show::display_profiles(&lite.app)
            .into_iter()
            .find(|d| match &target {
                Some(id) => &d.id == id,
                None => d.primary,
            })
    else {
        return;
    };
    let wall = lite.settings().wall_settings(&display.id).into_owned();
    let now = size(&wall).unwrap_or(native_ui::USUAL_SIZE);
    let next = now
        .saturating_add_signed(by)
        .clamp(*native_ui::SIZES.start(), *native_ui::SIZES.end());
    // Not past what this screen can hold, or − would seem to do nothing.
    let next = crate::handles::drawn_size(display.scene_box(), &wall, key, next);
    save_look(lite, serde_json::json!({ key: next }));
}

fn save_where(lite: &Lite, anchor: &str) {
    let other = lyrics_move::target();
    let id = other
        .clone()
        .or_else(|| crate::show::primary_display(&lite.app).map(|d| d.id));
    let patch = serde_json::json!({ "lyricsWhere": anchor });
    if let Err(error) = lite.change_settings_with_save(
        |settings| match &other {
            Some(id) => {
                show_wallpaper(settings, id)?;
                settings.apply_display_patch(id, &patch)
            }
            None => settings.apply_lyrics_layout_patch(id.as_deref(), &patch),
        },
        true,
    ) {
        tracing::warn!("lyrics position not saved: {error}");
    }
}

fn save_style(lite: &Lite, frame: HWND, action: Action) {
    // The screen being edited: the picked one, or else the main one.
    let other = lyrics_move::target();
    let id = other
        .clone()
        .or_else(|| crate::show::primary_display(&lite.app).map(|d| d.id));
    let result = lite.change_settings_with_save(
        |settings| {
            let patch = match action {
                Action::Style(motion @ ("rise" | "still" | "karaoke")) => {
                    serde_json::json!({ "lyricsStyle": "simple", "lyricsMotion": motion })
                }
                Action::Style(style) => serde_json::json!({ "lyricsStyle": style }),
                Action::Size(by) => {
                    let size = match &id {
                        Some(id) if other.is_some() || settings.lyrics_place == "wall" => {
                            settings.wall_settings(id).lyrics_size
                        }
                        _ => settings.lyrics_size,
                    };
                    serde_json::json!({ "lyricsSize": (size + by).clamp(70.0, 160.0) })
                }
                _ => return Ok(()),
            };
            match &other {
                Some(id) => {
                    show_wallpaper(settings, id)?;
                    settings.apply_display_patch(id, &patch)
                }
                None => settings.apply_lyrics_layout_patch(id.as_deref(), &patch),
            }
        },
        true,
    );
    if let Err(error) = result {
        tracing::warn!("lyrics style not saved: {error}");
    } else if matches!(action, Action::Size(_)) {
        lyrics_move::text_size_changed(frame);
    }
}

/// The main screen's Lyrics switch. It also clears a "no lyrics on the main
/// screen" left by the older Settings page, which nothing else could now undo.
fn switch_all_lyrics(settings: &mut Settings, primary: Option<&str>) -> Result<(), String> {
    let hidden = |s: &Settings| primary.is_some_and(|id| !s.wall_settings(id).lyrics_on);
    settings.lyrics_on = !settings.lyrics_on || hidden(settings);
    if settings.lyrics_on
        && hidden(settings)
        && let Some(id) = primary
    {
        settings.apply_display_patch(id, &serde_json::json!({ "lyricsOn": true }))?;
    }
    Ok(())
}

/// Turns one screen's wallpaper on. With the wallpaper off altogether, that
/// screen alone must light up, not every screen that had it before.
fn switch_screen_on(settings: &mut Settings, id: &str, screens: &[String]) -> Result<(), String> {
    if !settings.wall_on {
        for other in screens.iter().filter(|other| other.as_str() != id) {
            settings.apply_display_patch(other, &serde_json::json!({ "wallOn": false }))?;
        }
    }
    settings.wall_on = true;
    settings.apply_display_patch(id, &serde_json::json!({ "wallOn": true }))
}

/// The footer's switches. Wallpaper is per screen; the main screen's Lyrics
/// switch is the one for all lyrics.
/// `other` is the screen's id when it isn't the main one.
pub(crate) fn save_switch(lite: &Lite, other: Option<String>, action: Action) {
    let primary = crate::show::primary_display(&lite.app).map(|d| d.id);
    let screens: Vec<String> = crate::show::display_profiles(&lite.app)
        .into_iter()
        .map(|d| d.id)
        .collect();
    if action == Action::Lyrics && other.is_none() {
        if let Err(error) = lite.change_settings_with_save(
            |settings| switch_all_lyrics(settings, primary.as_deref()),
            true,
        ) {
            tracing::warn!("lyrics switch not saved: {error}");
        }
        return;
    }
    let Some(id) = other.clone().or_else(|| primary.clone()) else {
        lite.update(|s| s.wall_on = !s.wall_on);
        return;
    };
    if let Err(error) = lite.change_settings_with_save(
        |settings| {
            if action == Action::Lyrics {
                let on = settings.lyrics_on && settings.wall_settings(&id).lyrics_on;
                settings.lyrics_on |= !on;
                settings.apply_display_patch(&id, &serde_json::json!({ "lyricsOn": !on }))
            } else if settings.wallpaper_enabled(&id, other.is_none()) {
                settings.apply_display_patch(&id, &serde_json::json!({ "wallOn": false }))
            } else {
                switch_screen_on(settings, &id, &screens)
            }
        },
        true,
    ) {
        tracing::warn!("screen switch not saved: {error}");
    }
}

fn presets_path(lite: &Lite) -> std::path::PathBuf {
    lite.settings_path.with_file_name("presets.json")
}

fn preset_names(lite: &Lite) -> Vec<String> {
    crate::presets::Presets::read(&presets_path(lite))
        .map(|p| p.names())
        .unwrap_or_default()
}

/// A preset brings its own layout, so the editor's box follows it.
fn apply_preset(lite: &Lite, frame: HWND, name: &str) {
    let result = crate::presets::Presets::read(&presets_path(lite)).and_then(|presets| {
        lite.change_settings_with_save(|settings| presets.apply(name, settings), true)
    });
    match result {
        Ok(_) => lyrics_move::refit(frame),
        Err(error) => tracing::warn!("preset not applied: {error}"),
    }
}

/// Saves what is on the screen under the next free "Preset N".
fn save_preset(lite: &Lite, frame: HWND) {
    lyrics_move::commit(frame);
    let path = presets_path(lite);
    let result = crate::presets::Presets::read(&path).and_then(|mut presets| {
        let taken = presets.names();
        let name = (1..)
            .map(|n| format!("Preset {n}"))
            .find(|name| !taken.iter().any(|t| t.eq_ignore_ascii_case(name)))
            .expect("a free name");
        presets.save(&path, &name, false, &lite.settings())
    });
    match result {
        Ok(names) => with(|p| p.presets = names),
        Err(error) => tracing::warn!("preset not saved: {error}"),
    }
}

fn pick_colour(lite: &Lite, swatch: usize, colour: [u8; 3]) {
    let [r, g, b] = colour;
    lite.update(|s| {
        s.colour_mode = "mine".into();
        if let Some(slot) = s.my_colours.get_mut(swatch) {
            *slot = format!("#{r:02x}{g:02x}{b:02x}");
        }
    });
}

fn tick(lite: &Lite, kind: Kind, screen: Option<&str>, id: &str) {
    lite.update(|s| {
        let picks = &mut kind.section_mut(s, screen).picks;
        match picks.iter().position(|p| p == id) {
            Some(at) => {
                picks.remove(at);
            }
            None => picks.push(id.into()),
        }
    });
}

fn press(hwnd: HWND, action: Action) {
    let Some(now) = current().filter(|now| !now.moving) else {
        return;
    };
    let (lite, frame) = (now.lite.clone(), now.frame);
    let state = State::read(&lite);
    let view = state.view(now.tab, now.swatch, None);
    if let Some((kind, id)) = action.pick()
        && view.shuffling(kind)
    {
        tick(&lite, kind, state.screen.as_deref(), id);
        invalidate(hwnd);
        return;
    }
    match action {
        Action::Tab(tab) => with(|p| {
            p.tab = tab;
            p.scroll = 0.0;
            p.hover = None;
        }),
        Action::ScreenSwitch(n) => {
            let screen = crate::show::display_profiles(&lite.app).into_iter().nth(n);
            if let Some(d) = screen {
                save_switch(&lite, (!d.primary).then_some(d.id), Action::Wallpaper);
            }
        }
        Action::Screen(n) => {
            let id = crate::show::display_profiles(&lite.app)
                .into_iter()
                .nth(n)
                .filter(|d| !d.primary)
                .map(|d| d.id);
            lyrics_move::select_screen(frame, id);
            with(|p| p.scroll = 0.0);
        }
        Action::Place(place) => lyrics_move::select_place(frame, place),
        Action::Reset => lyrics_move::reset(frame),
        Action::Done => {
            lyrics_move::finish(frame, true);
            return;
        }
        Action::Style(_) | Action::Size(_) => save_style(&lite, frame, action),
        Action::Clock(clock) => save_look(&lite, serde_json::json!({ "wallClock": clock })),
        Action::Background(id) => save_look(&lite, serde_json::json!({ "wallBackground": id })),
        Action::Card(card) => {
            with(|p| p.last_card = card.into());
            save_look(&lite, serde_json::json!({ "artCard": card }));
        }
        Action::CardOn => {
            let shown = state.looks.art_card.clone();
            let next = if shown == "none" {
                PANEL.with_borrow(|p| p.as_ref().map(|p| p.last_card.clone()))
            } else {
                with(|p| p.last_card = shown);
                Some("none".into())
            };
            if let Some(card) = next {
                save_look(&lite, serde_json::json!({ "artCard": card }));
            }
        }
        Action::CardPlace(place) => lite.update(|s| {
            s.card_place = place.into();
            s.clear_card_spots();
        }),
        Action::ClockBack => save_look(
            &lite,
            serde_json::json!({ "clockAt": null, "clockSize": null }),
        ),
        Action::CardBack => save_look(
            &lite,
            serde_json::json!({ "cardAt": null, "cardSize": null }),
        ),
        Action::ClockSize(by) => save_size(&lite, "clockSize", by, |s| s.clock_size),
        Action::CardSize(by) => save_size(&lite, "cardSize", by, |s| s.card_size),
        Action::Shape(shape) => lite.update(|s| s.glow_shape = shape.into()),
        Action::Particles(particles) => lite.update(|s| s.glow_particles = particles.into()),
        // Saving keeps both within their ranges.
        Action::ParticleSize(by) => lite.update(|s| s.particle_size += by),
        Action::ParticleAmount(by) => lite.update(|s| s.particle_amount += by),
        Action::Glow => lite.update(|s| s.glow_on = !s.glow_on),
        Action::Lyrics | Action::Wallpaper => save_switch(&lite, lyrics_move::target(), action),
        Action::Shuffle(kind) => lite.update(|s| {
            let screen = state.screen.as_deref();
            let section = kind.section_mut(s, screen);
            section.on = !section.on;
            // Or nothing would be seen to shuffle on another screen.
            if section.on
                && kind != Kind::Light
                && let Some(id) = screen
                && let Err(error) = show_wallpaper(s, id)
            {
                tracing::warn!("screen switch not saved: {error}");
            }
        }),
        Action::All(kind) => {
            lite.update(|s| kind.section_mut(s, state.screen.as_deref()).picks = kind.all())
        }
        Action::Nothing(kind) => {
            lite.update(|s| kind.section_mut(s, state.screen.as_deref()).picks.clear())
        }
        Action::ColourMode(mode) => lite.update(|s| s.colour_mode = mode.into()),
        Action::Swatch(n) => {
            with(|p| p.swatch = n);
            lite.update(|s| s.colour_mode = "mine".into());
        }
        // Dragged with the mouse.
        Action::Wheel => {}
        Action::Where(anchor) => {
            save_where(&lite, anchor);
            lyrics_move::reset(frame);
        }
        Action::Timing(0) => {
            lite.lyrics.set_offset(0);
        }
        Action::Timing(by) => {
            lite.lyrics.nudge(by);
        }
        Action::Explicit => lite.update(|s| s.hide_explicit = !s.hide_explicit),
        Action::GlowSize(by) => lite.update(|s| s.glow_size += by),
        Action::GlowBrightness(by) => lite.update(|s| s.glow_brightness += by),
        Action::GlowBeat(by) => lite.update(|s| s.glow_beat += by),
        Action::GlowHide => lite.update(|s| s.glow_hide_fullscreen = !s.glow_hide_fullscreen),
        Action::Preset(n) => {
            if let Some(name) = state.presets.get(n) {
                apply_preset(&lite, frame, name);
            }
        }
        Action::SavePreset => save_preset(&lite, frame),
        Action::Hotkeys => lite.update(|s| s.hotkeys = !s.hotkeys),
        Action::StartWithWindows => lite.update(|s| s.start_with_windows = !s.start_with_windows),
        // Both leave the editor, keeping what was placed.
        Action::Pause => {
            lyrics_move::finish(frame, true);
            crate::set_paused(&lite, true);
            return;
        }
        Action::OpenSettings => {
            lyrics_move::finish(frame, true);
            crate::open_settings(&lite.app);
            return;
        }
    }
    crate::handles::sync(frame, &lite);
    invalidate(hwnd);
}

fn done() {
    if let Some(frame) = PANEL.with_borrow(|panel| panel.as_ref().map(|p| p.frame)) {
        lyrics_move::finish(frame, true);
    }
}

fn abort() {
    if let Some(frame) = PANEL.with_borrow(|panel| panel.as_ref().map(|p| p.frame)) {
        lyrics_move::finish(frame, false);
    }
}

fn hover(hwnd: HWND, point: Option<POINT>) {
    let next = point.and_then(|point| {
        let (x, y) = units(hwnd, point);
        painted(|layout, scroll| layout.hit(x, y, scroll)).flatten()
    });
    let changed = PANEL.with_borrow_mut(|panel| {
        panel
            .as_mut()
            .is_some_and(|p| std::mem::replace(&mut p.hover, next) != next)
    });
    if changed {
        invalidate(hwnd);
    }
}

/// The control under a mouse position.
fn hit(hwnd: HWND, point: POINT) -> Option<(usize, Action, [f32; 4])> {
    let (x, y) = units(hwnd, point);
    painted(|layout, scroll| {
        let index = layout.hit(x, y, scroll)?;
        let item = layout.items.get(index)?;
        Some((index, item.action?, layout.place(item, scroll)))
    })
    .flatten()
}

/// The colour under a mouse position, with the wheel at `area`.
fn wheel_at(hwnd: HWND, point: POINT, [x, y, w, h]: [f32; 4]) -> [u8; 3] {
    let (px, py) = units(hwnd, point);
    let dx = (px - x - w / 2.0) / (w / 2.0);
    let dy = (py - y - h / 2.0) / (h / 2.0);
    panel_view::wheel_colour(dx, dy)
}

/// Where the wheel is now.
fn wheel_area() -> Option<[f32; 4]> {
    painted(|layout, scroll| {
        let wheel = layout
            .items
            .iter()
            .find(|i| i.action == Some(Action::Wheel))?;
        Some(layout.place(wheel, scroll))
    })
    .flatten()
}

fn scroll(hwnd: HWND, delta: f32) {
    let Some(max) = painted(|layout, _| layout.max_scroll()) else {
        return;
    };
    with(|p| {
        p.scroll = (p.scroll + delta).clamp(0.0, max);
        p.hover = None;
    });
    invalidate(hwnd);
}

fn step_focus(hwnd: HWND, reverse: bool) {
    let Some(now) = current() else {
        return;
    };
    let Some(controls) = painted(|layout, _| {
        (0..layout.items.len())
            .filter(|&i| layout.items[i].action.is_some())
            .collect::<Vec<_>>()
    }) else {
        return;
    };
    let (Some(&first), Some(&last)) = (controls.first(), controls.last()) else {
        return;
    };
    let next = if !now.keys {
        // The first press only shows where we are.
        controls
            .iter()
            .copied()
            .find(|&i| i >= now.focus)
            .or(Some(first))
    } else if reverse {
        controls.iter().copied().rfind(|&i| i < now.focus)
    } else {
        controls.iter().copied().find(|&i| i > now.focus)
    };
    // Past either end, the keyboard goes back to the lyrics box.
    let leaving = next.is_none();
    let focus = next.unwrap_or(if reverse { last } else { first });
    let scroll = painted(|layout, scroll| layout.reveal(focus, scroll)).unwrap_or(0.0);
    with(|p| {
        p.focus = focus;
        p.scroll = scroll;
        p.keys = !leaving;
    });
    if leaving {
        let _ = unsafe { SetForegroundWindow(now.frame) };
    }
    invalidate(hwnd);
}

fn activate(hwnd: HWND) {
    let Some(focus) = current().map(|now| now.focus) else {
        return;
    };
    let action = painted(|layout, _| layout.items.get(focus).and_then(|i| i.action));
    if let Some(action) = action.flatten() {
        press(hwnd, action);
    }
}

fn paint(hwnd: HWND, hdc: HDC) {
    let Some(now) = current() else {
        return;
    };
    let state = State::read(&now.lite);
    let view = state.view(now.tab, now.swatch, now.dragging);
    let layout = panel_view::layout(&view, client(hwnd).bottom as f32 / unit(hwnd));
    let scroll = now.scroll.clamp(0.0, layout.max_scroll());
    if scroll != now.scroll {
        with(|p| p.scroll = scroll);
    }
    let active = unsafe { GetForegroundWindow() } == hwnd;
    let list = panel_view::draw(
        &view,
        &layout,
        scroll,
        now.hover,
        (active && now.keys).then_some(now.focus),
    );
    let r = client(hwnd);
    PAINTER.with_borrow_mut(|painter| {
        if let Some(painter) = painter
            && !painter.paint(hdc.0 as isize, (r.right, r.bottom), unit(hwnd), &list)
        {
            tracing::warn!("quick panel not painted");
        }
    });
    with(|p| p.layout = Some(layout));
}

/// The title row and the gaps of the head drag the window.
fn is_caption(hwnd: HWND, point: POINT) -> bool {
    let (x, y) = units(hwnd, point);
    painted(|layout, _| {
        y < layout.top
            && !layout.items.iter().any(|item| {
                let [left, top, w, h] = item.area;
                item.zone == Zone::Head
                    && item.action.is_some()
                    && x >= left
                    && x < left + w
                    && y >= top
                    && y < top + h
            })
    })
    .unwrap_or(false)
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => {
            if current().is_some_and(|now| now.moving) {
                return LRESULT(HTTRANSPARENT as isize);
            }
            let screen = cursor_point(lp);
            if let Some([x, y, _, _]) = window_box(hwnd)
                && is_caption(
                    hwnd,
                    POINT {
                        x: screen.x - x,
                        y: screen.y - y,
                    },
                )
            {
                return LRESULT(HTCAPTION as isize);
            }
            return LRESULT(HTCLIENT as isize);
        }
        WM_NCLBUTTONDBLCLK if wp.0 == HTCAPTION as usize => reposition(hwnd, true, None),
        WM_DPICHANGED => {
            let rect = unsafe { *(lp.0 as *const RECT) };
            reposition(hwnd, false, Some((rect.left, rect.top)));
        }
        WM_DISPLAYCHANGE => reposition(hwnd, false, None),
        WM_MOUSEMOVE => {
            let point = cursor_point(lp);
            if current().is_some_and(|now| now.dragging.is_some()) {
                if let Some(area) = wheel_area() {
                    let colour = wheel_at(hwnd, point, area);
                    with(|p| p.dragging = Some(colour));
                    invalidate(hwnd);
                }
            } else {
                hover(hwnd, Some(point));
            }
            let mut tracking = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = unsafe { TrackMouseEvent(&mut tracking) };
        }
        WM_MOUSELEAVE => hover(hwnd, None),
        WM_MOUSEWHEEL => scroll(hwnd, -f32::from((wp.0 >> 16) as u16 as i16) / 120.0 * 48.0),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let point = cursor_point(lp);
            if let Some((_, Action::Wheel, area)) = hit(hwnd, point) {
                let colour = wheel_at(hwnd, point, area);
                with(|p| p.dragging = Some(colour));
                unsafe { SetCapture(hwnd) };
                invalidate(hwnd);
            }
        }
        WM_LBUTTONUP => {
            let point = cursor_point(lp);
            if let Some(now) = current()
                && let Some(colour) = now.dragging
            {
                with(|p| p.dragging = None);
                let _ = unsafe { ReleaseCapture() };
                pick_colour(&now.lite, now.swatch, colour);
                invalidate(hwnd);
            } else if let Some((index, action, _)) = hit(hwnd, point) {
                with(|p| {
                    p.focus = index;
                    p.keys = false;
                });
                press(hwnd, action);
            }
        }
        WM_CAPTURECHANGED => {
            with(|p| p.dragging = None);
            invalidate(hwnd);
        }
        WM_KEYDOWN => match wp.0 {
            // Escape keeps what was changed, like Done.
            0x1B => done(),
            0x09 => step_focus(hwnd, unsafe { GetKeyState(0x10) } < 0),
            0x25 | 0x26 => step_focus(hwnd, true),
            0x27 | 0x28 => step_focus(hwnd, false),
            0x21 => scroll(hwnd, -200.0),
            0x22 => scroll(hwnd, 200.0),
            0x0D | 0x20 => activate(hwnd),
            _ => {}
        },
        WM_SETFOCUS | WM_KILLFOCUS => invalidate(hwnd),
        WM_TIMER if wp.0 == FADE => fade(hwnd),
        WM_TIMER if wp.0 == FOLLOW => follow(hwnd),
        PICTURES => take_pictures(hwnd),
        WM_CLOSE => abort(),
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => unsafe {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            paint(hwnd, hdc);
            let _ = EndPaint(hwnd, &ps);
        },
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel_view::tests::{screens, view};

    #[test]
    fn default_position_and_short_high_dpi_screen() {
        assert_eq!(
            geometry([0, 0, 1920, 1040], 1.0, None, 2),
            [1490, 170, 388, 700]
        );
        assert_eq!(
            geometry([-1280, 20, 1280, 600], 1.5, Some((-300, 580)), 1),
            [-582, 20, 582, 600]
        );
        // Ten screens take a second row, and the panel grows for it.
        assert_eq!(geometry([0, 0, 1920, 1040], 1.0, None, 10)[3], 727);
    }

    #[test]
    fn an_off_screen_loses_only_the_words_in_its_picture() {
        let shown = Settings {
            wall_on: false,
            ..Settings::default()
        };
        assert!(!words_shown(&shown, false));
        // The main screen's lyrics float without a wallpaper, and the Lyrics
        // switch still reads what is saved.
        assert!(words_shown(&shown, true));
        assert!(shown.lyrics_on);
    }

    #[test]
    fn one_screen_switched_on_lights_only_that_screen() {
        let mut s = Settings::default();
        let screens = ["main".to_string(), "side".to_string()];
        switch_screen_on(&mut s, "side", &screens).unwrap();
        assert!(s.wallpaper_enabled("main", true) && s.wallpaper_enabled("side", false));
        // Off altogether (the tray, the hotkey), then one screen's switch.
        s.wall_on = false;
        switch_screen_on(&mut s, "main", &screens).unwrap();
        assert!(s.wallpaper_enabled("main", true) && !s.wallpaper_enabled("side", false));
    }

    #[test]
    fn the_main_lyrics_switch_clears_an_old_screen_switch() {
        let mut settings = Settings::default();
        settings
            .apply_display_patch("main", &serde_json::json!({ "lyricsOn": false }))
            .unwrap();
        switch_all_lyrics(&mut settings, Some("main")).unwrap();
        assert!(settings.lyrics_on && settings.wall_settings("main").lyrics_on);
        switch_all_lyrics(&mut settings, Some("main")).unwrap();
        assert!(!settings.lyrics_on);
        switch_all_lyrics(&mut settings, Some("main")).unwrap();
        assert!(settings.lyrics_on && settings.wall_settings("main").lyrics_on);
    }

    #[test]
    fn every_picture_has_a_name() {
        let all = wanted(&screens(2));
        assert_eq!(all.len(), BACKGROUNDS.len() + CARDS.len());
        assert!(all.iter().all(|t| key(*t).is_some()));
        assert!(
            lyric_pictures()
                .map(|(id, _)| id)
                .eq(LYRICS.map(|(id, _)| id))
        );
    }

    #[test]
    fn pictures_are_drawn_once_a_song() {
        let all = wanted(&screens(2));
        let mut kept = Kept::default();
        let song = (1, [[1; 3]; 3]);
        assert_eq!(kept.missing(song, all.clone()), all);
        kept.keys.extend(all.iter().skip(1).filter_map(|t| key(*t)));
        // Only what was not finished, the next time.
        assert_eq!(kept.missing(song, all.clone()), all[..1]);
        kept.keys.extend(key(all[0]));
        assert!(kept.missing(song, all.clone()).is_empty());
        // A new cover, or new colours, draws them all again.
        assert_eq!(kept.missing((2, song.1), all.clone()), all);
        kept.keys.extend(key(all[0]));
        assert_eq!(kept.missing((2, [[2; 3]; 3]), all.clone()), all);
    }

    /// Draws every tab with the real painter and pictures. With
    /// `PANEL_PNG=<folder>` set, saves them to look at (`PANEL_SCREENS=<n>`
    /// for more or fewer screens than two).
    #[test]
    fn every_tab_paints() {
        let out = std::env::var_os("PANEL_PNG").map(std::path::PathBuf::from);
        let cover = test_cover();
        let mut painter = Painter::new().expect("painter");
        for (id, png) in lyric_pictures() {
            assert!(painter.set_image(&format!("l:{id}"), png, true), "{id}");
        }
        painter.set_rgba("wheel", WHEEL, WHEEL, &panel_view::wheel_rgba(WHEEL));
        // The GPU pictures only when we look at them: a test machine may have
        // no GPU to speak of.
        if let Some(out) = &out {
            let list = wanted(&screens(2));
            let mut drawn = 0;
            native_ui::render_thumbs(
                None,
                [[0x8b, 0x7c, 0xff]; 3],
                &list,
                THUMB,
                |thumb, rgba| {
                    painter.set_rgba(&key(thumb).expect("named"), THUMB.0, THUMB.1, &rgba);
                    drawn += 1;
                    true
                },
            )
            .expect("pictures with no cover");
            assert_eq!(drawn, list.len(), "a look fails with no cover");
            let settings = Settings::default();
            let screens = screens(2);
            for (tab, name) in [(Tab::Wallpaper, "wallpaper"), (Tab::Art, "art")] {
                let view = view(tab, &screens, 0, &settings);
                let layout = panel_view::layout(&view, panel_view::HEIGHT);
                let list = panel_view::draw(&view, &layout, 0.0, None, None);
                let size = (panel_view::WIDTH as u32, panel_view::HEIGHT as u32);
                let rgba = painter.render_rgba(size, 1.0, &list).expect("painted");
                image::save_buffer(
                    out.join(format!("nocover-{name}.png")),
                    &rgba,
                    size.0,
                    size.1,
                    image::ExtendedColorType::Rgba8,
                )
                .expect("saved");
            }
        }
        if out.is_some() {
            let colours = [[0xf7, 0xa0, 0x4b], [0xb0, 0x52, 0xff], [0x2b, 0xb3, 0xc0]];
            let list = wanted(&screens(2));
            native_ui::render_thumbs(Some(cover), colours, &list, THUMB, |thumb, rgba| {
                painter.set_rgba(&key(thumb).expect("named"), THUMB.0, THUMB.1, &rgba);
                true
            })
            .expect("pictures");
        }
        let mut settings = Settings {
            lyrics_place: "wall".into(),
            lyrics_style: "spark".into(),
            wall_background: "silk".into(),
            art_card: "vinyl".into(),
            wall_clock: "flip".into(),
            ..Settings::default()
        };
        let tabs = [
            (Tab::Lyrics, "lyrics"),
            (Tab::Wallpaper, "wallpaper"),
            (Tab::Clock, "clock"),
            (Tab::Glow, "glow"),
            (Tab::Art, "art"),
            (Tab::Colours, "colours"),
            (Tab::More, "more"),
        ];
        let presets = ["Evening".to_string(), "Preset 1".to_string()];
        let count = std::env::var("PANEL_SCREENS")
            .ok()
            .and_then(|n| n.parse().ok())
            .unwrap_or(2usize)
            .max(1);
        for shuffle in [false, true] {
            if shuffle {
                for kind in [
                    Kind::Lyrics,
                    Kind::Wallpaper,
                    Kind::Clock,
                    Kind::Light,
                    Kind::Art,
                ] {
                    for screen in [None, Some("side")] {
                        let section = kind.section_mut(&mut settings, screen);
                        section.on = true;
                        section.picks = kind.all().into_iter().step_by(3).collect();
                    }
                }
                settings.colour_mode = "mine".into();
            }
            let screens = screens(count);
            for (tab, name) in tabs {
                for (scale, short) in [(1.0, false), (1.5, true)] {
                    let tall = panel_view::HEIGHT + panel_view::extra(count);
                    let height = if short { 540.0 } else { tall };
                    let picked = usize::from(short).min(count - 1);
                    let mut view = view(tab, &screens, picked, &settings);
                    view.presets = &presets;
                    let layout = panel_view::layout(&view, height);
                    let list = panel_view::draw(&view, &layout, 0.0, None, Some(3));
                    let size = ((panel_view::WIDTH * scale) as u32, (height * scale) as u32);
                    let rgba = painter.render_rgba(size, scale, &list).expect("painted");
                    if let Some(out) = &out {
                        let file = format!("{name}-{}-{}.png", u8::from(shuffle), u8::from(short));
                        image::save_buffer(
                            out.join(file),
                            &rgba,
                            size.0,
                            size.1,
                            image::ExtendedColorType::Rgba8,
                        )
                        .expect("saved");
                    }
                }
            }
        }
    }

    fn test_cover() -> Arc<[u8]> {
        let picture = image::RgbImage::from_fn(300, 300, |x, y| {
            let t = (x + y) as f32 / 600.0;
            let ring = if (x as i32 - 190).pow(2) + (y as i32 - 110).pow(2) < 3600 {
                60
            } else {
                0
            };
            image::Rgb([
                (247.0 - 204.0 * t) as u8 + ring.min(8),
                (160.0 - 70.0 * t) as u8 + ring,
                (75.0 + 130.0 * t) as u8,
            ])
        });
        let mut bytes = std::io::Cursor::new(Vec::new());
        picture
            .write_to(&mut bytes, image::ImageFormat::Png)
            .expect("cover");
        bytes.into_inner().into()
    }
}
