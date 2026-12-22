//! The small wallpaper and art card pictures of the Settings window. They are
//! drawn in the Settings process itself, so the main Lite pays nothing for
//! them and everything goes when the window closes.

use std::io::Cursor;
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine as _;
use serde::Serialize;
use serde_json::Value;
use tauri::State;
use tauri::ipc::Channel;

use crate::bridge;

/// The latest request; drawing for an older one stops.
static ASKED: AtomicU64 = AtomicU64::new(0);

const SIZE: (u32, u32) = (256, 144);

#[derive(Clone, Serialize)]
pub(crate) struct Picture {
    /// "w:silk", "c:vinyl": as in the quick panel.
    key: String,
    url: String,
}

/// Draws every wallpaper and card with the playing cover, sending each as it
/// is ready.
#[tauri::command]
pub(crate) async fn pictures(
    colours: [String; 3],
    address: State<'_, bridge::Address>,
    channel: Channel<Picture>,
) -> Result<(), String> {
    let address = address.inner().clone();
    let ask = ASKED.fetch_add(1, Ordering::SeqCst) + 1;
    tauri::async_runtime::spawn_blocking(move || {
        let art = bridge::ask(&address, "get_art", Value::Null)?;
        let colours = colours.map(|c| crate::settings::rgb(&c).unwrap_or([0x8b, 0x7c, 0xff]));
        draw(art.as_str(), colours, |picture| {
            channel.send(picture).is_ok() && ASKED.load(Ordering::SeqCst) == ask
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// `art` is the cover as the data URL `get_art` gives; `done` returns false
/// to stop.
fn draw(
    art: Option<&str>,
    colours: [[u8; 3]; 3],
    mut done: impl FnMut(Picture) -> bool,
) -> Result<(), String> {
    let base64 = base64::engine::general_purpose::STANDARD;
    let art = art
        .and_then(|url| url.split_once("base64,"))
        .and_then(|(_, data)| base64.decode(data).ok())
        // With nothing playing, the pictures would be mostly empty frames.
        .or_else(|| stand_in(colours))
        .map(Into::into);
    native_ui::render_thumbs(
        art,
        colours,
        &crate::quick::wanted(&[]),
        SIZE,
        |thumb, rgba| {
            let Some(key) = crate::quick::key(thumb) else {
                return true;
            };
            let mut png = Cursor::new(Vec::new());
            if image::write_buffer_with_format(
                &mut png,
                &rgba,
                SIZE.0,
                SIZE.1,
                image::ExtendedColorType::Rgba8,
                image::ImageFormat::Png,
            )
            .is_err()
            {
                return true;
            }
            done(Picture {
                key,
                url: format!("data:image/png;base64,{}", base64.encode(png.into_inner())),
            })
        },
    )
}

/// A plain cover in the colours in use.
fn stand_in(colours: [[u8; 3]; 3]) -> Option<Vec<u8>> {
    let cover = image::RgbImage::from_fn(256, 256, |x, y| {
        let t = (x + y) as f32 / 510.0;
        image::Rgb(std::array::from_fn(|i| {
            (f32::from(colours[0][i]) * (1.0 - t) + f32::from(colours[1][i]) * t) as u8
        }))
    });
    let mut png = Cursor::new(Vec::new());
    cover.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{ART_CARDS, BACKGROUNDS};

    #[test]
    fn every_wallpaper_and_card_gets_a_picture() {
        let mut keys = Vec::new();
        let drawn = draw(None, [[200, 120, 60]; 3], |picture| {
            assert!(picture.url.starts_with("data:image/png;base64,"));
            keys.push(picture.key);
            true
        });
        // A test machine may have no drawing device at all.
        if drawn.is_err() {
            return;
        }
        for id in BACKGROUNDS {
            assert!(keys.contains(&format!("w:{id}")), "{id}");
        }
        for id in &ART_CARDS[1..] {
            assert!(keys.contains(&format!("c:{id}")), "{id}");
        }
    }
}
