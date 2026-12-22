//! The native pop-up: one thread with its own Win32 window, made on demand.
//!
//! ```text
//!  show() ─► channel + wake ─► toast thread
//!                               ├─ new / leaving / other icon → pop in again (260 ms)
//!                               ├─ same icon (holding volume) → update in place, bar eases 120 ms
//!                               ├─ 1450 ms after the last show → fade out (300 ms)
//!                               ├─ 1800 ms → window hidden, no frames, thread asleep
//!                               └─ idle IDLE_RELEASE → GPU + window released, thread ends
//! ```

mod draw;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Threading::{GetCurrentThreadId, INFINITE};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};

pub(crate) use draw::render_rgba;
use draw::{BAR_MS, Content, Frame, Painter};

use crate::gpu::{self, Surface, reduce_motion};
use crate::motion::{EASE, lerp};
use crate::{Placement, ToastSpec};

const LEAVE_AFTER: Duration = Duration::from_millis(1450);
const HIDE_AFTER: Duration = Duration::from_millis(1800);
/// How long the thread keeps its GPU device after the pop-up hid.
const IDLE_RELEASE: Duration = Duration::from_secs(30);
const WM_WAKE: u32 = WM_APP + 1;

struct Link {
    tx: Sender<Job>,
    thread_id: u32,
}

/// A toast to show, and when it was asked for (for the latency log).
type Job = (ToastSpec, Placement, Instant);

static LINK: Mutex<Option<Link>> = Mutex::new(None);
/// Set when the native path failed to start: the app falls back to its web pop-up.
static BROKEN: AtomicBool = AtomicBool::new(false);

pub(crate) fn show(spec: ToastSpec, place: Placement) -> bool {
    if BROKEN.load(Ordering::Relaxed) {
        return false;
    }
    let Ok(mut link) = LINK.lock() else {
        return false;
    };
    if let Some(l) = link.as_ref()
        && l.tx.send((spec.clone(), place, Instant::now())).is_ok()
    {
        unsafe {
            let _ = PostThreadMessageW(l.thread_id, WM_WAKE, WPARAM(0), LPARAM(0));
        }
        return true;
    }
    let (tx, rx) = channel();
    let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
    let spawned = std::thread::Builder::new()
        .name("glowtune-native-toast".into())
        .spawn(move || {
            // Make the message queue exist before anyone posts to it.
            let mut msg = MSG::default();
            unsafe {
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            }
            let me = unsafe { GetCurrentThreadId() };
            let _ = ready_tx.send(me);
            if let Err(e) = run(rx) {
                tracing::warn!("native toast failed, using the web pop-up: {e}");
                BROKEN.store(true, Ordering::Relaxed);
            }
            // Only forget the link if it's still ours (a newer thread may own it).
            if let Ok(mut l) = LINK.lock()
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
    if tx.send((spec, place, Instant::now())).is_err() {
        return false;
    }
    *link = Some(Link { tx, thread_id });
    true
}

/// What's on screen right now.
struct Live {
    content: Content,
    place: Placement,
    popped: Instant,
    last_show: Instant,
    bar_from: f32,
    bar_to: f32,
    bar_since: Instant,
}

impl Live {
    fn bar(&self, now: Instant) -> f32 {
        let t = now.duration_since(self.bar_since).as_secs_f32() * 1000.0 / BAR_MS;
        lerp(self.bar_from, self.bar_to, EASE.at(t))
    }

    fn leave_ms(&self, now: Instant) -> Option<f32> {
        let since = now.duration_since(self.last_show);
        (since >= LEAVE_AFTER).then(|| (since - LEAVE_AFTER).as_secs_f32() * 1000.0)
    }

    fn frame(&self, now: Instant, reduce_motion: bool) -> Frame {
        let bar = self.bar(now);
        match self.leave_ms(now) {
            Some(ms) => Frame::leave(if reduce_motion { 1e6 } else { ms }, bar),
            None => {
                let ms = now.duration_since(self.popped).as_secs_f32() * 1000.0;
                Frame::pop(if reduce_motion { 1e6 } else { ms }, bar)
            }
        }
    }

    /// Still moving: pop-in, bar easing or fade-out in progress.
    fn moving(&self, now: Instant) -> bool {
        let pop_ms = now.duration_since(self.popped).as_secs_f32() * 1000.0;
        let bar_ms = now.duration_since(self.bar_since).as_secs_f32() * 1000.0;
        !Frame::pop_done(pop_ms)
            || bar_ms < BAR_MS
            || self.leave_ms(now).is_some_and(|ms| !Frame::leave_done(ms))
    }
}

fn target_level(spec: &ToastSpec) -> f32 {
    // The page sets `width: {Math.round(level * 100)}%`.
    spec.level
        .map(|l| (l * 100.0).round() / 100.0)
        .unwrap_or(0.0)
}

fn run(rx: Receiver<Job>) -> Result<()> {
    let started = Instant::now();
    let mut painter = Painter::new()?;
    let surface = gpu::make_window(&painter.d3d, w!("GlowtuneNativeToast"))?;
    tracing::debug!(
        "toast thread ready in {:.1} ms (GPU device + window)",
        started.elapsed().as_secs_f64() * 1000.0
    );
    let mut surface = Some(surface);
    let mut live: Option<Live> = None;
    let mut hidden_since: Option<Instant> = None;
    let reduce = reduce_motion();
    // A show that arrived while we were about to shut down.
    let mut carry: Option<Job> = None;

    loop {
        // Window messages (broadcasts must never wait on us).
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

        // New toasts.
        loop {
            let next = match carry.take() {
                Some(job) => Ok(job),
                None => rx.try_recv(),
            };
            match next {
                Ok((spec, place, asked)) => {
                    let now = Instant::now();
                    let leaving = live.as_ref().is_some_and(|l| l.leave_ms(now).is_some());
                    let same = live.as_ref().is_some_and(|l| {
                        !leaving && l.content.spec.icon == spec.icon && l.place == place
                    });
                    let content = painter.prepare(&spec, place.scale)?;
                    let to = target_level(&spec);
                    live = Some(match live.take() {
                        Some(old) if same => Live {
                            content,
                            place,
                            popped: old.popped,
                            last_show: now,
                            bar_from: old.bar(now),
                            bar_to: to,
                            bar_since: now,
                        },
                        _ => Live {
                            content,
                            place,
                            popped: now,
                            last_show: now,
                            bar_from: to,
                            bar_to: to,
                            // Already settled: no bar easing on a fresh pop.
                            bar_since: now.checked_sub(Duration::from_secs(1)).unwrap_or(now),
                        },
                    });
                    hidden_since = None;
                    let s = surface.as_mut().expect("surface");
                    place_window(s, place)?;
                    if let Some(l) = &live {
                        paint(&painter, s, l, now, reduce)?;
                    }
                    gpu::show_topmost(s.hwnd);
                    tracing::debug!(
                        "toast on screen {:.1} ms after show",
                        asked.elapsed().as_secs_f64() * 1000.0
                    );
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Ok(()),
            }
        }

        let now = Instant::now();
        let timeout = if let Some(l) = &live {
            if now.duration_since(l.last_show) >= HIDE_AFTER {
                let s = surface.as_mut().expect("surface");
                unsafe {
                    let _ = ShowWindow(s.hwnd, SW_HIDE);
                }
                // Keep the device; drop the pictures.
                s.clear();
                live = None;
                hidden_since = Some(now);
                Some(IDLE_RELEASE)
            } else if l.moving(now) {
                let s = surface.as_mut().expect("surface");
                paint(&painter, s, l, now, reduce)?;
                continue;
            } else {
                // Nothing moves until the fade-out (or the hide).
                let next = if l.leave_ms(now).is_none() {
                    LEAVE_AFTER
                } else {
                    HIDE_AFTER
                };
                Some((l.last_show + next).saturating_duration_since(now))
            }
        } else {
            match hidden_since {
                Some(t) if now.duration_since(t) >= IDLE_RELEASE => {
                    // Release everything; a new show starts a fresh thread.
                    let Ok(mut link) = LINK.lock() else {
                        return Ok(());
                    };
                    match rx.try_recv() {
                        Ok(job) => {
                            // A show raced us: keep going.
                            drop(link);
                            carry = Some(job);
                            continue;
                        }
                        Err(_) => {
                            *link = None;
                            drop(surface.take());
                            tracing::debug!("toast idle: window and GPU device released");
                            return Ok(());
                        }
                    }
                }
                Some(t) => Some(IDLE_RELEASE - now.duration_since(t)),
                None => Some(IDLE_RELEASE),
            }
        };
        let ms = timeout
            .map(|d| d.as_millis().min(u32::MAX as u128) as u32)
            .unwrap_or(INFINITE);
        unsafe {
            MsgWaitForMultipleObjects(None, false, ms.max(1), QS_ALLINPUT);
        }
    }
}

fn paint(p: &Painter, s: &mut Surface, l: &Live, now: Instant, reduce: bool) -> Result<()> {
    let scale = l.place.scale;
    let (w, h) = draw::device_size(scale);
    let sc = s.swapchain_for(&p.d3d, w, h, scale)?;
    let target = gpu::back_buffer(&p.ctx, &sc, scale)?;
    unsafe {
        p.ctx.SetTarget(&target);
        // SetTarget keeps the old DPI: draw in DIPs at this monitor's scale.
        p.ctx.SetDpi(96.0 * scale, 96.0 * scale);
        p.ctx.BeginDraw();
        p.ctx.Clear(Some(&D2D1_COLOR_F::default()));
        p.draw(&l.content, l.frame(now, reduce))?;
        p.ctx.EndDraw(None, None)?;
        p.ctx.SetTarget(None);
        sc.Present(1, DXGI_PRESENT(0)).ok()?;
    }
    Ok(())
}

fn place_window(s: &mut Surface, place: Placement) -> Result<()> {
    let (w, h) = draw::device_size(place.scale);
    unsafe {
        SetWindowPos(
            s.hwnd,
            Some(HWND_TOPMOST),
            place.x,
            place.y,
            w as i32,
            h as i32,
            SWP_NOACTIVATE,
        )
    }
}
