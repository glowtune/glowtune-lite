//! The scene thread: owns the window, the GPU device and the layer tree.
//!
//! ```text
//!  set(state) ─► channel + wake ─► scene thread
//!                                   ├─ new song / palette / screen → bake layers, cross-fade
//!                                   ├─ motion = compositor animations (no app frames)
//!                                   ├─ frozen (covered) → layers stand still where they are
//!                                   └─ hidden IDLE_RELEASE → window + GPU released, thread ends
//! ```

use super::clock_looks::FLIP_SECS;
use crate::ClockStyle;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::System::Threading::{GetCurrentThreadId, INFINITE};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

use super::Painter;
use super::card_stage::CardStage;
use super::shader;
use super::wall::{self, Wall};
use super::window::{self, SceneWindow};
use crate::{SceneAction, SceneState};

/// Hidden this long (scene off, or the app switched to the web scene) →
/// window and GPU device released.
const IDLE_RELEASE: Duration = Duration::from_secs(30);
const WM_WAKE: u32 = WM_APP + 1;
/// `{#key}` fades of the page: wash 1200 ms, blobs 1600 ms; base 1.2 s ease.
const WASH_FADE: f64 = 1.2;
const BLOB_FADE: f64 = 1.6;

enum Msg {
    State(Box<SceneState>),
    Hide,
    Stop,
    Kick(f32),
}

struct Link {
    tx: Sender<Msg>,
    thread_id: u32,
}

static LINK: Mutex<Option<Link>> = Mutex::new(None);
static SECONDARY: Mutex<Option<HashMap<String, Link>>> = Mutex::new(None);
static BROKEN: AtomicBool = AtomicBool::new(false);
type Handler = Arc<dyn Fn(SceneAction) + Send + Sync>;
static HANDLER: Mutex<Option<Handler>> = Mutex::new(None);

pub(crate) fn available() -> bool {
    !BROKEN.load(Ordering::Relaxed)
}

pub(crate) fn on_action(f: Handler) {
    if let Ok(mut h) = HANDLER.lock() {
        *h = Some(f);
    }
}

/// Tells the app (from the window procedure).
pub(crate) fn action(a: SceneAction) {
    let h = HANDLER.lock().ok().and_then(|h| h.clone());
    if let Some(h) = h {
        h(a);
    }
}

fn post(l: &Link) {
    unsafe {
        let _ = PostThreadMessageW(l.thread_id, WM_WAKE, WPARAM(0), LPARAM(0));
    }
}

pub(crate) fn hide() {
    set_secondary(Vec::new());
    hide_primary();
}

pub(crate) fn hide_primary() {
    if let Ok(link) = LINK.lock()
        && let Some(l) = link.as_ref()
        && l.tx.send(Msg::Hide).is_ok()
    {
        post(l);
    }
}

/// A kick: only to a scene that's already up (never starts one).
pub(crate) fn kick(strength: f32) {
    if let Ok(link) = LINK.lock()
        && let Some(l) = link.as_ref()
        && l.tx.send(Msg::Kick(strength)).is_ok()
    {
        post(l);
    }
    if let Ok(scenes) = SECONDARY.lock()
        && let Some(scenes) = scenes.as_ref()
    {
        for link in scenes.values() {
            if link.tx.send(Msg::Kick(strength)).is_ok() {
                post(link);
            }
        }
    }
}

pub(crate) fn set_secondary(states: Vec<(String, SceneState)>) {
    let Ok(mut scenes) = SECONDARY.lock() else {
        return;
    };
    let mut previous = scenes.take().unwrap_or_default();
    let mut next = HashMap::new();
    for (id, state) in states.into_iter().filter(|(_, state)| state.shown) {
        let state = if let Some(link) = next.remove(&id).or_else(|| previous.remove(&id)) {
            match link.tx.send(Msg::State(Box::new(state))) {
                Ok(()) => {
                    post(&link);
                    next.insert(id, link);
                    continue;
                }
                Err(error) => match error.0 {
                    Msg::State(state) => *state,
                    _ => unreachable!(),
                },
            }
        } else {
            state
        };
        if let Some(link) = spawn(state, false) {
            next.insert(id, link);
        }
    }
    for (_, link) in previous {
        // Stop the worker and wake it even when it is waiting indefinitely.
        let _ = link.tx.send(Msg::Stop);
        post(&link);
    }
    *scenes = (!next.is_empty()).then_some(next);
}

pub(crate) fn set(state: SceneState) -> bool {
    if BROKEN.load(Ordering::Relaxed) {
        return false;
    }
    let Ok(mut link) = LINK.lock() else {
        return false;
    };
    if let Some(l) = link.as_ref() {
        if l.tx.send(Msg::State(Box::new(state.clone()))).is_ok() {
            post(l);
            return true;
        }
        *link = None;
    }
    if !state.shown {
        return true;
    }
    *link = spawn(state, true);
    link.is_some()
}

fn spawn(state: SceneState, primary: bool) -> Option<Link> {
    let (tx, rx) = channel();
    let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
    let spawned = std::thread::Builder::new()
        .name("glowtune-native-scene".into())
        .spawn(move || {
            let mut msg = MSG::default();
            unsafe {
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            }
            let me = unsafe { GetCurrentThreadId() };
            let _ = ready_tx.send(me);
            if let Err(e) = run(rx, primary) {
                if !primary {
                    tracing::warn!("secondary native scene failed: {e}");
                    return;
                }
                tracing::warn!("native scene failed, using the web scene: {e}");
                BROKEN.store(true, Ordering::Relaxed);
                action(SceneAction::Failed);
            }
            if primary
                && let Ok(mut l) = LINK.lock()
                && l.as_ref().is_some_and(|l| l.thread_id == me)
            {
                *l = None;
            }
        });
    spawned.ok()?;
    let thread_id = ready_rx.recv().ok()?;
    tx.send(Msg::State(Box::new(state))).ok()?;
    let link = Link { tx, thread_id };
    post(&link);
    Some(link)
}

/// One generation of art layers (they cross-fade on a song change).
struct ArtGen {
    container: IDCompositionVisual,
    pulse_scale: f32,
    /// When it started fading out (removed after the longest fade).
    leaving: Option<Instant>,
}

/// The motion clock: like CSS animation time, it stops while frozen.
#[derive(Default)]
pub(super) struct Clock {
    done: f64,
    running_since: Option<Instant>,
}

impl Clock {
    pub(super) fn now(&self) -> f64 {
        self.done
            + self
                .running_since
                .map_or(0.0, |t| t.elapsed().as_secs_f64())
    }
    pub(super) fn run(&mut self, on: bool) {
        match (on, self.running_since) {
            (true, None) => self.running_since = Some(Instant::now()),
            (false, Some(t)) => {
                self.done += t.elapsed().as_secs_f64();
                self.running_since = None;
            }
            _ => {}
        }
    }
}

struct Live {
    painter: Painter,
    win: Option<SceneWindow>,
    state: Option<SceneState>,
    wall: Option<Wall>,
    /// Visuals: base colours (old + new while fading), art generations, the rest.
    base: Vec<(IDCompositionVisual, Option<Instant>)>,
    arts: Vec<ArtGen>,
    fields: Option<IDCompositionVisual>,
    veil: Option<IDCompositionVisual>,
    clock_visual: Option<IDCompositionVisual>,
    card: CardStage,
    /// Flip cards turning: the old time, since when, and the last frame.
    flip: Option<(String, Instant, Instant)>,
    clock: Clock,
    on_screen: bool,
    /// Shader wallpapers: the compiled shaders (kept while the thread
    /// lives) and the layer on screen.
    renderer: Option<shader::Renderer>,
    shader: Option<shader::Layer>,
}

fn run(rx: Receiver<Msg>, primary: bool) -> Result<()> {
    let started = Instant::now();
    let painter = Painter::new()?;
    let win = window::make(&painter.gpu.d3d, primary)?;
    tracing::debug!(
        "native scene ready in {:.1} ms (GPU device + window)",
        started.elapsed().as_secs_f64() * 1000.0
    );
    let mut live = Live {
        painter,
        win: Some(win),
        state: None,
        wall: None,
        base: Vec::new(),
        arts: Vec::new(),
        fields: None,
        veil: None,
        clock_visual: None,
        card: CardStage::default(),
        flip: None,
        clock: Clock {
            done: 0.0,
            running_since: None,
        },
        on_screen: false,
        renderer: None,
        shader: None,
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
                Ok(Msg::State(s)) => live.take(*s)?,
                Ok(Msg::Stop) => return Ok(()),
                Ok(Msg::Hide) => {
                    if let Some(mut s) = live.state.clone() {
                        s.shown = false;
                        live.take(s)?;
                    }
                }
                Ok(Msg::Kick(k)) => {
                    let moving = live.moving();
                    if moving && let Some(l) = live.shader.as_mut() {
                        l.kick(k);
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Ok(()),
            }
        }
        let now = Instant::now();
        let timeout = if live.on_screen {
            hidden_since = None;
            let sweep = live.sweep(now)?;
            let frame = live.shader_tick(now);
            let flip = live.flip_tick(now)?;
            [sweep, frame, flip].into_iter().flatten().min()
        } else {
            let since = *hidden_since.get_or_insert(now);
            if now.duration_since(since) >= IDLE_RELEASE {
                if !primary {
                    return Ok(());
                }
                let Ok(mut link) = LINK.lock() else {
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
                        live.clear_tree();
                        drop(live.win.take());
                        tracing::debug!("native scene idle: window and GPU device released");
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

/// The pointer over the desktop wipes the cover looks (ArtWall).
fn pointer(l: &mut shader::Layer, s: Option<&SceneState>, ours: Option<HWND>) {
    let (Some(s), Some(ours)) = (s, ours) else {
        return;
    };
    let mut pt = POINT::default();
    unsafe {
        if GetCursorPos(&mut pt).is_err() {
            return;
        }
    }
    let dx = i64::from(pt.x) - i64::from(s.place.x);
    let dy = i64::from(pt.y) - i64::from(s.place.y);
    if !(0..i64::from(s.place.width)).contains(&dx)
        || !(0..i64::from(s.place.height)).contains(&dy)
        || !shader::over_desktop(pt.x, pt.y, ours)
    {
        return;
    }
    let (x, y, w, h) = l.spec.rect;
    let px = dx as f32 - x;
    let py = dy as f32 - y;
    l.pointer(px / w.max(1.0), py / h.max(1.0));
}

impl Live {
    fn win(&self) -> &SceneWindow {
        self.win.as_ref().expect("window")
    }

    fn dcomp(&self) -> IDCompositionDevice {
        self.win().dcomp.clone()
    }

    fn take(&mut self, s: SceneState) -> Result<()> {
        let old = self.state.replace(s.clone());
        let hwnd = self.win().hwnd;
        if !s.shown {
            if self.on_screen {
                window::hide(hwnd);
                self.clear_tree();
                self.wall = None;
            }
            self.on_screen = false;
            self.flip = None;
            self.clock.run(false);
            // The swap chain goes; the compiled shaders stay for next time.
            self.shader = None;
            return Ok(());
        }
        let p = s.place;
        let moved = old.as_ref().is_none_or(|o| o.place != p);
        // Into the desktop before anything is drawn: a window drawn first and
        // moved there afterwards stays empty until something draws it again.
        if !self.on_screen || !crate::wallpaper_layer::is_attached(hwnd.0 as isize) {
            window::hide(hwnd);
            self.on_screen = false;
            if !crate::wallpaper_layer::attach_scene(
                hwnd,
                [p.x, p.y, p.width as i32, p.height as i32],
            ) {
                tracing::debug!("wallpaper: the desktop's wallpaper layer wasn't found");
                self.clock.run(false);
                return Ok(());
            }
            // For every look, so that "None" works whenever it is picked.
            crate::wallpaper_layer::see_through(hwnd);
            tracing::debug!("wallpaper: under the desktop icons");
        }
        let rebake = !self.on_screen
            || old.as_ref().is_none_or(|o| {
                o.place != p
                    || o.wallpaper != s.wallpaper
                    || o.palette != s.palette
                    || o.art != s.art
            });
        let art_changed = self.on_screen && old.as_ref().is_some_and(|o| o.art != s.art);
        let froze = old.as_ref().is_none_or(|o| o.frozen != s.frozen) || !self.on_screen;
        let clock_changed = !self.on_screen
            || moved
            || old
                .as_ref()
                .is_some_and(|o| o.clock != s.clock || o.palette != s.palette);
        if clock_changed {
            // A new minute on the Flip clock turns the cards.
            let turning = old
                .as_ref()
                .and_then(|o| o.clock.as_ref())
                .zip(s.clock.as_ref());
            if let Some((before, after)) = turning
                && after.style == ClockStyle::Flip
                && before.style == ClockStyle::Flip
                && before.time != after.time
                && self.on_screen
                && !crate::gpu::reduce_motion()
            {
                let now = Instant::now();
                self.flip = Some((before.time.clone(), now, now));
            }
            let new = self.clock_layer(&s);
            let old = std::mem::replace(&mut self.clock_visual, new);
            if !rebake && !froze {
                self.replace_clock(old.as_ref())?;
            }
        }
        if rebake || froze {
            self.reset_living_pulse()?;
        }
        self.clock.run(!s.frozen);
        let card_changed = froze
            || moved
            || old
                .as_ref()
                .is_some_and(|o| o.card != s.card || o.palette != s.palette);
        if card_changed {
            let fresh = !self.on_screen || moved;
            let root = self.win().root.clone();
            let dcomp = self.dcomp();
            // A card that won't draw must not take the wallpaper with it.
            if let Err(err) =
                self.card
                    .update(&self.painter, &dcomp, &root, old.as_ref(), &s, fresh)
            {
                tracing::warn!("wallpaper art card: {err}");
            }
            if !rebake && !froze {
                let below = self.veil.as_ref().or(self.fields.as_ref());
                self.card.attach(&root, below);
                unsafe { dcomp.Commit()? };
            }
        }
        if rebake {
            let started = Instant::now();
            self.wall = Some(self.painter.wall(&s)?);
            tracing::debug!(
                "native scene: wall baked in {:.0} ms",
                started.elapsed().as_secs_f64() * 1000.0
            );
            self.sync_shader(&s, art_changed)?;
            self.build(art_changed && !moved)?;
            self.shader_frame()?;
        } else if froze {
            // Same pictures; restart or stop the motion where it is.
            self.build(false)?;
            self.shader_frame()?;
        }
        if moved || !self.on_screen {
            window::place(hwnd, p.x, p.y, p.width, p.height);
        }
        self.on_screen = true;
        Ok(())
    }

    fn clear_tree(&mut self) {
        let Some(win) = self.win.as_ref() else {
            return;
        };
        unsafe {
            let _ = win.root.RemoveAllVisuals();
            let _ = win.dcomp.Commit();
        }
        self.base.clear();
        self.arts.clear();
        self.fields = None;
        self.veil = None;
        self.clock_visual = None;
        self.card.clear();
    }

    fn clock_layer(&self, s: &SceneState) -> Option<IDCompositionVisual> {
        let flip = self
            .flip
            .as_ref()
            .map(|(old, since, _)| (old.as_str(), since.elapsed().as_secs_f32()));
        self.painter
            .clock(s, flip)
            .and_then(|layer| {
                layer
                    .map(|l| wall::visual(&self.dcomp(), &self.painter.gpu.ctx, &l, 0.0, true))
                    .transpose()
            })
            .unwrap_or_else(|err| {
                tracing::warn!("wallpaper clock: {err}");
                None
            })
    }

    /// Draws the next frame of turning Flip cards; returns when to come back.
    fn flip_tick(&mut self, now: Instant) -> Result<Option<Duration>> {
        let Some((_, since, last)) = &mut self.flip else {
            return Ok(None);
        };
        let done = now.duration_since(*since).as_secs_f32() >= FLIP_SECS;
        if !done && now.duration_since(*last) < shader::FRAME {
            return Ok(Some(shader::FRAME - now.duration_since(*last)));
        }
        *last = now;
        if done {
            self.flip = None;
        }
        if let Some(s) = self.state.clone() {
            let new = self.clock_layer(&s);
            let old = std::mem::replace(&mut self.clock_visual, new);
            self.replace_clock(old.as_ref())?;
        }
        Ok((!done).then_some(shader::FRAME))
    }

    fn replace_clock(&self, old: Option<&IDCompositionVisual>) -> Result<()> {
        if old.is_none() && self.clock_visual.is_none() {
            return Ok(());
        }
        let win = self.win();
        unsafe {
            if let Some(old) = old {
                win.root.RemoveVisual(old)?;
            }
            if let Some(clock) = &self.clock_visual {
                win.root
                    .AddVisual(clock, true, self.veil.as_ref().or(self.fields.as_ref()))?;
            }
            win.dcomp.Commit()
        }
    }

    /// (Re)builds the layer tree from the baked wall. `crossfade`: keep the
    /// old song's art and base on top, fading out, like the page's `{#key}`.
    fn build(&mut self, crossfade: bool) -> Result<()> {
        let dcomp = self.dcomp();
        let root = self.win().root.clone();
        let ctx = self.painter.gpu.ctx.clone();
        let s = self.state.clone().expect("state");
        let wall = self.wall.as_ref().expect("wall");
        let frozen = s.frozen;
        let t = self.clock.now();
        let now = Instant::now();
        unsafe {
            // Old art + base fade out (only on a song change).
            if crossfade {
                for g in &mut self.arts {
                    if g.leaving.is_none() {
                        g.leaving = Some(now);
                        wall::set_opacity(
                            &dcomp,
                            &g.container,
                            0.0,
                            Some((1.0, BLOB_FADE, false)),
                        )?;
                    }
                }
                for (v, leaving) in &mut self.base {
                    if leaving.is_none() {
                        *leaving = Some(now);
                        wall::set_opacity(&dcomp, v, 0.0, Some((1.0, WASH_FADE, true)))?;
                    }
                }
            } else {
                self.base.clear();
                self.arts.clear();
            }
            root.RemoveAllVisuals()?;
            // Base: under everything (a new one under the leaving one).
            let (w, h) = (s.place.width, s.place.height);
            let base = wall::solid(&dcomp, &ctx, wall.base, w, h)?;
            // New base at the back; a leaving one fades out above it.
            self.base.insert(0, (base, None));
            // This song's art, above the base and any leaving art.
            let container = dcomp.CreateVisual()?;
            // AddVisual with no reference puts a child at the BOTTOM, so
            // each one goes above the one before it (painter's order).
            let mut prev: Option<IDCompositionVisual> = None;
            for (i, l) in wall.art.iter().enumerate() {
                let v = wall::visual(&dcomp, &ctx, l, t, frozen)?;
                // The wash fades 1.2 s, the blobs 1.6 s (svelte `fade`).
                let secs = if i == 0 { WASH_FADE } else { BLOB_FADE };
                let from = crossfade.then_some((0.0, secs, false));
                wall::set_opacity(&dcomp, &v, l.motion.opacity, from)?;
                container.AddVisual(&v, true, prev.as_ref())?;
                prev = Some(v);
            }
            self.arts.push(ArtGen {
                container,
                pulse_scale: 1.0,
                leaving: None,
            });
            let shader_visual = self.shader.as_ref().map(|l| l.visual.clone());
            let fields = dcomp.CreateVisual()?;
            let mut prev: Option<IDCompositionVisual> = None;
            for l in &wall.fields {
                let v = wall::visual(&dcomp, &ctx, l, t, frozen)?;
                wall::set_opacity(&dcomp, &v, l.motion.opacity, None)?;
                fields.AddVisual(&v, true, prev.as_ref())?;
                prev = Some(v);
            }
            self.fields = Some(fields);
            self.veil = match &wall.veil {
                Some(l) => Some(wall::visual(&dcomp, &ctx, l, t, true)?),
                None => None,
            };
            // Back to front: bases, art (old, new), fields, veil.
            let order: Vec<IDCompositionVisual> = self
                .base
                .iter()
                .map(|(v, _)| v.clone())
                .chain(self.arts.iter().map(|g| g.container.clone()))
                .chain(shader_visual)
                .chain(self.fields.clone())
                .chain(self.veil.clone())
                .chain(self.card.visuals())
                .chain(self.clock_visual.clone())
                .collect();
            let mut below: Option<IDCompositionVisual> = None;
            for v in &order {
                root.AddVisual(v, true, below.as_ref())?;
                below = Some(v.clone());
            }
            dcomp.Commit()?;
        }
        Ok(())
    }

    /// The wallpaper moves now: shown, not frozen, motion allowed.
    fn moving(&self) -> bool {
        self.on_screen
            && self.state.as_ref().is_some_and(|s| !s.frozen)
            && !crate::gpu::reduce_motion()
            && !self.renderer.as_ref().is_some_and(|r| r.software)
    }

    /// Makes, updates or drops the shader layer for the baked wall.
    fn sync_shader(&mut self, s: &SceneState, animate: bool) -> Result<()> {
        let Some(spec) = self.wall.as_ref().and_then(|w| w.shader.clone()) else {
            self.shader = None;
            return Ok(());
        };
        if self.renderer.is_none() {
            self.renderer = Some(shader::Renderer::new(&self.painter.gpu.d3d)?);
        }
        let dcomp = self.dcomp();
        let r = self.renderer.as_mut().expect("renderer");
        match self.shader.as_mut() {
            Some(l) => l.respec(r, spec)?,
            None => self.shader = Some(shader::Layer::new(r, &dcomp, spec)?),
        }
        let l = self.shader.as_mut().expect("shader layer");
        l.set_art(
            r,
            &self.painter.gpu.ctx,
            &self.painter.wic,
            s.art.as_ref(),
            animate,
        )?;
        Ok(())
    }

    fn set_cover_pulse(&mut self, scale: f32) -> Result<()> {
        let Some(art) = self.arts.last_mut() else {
            return Ok(());
        };
        if art.pulse_scale != scale {
            let place = self.state.as_ref().expect("scene state").place;
            let matrix = wall::cover_pulse_matrix(scale, place.width, place.height);
            unsafe {
                art.container.SetTransform2(&matrix)?;
                self.dcomp().Commit()?;
            }
            self.arts.last_mut().expect("art generation").pulse_scale = scale;
        }
        Ok(())
    }

    fn reset_living_pulse(&mut self) -> Result<()> {
        if let Some(layer) = &mut self.shader {
            layer.clear_living_kick();
        }
        self.set_cover_pulse(1.0)
    }

    /// Draws one shader frame now (a still one when it doesn't move).
    fn shader_frame(&mut self) -> Result<()> {
        let t = self.clock.now();
        let calm = !crate::gpu::reduce_motion();
        let moving = self.moving();
        if let Some(l) = &self.shader
            && l.spec.look == shader::Look::Living
        {
            let scale = if moving {
                l.living_cover_scale(Instant::now())
            } else {
                1.0
            };
            self.set_cover_pulse(scale)?;
        }
        if let (Some(r), Some(l)) = (self.renderer.as_mut(), self.shader.as_mut()) {
            if moving && l.spec.look.is_art() {
                pointer(l, self.state.as_ref(), self.win.as_ref().map(|w| w.hwnd));
            }
            l.frame(r, &self.painter.gpu.ctx, t, calm, true)?;
        }
        Ok(())
    }

    /// Draws the shader's frame when it's due; returns when the next one is.
    fn shader_tick(&mut self, now: Instant) -> Option<Duration> {
        let moving = self.moving();
        if !moving && let Err(e) = self.reset_living_pulse() {
            tracing::warn!("wallpaper cover pulse reset: {e}");
        }
        let next = self.shader.as_ref()?.next_frame(moving, now)?;
        if now >= next {
            if let Err(e) = self.shader_frame() {
                tracing::warn!("wallpaper frame: {e}");
                if let Err(e) = self.reset_living_pulse() {
                    tracing::warn!("wallpaper cover pulse reset: {e}");
                }
                self.shader = None;
                return None;
            }
            return Some(shader::FRAME);
        }
        Some(next - now)
    }

    /// Drops faded-out generations; returns when to look again.
    fn sweep(&mut self, now: Instant) -> Result<Option<Duration>> {
        let done = |t: Option<Instant>, secs: f64| {
            t.is_some_and(|t| now.duration_since(t).as_secs_f64() >= secs)
        };
        let root = self.win().root.clone();
        let dcomp = self.dcomp();
        let mut changed = false;
        unsafe {
            self.arts.retain(|g| {
                let gone = done(g.leaving, BLOB_FADE);
                if gone {
                    let _ = root.RemoveVisual(&g.container);
                    changed = true;
                }
                !gone
            });
            self.base.retain(|(v, t)| {
                let gone = done(*t, WASH_FADE);
                if gone {
                    let _ = root.RemoveVisual(v);
                    changed = true;
                }
                !gone
            });
            changed |= self.card.sweep(&root, now);
            if changed {
                dcomp.Commit()?;
            }
        }
        let pending = self.arts.iter().any(|g| g.leaving.is_some())
            || self.base.iter().any(|(_, t)| t.is_some());
        // The card's exits are short; look again sooner for them.
        let wait = if self.card.pending() { 100 } else { 250 };
        Ok((pending || self.card.pending()).then_some(Duration::from_millis(wait)))
    }
}
