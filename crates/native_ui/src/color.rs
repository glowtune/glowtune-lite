//! CSS colour maths the pages use: `color-mix(in oklab, a p%, b)`.
//! (Pure Rust, any platform.)

/// sRGB 0..1 per channel plus alpha (straight, not premultiplied).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const TRANSPARENT: Rgba = Rgba {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    };

    pub fn rgb(c: [u8; 3]) -> Self {
        Self {
            r: c[0] as f32 / 255.0,
            g: c[1] as f32 / 255.0,
            b: c[2] as f32 / 255.0,
            a: 1.0,
        }
    }

    pub fn white() -> Self {
        Self::rgb([255, 255, 255])
    }

    pub fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }
}

fn to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn oklab(c: Rgba) -> [f32; 3] {
    let (r, g, b) = (to_linear(c.r), to_linear(c.g), to_linear(c.b));
    let l = 0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b;
    let m = 0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b;
    let s = 0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b;
    let (l, m, s) = (l.cbrt(), m.cbrt(), s.cbrt());
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn from_oklab(lab: [f32; 3], a: f32) -> Rgba {
    let l = lab[0] + 0.396_337_78 * lab[1] + 0.215_803_76 * lab[2];
    let m = lab[0] - 0.105_561_346 * lab[1] - 0.063_854_17 * lab[2];
    let s = lab[0] - 0.089_484_18 * lab[1] - 1.291_485_5 * lab[2];
    let (l, m, s) = (l * l * l, m * m * m, s * s * s);
    let r = 4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s;
    let g = -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s;
    let b = -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s;
    Rgba {
        r: to_srgb(r).clamp(0.0, 1.0),
        g: to_srgb(g).clamp(0.0, 1.0),
        b: to_srgb(b).clamp(0.0, 1.0),
        a,
    }
}

/// `color-mix(in oklab, a p, b)` with `p` in 0..1: premultiplied
/// interpolation, like CSS (so mixing with `transparent` keeps the hue and
/// only lowers alpha).
pub fn mix(a: Rgba, p: f32, b: Rgba) -> Rgba {
    let q = 1.0 - p;
    let alpha = a.a * p + b.a * q;
    if alpha <= 0.0 {
        return Rgba::TRANSPARENT;
    }
    let (la, lb) = (oklab(a), oklab(b));
    let mut lab = [0.0; 3];
    for i in 0..3 {
        lab[i] = (la[i] * a.a * p + lb[i] * b.a * q) / alpha;
    }
    from_oklab(lab, alpha)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Rgba, b: [u8; 3], alpha: f32) {
        let got = [a.r, a.g, a.b].map(|v| (v * 255.0).round() as i32);
        for i in 0..3 {
            assert!((got[i] - b[i] as i32).abs() <= 1, "{got:?} vs {b:?}");
        }
        assert!((a.a - alpha).abs() < 1e-4);
    }

    #[test]
    fn mixes_like_chromium() {
        // Values read from Edge (canvas fillStyle = the color-mix string).
        let m = mix(Rgba::rgb([0xc9, 0xa7, 0xff]), 0.16, Rgba::rgb([6, 5, 11]));
        close(m, [30, 25, 42], 1.0);
        let w = mix(Rgba::rgb([0x7f, 0xd6, 0xff]), 0.7, Rgba::white());
        close(w, [169, 227, 255], 1.0);
        // With transparent: same colour, lower alpha.
        let t = mix(Rgba::rgb([0xc9, 0xa7, 0xff]), 0.8, Rgba::TRANSPARENT);
        close(t, [201, 168, 255], 0.8);
        // Pure ends.
        close(
            mix(Rgba::white(), 1.0, Rgba::rgb([0, 0, 0])),
            [255, 255, 255],
            1.0,
        );
    }
}
