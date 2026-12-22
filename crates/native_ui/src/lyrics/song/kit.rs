//! What the song-wide styles share: word times, seeded randoms, easings, the
//! album colours, text baked into bitmaps and a small drawing canvas.

use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{Interface, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use super::super::{Baked, Painter, Shadow, covered_runs, rect, stars};
use crate::LyricLine;

// ── numbers ──────────────────────────────────────────────────────────────

pub fn clamp01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}
/// Ease out, cubic.
pub fn ease(x: f32) -> f32 {
    1.0 - (1.0 - clamp01(x)).powi(3)
}
pub fn ease_in_out(x: f32) -> f32 {
    let x = clamp01(x);
    if x < 0.5 {
        4.0 * x * x * x
    } else {
        1.0 - (-2.0 * x + 2.0).powi(3) / 2.0
    }
}
/// A springy settle: overshoots a little, then lands.
pub fn spring(t: f32, f: f32, z: f32) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    let w = std::f32::consts::TAU * f;
    let wd = w * (1.0 - z * z).sqrt();
    1.0 - (-z * w * t).exp() * ((wd * t).cos() + z * w / wd * (wd * t).sin())
}
/// Overshooting ease (CSS back).
pub fn back(x: f32) -> f32 {
    let x = clamp01(x);
    let c = 1.9;
    1.0 + (c + 1.0) * (x - 1.0).powi(3) + c * (x - 1.0).powi(2)
}
pub fn lerp(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}
/// Deterministic randoms, so a line always draws the same way.
pub struct Rng(u32);
impl Rng {
    pub fn new(seed: u32) -> Self {
        Self(seed.max(1))
    }
    /// 0..1
    pub fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 as f64 / 4_294_967_296.0) as f32
    }
    pub fn below(&mut self, n: usize) -> usize {
        ((self.unit() * n as f32) as usize).min(n.saturating_sub(1))
    }
}
pub fn hash(s: &str) -> u32 {
    s.chars().fold(2_166_136_261u32, |h, c| {
        (h ^ c as u32).wrapping_mul(16_777_619)
    })
}

// ── words and their times ────────────────────────────────────────────────

pub struct Word {
    pub text: String,
    /// When it is sung, seconds of song time.
    pub t0: f32,
    pub t1: f32,
}

#[derive(Default)]
pub struct Line {
    pub text: String,
    pub words: Vec<Word>,
    pub start: f32,
    pub end: f32,
}

impl Line {
    pub fn of(lines: &[LyricLine], i: usize) -> Line {
        let Some(line) = lines.get(i) else {
            return Line::default();
        };
        let start = (line.time_ms / 1000.0) as f32;
        let end = lines
            .get(i + 1)
            .map_or(start + 4.0, |l| (l.time_ms / 1000.0) as f32)
            .max(start + 0.05);
        let words = stars::timings(line, (end - start) * 1000.0, 1.0)
            .into_iter()
            .map(|w| Word {
                text: w.text.trim().to_owned(),
                t0: start + w.start / 1000.0,
                t1: start + (w.start + w.dur.max(80.0)) / 1000.0,
            })
            .filter(|w| !w.text.is_empty())
            .collect();
        Line {
            text: line.text.trim().to_owned(),
            words,
            start,
            end,
        }
    }

    /// The words joined with single spaces, and each word's UTF-16 range.
    pub fn joined(&self) -> (String, Vec<(u32, u32)>) {
        let mut text = String::new();
        let mut ranges = Vec::with_capacity(self.words.len());
        let mut at = 0u32;
        for w in &self.words {
            if !text.is_empty() {
                text.push(' ');
                at += 1;
            }
            let len = w.text.encode_utf16().count() as u32;
            ranges.push((at, len));
            text.push_str(&w.text);
            at += len;
        }
        (text, ranges)
    }

    /// The last word sung at `t`, if any.
    pub fn sung(&self, t: f32) -> Option<usize> {
        self.words.partition_point(|w| w.t0 <= t).checked_sub(1)
    }

    /// When the next word after `t` starts.
    pub fn next_word_in(&self, t: f32) -> Option<f32> {
        self.words.iter().find(|w| w.t0 > t).map(|w| w.t0 - t)
    }
}

// ── colours ──────────────────────────────────────────────────────────────

pub type Rgb = [u8; 3];
pub const WHITE: Rgb = [255, 255, 255];
pub const BLACK: Rgb = [0, 0, 0];

pub fn col(c: Rgb, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(c[0]) / 255.0,
        g: f32::from(c[1]) / 255.0,
        b: f32::from(c[2]) / 255.0,
        a,
    }
}
pub fn mix(a: Rgb, b: Rgb, k: f32) -> Rgb {
    std::array::from_fn(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * k) as u8)
}

fn to_hsl(c: Rgb) -> [f32; 3] {
    let [r, g, b] = c.map(|v| f32::from(v) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    if max == min {
        return [0.0, 0.0, l];
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h * 60.0, s, l]
}
pub fn from_hsl([h, s, l]: [f32; 3]) -> Rgb {
    let a = s * l.min(1.0 - l);
    let f = |n: f32| {
        let k = (n + h / 30.0) % 12.0;
        ((l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)) * 255.0).round() as u8
    };
    [f(0.0), f(8.0), f(4.0)]
}
/// The colour with at least `min_s` saturation and its lightness in `lo..hi`.
pub fn lift(c: Rgb, min_s: f32, lo: f32, hi: f32) -> Rgb {
    let [h, s, l] = to_hsl(c);
    from_hsl([h, s.max(min_s), l.clamp(lo, hi)])
}

/// The song's colours, lifted so they read on a dark wall.
#[derive(Clone, Copy, PartialEq)]
pub struct Colors {
    pub main: Rgb,
    pub second: Rgb,
    pub deep: Rgb,
    pub soft: Rgb,
}

impl Colors {
    pub fn of(look: &crate::LyricsLook) -> Self {
        let [a, b] = look.colors;
        Self {
            main: lift(a, 0.55, 0.55, 0.66),
            second: lift(b, 0.5, 0.6, 0.74),
            deep: lift(look.accent, 0.4, 0.16, 0.24),
            soft: lift(a, 0.45, 0.84, 0.9),
        }
    }
}

// ── text ─────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq)]
pub enum Family {
    /// The theme's lyrics font.
    Lyrics,
    Serif,
    Sans,
}

#[derive(Clone, Copy)]
pub struct Type {
    pub family: Family,
    pub px: f32,
    pub weight: f32,
    /// `font-stretch` %.
    pub width: f32,
    pub italic: bool,
    /// Letter spacing in em.
    pub tracking: f32,
}

impl Type {
    pub fn new(px: f32, weight: f32) -> Self {
        Self {
            family: Family::Lyrics,
            px: px.max(4.0),
            weight,
            width: 100.0,
            italic: false,
            tracking: 0.0,
        }
    }
    pub fn stretch(mut self, width: f32) -> Self {
        self.width = width;
        self
    }
    pub fn family(mut self, family: Family) -> Self {
        self.family = family;
        self
    }
    pub fn italic(mut self, italic: bool) -> Self {
        self.italic = italic;
        self
    }
    pub fn tracking(mut self, em: f32) -> Self {
        self.tracking = em;
        self
    }
}

/// A laid-out piece of text. `w` × `h` is its box; (0, 0) is the box's
/// top-left corner.
#[derive(Clone)]
pub struct Text {
    pub layout: IDWriteTextLayout,
    pub w: f32,
    pub h: f32,
    pub px: f32,
    pub baseline: f32,
}

impl Text {
    /// The boxes covering a UTF-16 range (one per visual line, or more for
    /// mixed directions).
    pub fn rects(&self, start: u32, len: u32) -> Vec<D2D_RECT_F> {
        let mut hit = [DWRITE_HIT_TEST_METRICS::default(); 6];
        let mut n = 0;
        let ok = unsafe {
            self.layout
                .HitTestTextRange(start, len, 0.0, 0.0, Some(&mut hit), &mut n)
        };
        if ok.is_err() {
            return Vec::new();
        }
        hit[..(n as usize).min(hit.len())]
            .iter()
            .filter(|m| m.width > 0.0)
            .map(|m| rect(m.left, m.top, m.width, m.height))
            .collect()
    }

    /// One box around a UTF-16 range's first line.
    pub fn rect(&self, start: u32, len: u32) -> D2D_RECT_F {
        let mut all = self.rects(start, len).into_iter();
        let Some(mut r) = all.next() else {
            return rect(0.0, 0.0, 0.0, self.h);
        };
        for n in all.filter(|n| (n.top - r.top).abs() < 1.0) {
            r.left = r.left.min(n.left);
            r.right = r.right.max(n.right);
        }
        r
    }

    /// The boxes of each grapheme cluster: (UTF-16 start, box).
    pub fn clusters(&self) -> Vec<(u32, D2D_RECT_F)> {
        let mut m = vec![DWRITE_CLUSTER_METRICS::default(); 512];
        let mut n = 0;
        if unsafe { self.layout.GetClusterMetrics(Some(&mut m), &mut n) }.is_err() {
            return Vec::new();
        }
        let mut at = 0;
        let mut out = Vec::new();
        for c in &m[..(n as usize).min(m.len())] {
            let len = u32::from(c.length);
            // Bit 1 of the flags is isWhitespace.
            if c._bitfield & 2 == 0 {
                out.push((at, self.rect(at, len)));
            }
            at += len;
        }
        out
    }
}

/// A picture of text (or a glow of it), drawn at the text's origin.
pub type Sprite = Baked;

/// Lays text out and bakes it.
pub struct Kit<'a> {
    pub painter: &'a mut Painter,
    pub font: &'a str,
    pub scale: f32,
}

impl Kit<'_> {
    /// One line, as wide as its words.
    pub fn text(&mut self, text: &str, ty: Type) -> Result<Text> {
        self.layout(text, ty, None, false)
    }

    /// Wrapped to `max` and centred (or left-aligned).
    pub fn wrap(&mut self, text: &str, ty: Type, max: f32, centered: bool) -> Result<Text> {
        self.layout(text, ty, Some(max), centered)
    }

    /// One line shrunk until it is no wider than `max`.
    pub fn fit(&mut self, text: &str, mut ty: Type, max: f32) -> Result<Text> {
        let t = self.text(text, ty)?;
        if t.w <= max {
            return Ok(t);
        }
        ty.px = (ty.px * max / t.w).max(9.0);
        self.text(text, ty)
    }

    fn layout(&mut self, text: &str, ty: Type, max: Option<f32>, centered: bool) -> Result<Text> {
        let name = match ty.family {
            Family::Lyrics => self.font,
            Family::Serif => "Georgia",
            Family::Sans => "Instrument Sans",
        };
        let p = &mut *self.painter;
        let font = p.fonts.ui_font(name)?;
        let font = p.fonts.optical(&font, ty.px)?;
        let weight = DWRITE_FONT_WEIGHT(if ty.family == Family::Serif {
            if ty.weight >= 600.0 { 700 } else { 400 }
        } else {
            ty.weight as i32
        });
        let style = if ty.italic {
            DWRITE_FONT_STYLE_ITALIC
        } else {
            DWRITE_FONT_STYLE_NORMAL
        };
        unsafe {
            let fmt = p.dw.CreateTextFormat(
                &font.family,
                font.collection.as_ref(),
                weight,
                style,
                DWRITE_FONT_STRETCH_NORMAL,
                ty.px,
                w!("en-us"),
            )?;
            fmt.SetWordWrapping(if max.is_some() {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            })?;
            if let Some(fb) = &font.fallback {
                fmt.cast::<IDWriteTextFormat1>()?.SetFontFallback(fb)?;
            }
            let (ascent, descent) = p.ascent_descent(&font, ty.px)?;
            let lh = (ty.px * 1.18).round();
            let baseline = ascent + ((lh - ascent - descent) / 2.0).floor();
            fmt.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, lh, baseline)?;
            let wide: Vec<u16> = text.encode_utf16().collect();
            let layout =
                p.dw.CreateTextLayout(&wide, &fmt, max.unwrap_or(100_000.0), 100_000.0)?;
            let all = DWRITE_TEXT_RANGE {
                startPosition: 0,
                length: wide.len() as u32,
            };
            if ty.tracking != 0.0 {
                layout.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(
                    0.0,
                    ty.tracking * ty.px,
                    0.0,
                    all,
                )?;
            }
            if !font.variable.is_empty() {
                let axes = [
                    DWRITE_FONT_AXIS_VALUE {
                        axisTag: DWRITE_FONT_AXIS_TAG_WEIGHT,
                        value: ty.weight,
                    },
                    DWRITE_FONT_AXIS_VALUE {
                        axisTag: DWRITE_FONT_AXIS_TAG_WIDTH,
                        value: ty.width,
                    },
                ];
                let l4 = layout.cast::<IDWriteTextLayout4>()?;
                for range in covered_runs(text, &font) {
                    l4.SetFontAxisValues(&axes, range)?;
                }
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            let width = m.width.ceil().max(1.0);
            // Shrink the layout box to the text, so (0, 0) is its corner.
            layout.SetMaxWidth(width + 0.5)?;
            if centered {
                layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            }
            layout.GetMetrics(&mut m)?;
            Ok(Text {
                layout,
                w: width,
                h: m.height.max(lh),
                px: ty.px,
                baseline,
            })
        }
    }

    /// The glyphs in one colour.
    pub fn sharp(&mut self, t: &Text, color: D2D1_COLOR_F) -> Result<Sprite> {
        self.bake(t, &[], Some(color))
    }

    /// CSS text shadows cast by the glyphs (the glyphs themselves not drawn).
    pub fn glow(&mut self, t: &Text, shadows: &[Shadow]) -> Result<Sprite> {
        self.bake(t, shadows, None)
    }

    /// The glyphs out of focus: `blur` is the CSS blur radius (sigma).
    pub fn soft(&mut self, t: &Text, color: Rgb, alpha: f32, blur: f32) -> Result<Sprite> {
        self.bake(t, &[(0.0, blur.max(0.3) * 2.0, col(color, alpha))], None)
    }

    /// The glyphs with shadows under them.
    pub fn lit(&mut self, t: &Text, color: D2D1_COLOR_F, shadows: &[Shadow]) -> Result<Sprite> {
        self.bake(t, shadows, Some(color))
    }

    fn bake(&mut self, t: &Text, shadows: &[Shadow], text: Option<D2D1_COLOR_F>) -> Result<Sprite> {
        // Tall marks and italics reach outside the line box.
        let over = t.px * 0.3 + 4.0;
        let mut baked = self.painter.bake(
            &t.layout,
            0.0,
            0.0,
            t.w + over,
            t.h + over * 0.5,
            shadows,
            text,
            self.scale,
        )?;
        // bake() measures from the box; drawing moves the origin only.
        baked.x = (baked.x * self.scale).round() / self.scale;
        baked.y = (baked.y * self.scale).round() / self.scale;
        Ok(baked)
    }
}

// ── drawing ──────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Default)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Area {
    pub fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }
    pub fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }
}

pub fn identity() -> Matrix3x2 {
    Matrix3x2 {
        M11: 1.0,
        M12: 0.0,
        M21: 0.0,
        M22: 1.0,
        M31: 0.0,
        M32: 0.0,
    }
}

/// Whether a line reads right to left (Hebrew, Arabic and their kin).
pub fn rtl(text: &str) -> bool {
    text.chars().find(|c| c.is_alphabetic()).is_some_and(
        |c| matches!(u32::from(c), 0x0590..=0x08ff | 0xfb1d..=0xfdff | 0xfe70..=0xfeff),
    )
}

/// Scripts whose marks stand above and below the letters, so rows of them
/// can't sit as tight as rows of capitals.
pub fn tall(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(u32::from(c), 0x0590..=0x109f | 0x1780..=0x17ff | 0xfb1d..=0xfdff))
}

/// Puts the point `from` at `to`, scaled by (sx, sy) and turned `degrees`
/// around it.
pub fn place(from: (f32, f32), to: (f32, f32), (sx, sy): (f32, f32), degrees: f32) -> Matrix3x2 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (m11, m12, m21, m22) = (cos * sx, sin * sx, -sin * sy, cos * sy);
    Matrix3x2 {
        M11: m11,
        M12: m12,
        M21: m21,
        M22: m22,
        M31: to.0 - from.0 * m11 - from.1 * m21,
        M32: to.1 - from.0 * m12 - from.1 * m22,
    }
}

/// The device context with a brush and the few shapes the styles need.
pub struct Canvas {
    pub ctx: ID2D1DeviceContext5,
    pub factory: ID2D1Factory1,
    brush: ID2D1SolidColorBrush,
    round: ID2D1StrokeStyle,
}

fn v(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

impl Canvas {
    pub fn new(p: &Painter) -> Result<Self> {
        unsafe {
            let ctx = p.gpu.ctx.clone();
            let brush = ctx.CreateSolidColorBrush(&col(WHITE, 1.0), None)?;
            let round = ID2D1Factory::CreateStrokeStyle(
                &p.gpu.factory,
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 2.0,
                    ..Default::default()
                },
                None,
            )?;
            Ok(Self {
                ctx,
                factory: p.gpu.factory.clone(),
                brush,
                round,
            })
        }
    }

    pub fn transform(&self, m: Matrix3x2) {
        unsafe { self.ctx.SetTransform(&m) }
    }
    pub fn reset(&self) {
        self.transform(identity());
    }

    fn color(&self, c: D2D1_COLOR_F) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&c) };
        &self.brush
    }

    /// The picture with its text origin at (x, y), under the current
    /// transform.
    pub fn sprite(&self, s: &Sprite, x: f32, y: f32, alpha: f32) {
        self.sprite_clip(s, x, y, alpha, None);
    }

    /// As `sprite`, showing only `clip` (in the picture's text coordinates).
    pub fn sprite_clip(&self, s: &Sprite, x: f32, y: f32, alpha: f32, clip: Option<D2D_RECT_F>) {
        if alpha <= 0.004 {
            return;
        }
        unsafe {
            let size = s.bmp.GetSize();
            let (dest, source) = match clip {
                None => (rect(x + s.x, y + s.y, size.width, size.height), None),
                Some(c) => {
                    let src = D2D_RECT_F {
                        left: (c.left - s.x).max(0.0),
                        top: (c.top - s.y).max(0.0),
                        right: (c.right - s.x).min(size.width),
                        bottom: (c.bottom - s.y).min(size.height),
                    };
                    if src.right <= src.left || src.bottom <= src.top {
                        return;
                    }
                    let dest = D2D_RECT_F {
                        left: x + s.x + src.left,
                        top: y + s.y + src.top,
                        right: x + s.x + src.right,
                        bottom: y + s.y + src.bottom,
                    };
                    (dest, Some(src))
                }
            };
            self.ctx.DrawBitmap(
                &s.bmp,
                Some(&dest),
                alpha.min(1.0),
                D2D1_INTERPOLATION_MODE_LINEAR,
                source.as_ref().map(std::ptr::from_ref),
                None,
            );
        }
    }

    /// A slice of the picture (`src`, in its text coordinates) stretched
    /// into `dest`, with hard edges so neighbouring slices don't seam.
    pub fn slice(&self, s: &Sprite, src: D2D_RECT_F, dest: D2D_RECT_F, alpha: f32) {
        if alpha <= 0.004 {
            return;
        }
        unsafe {
            let size = s.bmp.GetSize();
            let source = D2D_RECT_F {
                left: (src.left - s.x).clamp(0.0, size.width),
                top: (src.top - s.y).clamp(0.0, size.height),
                right: (src.right - s.x).clamp(0.0, size.width),
                bottom: (src.bottom - s.y).clamp(0.0, size.height),
            };
            if source.right <= source.left {
                return;
            }
            self.ctx.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
            self.ctx.DrawBitmap(
                &s.bmp,
                Some(&dest),
                alpha.min(1.0),
                D2D1_INTERPOLATION_MODE_LINEAR,
                Some(&source),
                None,
            );
            self.ctx.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
    }

    pub fn rect(&self, r: D2D_RECT_F, color: D2D1_COLOR_F) {
        unsafe { self.ctx.FillRectangle(&r, self.color(color)) }
    }

    pub fn round_rect(&self, r: D2D_RECT_F, radius: f32, color: D2D1_COLOR_F) {
        unsafe {
            self.ctx.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: r,
                    radiusX: radius,
                    radiusY: radius,
                },
                self.color(color),
            );
        }
    }

    pub fn ellipse(&self, (x, y): (f32, f32), rx: f32, ry: f32, color: D2D1_COLOR_F) {
        unsafe {
            self.ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: v(x, y),
                    radiusX: rx,
                    radiusY: ry,
                },
                self.color(color),
            );
        }
    }

    pub fn ring(&self, (x, y): (f32, f32), rx: f32, ry: f32, width: f32, color: D2D1_COLOR_F) {
        unsafe {
            self.ctx.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: v(x, y),
                    radiusX: rx,
                    radiusY: ry,
                },
                self.color(color),
                width,
                None,
            );
        }
    }

    pub fn line(&self, a: (f32, f32), b: (f32, f32), width: f32, color: D2D1_COLOR_F) {
        unsafe {
            self.ctx.DrawLine(
                v(a.0, a.1),
                v(b.0, b.1),
                self.color(color),
                width,
                &self.round,
            );
        }
    }

    /// A soft-edged oval: colour stops from the middle (0) to the rim (1).
    pub fn radial(&self, (x, y): (f32, f32), rx: f32, ry: f32, stops: &[(f32, D2D1_COLOR_F)]) {
        self.gradient((x, y), rx, ry, ((x, y), rx, ry), stops);
    }

    /// A round gradient filling an ellipse of another centre and size.
    pub fn gradient(
        &self,
        (x, y): (f32, f32),
        rx: f32,
        ry: f32,
        (at, ax, ay): ((f32, f32), f32, f32),
        stops: &[(f32, D2D1_COLOR_F)],
    ) {
        if rx <= 0.5 || ry <= 0.5 {
            return;
        }
        let stops: Vec<_> = stops
            .iter()
            .map(|&(position, color)| D2D1_GRADIENT_STOP { position, color })
            .collect();
        unsafe {
            let Ok(collection) = ID2D1RenderTarget::CreateGradientStopCollection(
                &self.ctx,
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) else {
                return;
            };
            let Ok(brush) = ID2D1RenderTarget::CreateRadialGradientBrush(
                &self.ctx,
                &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: v(x, y),
                    gradientOriginOffset: v(0.0, 0.0),
                    radiusX: rx,
                    radiusY: ry,
                },
                None,
                &collection,
            ) else {
                return;
            };
            self.ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: v(at.0, at.1),
                    radiusX: ax,
                    radiusY: ay,
                },
                &brush,
            );
        }
    }

    /// A filled shape of cubic curves, kept to be drawn again and again.
    pub fn path(&self, points: &[(f32, f32)]) -> Option<ID2D1PathGeometry> {
        self.geometry(points, true, true)
    }

    /// A round glow one unit across, to be kept and placed with `shine`.
    pub fn glow_brush(&self, color: D2D1_COLOR_F) -> Option<ID2D1RadialGradientBrush> {
        let clear = D2D1_COLOR_F { a: 0.0, ..color };
        let stops = [(0.0, color), (1.0, clear)]
            .map(|(position, color)| D2D1_GRADIENT_STOP { position, color });
        unsafe {
            let stops = ID2D1RenderTarget::CreateGradientStopCollection(
                &self.ctx,
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )
            .ok()?;
            ID2D1RenderTarget::CreateRadialGradientBrush(
                &self.ctx,
                &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: v(0.0, 0.0),
                    gradientOriginOffset: v(0.0, 0.0),
                    radiusX: 1.0,
                    radiusY: 1.0,
                },
                None,
                &stops,
            )
            .ok()
        }
    }

    pub fn shine(&self, glow: &ID2D1RadialGradientBrush, at: (f32, f32), r: f32) {
        self.transform(place((0.0, 0.0), at, (r, r), 0.0));
        let unit = D2D1_ELLIPSE {
            point: v(0.0, 0.0),
            radiusX: 1.0,
            radiusY: 1.0,
        };
        unsafe { self.ctx.FillEllipse(&unit, glow) }
        self.reset();
    }

    /// A kept shape, placed by `m` under no other transform.
    pub fn shape(&self, shape: &ID2D1PathGeometry, m: Matrix3x2, color: D2D1_COLOR_F) {
        self.transform(m);
        unsafe { self.ctx.FillGeometry(shape, self.color(color), None) }
        self.reset();
    }

    fn geometry(
        &self,
        points: &[(f32, f32)],
        beziers: bool,
        closed: bool,
    ) -> Option<ID2D1PathGeometry> {
        let (&first, rest) = points.split_first()?;
        unsafe {
            let path = ID2D1Factory::CreatePathGeometry(&self.factory).ok()?;
            let sink = path.Open().ok()?;
            sink.SetFillMode(D2D1_FILL_MODE_WINDING);
            sink.BeginFigure(v(first.0, first.1), D2D1_FIGURE_BEGIN_FILLED);
            if beziers {
                for c in rest.chunks_exact(3) {
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: v(c[0].0, c[0].1),
                        point2: v(c[1].0, c[1].1),
                        point3: v(c[2].0, c[2].1),
                    });
                }
            } else {
                for p in rest {
                    sink.AddLine(v(p.0, p.1));
                }
            }
            sink.EndFigure(if closed {
                D2D1_FIGURE_END_CLOSED
            } else {
                D2D1_FIGURE_END_OPEN
            });
            sink.Close().ok()?;
            Some(path)
        }
    }

    pub fn polygon(&self, points: &[(f32, f32)], color: D2D1_COLOR_F) {
        if let Some(g) = self.geometry(points, false, true) {
            unsafe { self.ctx.FillGeometry(&g, self.color(color), None) }
        }
    }

    /// A filled shape of cubic curves: a start, then triples.
    pub fn curves(&self, points: &[(f32, f32)], color: D2D1_COLOR_F) {
        if let Some(g) = self.geometry(points, true, true) {
            unsafe { self.ctx.FillGeometry(&g, self.color(color), None) }
        }
    }

    pub fn polyline(&self, points: &[(f32, f32)], width: f32, color: D2D1_COLOR_F) {
        if points.len() < 2 {
            return;
        }
        if let Some(g) = self.geometry(points, false, false) {
            unsafe {
                self.ctx
                    .DrawGeometry(&g, self.color(color), width, &self.round)
            }
        }
    }

    pub fn push_alpha(&self, alpha: f32) {
        unsafe { super::super::push_opacity(&self.ctx, alpha.clamp(0.0, 1.0)) }
    }
    pub fn pop(&self) {
        unsafe { self.ctx.PopLayer() }
    }

    pub fn push_clip(&self, r: D2D_RECT_F) {
        unsafe {
            self.ctx
                .PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE)
        }
    }
    pub fn pop_clip(&self) {
        unsafe { self.ctx.PopAxisAlignedClip() }
    }
}
