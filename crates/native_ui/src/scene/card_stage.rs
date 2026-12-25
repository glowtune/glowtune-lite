//! The album art card on screen: its visuals, the spin while music plays, and
//! how one card leaves and the next arrives. Everything that moves is a
//! compositor animation, so no frames are drawn here.

use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::Win32::Graphics::DirectComposition::*;
use windows::core::Result;

use super::Painter;
use super::card::{Baked, Role};
use super::live::Clock;
use super::wall;
use crate::{ArtLook, SceneState};

/// One card in the tree.
struct Shown {
    container: IDCompositionVisual,
    /// The CD, wrapped so it can slide without disturbing its spin.
    disc: Option<IDCompositionVisual>,
    /// The blank paper over a developing photo.
    veil: Option<IDCompositionVisual>,
    /// The stack's top page, wrapped so it can flip.
    top: Option<IDCompositionVisual>,
}

#[derive(Default)]
pub(super) struct CardStage {
    baked: Option<Baked>,
    shown: Option<Shown>,
    leaving: Vec<(IDCompositionVisual, Instant)>,
    /// How long the record has turned: it stops with the music.
    spin: Clock,
    /// The covers before this one, newest first (for the stack).
    past: Vec<Arc<[u8]>>,
}

/// From `from` to `to`, starting after `delay` seconds and taking `secs`,
/// with CSS `ease`.
fn ramp(
    dcomp: &IDCompositionDevice,
    from: f32,
    to: f32,
    delay: f64,
    secs: f64,
) -> Result<IDCompositionAnimation> {
    unsafe {
        let a = dcomp.CreateAnimation()?;
        if delay > 0.0 {
            a.AddCubic(0.0, from, 0.0, 0.0, 0.0)?;
        }
        const PIECES: usize = 8;
        for i in 0..PIECES {
            let (t0, t1) = (i as f32 / PIECES as f32, (i + 1) as f32 / PIECES as f32);
            let v0 = from + (to - from) * crate::motion::EASE.at(t0);
            let v1 = from + (to - from) * crate::motion::EASE.at(t1);
            let slope = (v1 - v0) / ((t1 - t0) * secs as f32);
            a.AddCubic(delay + f64::from(t0) * secs, v0, slope, 0.0, 0.0)?;
        }
        a.End(delay + secs, to)?;
        Ok(a)
    }
}

fn fade(
    dcomp: &IDCompositionDevice,
    v: &IDCompositionVisual,
    (from, to): (f32, f32),
    delay: f64,
    secs: f64,
) -> Result<()> {
    unsafe {
        let group = dcomp.CreateEffectGroup()?;
        group.SetOpacity(&ramp(dcomp, from, to, delay, secs)?)?;
        v.SetEffect(&group)
    }
}

/// How the old card goes and the new one comes, like the page. Returns how
/// long the old one stays.
fn swap(
    dcomp: &IDCompositionDevice,
    look: ArtLook,
    u: f32,
    hinge: f32,
    old: &Shown,
    new: &Shown,
) -> Result<f64> {
    let slide_x = |v: &IDCompositionVisual, from: f32, to: f32, delay: f64, secs: f64| unsafe {
        v.SetOffsetX(&ramp(dcomp, from, to, delay, secs)?)
    };
    let slide_y = |v: &IDCompositionVisual, from: f32, to: f32, delay: f64, secs: f64| unsafe {
        v.SetOffsetY(&ramp(dcomp, from, to, delay, secs)?)
    };
    let (gone, come) = ((1.0, 0.0), (0.0, 1.0));
    Ok(match look {
        // The old tape slides out, the next one slides in.
        ArtLook::Cassette => {
            slide_x(&old.container, 0.0, -62.0 * u, 0.0, 0.76)?;
            fade(dcomp, &old.container, gone, 0.0, 0.76)?;
            slide_x(&new.container, 62.0 * u, 0.0, 0.14, 0.82)?;
            fade(dcomp, &new.container, come, 0.14, 0.4)?;
            0.76
        }
        // The disc goes back, the case leaves, the next case brings its disc.
        ArtLook::Cd => {
            if let Some(disc) = &old.disc {
                slide_x(disc, 0.0, -12.0 * u, 0.0, 0.48)?;
            }
            slide_x(&old.container, 0.0, -40.0 * u, 0.48, 0.56)?;
            fade(dcomp, &old.container, gone, 0.48, 0.56)?;
            slide_x(&new.container, 40.0 * u, 0.0, 0.56, 0.6)?;
            fade(dcomp, &new.container, come, 0.56, 0.3)?;
            if let Some(disc) = &new.disc {
                slide_x(disc, -12.0 * u, 0.0, 1.16, 0.52)?;
            }
            1.04
        }
        // A new photo drops in blank and develops.
        ArtLook::Polaroid => {
            slide_y(&old.container, 0.0, 1.2 * u, 0.0, 0.52)?;
            fade(dcomp, &old.container, gone, 0.0, 0.52)?;
            slide_y(&new.container, -1.4 * u, 0.0, 0.0, 0.42)?;
            fade(dcomp, &new.container, come, 0.0, 0.42)?;
            if let Some(veil) = &new.veil {
                fade(dcomp, veil, gone, 0.42, 3.4)?;
            }
            0.52
        }
        // The top page flips up and away; the next is already under it.
        ArtLook::Stack => {
            if let Some(top) = &old.top {
                unsafe {
                    old.container.RemoveAllVisuals()?;
                    old.container
                        .AddVisual(top, true, None::<&IDCompositionVisual>)?;
                    let flip = dcomp.CreateScaleTransform()?;
                    flip.SetCenterY2(hinge)?;
                    flip.SetScaleY(&ramp(dcomp, 1.0, 0.0, 0.0, 0.95)?)?;
                    top.SetTransform(&flip)?;
                }
            }
            fade(dcomp, &old.container, gone, 0.3, 0.65)?;
            0.95
        }
        ArtLook::Tilt | ArtLook::Print | ArtLook::Vinyl | ArtLook::Glow => {
            fade(dcomp, &old.container, gone, 0.0, 0.9)?;
            fade(dcomp, &new.container, come, 0.0, 0.9)?;
            0.9
        }
    })
}

impl CardStage {
    /// Brings the card in line with `s`. `fresh`: nothing was on screen (or
    /// it moved), so nothing animates. The new card is not yet in the tree.
    pub fn update(
        &mut self,
        painter: &Painter,
        dcomp: &IDCompositionDevice,
        root: &IDCompositionVisual,
        old: Option<&SceneState>,
        s: &SceneState,
        fresh: bool,
    ) -> Result<()> {
        let reduce = crate::gpu::reduce_motion();
        let playing = s.card.as_ref().is_some_and(|c| c.playing);
        self.spin.run(playing && !s.frozen && !reduce);

        let before = old.and_then(|o| o.card.as_ref());
        let animate = !fresh && !s.frozen && !reduce;
        let pictures = fresh
            || self.baked.is_none()
            || old.is_none_or(|o| o.palette != s.palette)
            || match (before, s.card.as_ref()) {
                (Some(a), Some(b)) => {
                    a.look != b.look
                        || a.place != b.place
                        || a.at != b.at
                        || a.size != b.size
                        || a.seq != b.seq
                        || a.title != b.title
                        || a.artist != b.artist
                        || a.art != b.art
                }
                _ => true,
            };
        let new_song = before
            .zip(s.card.as_ref())
            .is_some_and(|(a, b)| a.look == b.look && a.place == b.place && a.seq != b.seq);
        // Another look or place (by hand or Shuffle) cross-fades.
        let restyled = before
            .zip(s.card.as_ref())
            .is_some_and(|(a, b)| a.look != b.look || a.place != b.place);
        if let Some((a, b)) = before.zip(s.card.as_ref())
            && (a.seq != b.seq || (a.title != b.title && a.art != b.art))
            && let Some(cover) = &a.art
        {
            self.past.insert(0, cover.clone());
            self.past.truncate(3);
        }
        if pictures {
            self.baked = match painter.card(s, &self.past) {
                Ok(baked) => baked,
                Err(err) => {
                    tracing::warn!("wallpaper art card: {err}");
                    None
                }
            };
        }

        let previous = self.shown.take();
        let developing = animate && new_song && previous.is_some();
        self.shown = match &self.baked {
            Some(baked) => {
                // Covered or paused: one still picture.
                let still = reduce || !playing || s.frozen;
                Some(self.make(painter, dcomp, baked, still, developing)?)
            }
            None => None,
        };
        let Some(previous) = previous else {
            // The first card fades in.
            if animate && let Some(new) = &self.shown {
                fade(dcomp, &new.container, (0.0, 1.0), 0.0, 0.6)?;
            }
            return Ok(());
        };
        let stays = match (&self.shown, &self.baked) {
            (Some(new), Some(baked)) if developing => Some(swap(
                dcomp,
                baked.look,
                baked.u,
                baked.hinge,
                &previous,
                new,
            )?),
            (Some(new), _) if animate && restyled => {
                fade(dcomp, &previous.container, (1.0, 0.0), 0.0, 0.9)?;
                fade(dcomp, &new.container, (0.0, 1.0), 0.0, 0.9)?;
                Some(0.9)
            }
            // The music ended.
            (None, _) if animate => {
                fade(dcomp, &previous.container, (1.0, 0.0), 0.0, 0.9)?;
                Some(0.9)
            }
            _ => None,
        };
        match stays {
            Some(secs) => self.leaving.push((
                previous.container,
                Instant::now() + Duration::from_secs_f64(secs),
            )),
            None => unsafe {
                // It may already be out of the tree.
                let _ = root.RemoveVisual(&previous.container);
            },
        }
        Ok(())
    }

    fn make(
        &self,
        painter: &Painter,
        dcomp: &IDCompositionDevice,
        baked: &Baked,
        still: bool,
        developing: bool,
    ) -> Result<Shown> {
        unsafe {
            let mut shown = Shown {
                container: dcomp.CreateVisual()?,
                disc: None,
                veil: None,
                top: None,
            };
            let mut below: Option<IDCompositionVisual> = None;
            for piece in &baked.pieces {
                if piece.role == Role::Veil && !developing {
                    continue;
                }
                let l = &piece.layer;
                let mut v = wall::visual(dcomp, &painter.gpu.ctx, l, self.spin.now(), still)?;
                if l.motion.opacity < 1.0 {
                    wall::set_opacity(dcomp, &v, l.motion.opacity, None)?;
                }
                if matches!(piece.role, Role::Disc | Role::Top) {
                    let wrapper = dcomp.CreateVisual()?;
                    wrapper.AddVisual(&v, true, None::<&IDCompositionVisual>)?;
                    v = wrapper;
                }
                match piece.role {
                    Role::Disc => shown.disc = Some(v.clone()),
                    Role::Top => shown.top = Some(v.clone()),
                    Role::Veil => shown.veil = Some(v.clone()),
                    Role::Still => {}
                }
                shown.container.AddVisual(&v, true, below.as_ref())?;
                below = Some(v);
            }
            Ok(shown)
        }
    }

    /// Back to front: the card, then any on its way out.
    pub fn visuals(&self) -> impl Iterator<Item = IDCompositionVisual> + '_ {
        self.shown
            .iter()
            .map(|s| s.container.clone())
            .chain(self.leaving.iter().map(|(v, _)| v.clone()))
    }

    /// Puts a new card into a tree that already holds the rest: just above
    /// `below`, so under any card still on its way out.
    pub fn attach(&self, root: &IDCompositionVisual, below: Option<&IDCompositionVisual>) {
        if let Some(shown) = &self.shown {
            unsafe {
                // Already there when only something else changed.
                let _ = root.RemoveVisual(&shown.container);
                if let Err(err) = root.AddVisual(&shown.container, true, below) {
                    tracing::warn!("wallpaper art card: {err}");
                }
            }
        }
    }

    /// Drops cards that have left. True when the tree changed.
    pub fn sweep(&mut self, root: &IDCompositionVisual, now: Instant) -> bool {
        let before = self.leaving.len();
        self.leaving.retain(|(v, until)| {
            let stays = now < *until;
            if !stays {
                unsafe {
                    let _ = root.RemoveVisual(v);
                }
            }
            stays
        });
        self.leaving.len() != before
    }

    /// Something is still on its way out.
    pub fn pending(&self) -> bool {
        !self.leaving.is_empty()
    }

    /// The tree was emptied; the pictures go too.
    pub fn clear(&mut self) {
        self.baked = None;
        self.shown = None;
        self.leaving.clear();
        self.spin.run(false);
    }
}
