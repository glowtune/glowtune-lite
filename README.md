<div align="center">

<img src="docs/media/logo.png" width="84" height="84" alt="" />

# Glowtune Lite

### The light version of Glowtune

Album-coloured glow around your screen edges · lyrics in time with the song · a live wallpaper for whatever's playing.

**[⬇️ The full Glowtune](https://github.com/glowtune/glowtune/releases/latest)** &nbsp;·&nbsp; [🔒 Privacy](PRIVACY.md) &nbsp;·&nbsp; [🐞 Report a bug](#-report-a-problem) &nbsp;·&nbsp; **[☕ Support us](https://ko-fi.com/glowtune)**

</div>

> [!NOTE]
> Glowtune Lite is an early build, and there's no download yet. Releases will appear on the [releases page](../../releases).

## Lite or the full Glowtune?

[Glowtune](https://github.com/glowtune/glowtune) has the music services, the mini player, the notch and much more. Lite keeps the looks and leaves the rest out, so it stays small: about 50 MB of memory and close to 0% CPU while nothing plays. It uses more while music plays, depending on what you turn on.

Lite has no music player of its own. It follows whatever is already playing on your PC: the Spotify app, a browser tab, any player that shows up in Windows' media controls.

You can keep both installed. While the full Glowtune is open, Lite pauses itself, so you never get two glows.

## ✨ What it does

### 🌈 Edge glow

The edges of your screen light up in the album's colours and flash on the beat. Thirteen shapes and nine kinds of particles.

### 🎤 Lyrics in time

22 styles, word by word. Some float above your windows; all of them work on the wallpaper. Drag them where you want them.

<p align="center"><img src="docs/media/lyric-styles.png" alt="The 22 lyric styles" width="860" /></p>

### 🎨 Wallpapers that move

Eleven moving wallpapers and a still one, drawn under your desktop icons. Or pick None to keep your own Windows wallpaper (or Wallpaper Engine) behind the lyrics, clock and album art. Ours draw at up to 30 frames a second, and hold a single still frame while music is paused or windows cover them.

<p align="center"><img src="docs/media/wallpapers.png" alt="Ten of the moving wallpapers" width="860" /></p>

### 💿 Album art cards

Eight cards that show the cover, and move when the song changes. Drag the card or the clock where you like, and make either one bigger or smaller.

<p align="center"><img src="docs/media/album-art-cards.png" alt="The eight album art cards: tilt, print, vinyl, glow, cassette, CD, Polaroid and stack" width="860" /></p>

### 🕰️ And the rest

- **Six clocks:** Outline, Solid, Minimal, Flip, Dial and Ring.
- **Shuffle:** tick the looks you like, and each new song picks another one.
- **My colours:** your own colours in place of the album's.
- **Presets:** save a whole look and switch back to it.
- **Each screen its own look** when you have more than one monitor.

## 📥 Install

There's no download yet. When there is, it will be a single installer that installs for your user only, with no admin rights, and a card will tell you when a new version is out.

Needs Windows 10 or 11 (64-bit). The Settings window and the pop-up cards use Microsoft's WebView2 runtime; the part that draws on your screen doesn't.

## ⌨️ Hotkeys

They work from any app. Settings › General lists them all, and you can add a second key of your own.

| Ctrl+Alt + | Does |
|---|---|
| L | Lyrics on / off |
| D | Wallpaper on / off |
| E | Arrange the lyrics and open the quick panel / Done |
| B | Edge glow on / off |
| , / . | Lyrics later / earlier |
| T | Lyrics timing back to 0 s |
| O | Open / close Settings |

## 🔒 Privacy

No account, no analytics, no Glowtune server. What goes online (lyrics lookups, the update check, and feedback when you press Send) is listed in [PRIVACY.md](PRIVACY.md).

## 🐞 Report a problem

[Open an issue](../../issues/new/choose), send it from the app (Settings › Feedback) or ask on [our Discord](https://discord.gg/j6sxamF2ds). Say what you did, what happened and what was playing; a screenshot helps. Security problems: [SECURITY.md](SECURITY.md).

## ☕ Support Glowtune

Glowtune is free and open source. If you enjoy it, you can [buy us a coffee on Ko-fi](https://ko-fi.com/glowtune). Tips are optional, and they help us keep building it.

## 🛠️ Build from source

You need [Rust](https://rustup.rs) and the Visual Studio C++ build tools. The right Rust version is picked up from `rust-toolchain.toml`.

```sh
cargo run --release -p glowtune-lite
```

There's no Node.js or front-end build step: the Settings window is plain HTML. How the code is laid out: [docs/architecture.md](docs/architecture.md). How to help: [CONTRIBUTING.md](CONTRIBUTING.md).

## 💛 Thanks

- [Coucou](https://github.com/Louis-CFM/coucou) by Louis Raillé (MIT): the Settings window and its cards are adapted from its code. Only the code is used; Glowtune isn't made or endorsed by Coucou's author. The full notice is in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
- The lyric styles share their inspiration with the full Glowtune, listed in [its thanks](https://github.com/glowtune/glowtune#-thanks).

Built with [Tauri](https://tauri.app), Direct2D and [wgpu](https://wgpu.rs). Lyrics from [LRCLIB](https://lrclib.net), NetEase and KuGou. Fonts: Bricolage Grotesque and Instrument Sans (SIL Open Font License).

## 📄 License

[GPL-3.0](LICENSE): you can use, change and share Glowtune Lite, but anything you build from its code and share must also be open source under GPL-3.0. Glowtune is an independent project, not affiliated with or endorsed by any music service. Their names belong to them.

<p align="right"><a href="#glowtune-lite">↑ Back to top</a></p>
