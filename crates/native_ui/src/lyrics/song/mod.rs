//! Lyric styles that see the whole song. Each one draws a frame from the song
//! position alone (plus a little history for camera moves and petals), so
//! seeks, pauses and off-screen renders need no special handling.
//!
//! ```text
//!  prepare(t)  bake whatever this moment needs (words into bitmaps, once)
//!  paint(t)    only move, fade and stretch those bitmaps, draw shapes
//!              └─ returns how long nothing will change
//! ```
//! Looks follow Glowtune's web versions (`app/src/lib/*Lyrics.svelte`).

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use super::*;
use crate::LyricLine;

mod depth;
mod flow;
mod garden;
mod kit;
mod lens;
mod messages;
mod orbit;
mod poster;
mod spark;
mod stack;
mod tags;

use kit::{Canvas, Kit};

/// Redraw on the next frame.
pub(super) const NOW_AGAIN: Option<f32> = Some(0.0);

/// One moment to draw.
pub(super) struct Frame<'a> {
    pub lines: &'a [LyricLine],
    pub look: &'a LyricsLook,
    pub title: &'a str,
    pub artist: &'a str,
    /// Song length in seconds, if known.
    pub duration: Option<f32>,
    /// Song time in seconds (with the per-song offset).
    pub t: f32,
    /// Seconds on the wall clock, for loops that don't follow the song.
    pub clock: f32,
    /// Seconds since this frame's predecessor (0 on the first and when paused).
    pub dt: f32,
    pub playing: bool,
    /// Windows "Show animations" is off.
    pub reduced: bool,
    /// The kick drum's envelope now (0 when the beat isn't listened to).
    pub pulse: f32,
    /// The lyrics box inside the drawing surface, in DIPs.
    pub area: kit::Area,
    /// The whole surface in DIPs.
    pub size: (f32, f32),
}

impl Frame<'_> {
    /// Index of the line active at `t`.
    pub fn index(&self) -> Option<usize> {
        self.index_at(self.t)
    }

    pub fn now(&self) -> f32 {
        self.clock
    }

    pub fn index_at(&self, t: f32) -> Option<usize> {
        let ms = f64::from(t) * 1000.0;
        self.lines
            .partition_point(|l| l.time_ms <= ms)
            .checked_sub(1)
    }

    /// Seconds until the next line after `t` starts (a minute if none).
    pub fn next_line_in(&self) -> f32 {
        let next = self.index().map_or(0, |i| i + 1);
        self.lines
            .get(next)
            .map_or(60.0, |l| ((l.time_ms / 1000.0) as f32 - self.t).max(0.016))
    }
}

pub(super) trait Scene {
    /// Bakes what `f` needs. Called outside BeginDraw.
    fn prepare(&mut self, kit: &mut Kit, f: &Frame) -> Result<()>;
    /// Draws. `None`: nothing changes until the song moves on to a new line
    /// or state; `Some(0.0)`: next frame; `Some(s)`: not for `s` seconds.
    fn paint(&mut self, c: &Canvas, f: &Frame) -> Result<Option<f32>>;
}

/// What one frame of a song-wide style is drawn from.
pub(in crate::lyrics) struct Input<'a> {
    pub lines: &'a [LyricLine],
    pub look: &'a LyricsLook,
    pub title: &'a str,
    pub artist: &'a str,
    pub duration: Option<f32>,
    pub t: f32,
    pub playing: bool,
    pub reduced: bool,
    pub pulse: f32,
    /// The lyrics box in the surface: x, y, width, height (DIPs).
    pub area: [f32; 4],
    pub size: (f32, f32),
    pub scale: f32,
}

/// A song-wide style on screen, with what it has baked so far.
pub(in crate::lyrics) struct SongArt {
    scene: Box<dyn Scene>,
    canvas: Canvas,
    started: std::time::Instant,
    last: Option<std::time::Instant>,
}

impl SongArt {
    pub fn new(painter: &Painter, style: LyricsStyle) -> Result<Self> {
        Ok(Self {
            scene: make(style),
            canvas: Canvas::new(painter)?,
            started: std::time::Instant::now(),
            last: None,
        })
    }

    /// Bakes and draws one frame into `target` at `opacity`. Returns how long
    /// nothing will change, in seconds of song time.
    pub fn draw(
        &mut self,
        painter: &mut Painter,
        target: &ID2D1Bitmap1,
        opacity: f32,
        background: Option<D2D1_COLOR_F>,
        input: &Input,
        step: Option<f32>,
    ) -> Result<Option<f32>> {
        let now = std::time::Instant::now();
        // A long sleep is not a long step: nothing was moving.
        let dt = step.unwrap_or_else(|| {
            self.last
                .map_or(0.0, |l| now.duration_since(l).as_secs_f32().min(0.1))
        });
        self.last = Some(now);
        let [x, y, w, h] = input.area;
        let frame = Frame {
            lines: input.lines,
            look: input.look,
            title: input.title,
            artist: input.artist,
            duration: input.duration,
            t: input.t,
            clock: now.duration_since(self.started).as_secs_f32(),
            dt: if input.playing { dt } else { 0.0 },
            playing: input.playing,
            reduced: input.reduced,
            pulse: input.pulse,
            area: kit::Area { x, y, w, h },
            size: input.size,
        };
        let mut kit = Kit {
            painter,
            font: &input.look.font,
            scale: input.scale,
        };
        self.scene.prepare(&mut kit, &frame)?;
        let ctx = &self.canvas.ctx;
        unsafe {
            ctx.SetTarget(target);
            ctx.SetDpi(96.0 * input.scale, 96.0 * input.scale);
            ctx.BeginDraw();
            ctx.Clear(Some(&background.unwrap_or_default()));
            self.canvas.reset();
            let group = opacity < 1.0;
            if group {
                self.canvas.push_alpha(opacity);
            }
            let wait = self.scene.paint(&self.canvas, &frame);
            self.canvas.reset();
            if group {
                self.canvas.pop();
            }
            ctx.EndDraw(None, None)?;
            ctx.SetTarget(None);
            wait
        }
    }
}

/// Is this one of the song-wide styles?
pub(in crate::lyrics) fn is_song(style: LyricsStyle) -> bool {
    matches!(
        style,
        LyricsStyle::Flow
            | LyricsStyle::Depth
            | LyricsStyle::Orbit
            | LyricsStyle::Tags
            | LyricsStyle::Garden
            | LyricsStyle::Stack
            | LyricsStyle::Lens
            | LyricsStyle::Focus
            | LyricsStyle::Poster
            | LyricsStyle::Messages
            | LyricsStyle::Spark
    )
}

pub(super) fn make(style: LyricsStyle) -> Box<dyn Scene> {
    match style {
        LyricsStyle::Depth => Box::<depth::Depth>::default(),
        LyricsStyle::Orbit => Box::<orbit::Orbit>::default(),
        LyricsStyle::Tags => Box::<tags::Tags>::default(),
        LyricsStyle::Garden => Box::<garden::Garden>::default(),
        LyricsStyle::Stack => Box::<stack::Stack>::default(),
        LyricsStyle::Lens => Box::new(lens::Lens::new(true)),
        LyricsStyle::Focus => Box::new(lens::Lens::new(false)),
        LyricsStyle::Poster => Box::<poster::Poster>::default(),
        LyricsStyle::Messages => Box::<messages::Messages>::default(),
        LyricsStyle::Spark => Box::<spark::Spark>::default(),
        _ => Box::<flow::Flow>::default(),
    }
}

/// How far a style draws beyond the lyrics box, as parts of the box:
/// (left and right, above, below). `None`: the whole screen.
pub(in crate::lyrics) fn bleed(style: LyricsStyle) -> Option<(f32, f32, f32)> {
    Some(match style {
        LyricsStyle::Stack => (0.12, 0.55, 0.25),
        LyricsStyle::Garden => (0.08, 0.22, 0.22),
        LyricsStyle::Lens | LyricsStyle::Focus => (0.06, 0.40, 0.40),
        LyricsStyle::Flow => (0.0, 0.30, 0.30),
        LyricsStyle::Depth => (0.06, 0.15, 0.15),
        LyricsStyle::Orbit => (0.05, 0.20, 0.20),
        LyricsStyle::Tags => (0.05, 0.30, 0.25),
        LyricsStyle::Poster => (0.0, 0.25, 0.25),
        LyricsStyle::Messages => (0.0, 0.45, 0.10),
        // The thread runs off the screen edges.
        LyricsStyle::Spark => return None,
        _ => (0.0, 0.0, 0.0),
    })
}

// ── the kick drum ────────────────────────────────────────────────────────

/// When the last kick landed (ms since `clock_ms`'s start) and how hard.
static KICK_AT: AtomicU64 = AtomicU64::new(0);
static KICK_POWER: AtomicU32 = AtomicU32::new(0);

fn clock_ms() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_millis() as u64
        + 1000
}

pub(crate) fn kick(strength: f32) {
    KICK_POWER.store(strength.to_bits(), Ordering::Relaxed);
    KICK_AT.store(clock_ms(), Ordering::Relaxed);
}

/// The web styles' kick envelope: up in 50 ms, then a long fall.
pub(in crate::lyrics) fn pulse() -> f32 {
    let at = KICK_AT.load(Ordering::Relaxed);
    if at == 0 {
        return 0.0;
    }
    let since = clock_ms().saturating_sub(at) as f32 / 1000.0;
    let power = f32::from_bits(KICK_POWER.load(Ordering::Relaxed)).clamp(0.35, 1.0);
    if since < 0.05 {
        power * (since / 0.05 * std::f32::consts::FRAC_PI_2).sin()
    } else {
        power * (1.0 - (since - 0.05) / 0.45).max(0.0).powi(3)
    }
}
