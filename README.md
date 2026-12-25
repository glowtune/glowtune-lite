<div align="center">

<img src="docs/media/logo.png" width="84" height="84" alt="" />

# Glowtune Lite

### The light version of Glowtune

Album-coloured glow around your screen edges · lyrics in time with the song · a live wallpaper for whatever's playing.

<br />

<img src="docs/media/hero.jpg" alt="Glowtune Lite as the wallpaper: a flip clock, a CD card and the lyric line being sung" width="860" />

<br />

**[⬇️ Download for Windows](../../releases/latest)** &nbsp;·&nbsp; [Get the full Glowtune](https://github.com/glowtune/glowtune/releases/latest) &nbsp;·&nbsp; [🔒 Privacy](PRIVACY.md) &nbsp;·&nbsp; [🐞 Report a bug](#-report-a-problem) &nbsp;·&nbsp; **[☕ Support us](https://ko-fi.com/glowtune)**

[![Latest release](https://img.shields.io/github/v/release/glowtune/glowtune-lite?style=flat-square&label=release)](../../releases/latest)
[![Downloads](https://img.shields.io/github/downloads/glowtune/glowtune-lite/total?style=flat-square)](../../releases)
[![Windows 10 and 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6?style=flat-square)](#-install)
[![GPL-3.0 license](https://img.shields.io/github/license/glowtune/glowtune-lite?style=flat-square)](LICENSE)

</div>

> [!NOTE]
> Glowtune Lite is an early build. Things will break now and then; when they do, please [tell us](#-report-a-problem).

<p align="center">
  <b>Jump to:</b>
  <a href="#lite-or-the-full-glowtune">Lite or full</a> ·
  <a href="#-what-it-does">Features</a> ·
  <a href="#-install">Install</a> ·
  <a href="#%EF%B8%8F-hotkeys">Hotkeys</a> ·
  <a href="#-faq">FAQ</a> ·
  <a href="#-support-glowtune">Support</a> ·
  <a href="#%EF%B8%8F-build-from-source">Build</a>
</p>

---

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

Download `Glowtune-Lite_x.y.z_x64-setup.exe` from the [latest release](../../releases/latest) and run it. It installs for your user only, no admin rights needed, and a small card tells you when there's a new version.

**[⬇️ Latest release](../../releases/latest)**

Needs Windows 10 or 11 (64-bit). The installer fetches Microsoft's WebView2 runtime if your PC doesn't have it: the Settings window and the pop-up cards use it, the part that draws on your screen doesn't.

Lite waits in the tray, by the clock. Play a song in any app, and press Ctrl+Alt+E for the quick panel.

<details>
<summary><b>Windows says "Windows protected your PC"?</b></summary>

<br />

Windows shows this for new downloads it hasn't seen often yet. It isn't a virus warning. To check the file is the one we published, compare its fingerprint with `SHA256SUMS.txt` on the release page:

```powershell
Get-FileHash .\Glowtune-Lite_x.y.z_x64-setup.exe
```

If they match, choose **More info**, then **Run anyway**. Never turn off Microsoft Defender for any app.

</details>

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

## ❓ FAQ

<details>
<summary><b>I started it and nothing appeared</b></summary>

<br />

Lite has no window of its own. It waits in the tray, by the clock (it may be behind the **^** arrow). Click its icon to open Settings, then play a song in any app.

</details>

<details>
<summary><b>A song has no lyrics</b></summary>

<br />

Not every song has timed lyrics. Lite asks LRCLIB first, then NetEase and KuGou. Settings › Lyrics turns those two on or off.

</details>

<details>
<summary><b>The lyrics run early or late</b></summary>

<br />

Press **Sync** in Settings › Lyrics as the singer starts a line, or nudge them with <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>,</kbd> and <kbd>.</kbd> from any app. Lite remembers it for that song.

</details>

<details>
<summary><b>Can I keep my own wallpaper, or Wallpaper Engine?</b></summary>

<br />

Yes. Pick **None** under Wallpaper: your Windows wallpaper stays, with the lyrics, clock and album art on top of it.

</details>

<details>
<summary><b>I don't want the glow over games</b></summary>

<br />

Settings › Glow can hide it over full-screen games and videos, and it does from the start.

</details>

## 🔒 Privacy

No account, no analytics, no Glowtune server. What goes online (lyrics lookups, the update check, and feedback when you press Send) is listed in [PRIVACY.md](PRIVACY.md).

## 🐞 Report a problem

[Open an issue](../../issues/new/choose), send it from the app (Settings › Feedback), ask on [our Discord](https://discord.gg/j6sxamF2ds) or write to us on [Instagram](https://www.instagram.com/glowtune.glow). Say what you did, what happened and what was playing; a screenshot helps. Security problems: [SECURITY.md](SECURITY.md).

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
