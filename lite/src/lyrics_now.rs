//! The current song's lyrics: from the cache, else LRCLIB, else NetEase and
//! KuGou. Same lookup order and cache format as Glowtune.
//!
//! ```text
//!  new song ─► cache hit? ──yes──► lines
//!                 └─no──► LRCLIB ─synced?─► lines (cached)
//!                            └─no──► NetEase / KuGou ─► lines or "none" (cached)
//! ```
//! Network trouble isn't cached: the next play of that song asks again.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use lyrics::{CacheEntry, CachedLyrics, LrclibClient, LyricsCache, MoreSources};
use native_ui::{LyricLine, LyricWord};

/// Furthest the timing can be moved either way.
const MAX_OFFSET_MS: i64 = 10_000;

/// What's known about the current song's lyrics.
#[derive(Debug, Clone)]
pub struct Shown {
    /// Cache key of the song, None when nothing plays.
    pub key: Option<String>,
    /// "loading", "synced", "plain", "instrumental" or "none".
    pub status: &'static str,
    pub lines: Arc<[LyricLine]>,
    /// Per-song timing (positive = earlier).
    pub offset_ms: i64,
}

impl Shown {
    fn empty(key: Option<String>, status: &'static str) -> Self {
        Self {
            key,
            status,
            lines: Arc::from(Vec::new()),
            offset_ms: 0,
        }
    }

    fn from_entry(key: String, entry: &CacheEntry) -> Self {
        let (status, parsed) = match &entry.lyrics {
            CachedLyrics::Synced(text) => {
                let l = lyrics::Lyrics::parse_lrc(text);
                (if l.synced { "synced" } else { "plain" }, l)
            }
            CachedLyrics::Plain(_) => {
                return Self {
                    offset_ms: entry.offset_ms,
                    ..Self::empty(Some(key), "plain")
                };
            }
            CachedLyrics::Instrumental => {
                return Self {
                    offset_ms: entry.offset_ms,
                    ..Self::empty(Some(key), "instrumental")
                };
            }
            CachedLyrics::NotFound { .. } => {
                return Self {
                    offset_ms: entry.offset_ms,
                    ..Self::empty(Some(key), "none")
                };
            }
        };
        let lines: Vec<LyricLine> = parsed
            .lines
            .into_iter()
            .map(|l| LyricLine {
                time_ms: l.time.as_secs_f64() * 1000.0,
                text: l.text,
                words: l
                    .words
                    .into_iter()
                    .map(|word| LyricWord {
                        time_ms: word.time.as_secs_f64() * 1000.0,
                        text: word.text,
                    })
                    .collect(),
            })
            .collect();
        Self {
            key: Some(key),
            status,
            lines: Arc::from(lines),
            offset_ms: entry.offset_ms,
        }
    }
}

pub struct LyricsNow {
    client: Option<LrclibClient>,
    more: Option<MoreSources>,
    /// The "More lyrics sources" setting.
    ask_more: AtomicBool,
    cache: Option<LyricsCache>,
    generation: AtomicU64,
    shown: Mutex<Shown>,
    /// Called whenever `shown` changes (wakes the show loop).
    changed: Box<dyn Fn() + Send + Sync>,
}

enum Elsewhere {
    Found(lyrics::Found),
    Missed,
    Failed,
}

impl LyricsNow {
    pub fn new(cache_dir: std::path::PathBuf, changed: Box<dyn Fn() + Send + Sync>) -> Self {
        Self {
            client: LrclibClient::new()
                .map_err(|e| tracing::error!("lyrics client: {e}"))
                .ok(),
            more: MoreSources::new()
                .map_err(|e| tracing::warn!("more lyrics sources: {e}"))
                .ok(),
            ask_more: AtomicBool::new(true),
            cache: LyricsCache::new(cache_dir)
                .map_err(|e| tracing::warn!("lyrics cache off: {e}"))
                .ok(),
            generation: AtomicU64::new(0),
            shown: Mutex::new(Shown::empty(None, "none")),
            changed,
        }
    }

    /// Takes the "More lyrics sources" setting, for the lookups from now on.
    pub fn ask_more(&self, on: bool) {
        self.ask_more.store(on, Ordering::Relaxed);
    }

    pub fn shown(&self) -> Shown {
        self.shown
            .lock()
            .map(|s| s.clone())
            .unwrap_or_else(|_| Shown::empty(None, "none"))
    }

    fn publish(&self, shown: Shown) {
        if let Ok(mut s) = self.shown.lock() {
            *s = shown;
        }
        (self.changed)();
    }

    /// Nothing plays any more.
    pub fn clear(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.publish(Shown::empty(None, "none"));
    }

    /// A song started (or its details were corrected): look up its lyrics.
    pub fn on_track(
        self: &Arc<Self>,
        title: &str,
        artist: &str,
        album: &str,
        duration: Option<Duration>,
    ) {
        let key = LyricsCache::key(title, artist, duration);
        if self.shown().key.as_deref() == Some(key.as_str()) {
            return;
        }
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(entry) = self.cache.as_ref().and_then(|c| c.get(&key)) {
            self.publish(Shown::from_entry(key, &entry));
            return;
        }
        self.publish(Shown::empty(Some(key.clone()), "loading"));

        // Ads (Spotify free) and blank titles have no lyrics to look up.
        let ad = title.trim().is_empty()
            || title.trim().eq_ignore_ascii_case("advertisement")
            || artist.trim().is_empty() && title.trim().eq_ignore_ascii_case("spotify");
        let Some(client) = self.client.clone().filter(|_| !ad) else {
            self.publish(Shown::empty(Some(key), "none"));
            return;
        };
        let this = self.clone();
        let (title, artist) = (title.to_owned(), artist.to_owned());
        let album = (!album.is_empty()).then(|| album.to_owned());
        tauri::async_runtime::spawn(async move {
            let not_found = || CachedLyrics::NotFound {
                checked_unix: unix_now(),
            };
            let (found, mut failed) = match client
                .find(&title, &artist, album.as_deref(), duration)
                .await
            {
                Ok(Some(r)) if r.instrumental => (CachedLyrics::Instrumental, false),
                Ok(Some(r)) => match (r.synced_lyrics, r.plain_lyrics) {
                    (Some(s), _) if !s.trim().is_empty() => (CachedLyrics::Synced(s), false),
                    (_, Some(p)) if !p.trim().is_empty() => (CachedLyrics::Plain(p), false),
                    _ => (not_found(), false),
                },
                Ok(None) => (not_found(), false),
                Err(e) => {
                    tracing::warn!("lyrics lookup failed for {title}: {e}");
                    (not_found(), true)
                }
            };
            let more = this
                .more
                .as_ref()
                .filter(|_| this.ask_more.load(Ordering::Relaxed));
            let mut entry = CacheEntry {
                lyrics: found,
                offset_ms: 0,
                // The "+" says the other catalogues were asked too.
                source: if more.is_some() { "lrclib+" } else { "lrclib" }.into(),
            };
            if let (CachedLyrics::Plain(_) | CachedLyrics::NotFound { .. }, Some(more)) =
                (&entry.lyrics, more)
            {
                match elsewhere(more, &title, &artist, duration).await {
                    Elsewhere::Found(f) => {
                        entry.lyrics = CachedLyrics::Synced(f.lrc);
                        entry.source = f.source.into();
                        failed = false;
                    }
                    Elsewhere::Missed => {}
                    Elsewhere::Failed => failed = true,
                }
            }
            let current = this.generation.load(Ordering::SeqCst) == generation;
            if failed && matches!(entry.lyrics, CachedLyrics::NotFound { .. }) {
                if current {
                    this.publish(Shown::empty(Some(key), "none"));
                }
                return;
            }
            if let Some(cache) = this.cache.as_ref()
                && let Err(e) = cache.put(&key, &entry)
            {
                tracing::warn!("lyrics cache: {e}");
            }
            if current {
                let shown = Shown::from_entry(key, &entry);
                tracing::info!(
                    "lyrics for {title}: {} ({} lines, {})",
                    shown.status,
                    shown.lines.len(),
                    entry.source
                );
                this.publish(shown);
            }
        });
    }

    /// Sets this song's timing (positive = earlier) and remembers it.
    pub fn set_offset(&self, offset_ms: i64) -> i64 {
        let offset = offset_ms.clamp(-MAX_OFFSET_MS, MAX_OFFSET_MS);
        let key = {
            let Ok(mut s) = self.shown.lock() else {
                return 0;
            };
            s.offset_ms = offset;
            s.key.clone()
        };
        if let (Some(key), Some(cache)) = (key, self.cache.as_ref())
            && let Err(e) = cache.set_offset(&key, offset)
        {
            tracing::warn!("lyrics timing not saved: {e}");
        }
        (self.changed)();
        offset
    }

    /// Moves this song's timing by `delta_ms`.
    pub fn nudge(&self, delta_ms: i64) -> i64 {
        let now = self.shown().offset_ms;
        self.set_offset(now + delta_ms)
    }
}

async fn elsewhere(
    more: &MoreSources,
    title: &str,
    artist: &str,
    duration: Option<Duration>,
) -> Elsewhere {
    let query = lyrics::clean_query(title, artist);
    let (netease, kugou) =
        tokio::join!(more.netease(&query, duration), more.kugou(&query, duration));
    let mut failed = false;
    for (name, answer) in [("netease", netease), ("kugou", kugou)] {
        match answer {
            Ok(Some(found)) => return Elsewhere::Found(found),
            Ok(None) => {}
            Err(e) => {
                tracing::warn!("lyrics: {name} for {title}: {e}");
                failed = true;
            }
        }
    }
    if failed {
        Elsewhere::Failed
    } else {
        Elsewhere::Missed
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_enhanced_lyrics_keep_word_timing() {
        let entry = CacheEntry {
            lyrics: CachedLyrics::Synced(
                "[00:02]<00:02.00>Hello <00:02.50>world\n[00:04]Plain line".into(),
            ),
            offset_ms: 500,
            source: String::new(),
        };
        let shown = Shown::from_entry("test".into(), &entry);
        assert_eq!(shown.offset_ms, 500);
        assert_eq!(shown.lines[0].time_ms, 2000.0);
        assert_eq!(shown.lines[0].words[1].time_ms, 2500.0);
        assert_eq!(shown.lines[0].words[1].text, "world");
        assert!(shown.lines[1].words.is_empty());
    }
}
