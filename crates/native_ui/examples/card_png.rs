//! Renders the eight album art cards to one PNG sheet, plus one screen per
//! position, for checking them by eye.
//! `cargo run -p native_ui --example card_png -- <dir> [art.png|jpg]`
use std::sync::Arc;

use image::{GenericImage, imageops};
use native_ui::{
    ArtLook, CardPlace, SceneBox, SceneCard, SceneState, SceneWallpaper, render_scene_rgba,
};

/// Colour blocks with an off-centre circle and stripes: a flipped or
/// stretched picture shows at once.
fn test_cover() -> Vec<u8> {
    let (w, h) = (600u32, 600u32);
    let mut img = image::RgbaImage::new(w, h);
    for (x, y, p) in img.enumerate_pixels_mut() {
        let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
        let mut c = [
            (230.0 * (1.0 - fy) + 30.0 * fy) as u8,
            (90.0 + 80.0 * fx) as u8,
            (60.0 * (1.0 - fx) + 210.0 * fy) as u8,
        ];
        if ((fx - 0.35).powi(2) + (fy - 0.3).powi(2)).sqrt() < 0.16 {
            c = [250, 235, 120];
        }
        if fy > 0.8 && (x / 12) % 2 == 0 {
            c = [20, 20, 30];
        }
        *p = image::Rgba([c[0], c[1], c[2], 255]);
    }
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::path::PathBuf::from(args.first().expect("output directory"));
    std::fs::create_dir_all(&dir).unwrap();
    let art: Arc<[u8]> = match args.get(1) {
        Some(p) => Arc::from(std::fs::read(p).expect("art")),
        None => Arc::from(test_cover()),
    };
    let (width, height) = (1920u32, 1080u32);
    let render = |look: ArtLook, place: CardPlace| {
        let state = SceneState {
            shown: true,
            frozen: true,
            wallpaper: SceneWallpaper::Cover,
            clock: None,
            palette: [[0xc9, 0x6a, 0x3f], [0x3f, 0x8f, 0xd6], [0xff, 0x9f, 0xc8]],
            art: Some(art.clone()),
            place: SceneBox {
                x: 0,
                y: 0,
                width,
                height,
                scale: 1.0,
            },
            card: Some(SceneCard {
                look,
                place,
                title: "A song with a fairly long title".into(),
                artist: "The artist".into(),
                art: Some(art.clone()),
                seq: 1,
                playing: true,
                at: None,
                size: 100,
            }),
        };
        let (w, h, px) = render_scene_rgba(&state, 0.6).unwrap_or_else(|e| panic!("{look:?}: {e}"));
        image::RgbaImage::from_raw(w, h, px).expect("image")
    };

    // The cards, cut out of the left of the screen, four to a row.
    let (cw, ch) = (560u32, 560u32);
    let mut sheet = image::RgbaImage::new(cw * 4, ch * 2);
    let looks = [
        ArtLook::Tilt,
        ArtLook::Print,
        ArtLook::Vinyl,
        ArtLook::Glow,
        ArtLook::Cassette,
        ArtLook::Cd,
        ArtLook::Polaroid,
        ArtLook::Stack,
    ];
    for (i, look) in looks.into_iter().enumerate() {
        let full = render(look, CardPlace::Left);
        let card = imageops::crop_imm(&full, 0, (height - ch) / 2, cw, ch).to_image();
        sheet
            .copy_from(&card, (i as u32 % 4) * cw, (i as u32 / 4) * ch)
            .unwrap();
    }
    sheet.save(dir.join("cards.png")).unwrap();

    for (name, place) in [
        ("right", CardPlace::Right),
        ("bottom-left", CardPlace::BottomLeft),
        ("bottom-right", CardPlace::BottomRight),
    ] {
        let full = render(ArtLook::Cd, place);
        full.save(dir.join(format!("{name}.png"))).unwrap();
    }
    println!("-> {}", dir.display());
}
