//! Real letter outlines for the Outline look (`-webkit-text-stroke`): the
//! laid-out line's glyph shapes as one geometry, overlaps merged, so it can
//! be stroked as a smooth line.

use std::cell::RefCell;
use std::ffi::c_void;

use windows::Win32::Graphics::Direct2D::Common::D2D1_FILL_MODE_WINDING;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{BOOL, IUnknown, Interface, Ref, Result, implement};
use windows_numerics::Matrix3x2;

/// Collects each glyph run's outline, moved to its place in the layout.
#[implement(IDWriteTextRenderer)]
struct Collector {
    factory: ID2D1Factory1,
    runs: std::rc::Rc<RefCell<Vec<Option<ID2D1Geometry>>>>,
}

impl IDWritePixelSnapping_Impl for Collector_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> Result<BOOL> {
        Ok(true.into())
    }

    fn GetCurrentTransform(&self, _: *const c_void, transform: *mut DWRITE_MATRIX) -> Result<()> {
        // SAFETY: DirectWrite passes a valid out pointer.
        unsafe {
            *transform = DWRITE_MATRIX {
                m11: 1.0,
                m22: 1.0,
                ..Default::default()
            };
        }
        Ok(())
    }

    fn GetPixelsPerDip(&self, _: *const c_void) -> Result<f32> {
        Ok(1.0)
    }
}

impl IDWriteTextRenderer_Impl for Collector_Impl {
    fn DrawGlyphRun(
        &self,
        _: *const c_void,
        x: f32,
        y: f32,
        _: DWRITE_MEASURING_MODE,
        run: *const DWRITE_GLYPH_RUN,
        _: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        // SAFETY: the run and its arrays are valid for this call; the font
        // face is borrowed, not taken.
        unsafe {
            let run = &*run;
            let Some(face) = run.fontFace.as_ref() else {
                return Ok(());
            };
            let path = ID2D1Factory::CreatePathGeometry(&self.factory)?;
            let sink = path.Open()?;
            if run.glyphCount > 0 {
                face.GetGlyphRunOutline(
                    run.fontEmSize,
                    run.glyphIndices,
                    Some(run.glyphAdvances),
                    Some(run.glyphOffsets),
                    run.glyphCount,
                    run.isSideways.as_bool(),
                    run.bidiLevel % 2 == 1,
                    &sink,
                )?;
            }
            sink.Close()?;
            let moved = ID2D1Factory::CreateTransformedGeometry(
                &self.factory,
                &path,
                &Matrix3x2::translation(x, y),
            )?;
            self.runs.borrow_mut().push(Some(moved.cast()?));
        }
        Ok(())
    }

    fn DrawUnderline(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: *const DWRITE_UNDERLINE,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        Ok(())
    }

    fn DrawStrikethrough(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: *const DWRITE_STRIKETHROUGH,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        Ok(())
    }

    fn DrawInlineObject(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: Ref<IDWriteInlineObject>,
        _: BOOL,
        _: BOOL,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        Ok(())
    }
}

/// The outline of every letter in `layout`, drawn with its top-left at
/// (`x`, `y`). Variable fonts draw letters as overlapping pieces, so the
/// pieces are merged: no lines inside a letter.
pub(super) fn geometry(
    factory: &ID2D1Factory1,
    layout: &IDWriteTextLayout,
    (x, y): (f32, f32),
) -> Result<ID2D1PathGeometry> {
    let runs = std::rc::Rc::new(RefCell::new(Vec::new()));
    let renderer: IDWriteTextRenderer = Collector {
        factory: factory.clone(),
        runs: runs.clone(),
    }
    .into();
    // SAFETY: the renderer and layout outlive the call.
    unsafe {
        layout.Draw(None, &renderer, x, y)?;
        let group =
            ID2D1Factory::CreateGeometryGroup(factory, D2D1_FILL_MODE_WINDING, &runs.borrow())?;
        let merged = ID2D1Factory::CreatePathGeometry(factory)?;
        let sink = merged.Open()?;
        group.Outline(None, 0.1, &sink)?;
        sink.Close()?;
        Ok(merged)
    }
}
