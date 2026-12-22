//! When the cover card changes, following Glowtune's rules: a new song
//! reaches us in pieces (the title, then the cover), so a change waits a beat
//! for the rest, and the card stays through the short gap between songs.
//! Times are milliseconds from any fixed start.

use std::sync::Arc;

/// Time for the rest of a song change to arrive.
pub const SETTLE_MS: u64 = 260;
/// A new title still showing the old cover (or none) waits this long for it.
const COVER_WAIT_MS: u64 = 1600;
/// A title this soon after its cover already changed is only rewritten.
const TITLE_FOLLOWS_MS: u64 = 3000;
/// "Nothing playing" for less than this keeps the card.
const GAP_MS: u64 = 4000;

#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub title: String,
    pub artist: String,
    pub art: Option<Arc<[u8]>>,
    /// Goes up by one for each change that should be animated.
    pub seq: u32,
}

/// What the player reports: the song and its cover.
#[derive(Debug, Clone, Copy)]
pub struct Playing<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub art: Option<&'a Arc<[u8]>>,
}

/// A change we are waiting on, and since when.
struct Pending {
    title: String,
    artist: String,
    art: Option<Arc<[u8]>>,
    since: u64,
}

#[derive(Default)]
pub struct CardState {
    shown: Option<Card>,
    pending: Option<Pending>,
    /// When a new cover last came in for an unchanged song.
    cover_alone: Option<u64>,
    gone_since: Option<u64>,
}

fn same_art(a: Option<&Arc<[u8]>>, b: Option<&Arc<[u8]>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
        (None, None) => true,
        _ => false,
    }
}

impl CardState {
    /// The card to show at `now`. A change settles for at least `settle_ms`.
    /// With `animate` off when it lands (paused, covered) it keeps `seq`.
    pub fn update(
        &mut self,
        now: u64,
        playing: Option<Playing>,
        animate: bool,
        settle_ms: u64,
    ) -> Option<&Card> {
        let Some(p) = playing else {
            self.pending = None;
            let since = *self.gone_since.get_or_insert(now);
            if now.saturating_sub(since) >= GAP_MS {
                self.shown = None;
            }
            return self.shown.as_ref();
        };
        self.gone_since = None;
        let Some(shown) = &mut self.shown else {
            self.shown = Some(Card {
                title: p.title.into(),
                artist: p.artist.into(),
                art: p.art.cloned(),
                seq: 0,
            });
            return self.shown.as_ref();
        };
        let same_song = shown.title == p.title && shown.artist == p.artist;
        let same_cover = same_art(shown.art.as_ref(), p.art);
        if same_song && same_cover {
            self.pending = None;
            return self.shown.as_ref();
        }
        if same_cover
            && self
                .cover_alone
                .is_some_and(|at| now.saturating_sub(at) < TITLE_FOLLOWS_MS)
        {
            shown.title = p.title.into();
            shown.artist = p.artist.into();
            self.cover_alone = None;
            self.pending = None;
            return self.shown.as_ref();
        }
        let since = match &self.pending {
            Some(w)
                if w.title == p.title
                    && w.artist == p.artist
                    && same_art(w.art.as_ref(), p.art) =>
            {
                w.since
            }
            _ => {
                self.pending = Some(Pending {
                    title: p.title.into(),
                    artist: p.artist.into(),
                    art: p.art.cloned(),
                    since: now,
                });
                now
            }
        };
        // The same album keeps its cover, so this wait also ends.
        let waiting_for_cover = !same_song && (same_cover || p.art.is_none());
        let wait = if waiting_for_cover {
            COVER_WAIT_MS
        } else {
            SETTLE_MS
        };
        // Players can report "not playing" for a moment during a skip, so
        // the wait doesn't depend on `animate`.
        if now.saturating_sub(since) < wait.max(settle_ms) {
            return self.shown.as_ref();
        }
        self.cover_alone = (same_song && !same_cover).then_some(now);
        shown.title = p.title.into();
        shown.artist = p.artist.into();
        shown.art = p.art.cloned();
        if animate {
            shown.seq = shown.seq.wrapping_add(1);
        }
        self.pending = None;
        self.shown.as_ref()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn art(n: u8) -> Arc<[u8]> {
        Arc::from([n, n])
    }

    fn step(
        s: &mut CardState,
        now: u64,
        title: &str,
        cover: Option<&Arc<[u8]>>,
    ) -> (String, Option<u8>, u32) {
        let playing = Playing {
            title,
            artist: "a",
            art: cover,
        };
        let c = s.update(now, Some(playing), true, 0).expect("a card");
        (c.title.clone(), c.art.as_ref().map(|a| a[0]), c.seq)
    }

    #[test]
    fn title_before_cover_swaps_once() {
        let (one, two) = (art(1), art(2));
        let mut s = CardState::default();
        assert_eq!(step(&mut s, 0, "x", Some(&one)), ("x".into(), Some(1), 0));
        assert_eq!(step(&mut s, 100, "y", Some(&one)), ("x".into(), Some(1), 0));
        assert_eq!(step(&mut s, 900, "y", Some(&two)), ("x".into(), Some(1), 0));
        assert_eq!(
            step(&mut s, 1200, "y", Some(&two)),
            ("y".into(), Some(2), 1)
        );
    }

    #[test]
    fn cover_before_title_only_rewrites_the_title() {
        let (one, two) = (art(1), art(2));
        let mut s = CardState::default();
        step(&mut s, 0, "x", Some(&one));
        step(&mut s, 100, "x", Some(&two));
        assert_eq!(step(&mut s, 400, "x", Some(&two)), ("x".into(), Some(2), 1));
        assert_eq!(step(&mut s, 900, "y", Some(&two)), ("y".into(), Some(2), 1));
    }

    #[test]
    fn same_album_and_missing_cover_wait_then_swap() {
        let one = art(1);
        let mut s = CardState::default();
        step(&mut s, 0, "x", Some(&one));
        assert_eq!(step(&mut s, 10, "y", Some(&one)).2, 0);
        assert_eq!(
            step(&mut s, 1700, "y", Some(&one)),
            ("y".into(), Some(1), 1)
        );
        assert_eq!(step(&mut s, 1800, "z", None).2, 1);
        assert_eq!(step(&mut s, 3500, "z", None), ("z".into(), None, 2));
    }

    #[test]
    fn two_quick_skips_swap_to_the_last() {
        let (one, two, three) = (art(1), art(2), art(3));
        let mut s = CardState::default();
        step(&mut s, 0, "x", Some(&one));
        step(&mut s, 10, "y", Some(&two));
        step(&mut s, 150, "z", Some(&three));
        assert_eq!(step(&mut s, 300, "z", Some(&three)).2, 0);
        assert_eq!(
            step(&mut s, 420, "z", Some(&three)),
            ("z".into(), Some(3), 1)
        );
    }

    #[test]
    fn stays_through_a_gap_and_changes_quietly_when_not_animating() {
        let (one, two) = (art(1), art(2));
        let mut s = CardState::default();
        step(&mut s, 0, "x", Some(&one));
        assert!(s.update(100, None, true, 0).is_some());
        assert!(s.update(3000, None, true, 0).is_some());
        assert!(s.update(4200, None, true, 0).is_none());
        step(&mut s, 5000, "x", Some(&one));
        let playing = Playing {
            title: "y",
            artist: "a",
            art: Some(&two),
        };
        let c = s.update(5001, Some(playing), false, 0).unwrap();
        assert_eq!(c.title, "x");
        let c = s.update(5400, Some(playing), false, 0).unwrap();
        assert_eq!((c.title.as_str(), c.seq), ("y", 0));
    }

    #[test]
    fn a_blip_of_not_playing_still_swaps() {
        let (one, two) = (art(1), art(2));
        let mut s = CardState::default();
        step(&mut s, 0, "x", Some(&one));
        let playing = Playing {
            title: "y",
            artist: "a",
            art: Some(&two),
        };
        assert_eq!(s.update(10, Some(playing), false, 0).unwrap().seq, 0);
        assert_eq!(s.update(500, Some(playing), true, 0).unwrap().seq, 1);
    }

    #[test]
    fn a_longer_settle_holds_the_change() {
        let (one, two) = (art(1), art(2));
        let mut s = CardState::default();
        step(&mut s, 0, "x", Some(&one));
        let playing = Playing {
            title: "y",
            artist: "a",
            art: Some(&two),
        };
        assert_eq!(s.update(10, Some(playing), true, 900).unwrap().title, "x");
        assert_eq!(s.update(600, Some(playing), true, 900).unwrap().title, "x");
        assert_eq!(s.update(910, Some(playing), true, 900).unwrap().title, "y");
    }
}
