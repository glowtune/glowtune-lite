# How Glowtune Lite is laid out

One Rust workspace. Everything drawn on your screen is native; web pages are only used for Settings and the small pop-up cards, each in its own process that exits when you close it.

```text
 main process (tray, glow, lyrics, wallpaper)     --settings   (the Settings window)
     bridge ◄── 127.0.0.1, secret per start ──    --support    (support card)
                                                  --update     (update pop-up)
```

## lite/

| Where | What |
|---|---|
| `src/main.rs` | Start-up, tray, and the commands the pages can send |
| `src/show.rs` | The show loop: decides what's on screen |
| `src/settings.rs` | The one JSON settings file |
| `src/lyrics_now.rs` | The current song's lyrics |
| `src/lyrics_move.rs`, `src/handles.rs` | Dragging the lyrics, clock and album art |
| `src/quick.rs`, `src/panel_view.rs` | The native quick panel (Ctrl+Alt+E) |
| `src/shuffle.rs`, `src/card.rs`, `src/presets.rs` | Shuffle, album art card timing, presets |
| `src/bridge.rs` | How the pages talk to the main process |
| `src/corner.rs`, `src/support.rs`, `src/update.rs` | The corner cards and in-app updates |
| `ui/` | The pages (plain HTML, CSS and JavaScript; no build step) |

## crates/

| Crate | What |
|---|---|
| `media_source` | What's playing, from Windows' media controls |
| `lyrics` | Finding, parsing and caching synced lyrics |
| `audio_capture` | Listening to the PC's output, for the beat |
| `analysis` | Beat detection and the colours from the cover |
| `overlay` | The edge glow (wgpu) |
| `native_ui` | Lyrics, wallpapers, clocks and cards (Direct2D and DirectComposition) |

`crates/native_ui/examples/` renders most looks to PNG files, which is the quickest way to check a drawing change.

## Releases

Push a tag like `v0.1.1` that matches the version in `lite/Cargo.toml` and `lite/tauri.conf.json`. `.github/workflows/release.yml` builds the installer, signs the update and writes `latest.json`, all attached to a draft release. Installed copies are offered the update once that release is published.
