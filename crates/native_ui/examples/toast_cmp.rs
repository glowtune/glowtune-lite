//! Side-by-side check: `cargo run -p native_ui --example toast_cmp -- <web dir> <native dir> <sheet.png>`.
//! Per frame: mean diff, % pixels off by >24,
//! best (dx,dy) shift of the native frame, and one sheet: web | native | diff x4.
use image::{Rgba, RgbaImage};
fn d(p: &Rgba<u8>, q: &Rgba<u8>) -> i32 {
    (0..3)
        .map(|k| (p[k] as i32 - q[k] as i32).abs())
        .max()
        .unwrap()
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut names: Vec<_> = std::fs::read_dir(&a[1])
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().into_string().unwrap())
        .filter(|n| n.ends_with(".png"))
        .collect();
    names.sort();
    let mut rows = Vec::new();
    for n in &names {
        let Ok(y) = image::open(format!("{}/{n}", a[2])) else {
            continue;
        };
        let x = image::open(format!("{}/{n}", a[1])).unwrap().to_rgba8();
        let y = y.to_rgba8();
        let (w, h) = x.dimensions();
        let (mut tot, mut off) = (0f64, 0u64);
        let mut heat = RgbaImage::new(w, h);
        for j in 0..h {
            for i in 0..w {
                let v = d(x.get_pixel(i, j), y.get_pixel(i, j));
                tot += v as f64;
                if v > 24 {
                    off += 1;
                }
                let c = (v * 4).min(255) as u8;
                heat.put_pixel(i, j, Rgba([c, c / 3, 0, 255]));
            }
        }
        let mut best = (0, 0, f64::MAX);
        for dy in -4i32..=4 {
            for dx in -4i32..=4 {
                let mut s = 0f64;
                for j in 8..h as i32 - 8 {
                    for i in 8..w as i32 - 8 {
                        s += d(
                            x.get_pixel(i as u32, j as u32),
                            y.get_pixel((i + dx) as u32, (j + dy) as u32),
                        ) as f64;
                    }
                }
                if s < best.2 {
                    best = (dx, dy, s);
                }
            }
        }
        println!(
            "{n:24} mean {:5.2}  off>24 {:5.2}%  best shift native({:+},{:+})",
            tot / (w * h) as f64,
            off as f64 * 100.0 / (w * h) as f64,
            best.0,
            best.1
        );
        rows.push((x, y, heat));
    }
    if rows.is_empty() {
        return;
    }
    let (w, h) = rows[0].0.dimensions();
    let mut sheet = RgbaImage::new(w * 3 + 8, (h + 4) * rows.len() as u32);
    for (k, (x, y, heat)) in rows.iter().enumerate() {
        let top = k as u32 * (h + 4);
        image::imageops::overlay(&mut sheet, x, 0, top as i64);
        image::imageops::overlay(&mut sheet, y, (w + 4) as i64, top as i64);
        image::imageops::overlay(&mut sheet, heat, (2 * w + 8) as i64, top as i64);
    }
    sheet.save(&a[3]).unwrap();
}
