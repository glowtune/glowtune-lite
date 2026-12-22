//! More places to find synced lyrics when LRCLIB has none: NetEase Cloud
//! Music and KuGou, two big catalogues with many synced lyrics for Western,
//! Indian and Asian songs. No account or key needed.
//!
//! ```text
//!  song ─► search (title + artist) ─► candidates ─► pick: same title, length within 3 s
//!                                                    └─► download LRC ─► drop credit lines
//! ```
//! These are the services' own public endpoints, not official APIs: any
//! failure is just "not found here". A wrong match would be saved for good,
//! so matching is strict: the title must match and, when the song's length
//! is known, the candidate's length must be within 3 s. The artist only
//! breaks ties (NetEase lists "Kesariya" under its composer, not the singer).

use std::time::Duration;

use base64::Engine;
use reqwest::Client;
use serde::Deserialize;

use crate::{Lyrics, Query, Result};

/// A browser's User-Agent: both services turn unknown clients away.
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36";
/// Short: these run side by side after LRCLIB missed, and the song is playing.
const TIMEOUT: Duration = Duration::from_secs(5);
/// Furthest a candidate's length may be from the song's.
const MAX_LENGTH_GAP: f64 = 3.0;
/// Words that mark a different recording of the song.
const VERSION_WORDS: [&str; 10] = [
    "slowed",
    "reverb",
    "sped up",
    "remix",
    "live",
    "instrumental",
    "karaoke",
    "cover",
    "acoustic",
    "8d",
];

/// Synced lyrics found somewhere other than LRCLIB.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// LRC text, credit lines removed.
    pub lrc: String,
    /// "netease" or "kugou".
    pub source: &'static str,
}

/// One client for both services.
#[derive(Debug, Clone)]
pub struct MoreSources {
    client: Client,
}

/// A search result from either service, reduced to what matching needs.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub title: String,
    pub artist: String,
    /// Seconds, when the service knows.
    pub length: Option<f64>,
}

impl MoreSources {
    pub fn new() -> Result<Self> {
        Ok(Self {
            client: Client::builder()
                .timeout(TIMEOUT)
                .user_agent(USER_AGENT)
                .build()?,
        })
    }

    /// NetEase Cloud Music: search, then the best match's LRC.
    pub async fn netease(&self, query: &Query, length: Option<Duration>) -> Result<Option<Found>> {
        #[derive(Deserialize)]
        struct Search {
            result: Option<Songs>,
        }
        #[derive(Deserialize)]
        struct Songs {
            #[serde(default)]
            songs: Vec<Song>,
        }
        #[derive(Deserialize)]
        struct Song {
            id: i64,
            name: String,
            #[serde(default)]
            duration: Option<f64>,
            #[serde(default)]
            artists: Vec<Named>,
        }
        #[derive(Deserialize)]
        struct Named {
            name: String,
        }
        #[derive(Deserialize)]
        struct LyricReply {
            lrc: Option<LrcText>,
        }
        #[derive(Deserialize)]
        struct LrcText {
            lyric: Option<String>,
        }

        let search: Search = self
            .client
            .get(with_query(
                "https://music.163.com/api/search/get",
                &[
                    (
                        "s",
                        format!("{} {}", query.title, query.artist)
                            .trim()
                            .to_owned(),
                    ),
                    ("type", "1".into()),
                    ("offset", "0".into()),
                    ("limit", "10".into()),
                ],
            ))
            .header("Referer", "https://music.163.com/")
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let songs = search.result.map(|r| r.songs).unwrap_or_default();
        let candidates: Vec<Candidate> = songs
            .iter()
            .map(|s| Candidate {
                title: s.name.clone(),
                artist: s
                    .artists
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                length: s.duration.map(|ms| ms / 1000.0),
            })
            .collect();
        for i in rank(&candidates, query, length).into_iter().take(TRIES) {
            let reply: LyricReply = self
                .client
                .get(with_query(
                    "https://music.163.com/api/song/lyric",
                    &[
                        ("id", songs[i].id.to_string()),
                        ("lv", "-1".into()),
                        ("kv", "-1".into()),
                        ("tv", "-1".into()),
                    ],
                ))
                .header("Referer", "https://music.163.com/")
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            let text = reply.lrc.and_then(|l| l.lyric).unwrap_or_default();
            if let Some(lrc) = synced(&text, &candidates[i]) {
                return Ok(Some(Found {
                    lrc,
                    source: "netease",
                }));
            }
        }
        Ok(None)
    }

    /// KuGou: its lyrics search (by "artist - title" and length), then the LRC.
    pub async fn kugou(&self, query: &Query, length: Option<Duration>) -> Result<Option<Found>> {
        #[derive(Deserialize)]
        struct Search {
            #[serde(default)]
            candidates: Vec<Hit>,
        }
        #[derive(Deserialize)]
        struct Hit {
            id: String,
            accesskey: String,
            #[serde(default)]
            song: String,
            #[serde(default)]
            singer: String,
            #[serde(default)]
            duration: Option<f64>,
        }
        #[derive(Deserialize)]
        struct Download {
            #[serde(default)]
            content: String,
        }

        let keyword = if query.artist.is_empty() {
            query.title.clone()
        } else {
            format!("{} - {}", query.artist, query.title)
        };
        let ms = length.map_or(String::new(), |d| d.as_millis().to_string());
        let search: Search = self
            .client
            .get(with_query(
                "https://lyrics.kugou.com/search",
                &[
                    ("ver", "1"),
                    ("man", "yes"),
                    ("client", "pc"),
                    ("keyword", keyword.as_str()),
                    ("duration", ms.as_str()),
                    ("hash", ""),
                ],
            ))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let candidates: Vec<Candidate> = search
            .candidates
            .iter()
            .map(|h| Candidate {
                title: h.song.clone(),
                artist: h.singer.clone(),
                length: h.duration.map(|ms| ms / 1000.0),
            })
            .collect();
        for i in rank(&candidates, query, length).into_iter().take(TRIES) {
            let hit = &search.candidates[i];
            let download: Download = self
                .client
                .get(with_query(
                    "https://lyrics.kugou.com/download",
                    &[
                        ("ver", "1"),
                        ("client", "pc"),
                        ("id", hit.id.as_str()),
                        ("accesskey", hit.accesskey.as_str()),
                        ("fmt", "lrc"),
                        ("charset", "utf8"),
                    ],
                ))
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            let Ok(bytes) =
                base64::engine::general_purpose::STANDARD.decode(download.content.trim())
            else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            if let Some(lrc) = synced(&text, &candidates[i]) {
                return Ok(Some(Found {
                    lrc,
                    source: "kugou",
                }));
            }
        }
        Ok(None)
    }
}

/// `base` with `pairs` as its query string, encoded.
fn with_query<K: AsRef<str>, V: AsRef<str>>(base: &str, pairs: &[(K, V)]) -> reqwest::Url {
    let mut url = reqwest::Url::parse(base).expect("valid base URL");
    url.query_pairs_mut()
        .extend_pairs(pairs.iter().map(|(k, v)| (k.as_ref(), v.as_ref())));
    url
}

/// Lowercase letters and digits only, without bracketed extras ("(feat. X)").
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0u32;
    for c in text.chars() {
        match c {
            '(' | '[' | '（' | '【' => depth += 1,
            ')' | ']' | '）' | '】' => depth = depth.saturating_sub(1),
            _ if depth == 0 && c.is_alphanumeric() => out.extend(c.to_lowercase()),
            _ => {}
        }
    }
    out
}

/// Marks a different recording that `want` didn't ask for.
fn other_version(candidate: &str, want: &str) -> bool {
    // " slowed reverb " → whole words only (no "live" inside "deliver").
    let words = |s: &str| {
        let w: String = s
            .to_lowercase()
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { ' ' })
            .collect();
        format!(" {} ", w.split_whitespace().collect::<Vec<_>>().join(" "))
    };
    let (c, w) = (words(candidate), words(want));
    VERSION_WORDS.iter().any(|v| {
        let v = format!(" {v} ");
        c.contains(&v) && !w.contains(&v)
    })
}

/// The best candidate that is this song, if any (see [`rank`]).
pub fn pick(candidates: &[Candidate], query: &Query, length: Option<Duration>) -> Option<usize> {
    rank(candidates, query, length).first().copied()
}

/// The candidates that are this song, best first: same title (brackets
/// aside), not a remix or live take, and within 3 s of the song's length
/// when known. Without a known length the artist must match too. A matching
/// artist first, then the closest length. Services list the same song
/// several times, some copies without lyrics: the next ones are tried too.
pub fn rank(candidates: &[Candidate], query: &Query, length: Option<Duration>) -> Vec<usize> {
    let title = plain(&query.title);
    if title.is_empty() {
        return Vec::new();
    }
    let artist = plain(&query.artist);
    let artist_matches = |c: &Candidate| {
        !artist.is_empty() && {
            let theirs = plain(&c.artist);
            !theirs.is_empty() && (theirs.contains(&artist) || artist.contains(&theirs))
        }
    };
    let want = length.map(|d| d.as_secs_f64());
    let mut ranked: Vec<(usize, f64, bool)> = candidates
        .iter()
        .enumerate()
        .filter(|(_, c)| plain(&c.title) == title && !other_version(&c.title, &query.title))
        .filter_map(|(i, c)| {
            let gap = match (want, c.length) {
                (Some(w), Some(l)) => (w - l).abs(),
                (Some(_), None) => return None,
                (None, _) => {
                    if !artist_matches(c) {
                        return None;
                    }
                    0.0
                }
            };
            (gap <= MAX_LENGTH_GAP).then_some((i, gap, !artist_matches(c)))
        })
        .collect();
    // Stable: equal candidates keep the service's own order.
    ranked.sort_by(|a, b| a.2.cmp(&b.2).then(a.1.total_cmp(&b.1)));
    ranked.into_iter().map(|(i, _, _)| i).collect()
}

/// How many copies of a song to try for lyrics.
const TRIES: usize = 3;

/// Labels of credit lines both services put before the first sung line.
const CREDITS: [&str; 24] = [
    "作词",
    "作曲",
    "编曲",
    "制作人",
    "监制",
    "混音",
    "母带",
    "和声",
    "录音",
    "出品",
    "词",
    "曲",
    "lyrics by",
    "lyricist",
    "written by",
    "composed by",
    "composer",
    "music by",
    "produced by",
    "producer",
    "arranged by",
    "mixed by",
    "mastered by",
    "vocals by",
];

/// The LRC without credit lines ("作词 : …", "Lyrics by：…", KuGou's opening
/// "Title - Artist"), if it's synced and has sung lines left.
pub fn synced(text: &str, candidate: &Candidate) -> Option<String> {
    let title = plain(&candidate.title);
    let mut first = true;
    let kept: Vec<&str> = text
        .lines()
        .filter(|line| {
            let Some(words) = timed_text(line) else {
                return true; // tags like [ti:...] (the parser skips them)
            };
            // KuGou opens with "Title - Artist/Artist/…".
            let heading = std::mem::take(&mut first)
                && words
                    .split_once(" - ")
                    .is_some_and(|(left, _)| !title.is_empty() && plain(left) == title);
            let w = words.trim().to_lowercase();
            let credit = CREDITS.iter().any(|label| {
                w.strip_prefix(label)
                    .is_some_and(|rest| rest.trim_start().starts_with([':', '：']))
            });
            !credit && !heading
        })
        .collect();
    let lrc = kept.join("\n");
    let parsed = Lyrics::parse_lrc(&lrc);
    let sung = parsed
        .lines
        .iter()
        .filter(|l| !l.text.trim().is_empty())
        .count();
    // "纯音乐，请欣赏" (instrumental, enjoy) and other one-line stand-ins.
    (parsed.synced && sung >= 3).then_some(lrc)
}

/// The words after a line's timestamps, or None for a non-lyric line.
fn timed_text(line: &str) -> Option<&str> {
    let mut rest = line.trim();
    let mut timed = false;
    while let Some(after) = rest.strip_prefix('[') {
        let (tag, tail) = after.split_once(']')?;
        if !tag.starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        timed = true;
        rest = tail;
    }
    timed.then_some(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(title: &str, artist: &str, length: Option<f64>) -> Candidate {
        Candidate {
            title: title.into(),
            artist: artist.into(),
            length,
        }
    }

    fn q(title: &str, artist: &str) -> Query {
        Query {
            title: title.into(),
            artist: artist.into(),
        }
    }

    #[test]
    fn picks_same_title_and_length_even_under_another_artist() {
        // NetEase lists Kesariya under its composer.
        let list = [
            c("Kesariya (From \"Brahmastra\")", "Pritam", Some(268.4)),
            c("Kesariya", "Pritam, Arijit Singh", Some(400.0)),
        ];
        let len = Some(Duration::from_secs(268));
        assert_eq!(pick(&list, &q("Kesariya", "Arijit Singh"), len), Some(0));
    }

    #[test]
    fn refuses_other_songs_and_other_versions() {
        let len = Some(Duration::from_secs(254));
        // Searching "Brown Munde" found a different song by an artist of that name.
        let list = [c(
            "Janam Janam (Slowed + Reverb)",
            "Brown Munde",
            Some(254.0),
        )];
        assert_eq!(pick(&list, &q("Brown Munde", "AP Dhillon"), len), None);
        let list = [c("Excuses - Slowed", "AP Dhillon", Some(254.0))];
        assert_eq!(pick(&list, &q("Excuses", "AP Dhillon"), len), None);
        let list = [c("Excuses (Remix)", "AP Dhillon", Some(254.0))];
        assert_eq!(pick(&list, &q("Excuses", "AP Dhillon"), len), None);
        // Too long: another edit.
        let list = [c("Excuses", "AP Dhillon", Some(260.0))];
        assert_eq!(pick(&list, &q("Excuses", "AP Dhillon"), len), None);
    }

    #[test]
    fn a_requested_version_still_matches() {
        let len = Some(Duration::from_secs(200));
        let list = [c("Excuses (Slowed)", "AP Dhillon", Some(201.0))];
        assert_eq!(
            pick(&list, &q("Excuses (Slowed)", "AP Dhillon"), len),
            Some(0)
        );
    }

    #[test]
    fn closest_length_then_artist() {
        let len = Some(Duration::from_secs(233));
        let list = [
            c("Shape of You", "Someone Else", Some(234.0)),
            c("Shape of You", "Ed Sheeran", Some(233.7)),
            c("Shape of You", "Ed Sheeran", Some(235.5)),
        ];
        assert_eq!(pick(&list, &q("Shape of You", "Ed Sheeran"), len), Some(1));
    }

    #[test]
    fn without_a_length_the_artist_must_match() {
        let list = [
            c("Shape of You", "Someone Else", Some(234.0)),
            c("Shape of You", "Ed Sheeran", None),
        ];
        assert_eq!(pick(&list, &q("Shape of You", "Ed Sheeran"), None), Some(1));
        assert_eq!(
            pick(&list[..1], &q("Shape of You", "Ed Sheeran"), None),
            None
        );
    }

    #[test]
    fn drops_netease_credit_lines() {
        // From NetEase's reply for "Shape of You".
        let text = "[00:00.000] 制作人 : Steve Mac\n[00:01.000] 作词 : Ed Sheeran/Johnny McDaid\n[00:02.000] 作曲 : Ed Sheeran\n[00:09.480]The club isn't the best place to find a lover\n[00:11.750]So the bar is where I go\n[00:14.590]Me and my friends at the table doing shots";
        let out = synced(text, &c("Shape of You", "Ed Sheeran", None)).unwrap();
        assert!(out.starts_with("[00:09.480]The club"), "{out}");
    }

    #[test]
    fn drops_a_long_kugou_heading() {
        let text = "[00:00.00]Excuses - AP Dhillon/Gurinder Gill/Intense
[00:07.58]Intense
[00:09.66]Mere dil naal
[00:12.25]Dil tera";
        let out = synced(text, &c("Excuses", "AP Dhillon", None)).unwrap();
        assert_eq!(Lyrics::parse_lrc(&out).lines[0].text, "Intense");
    }

    #[test]
    fn ranks_every_copy_of_the_song() {
        let len = Some(Duration::from_secs(268));
        let list = [
            c("Kesariya", "Pritam, Arijit Singh", Some(268.213)),
            c("Kesariya (Lofi Flip)", "VIBIE, Arijit Singh", Some(240.2)),
            c("Kesariya", "Pritam, Arijit Singh", Some(268.164)),
        ];
        assert_eq!(rank(&list, &q("Kesariya", "Arijit Singh"), len), vec![2, 0]);
    }

    #[test]
    fn drops_kugou_heading_and_credits() {
        // From KuGou's reply for "Shape of You".
        let text = "[ti:Shape of You]\r\n[ar:Ed Sheeran]\r\n[offset:0]\r\n[00:00.00]Shape of You - Ed Sheeran\r\n[00:02.38]Lyrics by：Ed Sheeran/Steve Mac\r\n[00:04.77]Composed by：Ed Sheeran\r\n[00:07.16]Produced by：Steve Mac\r\n[00:09.55]The club isn't the best place to find a lover\r\n[00:11.80]So the bar is where I go\r\n[00:14.60]Me and my friends at the table doing shots";
        let out = synced(text, &c("Shape of You", "Ed Sheeran", None)).unwrap();
        let parsed = Lyrics::parse_lrc(&out);
        assert_eq!(
            parsed.lines[0].text,
            "The club isn't the best place to find a lover"
        );
        assert_eq!(parsed.lines.len(), 3);
    }

    #[test]
    fn instrumental_stand_ins_and_plain_text_are_not_lyrics() {
        let cand = c("Song", "Artist", None);
        assert_eq!(synced("[00:00.00]纯音乐，请欣赏", &cand), None);
        assert_eq!(synced("Just words\nwithout times\nat all", &cand), None);
    }

    #[test]
    fn a_line_that_only_mentions_a_word_stays() {
        let text = "[00:01.00]词 and more words here\n[00:02.00]Second line\n[00:03.00]Third line";
        let out = synced(text, &c("Song", "Artist", None)).unwrap();
        assert!(out.contains("词 and more"));
    }
}

#[cfg(test)]
mod live {
    use super::*;

    /// Asks the real services: `cargo test -p lyrics live -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore = "needs the internet"]
    async fn finds_real_songs() {
        let more = MoreSources::new().unwrap();
        for (title, artist, secs) in [
            ("Shape of You", "Ed Sheeran", 233),
            ("Kesariya", "Arijit Singh", 268),
            ("Excuses", "AP Dhillon", 176),
        ] {
            let q = crate::clean_query(title, artist);
            let len = Some(Duration::from_secs(secs));
            let n = more.netease(&q, len).await;
            let k = more.kugou(&q, len).await;
            let first = |r: &Result<Option<Found>>| match r {
                Ok(Some(f)) => Lyrics::parse_lrc(&f.lrc)
                    .lines
                    .first()
                    .map(|l| l.text.clone())
                    .unwrap_or_default(),
                Ok(None) => "(none)".into(),
                Err(e) => format!("(error: {e})"),
            };
            println!("{title}: netease {:?} | kugou {:?}", first(&n), first(&k));
        }
    }
}
