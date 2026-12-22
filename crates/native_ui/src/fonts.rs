//! Text formats for the theme's UI font, matching the web pages' font stacks
//! (`FONT_STACKS` in `app/src/lib/theme.svelte.ts`).
//!
//! The two bundled fonts (Instrument Sans, Bricolage Grotesque) ship as the
//! same WOFF2 subset files the web pages use: "latin" plus "latin-ext". The
//! browser picks the file by `unicode-range`; DirectWrite doesn't, so the
//! latin-ext file is wired in as a font-fallback mapping for its ranges,
//! chained in front of the system fallback (emoji, Gurmukhi...).

use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, Result};

const INSTRUMENT: &[u8] = include_bytes!("../fonts/instrument-sans-latin-standard-normal.woff2");
const INSTRUMENT_EXT: &[u8] =
    include_bytes!("../fonts/instrument-sans-latin-ext-standard-normal.woff2");
const BRICOLAGE: &[u8] = include_bytes!("../fonts/bricolage-grotesque-latin-standard-normal.woff2");
const BRICOLAGE_EXT: &[u8] =
    include_bytes!("../fonts/bricolage-grotesque-latin-ext-standard-normal.woff2");

/// `unicode-range` of the fontsource latin-ext subset (same for both fonts).
const LATIN_EXT: &[(u32, u32)] = &[
    (0x0100, 0x02BA),
    (0x02BD, 0x02C5),
    (0x02C7, 0x02CC),
    (0x02CE, 0x02D7),
    (0x02DD, 0x02FF),
    (0x0304, 0x0304),
    (0x0308, 0x0308),
    (0x0329, 0x0329),
    (0x1D00, 0x1DBF),
    (0x1E00, 0x1E9F),
    (0x1EF2, 0x1EFF),
    (0x2020, 0x2020),
    (0x20A0, 0x20AB),
    (0x20AD, 0x20C0),
    (0x2113, 0x2113),
    (0x2C60, 0x2C7F),
    (0xA720, 0xA7FF),
];

/// A loaded font choice: where to find it and how to set its weight.
#[derive(Clone)]
pub(crate) struct UiFont {
    pub family: HSTRING,
    /// `None` = the system collection.
    pub collection: Option<IDWriteFontCollection>,
    pub fallback: Option<IDWriteFontFallback>,
    /// The variable faces of this choice (main + latin-ext subset). Only
    /// characters they contain get the exact `wght` axis value; anything
    /// else falls back like CSS does (Gurmukhi → Nirmala UI Bold). Empty for
    /// fonts without a weight axis.
    pub variable: Vec<IDWriteFont>,
    /// The bundled font's name, when it has other optical sizes to load.
    bundled: Option<&'static str>,
}

impl UiFont {
    /// Whether one of the variable faces draws `c`.
    pub fn covers(&self, c: char) -> bool {
        self.variable
            .iter()
            .any(|f| unsafe { f.HasCharacter(c as u32) }.is_ok_and(|b| b.as_bool()))
    }
}

/// Keeps the in-memory font loader registered while fonts are in use.
pub(crate) struct Fonts {
    dw: IDWriteFactory5,
    loader: IDWriteInMemoryFontFileLoader,
    instrument: Option<(IDWriteFontCollection, IDWriteFontCollection)>,
    bricolage: Option<(IDWriteFontCollection, IDWriteFontCollection)>,
    /// Bricolage's two files, and the collections made from them per size.
    bricolage_files: Option<(IDWriteFontFile, IDWriteFontFile)>,
    sized: Vec<(u32, (IDWriteFontCollection, IDWriteFontCollection))>,
}

impl Fonts {
    pub fn new(dw: &IDWriteFactory5) -> Result<Self> {
        unsafe {
            let loader = dw.CreateInMemoryFontFileLoader()?;
            dw.RegisterFontFileLoader(&loader)?;
            Ok(Self {
                dw: dw.clone(),
                loader,
                instrument: None,
                bricolage: None,
                bricolage_files: None,
                sized: Vec::new(),
            })
        }
    }

    /// `font` cut for text `px` tall (`font-optical-sizing`). Only Bricolage
    /// has optical sizes; anything else comes back as it was.
    pub fn optical(&mut self, font: &UiFont, px: f32) -> Result<UiFont> {
        if font.bundled != Some("Bricolage Grotesque") {
            return Ok(font.clone());
        }
        // The axis runs 12..96; steps of 4 keep the list of cuts short.
        let size = ((px / 4.0).round() as u32 * 4).clamp(12, 96);
        if !self.sized.iter().any(|(s, _)| *s == size) {
            if self.bricolage_files.is_none() {
                self.bricolage_files = Some((
                    font_file(&self.dw, &self.loader, BRICOLAGE)?,
                    font_file(&self.dw, &self.loader, BRICOLAGE_EXT)?,
                ));
            }
            let (main, ext) = self.bricolage_files.as_ref().expect("just loaded");
            let pair = (
                sized_collection(&self.dw, main, size as f32)?,
                sized_collection(&self.dw, ext, size as f32)?,
            );
            self.sized.push((size, pair));
        }
        let (main, ext) = &self
            .sized
            .iter()
            .find(|(s, _)| *s == size)
            .expect("just made")
            .1;
        bundled_font("Bricolage Grotesque", &self.dw, main, ext)
    }

    /// The font the web page would use for the theme font `name`.
    pub fn ui_font(&mut self, name: &str) -> Result<UiFont> {
        match name {
            "Instrument Sans" | "Bricolage Grotesque" => {
                let (main, ext) = match name {
                    "Instrument Sans" => (INSTRUMENT, INSTRUMENT_EXT),
                    _ => (BRICOLAGE, BRICOLAGE_EXT),
                };
                let slot = if name == "Instrument Sans" {
                    &mut self.instrument
                } else {
                    &mut self.bricolage
                };
                if slot.is_none() {
                    let a = collection(&self.dw, &self.loader, main)?;
                    let b = collection(&self.dw, &self.loader, ext)?;
                    *slot = Some((a, b));
                }
                let (main, ext) = slot.clone().expect("just loaded");
                let name = if name == "Instrument Sans" {
                    "Instrument Sans"
                } else {
                    "Bricolage Grotesque"
                };
                bundled_font(name, &self.dw, &main, &ext)
            }
            // "Segoe UI Variable Text", "Segoe UI", system-ui
            "Segoe UI" => Ok(system_or_segoe(&self.dw, "Segoe UI Variable Text")),
            // Georgia, "Times New Roman", serif
            "Georgia" => Ok(system_or_segoe(&self.dw, "Georgia")),
            // A font the user typed: itself if installed, else system-ui.
            other => Ok(system_or_segoe(&self.dw, other)),
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        unsafe {
            let _ = self.dw.UnregisterFontFileLoader(&self.loader);
        }
    }
}

/// An installed family, or Segoe UI Variable Text (what `system-ui` is on
/// Windows 11) when it isn't installed.
fn system_or_segoe(dw: &IDWriteFactory5, name: &str) -> UiFont {
    let mut coll = None;
    unsafe {
        IDWriteFactory::GetSystemFontCollection(dw, &mut coll, false).ok();
    }
    let find = |n: &str| {
        coll.as_ref().and_then(|c| unsafe {
            let (mut i, mut found) = (0u32, BOOL(0));
            (c.FindFamilyName(&HSTRING::from(n), &mut i, &mut found)
                .is_ok()
                && found.as_bool())
            .then_some(i)
        })
    };
    let (family, index) = match find(name) {
        Some(i) => (name, Some(i)),
        None => ("Segoe UI Variable Text", find("Segoe UI Variable Text")),
    };
    let variable = match (family.starts_with("Segoe UI Variable"), &coll, index) {
        (true, Some(c), Some(i)) => first_font(c, i).into_iter().collect(),
        _ => Vec::new(),
    };
    UiFont {
        family: HSTRING::from(family),
        collection: None,
        fallback: None,
        variable,
        bundled: None,
    }
}

/// A bundled font from its two subset collections.
fn bundled_font(
    name: &'static str,
    dw: &IDWriteFactory5,
    main: &IDWriteFontCollection,
    ext: &IDWriteFontCollection,
) -> Result<UiFont> {
    let family = first_family(main)?;
    let ext_family = first_family(ext)?;
    Ok(UiFont {
        family,
        fallback: Some(ext_fallback(dw, ext, &ext_family)?),
        variable: vec![first_font(main, 0)?, first_font(ext, 0)?],
        collection: Some(main.clone()),
        bundled: Some(name),
    })
}

/// A collection of one font at optical size `size`. DirectWrite keeps the
/// optical size of the instance it matched and ignores requests to change it,
/// so each size needs its own.
fn sized_collection(
    dw: &IDWriteFactory5,
    file: &IDWriteFontFile,
    size: f32,
) -> Result<IDWriteFontCollection> {
    unsafe {
        let factory: IDWriteFactory6 = dw.cast()?;
        let reference = factory.CreateFontFaceReference(
            file,
            0,
            DWRITE_FONT_SIMULATIONS_NONE,
            &[DWRITE_FONT_AXIS_VALUE {
                axisTag: DWRITE_FONT_AXIS_TAG_OPTICAL_SIZE,
                value: size,
            }],
        )?;
        let builder = dw.CreateFontSetBuilder()?;
        builder.AddFontFaceReference2(&reference.cast::<IDWriteFontFaceReference>()?)?;
        let set = builder.CreateFontSet()?;
        let coll: IDWriteFontCollection1 = dw.CreateFontCollectionFromFontSet(&set)?;
        coll.cast()
    }
}

/// One WOFF2 file as its own font collection.
fn collection(
    dw: &IDWriteFactory5,
    loader: &IDWriteInMemoryFontFileLoader,
    woff2: &[u8],
) -> Result<IDWriteFontCollection> {
    let file = font_file(dw, loader, woff2)?;
    unsafe {
        let builder = dw.CreateFontSetBuilder()?;
        builder.AddFontFile(&file)?;
        let set = builder.CreateFontSet()?;
        let coll: IDWriteFontCollection1 = dw.CreateFontCollectionFromFontSet(&set)?;
        coll.cast()
    }
}

/// One WOFF2 file, unpacked into DirectWrite's memory.
fn font_file(
    dw: &IDWriteFactory5,
    loader: &IDWriteInMemoryFontFileLoader,
    woff2: &[u8],
) -> Result<IDWriteFontFile> {
    unsafe {
        let stream = dw.UnpackFontFile(
            DWRITE_CONTAINER_TYPE_WOFF2,
            woff2.as_ptr().cast(),
            woff2.len() as u32,
        )?;
        let size = stream.GetFileSize()?;
        let mut start = std::ptr::null_mut();
        let mut ctx = std::ptr::null_mut();
        stream.ReadFileFragment(&mut start, 0, size, &mut ctx)?;
        let bytes = std::slice::from_raw_parts(start.cast::<u8>(), size as usize).to_vec();
        stream.ReleaseFileFragment(ctx);
        // No owner: DirectWrite copies the bytes.
        let file = loader.CreateInMemoryFontFileReference(
            dw,
            bytes.as_ptr().cast(),
            bytes.len() as u32,
            None,
        )?;
        Ok(file)
    }
}

fn first_font(coll: &IDWriteFontCollection, family: u32) -> Result<IDWriteFont> {
    unsafe {
        coll.GetFontFamily(family)?.GetFirstMatchingFont(
            DWRITE_FONT_WEIGHT_BOLD,
            DWRITE_FONT_STRETCH_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
        )
    }
}

fn first_family(coll: &IDWriteFontCollection) -> Result<HSTRING> {
    unsafe {
        let names = coll.GetFontFamily(0)?.GetFamilyNames()?;
        let len = names.GetStringLength(0)?;
        let mut buf = vec![0u16; len as usize + 1];
        names.GetString(0, &mut buf)?;
        buf.truncate(len as usize);
        Ok(HSTRING::from_wide(&buf))
    }
}

/// latin-ext ranges → the ext subset, then the system's own fallback.
fn ext_fallback(
    dw: &IDWriteFactory5,
    ext: &IDWriteFontCollection,
    family: &HSTRING,
) -> Result<IDWriteFontFallback> {
    unsafe {
        let builder = dw.CreateFontFallbackBuilder()?;
        let ranges: Vec<DWRITE_UNICODE_RANGE> = LATIN_EXT
            .iter()
            .map(|&(first, last)| DWRITE_UNICODE_RANGE { first, last })
            .collect();
        let names = [family.as_ptr()];
        builder.AddMapping(&ranges, &names, ext, PCWSTR::null(), PCWSTR::null(), 1.0)?;
        builder.AddMappings(&dw.GetSystemFontFallback()?)?;
        builder.CreateFontFallback()
    }
}
