//! The support card: on each start of Lite, a small corner card asking for a
//! coffee or a star, until "Don't show this again". As in the full Glowtune,
//! it never shows on a new install's first start or over a full-screen game.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::{Lite, bridge, corner};

/// Let the glow and lyrics come up first.
const AFTER: Duration = Duration::from_secs(8);
const RETRY: Duration = Duration::from_secs(5);

/// At start: the card, once the screen is free.
pub(crate) fn on_start(lite: Arc<Lite>, address: bridge::Address, had_settings: bool) {
    if !had_settings || lite.settings().support_off {
        return;
    }
    let shown = std::thread::Builder::new()
        .name("lite-support".into())
        .spawn(move || {
            std::thread::sleep(AFTER);
            while busy(&lite) {
                std::thread::sleep(RETRY);
            }
            if lite.settings().support_off {
                return;
            }
            if let Err(e) = corner::open(&corner::SUPPORT, &address) {
                tracing::warn!("support card: {e}");
            }
        });
    if let Err(e) = shown {
        tracing::warn!("support card: {e}");
    }
}

/// No card now: a full-screen game or video is up, or Lite is resting.
pub(crate) fn busy(lite: &Lite) -> bool {
    overlay::fullscreen_screen().is_some()
        || lite.paused()
        || lite.stepping_back.load(Ordering::Relaxed)
}
