# Privacy

**Short version:** Glowtune Lite runs on your PC. It has no account, no server of its own, no analytics, no ads and no tracking. The only things that go online are listed below, each with the reason.

## What Lite keeps on your PC

| What | Where | Why |
|---|---|---|
| Settings and presets | `%APPDATA%\dev.preet.glowtune.lite\` | Your choices |
| Lyrics cache | `%LOCALAPPDATA%\dev.preet.glowtune.lite\lyrics\` | So a song's lyrics load instantly the next time |
| The Settings window's own storage: the name you typed in Feedback, when you last sent, and a message waiting to be sent | `%LOCALAPPDATA%\dev.preet.glowtune.lite\` | So you don't type your name again, and a message written offline isn't lost |
| Start with Windows, **only if you turn it on** | One entry in your Windows registry | To start Lite when you sign in |

Lite keeps no listening history.

**Sound:** for the beat, Lite listens to your PC's audio output while music plays.
- It measures loudness and rhythm in memory, and nothing else.
- Audio is never recorded, saved or sent anywhere.
- It doesn't use your microphone.

**What's playing:** Lite reads the title, artist, album, cover and position that your music app already shares with Windows. That stays on your PC, except the lyrics lookup below.

**Other apps:** Lite looks at whether the window in front fills the screen, and at whether the full Glowtune is running, so it can step back. It doesn't look at what's in a window.

## What goes online, and why

| Where to | What is sent | Why |
|---|---|---|
| **lrclib.net** | Song title, artist, album and length | To find synced lyrics. LRCLIB is a free, open lyrics database. |
| **music.163.com** (NetEase) and **lyrics.kugou.com** (KuGou), **only when LRCLIB has no synced lyrics** | Song title, artist and length | To find synced lyrics for more songs. Settings › Lyrics turns this off; it starts off in the Microsoft Store copy |
| **github.com** (Glowtune Lite's own releases page), **only in copies installed with the installer** | Nothing about you (a plain file download) | To see if a new version is out: shortly after Lite starts and every 6 hours (switch off in Settings › About). If you choose to update, the new installer comes from the same place. |
| **api.web3forms.com**, **only when you press Send** in Settings › Feedback | What you wrote (your name or nickname, kind, part of the app, title, message, and for a review your rating and whether it may be shown on Glowtune's website), your email if you typed one, and, if "Include app info" is on: Lite's version and whether it was installed, your Windows version, which music app is playing, and which looks are on for each screen. Settings shows the exact list before you send. As with any website, the service also sees your internet (IP) address. | So your message reaches the developer. Web3Forms passes it on by email. Never your songs or history. |

That's the complete list. The buttons that open a web page (Ko-fi, Discord, GitHub) open it in your own browser, only when you press them.

The source code is public: you can check every network call yourself (`git grep -nE "https?://"`), or watch the app's traffic with any network monitor.

## Delete everything

1. Turn off **Start with Windows** in Settings › General if you had it on, then quit Lite from the tray.
2. Uninstall it: Windows Settings → Apps → Installed apps → Glowtune Lite.
3. Delete the folders `%APPDATA%\dev.preet.glowtune.lite` and `%LOCALAPPDATA%\dev.preet.glowtune.lite`.

## Questions

Open an issue on GitHub. For anything security-related, see [SECURITY.md](SECURITY.md).
