//! Renders the native scene wall to PNGs at moments of its motion.
//! `cargo run -p native_ui --example scene_png -- <dir> <art.jpg> [width height scale]`
use std::sync::Arc;

use native_ui::{SceneBox, SceneState, SceneWallpaper, render_scene_rgba};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::path::PathBuf::from(&a[0]);
    let art: Arc<[u8]> = Arc::from(std::fs::read(&a[1]).expect("art"));
    let w: u32 = a.get(2).and_then(|v| v.parse().ok()).unwrap_or(1600);
    let h: u32 = a.get(3).and_then(|v| v.parse().ok()).unwrap_or(900);
    let scale: f32 = a.get(4).and_then(|v| v.parse().ok()).unwrap_or(1.0);
    std::fs::create_dir_all(&dir).unwrap();
    let t0 = std::time::Instant::now();
    // Keep in step with tools/scene-ref.cjs.
    for (name, wall, t) in [
        ("art-t0", SceneWallpaper::Art, 0.0),
        ("art-t20", SceneWallpaper::Art, 20.0),
        ("art-t45", SceneWallpaper::Art, 45.0),
        ("cover", SceneWallpaper::Cover, 0.0),
    ] {
        let s = SceneState {
            shown: true,
            frozen: false,
            wallpaper: wall,
            card: None,
            clock: None,
            palette: [[0xc9, 0xa7, 0xff], [0x7f, 0xd6, 0xff], [0xff, 0x9f, 0xc8]],
            art: Some(art.clone()),
            place: SceneBox {
                x: 0,
                y: 0,
                width: w,
                height: h,
                scale,
            },
        };
        let (pw, ph, px) = render_scene_rgba(&s, t).unwrap();
        image::save_buffer(
            dir.join(format!("{name}.png")),
            &px,
            pw,
            ph,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    println!(
        "4 frames in {} ms -> {}",
        t0.elapsed().as_millis(),
        dir.display()
    );
}
