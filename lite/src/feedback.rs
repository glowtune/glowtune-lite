//! Settings › Feedback and About: the app info a message carries (if "Include
//! app info" is left on) and the only web pages Settings may open. Never the
//! song or anything personal. The page shows the info before sending, and
//! sends the message itself (`ui/feedback.js`).

use serde::Serialize;

use crate::settings::Settings;
use crate::update::Channel;

/// One line of app info, as shown and as sent.
#[derive(Serialize)]
pub(crate) struct InfoLine {
    name: String,
    value: String,
}

/// The pages behind the buttons, by name. A page's own URL is never taken.
pub(crate) fn link(to: &str) -> Option<&'static str> {
    match to {
        "discord" => Some("https://discord.gg/j6sxamF2ds"),
        "kofi" => Some("https://ko-fi.com/glowtune"),
        "star" => Some("https://github.com/glowtune/glowtune"),
        // The full Glowtune's download page.
        "get" => Some("https://github.com/glowtune/glowtune/releases/latest"),
        _ => None,
    }
}

/// `screens` is each screen's id and whether it is the main one, main first.
/// The ids are only used to look the looks up: they are never sent.
pub(crate) fn info(
    s: &Settings,
    channel: Channel,
    windows: String,
    player: Option<String>,
    screens: &[(&str, bool)],
) -> Vec<InfoLine> {
    let shown = |on: bool, look: &str| {
        if on {
            format!("on ({look})")
        } else {
            "off".into()
        }
    };
    let line = |name: &str, value: String| InfoLine {
        name: name.into(),
        value,
    };
    let mut lines = vec![
        line(
            "Glowtune Lite",
            format!(
                "{} ({})",
                env!("CARGO_PKG_VERSION"),
                match channel {
                    Channel::Installed => "installer",
                    Channel::Manual => "test or portable exe",
                    Channel::Store => "Microsoft Store",
                }
            ),
        ),
        line("Windows", windows),
        line(
            "Music app",
            player.unwrap_or_else(|| "Nothing playing".into()),
        ),
        line("Glow", shown(s.glow_on, &s.glow_shape)),
    ];
    for (index, &(id, primary)) in screens.iter().enumerate() {
        // What this screen really shows, by the quick panel's rules.
        let look = s.wall_settings(id);
        let lyrics_on = s.lyrics_on && (primary || look.lyrics_on);
        let floating = primary && s.lyrics_place != "wall";
        let words = if floating { s } else { &*look };
        let style = if words.lyrics_style == "simple" {
            &words.lyrics_motion
        } else {
            &words.lyrics_style
        };
        let style = if floating {
            format!("{style}, floating")
        } else {
            style.clone()
        };
        let name = if primary {
            "Main screen".into()
        } else {
            format!("Screen {}", index + 1)
        };
        lines.push(line(
            &name,
            format!(
                "wallpaper {}, lyrics {}, clock {}, card {}",
                shown(s.wallpaper_enabled(id, primary), &look.wall_background),
                shown(lyrics_on, &style),
                look.wall_clock,
                look.art_card,
            ),
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value<'a>(lines: &'a [InfoLine], name: &str) -> &'a str {
        lines
            .iter()
            .find(|l| l.name == name)
            .map_or("", |l| l.value.as_str())
    }

    #[test]
    fn only_the_known_pages_open() {
        for to in ["discord", "kofi", "star", "get"] {
            assert!(link(to).is_some_and(|url| url.starts_with("https://")));
        }
        assert!(link("https://example.com").is_none());
        assert!(link("").is_none());
    }

    #[test]
    fn app_info_says_what_each_screen_shows() {
        let mut s = Settings {
            glow_on: true,
            glow_shape: "lava".into(),
            wall_on: true,
            wall_background: "water".into(),
            ..Settings::default()
        };
        // The screens' own choices, not the shared ones.
        s.apply_display_patch("one", &serde_json::json!({"wallBackground": "living"}))
            .unwrap();
        s.apply_display_patch(
            "two",
            &serde_json::json!({"wallOn": true, "wallBackground": "caustics", "lyricsOn": false}),
        )
        .unwrap();
        let screens = [("one", true), ("two", false)];
        let lines = info(&s, Channel::Manual, "Windows 11".into(), None, &screens);
        assert_eq!(value(&lines, "Glow"), "on (lava)");
        assert_eq!(value(&lines, "Music app"), "Nothing playing");
        let main = value(&lines, "Main screen");
        assert!(
            main.starts_with("wallpaper on (living), lyrics on ("),
            "{main}"
        );
        assert!(main.contains(", floating)"), "{main}");
        let second = value(&lines, "Screen 2");
        assert!(
            second.starts_with("wallpaper on (caustics), lyrics off,"),
            "{second}"
        );
        assert!(lines.iter().all(|l| l.value != "one" && l.value != "two"));

        // The main switch turns every screen's wallpaper off.
        s.wall_on = false;
        let lines = info(&s, Channel::Manual, "Windows 11".into(), None, &screens);
        assert!(value(&lines, "Main screen").starts_with("wallpaper off,"));
        assert!(value(&lines, "Screen 2").starts_with("wallpaper off,"));
    }
}
