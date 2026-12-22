//! Drawing for Lite's quick panel: rounded boxes, pictures and text from a
//! plain list, with Direct2D in software (no GPU device) and our own fonts.
//! The same list renders off screen, so the panel can be checked as a picture.

use std::collections::HashMap;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::HDC;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::core::{Interface, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use crate::fonts::{Fonts, UiFont};

/// `[left, top, width, height]` in the panel's own units.
pub type Area = [f32; 4];
/// Red, green, blue, alpha.
pub type Colour = [u8; 4];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    /// Instrument Sans, for everything read.
    Body,
    /// Bricolage Grotesque, for the panel's name.
    Title,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Draw {
    /// A box with rounded corners (a circle when the radius is half its size).
    Box {
        area: Area,
        radius: f32,
        fill: Option<Colour>,
        /// Colour and width, drawn inside the box.
        stroke: Option<(Colour, f32)>,
    },
    /// One line, centred vertically, cut with "…" when too long.
    Text {
        area: Area,
        text: String,
        face: Face,
        size: f32,
        weight: u16,
        colour: Colour,
        align: Align,
    },
    /// A stored picture filling the box (cropped, never stretched).
    Picture {
        area: Area,
        radius: f32,
        key: String,
    },
    Line {
        from: (f32, f32),
        to: (f32, f32),
        width: f32,
        colour: Colour,
    },
    /// Until [`Draw::Unclip`], nothing shows outside this box.
    Clip(Area),
    Unclip,
}

struct Pixels {
    w: u32,
    h: u32,
    /// Premultiplied BGRA.
    bgra: Vec<u8>,
}

pub struct Painter {
    factory: ID2D1Factory1,
    dw: IDWriteFactory5,
    wic: IWICImagingFactory,
    body: UiFont,
    title: UiFont,
    fonts: Fonts,
    dc: Option<ID2D1DCRenderTarget>,
    pictures: HashMap<String, Pixels>,
    /// Made from `pictures` for the window's target.
    bitmaps: HashMap<String, ID2D1Bitmap>,
}

fn properties() -> D2D1_RENDER_TARGET_PROPERTIES {
    D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        ..Default::default()
    }
}

fn colour([r, g, b, a]: Colour) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: f32::from(a) / 255.0,
    }
}

fn rect([x, y, w, h]: Area) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

impl Painter {
    pub fn new() -> std::result::Result<Self, String> {
        Self::build().map_err(|e| e.to_string())
    }

    fn build() -> Result<Self> {
        unsafe {
            // Already initialised on a window's thread; either way is fine.
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let wic = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let mut fonts = Fonts::new(&dw)?;
            let body = fonts.ui_font("Instrument Sans")?;
            let title = fonts.ui_font("Bricolage Grotesque")?;
            Ok(Self {
                factory,
                dw,
                wic,
                body,
                title,
                fonts,
                dc: None,
                pictures: HashMap::new(),
                bitmaps: HashMap::new(),
            })
        }
    }

    /// Frees the window's target and every stored picture `keep` says no to.
    pub fn keep_pictures(&mut self, keep: impl Fn(&str) -> bool) {
        self.pictures.retain(|key, _| keep(key));
        self.pictures.shrink_to_fit();
        self.bitmaps = HashMap::new();
        self.dc = None;
    }

    pub fn has_picture(&self, key: &str) -> bool {
        self.pictures.contains_key(key)
    }

    /// Stores a picture from opaque RGBA pixels.
    pub fn set_rgba(&mut self, key: &str, w: u32, h: u32, rgba: &[u8]) {
        if rgba.len() != (w * h * 4) as usize {
            return;
        }
        let bgra = rgba
            .chunks_exact(4)
            .flat_map(|p| {
                let a = u32::from(p[3]);
                let pre = |c: u8| (u32::from(c) * a / 255) as u8;
                [pre(p[2]), pre(p[1]), pre(p[0]), p[3]]
            })
            .collect();
        self.bitmaps.remove(key);
        self.pictures.insert(key.into(), Pixels { w, h, bgra });
    }

    /// Stores a picture from PNG or JPEG bytes. `light`: it is light on black
    /// (lyric words), so black becomes see-through.
    pub fn set_image(&mut self, key: &str, bytes: &[u8], light: bool) -> bool {
        match self.decode(bytes) {
            Ok(mut pixels) => {
                if light {
                    for p in pixels.bgra.chunks_exact_mut(4) {
                        p[3] = p[0].max(p[1]).max(p[2]);
                    }
                }
                self.bitmaps.remove(key);
                self.pictures.insert(key.into(), pixels);
                true
            }
            Err(_) => false,
        }
    }

    fn decode(&self, bytes: &[u8]) -> Result<Pixels> {
        unsafe {
            let stream = self.wic.CreateStream()?;
            stream.InitializeFromMemory(bytes)?;
            let decoder = self.wic.CreateDecoderFromStream(
                &stream,
                std::ptr::null(),
                WICDecodeMetadataCacheOnDemand,
            )?;
            let frame = decoder.GetFrame(0)?;
            let convert = self.wic.CreateFormatConverter()?;
            convert.Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            let (mut w, mut h) = (0, 0);
            convert.GetSize(&mut w, &mut h)?;
            let mut bgra = vec![0; (w * h * 4) as usize];
            convert.CopyPixels(std::ptr::null(), w * 4, &mut bgra)?;
            Ok(Pixels { w, h, bgra })
        }
    }

    /// Paints the list onto a window's device context, `size` device px big,
    /// with one panel unit being `scale` px.
    pub fn paint(&mut self, hdc: isize, size: (i32, i32), scale: f32, list: &[Draw]) -> bool {
        self.paint_inner(hdc, size, scale, list).is_ok()
    }

    fn paint_inner(
        &mut self,
        hdc: isize,
        size: (i32, i32),
        scale: f32,
        list: &[Draw],
    ) -> Result<()> {
        unsafe {
            if self.dc.is_none() {
                self.bitmaps.clear();
                self.dc = Some(self.factory.CreateDCRenderTarget(&properties())?);
            }
            let dc = self.dc.clone().expect("just made");
            let bounds = RECT {
                left: 0,
                top: 0,
                right: size.0,
                bottom: size.1,
            };
            dc.BindDC(HDC(hdc as *mut _), &bounds)?;
            let target: ID2D1RenderTarget = dc.cast()?;
            let mut bitmaps = std::mem::take(&mut self.bitmaps);
            let drawn = self.draw(&target, &mut bitmaps, scale, list);
            self.bitmaps = bitmaps;
            if drawn.is_err() {
                // Start over next time.
                self.dc = None;
                self.bitmaps.clear();
            }
            drawn
        }
    }

    /// The same picture off screen, as RGBA.
    pub fn render_rgba(
        &mut self,
        size: (u32, u32),
        scale: f32,
        list: &[Draw],
    ) -> std::result::Result<Vec<u8>, String> {
        self.render_inner(size, scale, list)
            .map_err(|e| e.to_string())
    }

    fn render_inner(&mut self, size: (u32, u32), scale: f32, list: &[Draw]) -> Result<Vec<u8>> {
        unsafe {
            let bitmap = self.wic.CreateBitmap(
                size.0,
                size.1,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapCacheOnDemand,
            )?;
            let target = self
                .factory
                .CreateWicBitmapRenderTarget(&bitmap, &properties())?;
            self.draw(&target, &mut HashMap::new(), scale, list)?;
            let mut out = vec![0; (size.0 * size.1 * 4) as usize];
            bitmap.CopyPixels(std::ptr::null(), size.0 * 4, &mut out)?;
            for p in out.chunks_exact_mut(4) {
                p.swap(0, 2);
            }
            Ok(out)
        }
    }

    fn draw(
        &mut self,
        target: &ID2D1RenderTarget,
        bitmaps: &mut HashMap<String, ID2D1Bitmap>,
        scale: f32,
        list: &[Draw],
    ) -> Result<()> {
        unsafe {
            target.BeginDraw();
            target.SetTransform(&Matrix3x2 {
                M11: scale,
                M12: 0.0,
                M21: 0.0,
                M22: scale,
                M31: 0.0,
                M32: 0.0,
            });
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            target.Clear(Some(&colour([0, 0, 0, 255])));
            let mut clips = 0u32;
            let drawn = list
                .iter()
                .try_for_each(|item| self.one(target, bitmaps, item, &mut clips));
            while clips > 0 {
                target.PopAxisAlignedClip();
                clips -= 1;
            }
            let ended = target.EndDraw(None, None);
            drawn?;
            ended
        }
    }

    fn one(
        &mut self,
        target: &ID2D1RenderTarget,
        bitmaps: &mut HashMap<String, ID2D1Bitmap>,
        item: &Draw,
        clips: &mut u32,
    ) -> Result<()> {
        unsafe {
            match item {
                Draw::Box {
                    area,
                    radius,
                    fill,
                    stroke,
                } => {
                    let rounded = |area: Area, radius: f32| D2D1_ROUNDED_RECT {
                        rect: rect(area),
                        radiusX: radius,
                        radiusY: radius,
                    };
                    if let Some(c) = fill {
                        let brush = target.CreateSolidColorBrush(&colour(*c), None)?;
                        target.FillRoundedRectangle(&rounded(*area, *radius), &brush);
                    }
                    if let Some((c, width)) = stroke {
                        let brush = target.CreateSolidColorBrush(&colour(*c), None)?;
                        let half = width / 2.0;
                        let inside = [
                            area[0] + half,
                            area[1] + half,
                            area[2] - width,
                            area[3] - width,
                        ];
                        target.DrawRoundedRectangle(
                            &rounded(inside, (radius - half).max(0.0)),
                            &brush,
                            *width,
                            None,
                        );
                    }
                }
                Draw::Line {
                    from,
                    to,
                    width,
                    colour: c,
                } => {
                    let brush = target.CreateSolidColorBrush(&colour(*c), None)?;
                    target.DrawLine(
                        Vector2 {
                            X: from.0,
                            Y: from.1,
                        },
                        Vector2 { X: to.0, Y: to.1 },
                        &brush,
                        *width,
                        None,
                    );
                }
                Draw::Picture { area, radius, key } => {
                    let Some(pixels) = self.pictures.get(key) else {
                        return Ok(());
                    };
                    if !bitmaps.contains_key(key) {
                        let bitmap = target.CreateBitmap(
                            D2D_SIZE_U {
                                width: pixels.w,
                                height: pixels.h,
                            },
                            Some(pixels.bgra.as_ptr().cast()),
                            pixels.w * 4,
                            &D2D1_BITMAP_PROPERTIES {
                                pixelFormat: D2D1_PIXEL_FORMAT {
                                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                                },
                                dpiX: 96.0,
                                dpiY: 96.0,
                            },
                        )?;
                        bitmaps.insert(key.clone(), bitmap);
                    }
                    let [x, y, w, h] = *area;
                    let k = (w / pixels.w as f32).max(h / pixels.h as f32);
                    let brush = target.CreateBitmapBrush(&bitmaps[key], None, None)?;
                    brush.SetTransform(&Matrix3x2 {
                        M11: k,
                        M12: 0.0,
                        M21: 0.0,
                        M22: k,
                        M31: x + (w - pixels.w as f32 * k) / 2.0,
                        M32: y + (h - pixels.h as f32 * k) / 2.0,
                    });
                    target.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: rect(*area),
                            radiusX: *radius,
                            radiusY: *radius,
                        },
                        &brush,
                    );
                }
                Draw::Text {
                    area,
                    text,
                    face,
                    size,
                    weight,
                    colour: c,
                    align,
                } => self.text(target, *area, text, *face, *size, *weight, *c, *align)?,
                Draw::Clip(area) => {
                    target.PushAxisAlignedClip(&rect(*area), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    *clips += 1;
                }
                Draw::Unclip => {
                    if *clips > 0 {
                        target.PopAxisAlignedClip();
                        *clips -= 1;
                    }
                }
            }
            Ok(())
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        target: &ID2D1RenderTarget,
        area: Area,
        words: &str,
        face: Face,
        size: f32,
        weight: u16,
        c: Colour,
        align: Align,
    ) -> Result<()> {
        if words.is_empty() {
            return Ok(());
        }
        let font = match face {
            Face::Body => self.body.clone(),
            Face::Title => self.fonts.optical(&self.title, size)?,
        };
        let wide: Vec<u16> = words.encode_utf16().collect();
        unsafe {
            let format = self.dw.CreateTextFormat(
                &font.family,
                font.collection.as_ref(),
                DWRITE_FONT_WEIGHT(i32::from(weight)),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!(""),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            format.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            if let Some(fallback) = &font.fallback {
                format
                    .cast::<IDWriteTextFormat1>()?
                    .SetFontFallback(fallback)?;
            }
            let dots = self.dw.CreateEllipsisTrimmingSign(&format)?;
            format.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                },
                &dots,
            )?;
            let layout =
                self.dw
                    .CreateTextLayout(&wide, &format, area[2].max(1.0), area[3].max(1.0))?;
            let brush = target.CreateSolidColorBrush(&colour(c), None)?;
            target.DrawTextLayout(
                Vector2 {
                    X: area[0],
                    Y: area[1],
                },
                &layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
        Ok(())
    }
}
