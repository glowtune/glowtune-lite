//! A place the user chose on the screen, for the clock and the art card: the
//! middle of what is seen, in ten-thousandths of the screen's width and height,
//! so it holds on a screen of any size.

use crate::SceneBox;

/// The whole width or height.
pub const WHOLE: u16 = 10_000;

/// The top left of a box of `size` centred on `at`, kept on the screen.
pub(crate) fn placed(place: SceneBox, size: (f32, f32), at: [u16; 2]) -> (f32, f32) {
    let one = |screen: u32, size: f32, at: u16| {
        let screen = screen as f32;
        (screen * f32::from(at.min(WHOLE)) / f32::from(WHOLE) - size / 2.0)
            .min(screen - size)
            .max(0.0)
            .round()
    };
    (
        one(place.width, size.0, at[0]),
        one(place.height, size.1, at[1]),
    )
}

/// The factor to draw at for a chosen size (per cent), made smaller if what
/// is seen (`natural`, at the usual size) wouldn't fit on the screen.
pub(crate) fn factor(place: SceneBox, natural: (f32, f32), size: u16) -> f32 {
    let want = f32::from(size.clamp(*crate::SIZES.start(), *crate::SIZES.end())) / 100.0;
    if want <= 1.0 {
        return want;
    }
    let fits =
        (place.width as f32 / natural.0.max(1.0)).min(place.height as f32 / natural.1.max(1.0));
    // Room to spare for the tape, the tilt and the pages that reach past it.
    want.min((fits * 0.9).max(1.0))
}

/// The place to save for something seen at `[left, top, width, height]`.
pub fn spot_of(place: SceneBox, [x, y, w, h]: [f32; 4]) -> [u16; 2] {
    let one = |screen: u32, middle: f32| {
        (middle / screen.max(1) as f32 * f32::from(WHOLE))
            .round()
            .clamp(0.0, f32::from(WHOLE)) as u16
    };
    [
        one(place.width, x + w / 2.0),
        one(place.height, y + h / 2.0),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_never_outgrows_the_screen() {
        let place = SceneBox {
            x: 0,
            y: 0,
            width: 1000,
            height: 1000,
            scale: 1.0,
        };
        assert_eq!(factor(place, (100.0, 100.0), 100), 1.0);
        assert_eq!(factor(place, (100.0, 100.0), 250), 2.5);
        assert_eq!(factor(place, (500.0, 100.0), 300), 1.8);
        // Out of range, and a thing already as wide as the screen.
        assert_eq!(factor(place, (100.0, 100.0), 9), 0.5);
        assert_eq!(factor(place, (100.0, 100.0), 9000), 3.0);
        assert_eq!(factor(place, (990.0, 100.0), 200), 1.0);
    }

    #[test]
    fn a_place_comes_back_where_it_was_on_any_screen() {
        for (width, height) in [(2560, 1440), (1920, 1080), (3840, 2160), (1080, 1920)] {
            let place = SceneBox {
                x: 0,
                y: 0,
                width,
                height,
                scale: 1.0,
            };
            let size = (400.0, 300.0);
            for (x, y) in [(0.0, 0.0), (123.0, 456.0), (width as f32 - 400.0, 780.0)] {
                let at = spot_of(place, [x, y, size.0, size.1]);
                let (nx, ny) = placed(place, size, at);
                assert!((nx - x).abs() <= 1.0 && (ny - y).abs() <= 1.0, "{x},{y}");
            }
            // Never off the screen, wherever it was saved.
            for at in [[0, 0], [WHOLE, WHOLE], [u16::MAX, u16::MAX]] {
                let (x, y) = placed(place, size, at);
                assert!(x >= 0.0 && x + size.0 <= width as f32);
                assert!(y >= 0.0 && y + size.1 <= height as f32);
            }
        }
    }
}
