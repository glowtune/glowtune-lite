//! Native desktop lyrics: one thread with its own click-through window.
//!
//! ```text
//!  set(state) ─► channel + wake ─► lyrics thread
//!                                   ├─ song clock → current line; sleeps until the next one starts
//!                                   ├─ line change → old pair flies out, new one in (rise / fade)
//!                                   ├─ frames only while something moves (karaoke: while the line fills)
//!                                   ├─ shown = false → window hidden, pictures dropped
//!                                   └─ hidden IDLE_RELEASE → GPU + window released, thread ends
//! ```
//! Mirrors `app/src/routes/lyrics/+page.svelte` (the theme look).

mod draw;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Threading::{GetCurrentThreadId, INFINITE};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};

pub(crate) use draw::render_rgba;
pub(crate) use draw::render_song_rgba;
pub(crate) use draw::song::kick;
use draw::song::{self, SongArt};
use draw::stars::Stars;
use draw::{Fly, Painter, Pair, STAGE_MS, stage_ease};

use crate::gpu::{self, Surface};
use crate::{LyricsState, LyricsStyle};

/// How long the thread keeps its window and GPU device while hidden
/// (paused, a game in front). Same grace as the web lyrics window.
const IDLE_RELEASE: Duration = Duration::from_secs(90);
const WM_WAKE: u32 = WM_APP + 1;
const STARS_FRAME: Duration = Duration::from_nanos(1_000_000_000 / 60);

fn stars_frame_wait(started: Instant, now: Instant) -> Duration {
    STARS_FRAME.saturating_sub(now.saturating_duration_since(started))
}

enum Msg {
    State(Box<LyricsState>),
    Hide,
    Close,
}

struct Link {
    tx: Sender<Msg>,
    thread_id: u32,
}

static LINK: Mutex<Option<Link>> = Mutex::new(None);
type LinkSlot = Mutex<Option<Link>>;
static SECONDARY: Mutex<std::collections::BTreeMap<String, Arc<LinkSlot>>> =
    Mutex::new(std::collections::BTreeMap::new());
/// Set when the native path failed: the app falls back to its web window.
static BROKEN: AtomicBool = AtomicBool::new(false);

pub(crate) fn available() -> bool {
    !BROKEN.load(Ordering::Relaxed)
}

pub(crate) fn hide() {
    if let Ok(link) = LINK.lock()
        && let Some(l) = link.as_ref()
        && l.tx.send(Msg::Hide).is_ok()
    {
        unsafe {
            let _ = PostThreadMessageW(l.thread_id, WM_WAKE, WPARAM(0), LPARAM(0));
        }
    }
}

pub(crate) fn set(state: LyricsState) -> bool {
    set_on(None, state)
}

pub(crate) fn set_secondary(states: Vec<(String, LyricsState)>) {
    let Ok(mut slots) = SECONDARY.lock() else {
        return;
    };
    slots.retain(|id, slot| {
        if states.iter().any(|(candidate, _)| candidate == id) {
            return true;
        }
        if let Ok(mut link) = slot.lock()
            && let Some(link) = link.take()
        {
            let _ = link.tx.send(Msg::Close);
            unsafe {
                let _ = PostThreadMessageW(link.thread_id, WM_WAKE, WPARAM(0), LPARAM(0));
            }
        }
        false
    });
    for (id, state) in states {
        let slot = slots.entry(id).or_default();
        set_on(Some(slot.clone()), state);
    }
}

fn set_on(secondary: Option<Arc<LinkSlot>>, state: LyricsState) -> bool {
    if secondary.is_none() && BROKEN.load(Ordering::Relaxed) {
        return false;
    }
    let Ok(mut link) = secondary.as_deref().unwrap_or(&LINK).lock() else {
        return false;
    };
    if let Some(l) = link.as_ref() {
        if l.tx.send(Msg::State(Box::new(state.clone()))).is_ok() {
            unsafe {
                let _ = PostThreadMessageW(l.thread_id, WM_WAKE, WPARAM(0), LPARAM(0));
            }
            return true;
        }
        *link = None;
    }
    // Nothing on screen and nothing to show: don't start a thread for it.
    if !state.shown {
        return true;
    }
    let (tx, rx) = channel();
    let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
    let worker_slot = secondary.clone();
    let spawned = std::thread::Builder::new()
        .name("glowtune-native-lyrics".into())
        .spawn(move || {
            let mut msg = MSG::default();
            unsafe {
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            }
            let me = unsafe { GetCurrentThreadId() };
            let _ = ready_tx.send(me);
            let slot = worker_slot.as_deref().unwrap_or(&LINK);
            if let Err(e) = run(rx, slot) {
                tracing::warn!("native lyrics failed: {e}");
                if worker_slot.is_none() {
                    BROKEN.store(true, Ordering::Relaxed);
                }
            }
            if let Ok(mut l) = slot.lock()
                && l.as_ref().is_some_and(|l| l.thread_id == me)
            {
                *l = None;
            }
        });
    if spawned.is_err() {
        return false;
    }
    let Ok(thread_id) = ready_rx.recv() else {
        return false;
    };
    if tx.send(Msg::State(Box::new(state))).is_err() {
        return false;
    }
    *link = Some(Link { tx, thread_id });
    true
}

fn wall_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

/// Where the song is now (`np.positionAt()` + offset on the page).
fn position(s: &LyricsState) -> f64 {
    let c = &s.clock;
    let mut pos = c.position_ms;
    if c.playing {
        let rate = if c.rate > 0.0 { c.rate } else { 1.0 };
        pos += (wall_ms() - c.reported_at_ms).max(0.0) * rate;
    }
    match c.duration_ms {
        Some(d) if d > 0.0 && pos <= d + 3000.0 => pos.min(d),
        _ => pos,
    }
}

/// Index of the line active at `ms`, or None before the first.
fn line_at(s: &LyricsState, ms: f64) -> Option<usize> {
    let n = s.lines.partition_point(|l| l.time_ms <= ms);
    n.checked_sub(1)
}

fn playback_rate(rate: f64) -> f64 {
    if rate.is_finite() && rate > 0.0 {
        rate
    } else {
        1.0
    }
}

/// One `{#key}` block of the page: a line pair entering, resting or leaving.
struct Layer {
    art: LineArt,
    index: usize,
    born: Instant,
    leaving: Option<Instant>,
}

enum LineArt {
    Pair(Pair),
    Stars(Stars),
}

// Intro is a Stars sky with no text, before there is a line index.
const INTRO: usize = usize::MAX;

/// The `.stage` opacity transition.
struct Stage {
    from: f32,
    to: f32,
    since: Instant,
}

impl Stage {
    fn at(&self, now: Instant) -> f32 {
        let t = now.duration_since(self.since).as_secs_f32() * 1000.0 / STAGE_MS;
        self.from + (self.to - self.from) * stage_ease(t.min(1.0))
    }

    fn moving(&self, now: Instant) -> bool {
        now.duration_since(self.since).as_secs_f32() * 1000.0 < STAGE_MS && self.from != self.to
    }

    fn go(&mut self, to: f32, now: Instant) {
        if to != self.to {
            *self = Stage {
                from: self.at(now),
                to,
                since: now,
            };
        }
    }
}

struct Lyrics {
    painter: Painter,
    surface: Option<Surface>,
    state: Option<LyricsState>,
    layers: Vec<Layer>,
    /// (line index, re-plan count) of the pair on screen.
    key: Option<(usize, u64)>,
    plans: u64,
    stage: Stage,
    on_screen: bool,
    dirty: bool,
    stars_moving: bool,
    reduce_motion: bool,
    /// A song-wide style, and when it next changes.
    song: Option<SongArt>,
    song_wait: Option<Duration>,
    /// The window in physical pixels and the lyrics box inside it (DIPs).
    frame: Frame,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Frame {
    window: [i32; 4],
    area: [f32; 4],
}

/// The window a style needs around the lyrics box: most draw inside it, some
/// reach past it, one covers the screen.
fn frame_of(s: &LyricsState) -> Frame {
    let p = s.place;
    let (w, h) = draw::device_size((p.width, p.height), p.scale);
    let box_px = [p.x, p.y, w as i32, h as i32];
    let screen = draw::screen_of(box_px);
    let window = match song::bleed(s.look.style) {
        None => screen.unwrap_or(box_px),
        Some((side, above, below)) => {
            let dx = (w as f32 * side) as i32;
            let mut r = [
                p.x - dx,
                p.y - (h as f32 * above) as i32,
                p.x + w as i32 + dx,
                p.y + h as i32 + (h as f32 * below) as i32,
            ];
            if let Some([sx, sy, sw, sh]) = screen {
                r = [
                    r[0].max(sx.min(p.x)),
                    r[1].max(sy.min(p.y)),
                    r[2].min((sx + sw).max(p.x + w as i32)),
                    r[3].min((sy + sh).max(p.y + h as i32)),
                ];
            }
            [r[0], r[1], r[2] - r[0], r[3] - r[1]]
        }
    };
    Frame {
        window,
        area: [
            (p.x - window[0]) as f32 / p.scale,
            (p.y - window[1]) as f32 / p.scale,
            p.width,
            p.height,
        ],
    }
}

fn run(rx: Receiver<Msg>, slot: &LinkSlot) -> Result<()> {
    let started = Instant::now();
    let painter = Painter::new()?;
    let surface = gpu::make_window(&painter.gpu.d3d, w!("GlowtuneNativeLyrics"))?;
    tracing::debug!(
        "native lyrics ready in {:.1} ms (GPU device + window)",
        started.elapsed().as_secs_f64() * 1000.0
    );
    let now = Instant::now();
    let mut ly = Lyrics {
        painter,
        surface: Some(surface),
        state: None,
        layers: Vec::new(),
        key: None,
        plans: 0,
        stage: Stage {
            from: 0.0,
            to: 0.0,
            since: now,
        },
        on_screen: false,
        dirty: false,
        stars_moving: false,
        reduce_motion: gpu::reduce_motion(),
        song: None,
        song_wait: None,
        frame: Frame::default(),
    };
    let mut hidden_since: Option<Instant> = None;
    let mut carry: Option<Msg> = None;

    loop {
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return Ok(());
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        loop {
            let next = match carry.take() {
                Some(m) => Ok(m),
                None => rx.try_recv(),
            };
            match next {
                Ok(Msg::State(s)) => ly.take(*s)?,
                Ok(Msg::Hide) => {
                    if let Some(mut s) = ly.state.take() {
                        s.shown = false;
                        ly.take(s)?;
                    }
                }
                Ok(Msg::Close) => return Ok(()),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Ok(()),
            }
        }

        let now = Instant::now();
        let timeout = if ly.on_screen {
            hidden_since = None;
            ly.tick(now)?;
            if ly.song.is_some() {
                let timeout = ly.run_song(now)?;
                let Some(timeout) = timeout else { continue };
                timeout
            } else {
                let moving = ly.moving(now);
                let stars = matches!(
                    ly.style(),
                    LyricsStyle::Stars
                        | LyricsStyle::Rain
                        | LyricsStyle::Shards
                        | LyricsStyle::Code
                        | LyricsStyle::Melt
                );
                if stars {
                    ly.dirty |= ly.stars_moving && !moving;
                    ly.stars_moving = moving;
                }
                if moving && stars {
                    let started = Instant::now();
                    ly.paint(now)?;
                    ly.dirty = false;
                    let remaining = stars_frame_wait(started, Instant::now());
                    if !remaining.is_zero() {
                        std::thread::sleep(remaining);
                    }
                    continue;
                } else {
                    if ly.dirty || moving {
                        ly.paint(now)?;
                        ly.dirty = false;
                    }
                    if moving {
                        // Present waited for the next refresh: draw the next frame.
                        continue;
                    }
                    match (ly.next_line_in(), ly.stars_frame_in()) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (a, b) => a.or(b),
                    }
                }
            }
        } else {
            let since = *hidden_since.get_or_insert(now);
            if now.duration_since(since) >= IDLE_RELEASE {
                let Ok(mut link) = slot.lock() else {
                    return Ok(());
                };
                match rx.try_recv() {
                    Ok(m) => {
                        drop(link);
                        carry = Some(m);
                        continue;
                    }
                    Err(_) => {
                        *link = None;
                        drop(ly.surface.take());
                        tracing::debug!("native lyrics idle: window and GPU device released");
                        return Ok(());
                    }
                }
            }
            Some(IDLE_RELEASE - now.duration_since(since))
        };
        let ms = timeout
            .map(|d| d.as_millis().clamp(1, u32::MAX as u128) as u32)
            .unwrap_or(INFINITE);
        unsafe {
            MsgWaitForMultipleObjects(None, false, ms, QS_ALLINPUT);
        }
    }
}

#[cfg(test)]
#[test]
fn stars_frame_wait_counts_present_and_does_not_wait_after_a_late_frame() {
    let start = Instant::now();
    let four_ms = Duration::from_millis(4);
    assert_eq!(
        stars_frame_wait(start, start + four_ms),
        STARS_FRAME - four_ms
    );
    assert_eq!(stars_frame_wait(start, start + STARS_FRAME), Duration::ZERO);
    assert_eq!(
        stars_frame_wait(start, start + STARS_FRAME * 2),
        Duration::ZERO
    );
}

impl Lyrics {
    /// One turn of the loop for a song-wide style. `None`: draw again at
    /// once; otherwise how long to wait for a message.
    fn run_song(&mut self, now: Instant) -> Result<Option<Option<Duration>>> {
        let started = Instant::now();
        let playing = self.state.as_ref().is_some_and(|s| s.clock.playing);
        let settling = self.stage.moving(now);
        // Woken by the clock: what was waiting is due now.
        let due = self
            .song_wait
            .is_some_and(|w| w <= Duration::from_millis(2));
        if self.dirty || settling || due || playing {
            self.paint(now)?;
            self.dirty = false;
        }
        let wait = self.song_wait;
        if self.stage.moving(Instant::now()) || wait == Some(Duration::ZERO) {
            let remaining = stars_frame_wait(started, Instant::now());
            if !remaining.is_zero() {
                std::thread::sleep(remaining);
            }
            return Ok(None);
        }
        // Stands still until the song reaches the next change.
        Ok(Some(if playing {
            wait.map(|w| w.max(Duration::from_millis(8)))
        } else {
            None
        }))
    }

    fn surface(&mut self) -> &mut Surface {
        self.surface.as_mut().expect("surface")
    }

    /// A new state from the app.
    fn take(&mut self, s: LyricsState) -> Result<()> {
        let now = Instant::now();
        let old = self.state.take();
        let wall = s.wallpaper;
        let layer_changed = old.as_ref().is_some_and(|o| o.wallpaper != wall);
        if layer_changed
            || self
                .surface
                .as_ref()
                .is_some_and(|surf| unsafe { !IsWindow(Some(surf.hwnd)).as_bool() })
        {
            if let Some(surf) = self.surface.take() {
                unsafe {
                    let _ = ShowWindow(surf.hwnd, SW_HIDE);
                }
            }
            self.on_screen = false;
        }
        let song_changed = old.as_ref().is_none_or(|o| {
            o.look != s.look
                || o.lines != s.lines
                || o.title != s.title
                || o.artist != s.artist
                || (o.place.width, o.place.height, o.place.scale)
                    != (s.place.width, s.place.height, s.place.scale)
        });
        if song_changed {
            // Baked again for the new song, look or size.
            self.song = None;
        }
        let look_changed = old.as_ref().is_none_or(|o| {
            o.look != s.look
                || (o.place.width, o.place.height, o.place.scale)
                    != (s.place.width, s.place.height, s.place.scale)
        });
        let lines_changed = old.as_ref().is_none_or(|o| o.lines != s.lines);
        let clock_changed = old.as_ref().is_none_or(|o| o.clock != s.clock);
        let style_changed = old.as_ref().is_some_and(|o| o.look.style != s.look.style);
        let rate_changed = old.as_ref().is_some_and(|o| o.clock.rate != s.clock.rate);
        let stars = s.look.style == LyricsStyle::Stars;
        let reduce_changed = if stars || song::is_song(s.look.style) {
            let previous = self.reduce_motion;
            self.reduce_motion = gpu::reduce_motion();
            previous != self.reduce_motion
        } else {
            false
        };
        let moved = old
            .as_ref()
            .is_none_or(|o| o.place != s.place || o.editor_window != s.editor_window);
        let was_shown = self.on_screen;
        self.state = Some(s);

        if !self.state.as_ref().expect("state").shown {
            if was_shown {
                let surf = self.surface();
                unsafe {
                    let _ = ShowWindow(surf.hwnd, SW_HIDE);
                }
                surf.clear();
            }
            self.on_screen = false;
            self.layers.clear();
            self.key = None;
            self.song = None;
            self.stars_moving = false;
            self.stage = Stage {
                from: 0.0,
                to: 0.0,
                since: now,
            };
            return Ok(());
        }
        if self.surface.is_none() {
            self.surface = Some(gpu::make_window(
                &self.painter.gpu.d3d,
                w!("GlowtuneNativeLyrics"),
            )?);
        }
        if (style_changed
            && (stars
                || old
                    .as_ref()
                    .is_some_and(|o| o.look.style == LyricsStyle::Stars)))
            || lines_changed
        {
            self.layers.clear();
            self.key = None;
        } else if (look_changed || (stars && rate_changed)) && !self.layers.is_empty() {
            // New colors / font / size apply at once, like CSS variables.
            self.rebuild()?;
        }
        if clock_changed || lines_changed {
            // The page re-plans; karaoke re-keys so its fill restarts there.
            self.plans += 1;
        }
        let framed = frame_of(self.state.as_ref().expect("state"));
        let reframed = framed != self.frame;
        self.frame = framed;
        if (wall || moved || reframed || !was_shown) && !self.place(wall && was_shown)? {
            self.on_screen = false;
            self.surface().clear();
            return Ok(());
        }
        self.tick(now)?;
        if !was_shown {
            self.dirty = true;
            self.paint(now)?;
            let hwnd = self.surface().hwnd;
            self.on_screen = if wall || self.state.as_ref().expect("state").editor_window.is_some()
            {
                self.place(true)?
            } else {
                gpu::show_topmost(hwnd);
                true
            };
        }
        // The gate re-sends the same state every 500 ms and on every report:
        // only a real change costs a frame (a line change is marked by tick).
        if look_changed || lines_changed || clock_changed || moved || reduce_changed {
            self.dirty = true;
        }
        Ok(())
    }

    fn place(&mut self, show: bool) -> Result<bool> {
        let hwnd = self.surface().hwnd;
        let [x, y, w, h] = self.frame.window;
        let state = self.state.as_ref().expect("state");
        if state.wallpaper {
            return Ok(crate::wallpaper_layer::place_lyrics(
                hwnd,
                [x, y, w, h],
                show,
            ));
        }
        let flags = if show {
            SWP_NOACTIVATE | SWP_SHOWWINDOW
        } else {
            SWP_NOACTIVATE
        };
        let place_after = |after| unsafe { SetWindowPos(hwnd, Some(after), x, y, w, h, flags) };
        if let Some(address) = state.editor_window {
            let editor = HWND(address as *mut _);
            // Done or Escape can destroy the editor before a queued state is applied.
            if unsafe { IsWindow(Some(editor)).as_bool() } && place_after(editor).is_ok() {
                return Ok(true);
            }
        }
        place_after(HWND_TOPMOST)?;
        Ok(true)
    }

    fn style(&self) -> LyricsStyle {
        self.state
            .as_ref()
            .map_or(LyricsStyle::Rise, |s| s.look.style)
    }

    fn art_for(&mut self, index: usize) -> Result<LineArt> {
        let s = self.state.as_ref().expect("state");
        if s.look.style == LyricsStyle::Stars {
            let line = s.lines.get(index);
            if !line.is_some_and(draw::stars::long_line) {
                let rate = playback_rate(s.clock.rate) as f32;
                let duration = line
                    .and_then(|line| {
                        s.lines
                            .get(index + 1)
                            .map(|next| next.time_ms - line.time_ms)
                    })
                    .unwrap_or(4000.0)
                    .max(1.0) as f32
                    / rate;
                return Stars::prepare(
                    &mut self.painter,
                    line,
                    index,
                    (duration, rate),
                    &s.look,
                    (s.place.width, s.place.height),
                    s.place.scale,
                )
                .map(LineArt::Stars);
            }
        }
        let line = &s.lines[index];
        let rate = playback_rate(s.clock.rate) as f32;
        let duration = s
            .lines
            .get(index + 1)
            .map_or(4000.0, |next| next.time_ms - line.time_ms)
            .max(1.0) as f32
            / rate;
        let next = if s.look.style == LyricsStyle::Stars {
            None
        } else {
            s.lines.get(index + 1).map(|l| l.text.clone())
        };
        let look = s.look.clone();
        let size = (s.place.width, s.place.height);
        let scale = s.place.scale;
        self.painter
            .prepare(
                line,
                (duration, rate),
                index % 2 == 1,
                next.as_deref(),
                &look,
                (size, scale),
            )
            .map(LineArt::Pair)
    }

    /// Re-rasterises the pairs on screen for a new look (no animation restart).
    fn rebuild(&mut self) -> Result<()> {
        let mut layers = std::mem::take(&mut self.layers);
        for l in &mut layers {
            l.art = self.art_for(l.index)?;
        }
        self.layers = layers;
        Ok(())
    }

    /// Follows the clock: a new line (or a karaoke re-plan) swaps the pair.
    fn tick(&mut self, now: Instant) -> Result<()> {
        let Some(s) = self.state.as_ref() else {
            return Ok(());
        };
        if song::is_song(s.look.style) {
            let visible = s.clock.playing;
            let style = s.look.style;
            self.layers.clear();
            self.key = None;
            if self.song.is_none() {
                self.song = Some(SongArt::new(&self.painter, style)?);
                self.dirty = true;
            }
            self.stage.go(if visible { 1.0 } else { 0.0 }, now);
            return Ok(());
        }
        self.song = None;
        let fly = Fly::of(s.look.style);
        let index = line_at(s, position(s)).or_else(|| {
            (s.look.style == LyricsStyle::Stars && !s.lines.is_empty()).then_some(INTRO)
        });
        let karaoke = s.look.style == LyricsStyle::Karaoke;
        let key = index.map(|i| (i, if karaoke { self.plans } else { 0 }));
        let visible = s.clock.playing && index.is_some();
        if key != self.key {
            for l in &mut self.layers {
                if l.leaving.is_none() {
                    l.leaving = Some(now);
                }
            }
            if let Some(i) = index {
                let art = self.art_for(i)?;
                self.layers.push(Layer {
                    art,
                    index: i,
                    born: now,
                    leaving: None,
                });
            }
            self.key = key;
            self.dirty = true;
        }
        // Finished outros leave the page.
        self.layers.retain(|l| {
            l.leaving
                .is_none_or(|t| now.duration_since(t).as_secs_f32() * 1000.0 < fly.leave_ms)
        });
        self.stage.go(if visible { 1.0 } else { 0.0 }, now);
        Ok(())
    }

    /// Karaoke fill of line `i` now (0..1).
    fn fill(&self, i: usize) -> f32 {
        let s = self.state.as_ref().expect("state");
        let start = s.lines[i].time_ms;
        let len = s
            .lines
            .get(i + 1)
            .map_or(4000.0, |n| n.time_ms - start)
            .max(1.0);
        ((position(s) - start) / len).clamp(0.0, 1.0) as f32
    }

    fn moving(&self, now: Instant) -> bool {
        let fly = Fly::of(self.style());
        let ms = |t: Instant| now.duration_since(t).as_secs_f32() * 1000.0;
        let playing = self.state.as_ref().is_some_and(|s| s.clock.playing);
        self.stage.moving(now)
            || self.stars_frame_in().is_some_and(|wait| wait.is_zero())
            || self.layers.iter().any(|l| match l.leaving {
                Some(t) => ms(t) < fly.leave_ms,
                None => ms(l.born) < fly.enter_ms,
            })
            || (self.style() == LyricsStyle::Karaoke
                && playing
                && self
                    .layers
                    .iter()
                    .any(|l| l.leaving.is_none() && self.fill(l.index) < 1.0))
    }

    fn stars_elapsed(s: &LyricsState, index: usize) -> f32 {
        let start = s.lines.get(index).map_or(0.0, |line| line.time_ms);
        ((position(s) - start).max(0.0) / playback_rate(s.clock.rate)) as f32
    }

    fn stars_frame_in(&self) -> Option<Duration> {
        let s = self.state.as_ref()?;
        if !s.clock.playing {
            return None;
        }
        let current = self.layers.last()?;
        let elapsed = Self::stars_elapsed(s, current.index);
        let ms = match &current.art {
            LineArt::Stars(sky) => sky.frame_in(elapsed, self.reduce_motion)?,
            LineArt::Pair(pair) if !self.reduce_motion && current.leaving.is_none() => {
                pair.pieces.as_ref()?.frame_in(elapsed)?
            }
            _ => return None,
        };
        Some(Duration::from_secs_f32(ms / 1000.0))
    }

    /// Time until the next line starts (re-checked then), if playing.
    fn next_line_in(&self) -> Option<Duration> {
        let s = self.state.as_ref()?;
        if !s.clock.playing {
            return None;
        }
        let pos = position(s);
        let next = match line_at(s, pos) {
            Some(i) => s.lines.get(i + 1)?,
            None => s.lines.first()?,
        };
        let rate = if s.clock.rate > 0.0 {
            s.clock.rate
        } else {
            1.0
        };
        let wait = ((next.time_ms - pos) / rate).max(16.0);
        Some(Duration::from_secs_f64(wait / 1000.0))
    }

    fn paint_song(&mut self, now: Instant) -> Result<()> {
        let stage = self.stage.at(now);
        let frame = self.frame;
        let s = self.state.as_ref().expect("state");
        let scale = s.place.scale;
        let (w, h) = (frame.window[2].max(1) as u32, frame.window[3].max(1) as u32);
        let d3d = self.painter.gpu.d3d.clone();
        let sc = self
            .surface
            .as_mut()
            .expect("surface")
            .swapchain_for(&d3d, w, h, scale)?;
        let target = gpu::back_buffer(&self.painter.gpu.ctx, &sc, scale)?;
        let s = self.state.as_ref().expect("state");
        let rate = playback_rate(s.clock.rate);
        let input = song::Input {
            lines: &s.lines,
            look: &s.look,
            title: &s.title,
            artist: &s.artist,
            duration: s.clock.duration_ms.map(|d| (d / 1000.0) as f32),
            t: (position(s) / 1000.0) as f32,
            playing: s.clock.playing,
            reduced: self.reduce_motion,
            pulse: song::pulse(),
            area: frame.area,
            size: (w as f32 / scale, h as f32 / scale),
            scale,
        };
        let art = self.song.as_mut().expect("song");
        let wait = art.draw(&mut self.painter, &target, stage, None, &input, None)?;
        self.song_wait = wait.map(|w| Duration::from_secs_f64(f64::from(w.max(0.0)) / rate));
        unsafe { sc.Present(1, DXGI_PRESENT(0)).ok()? };
        Ok(())
    }

    fn paint(&mut self, now: Instant) -> Result<()> {
        tracing::trace!("native lyrics frame");
        if self.song.is_some() {
            return self.paint_song(now);
        }
        let s = self.state.as_ref().expect("state");
        let p = s.place;
        let (w, h) = (self.frame.window[2] as u32, self.frame.window[3] as u32);
        let fly = Fly::of(s.look.style);
        let karaoke = s.look.style == LyricsStyle::Karaoke;
        let stage = self.stage.at(now);
        let d3d = self.painter.gpu.d3d.clone();
        let sc = self.surface().swapchain_for(&d3d, w, h, p.scale)?;
        let ctx = self.painter.gpu.ctx.clone();
        let target = gpu::back_buffer(&ctx, &sc, p.scale)?;
        unsafe {
            ctx.SetTarget(&target);
            ctx.SetDpi(96.0 * p.scale, 96.0 * p.scale);
            ctx.BeginDraw();
            ctx.Clear(Some(&D2D1_COLOR_F::default()));
            let ms = |t: Instant| now.duration_since(t).as_secs_f32() * 1000.0;
            if stage > 0.0 {
                let group = stage < 1.0;
                if group {
                    draw::push_opacity(&ctx, stage);
                }
                // Leaving pairs first: the new one is later in the page.
                let state = self.state.as_ref().expect("state");
                for l in &self.layers {
                    let leaving = l.leaving.map(ms);
                    match &l.art {
                        LineArt::Pair(pair) => {
                            let (dy, op) =
                                leaving.map_or_else(|| fly.enter(ms(l.born)), |t| fly.leave(t));
                            self.painter.draw_pair(
                                pair,
                                dy,
                                op,
                                karaoke.then(|| self.fill(l.index)),
                                (!self.reduce_motion && leaving.is_none())
                                    .then(|| Self::stars_elapsed(state, l.index)),
                            )?;
                        }
                        LineArt::Stars(sky) => sky.paint(
                            &ctx,
                            Self::stars_elapsed(state, l.index),
                            ms(l.born),
                            leaving,
                            self.reduce_motion,
                        ),
                    }
                }
                if group {
                    ctx.PopLayer();
                }
            }
            ctx.EndDraw(None, None)?;
            ctx.SetTarget(None);
            sc.Present(1, DXGI_PRESENT(0)).ok()?;
        }
        Ok(())
    }
}
