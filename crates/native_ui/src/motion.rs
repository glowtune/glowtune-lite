//! The timing curves the web pages use, so native windows move the same way.
//!
//! CSS `cubic-bezier(x1, y1, x2, y2)`: x is time, y is progress. y may leave
//! 0..1 (an overshoot like `0.3, 1.25`); callers clamp only what can't
//! overshoot (opacity), never the transform.

/// A CSS `cubic-bezier()` timing function.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bezier {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

/// CSS `ease`.
pub const EASE: Bezier = Bezier::new(0.25, 0.1, 0.25, 1.0);

impl Bezier {
    pub const fn new(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        Self { x1, y1, x2, y2 }
    }

    /// Progress at time `t` (0..1, clamped); the result may overshoot.
    pub fn at(&self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        if t == 0.0 || t == 1.0 {
            return t;
        }
        let s = self.solve_x(t);
        curve(s, self.y1, self.y2)
    }

    /// The curve parameter whose x is `x` (Newton, then bisection).
    fn solve_x(&self, x: f32) -> f32 {
        let mut s = x;
        for _ in 0..8 {
            let err = curve(s, self.x1, self.x2) - x;
            if err.abs() < 1e-6 {
                return s;
            }
            let d = slope(s, self.x1, self.x2);
            if d.abs() < 1e-6 {
                break;
            }
            s -= err / d;
        }
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        s = x;
        for _ in 0..40 {
            let v = curve(s, self.x1, self.x2);
            if (v - x).abs() < 1e-6 {
                break;
            }
            if v < x {
                lo = s;
            } else {
                hi = s;
            }
            s = (lo + hi) / 2.0;
        }
        s
    }
}

/// One coordinate of the bezier from (0,0) to (1,1) with control values a, b.
fn curve(s: f32, a: f32, b: f32) -> f32 {
    let u = 1.0 - s;
    3.0 * u * u * s * a + 3.0 * u * s * s * b + s * s * s
}

fn slope(s: f32, a: f32, b: f32) -> f32 {
    let u = 1.0 - s;
    3.0 * u * u * a + 6.0 * u * s * (b - a) + 3.0 * s * s * (1.0 - b)
}

/// Linear blend.
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ends_are_exact() {
        for b in [EASE, Bezier::new(0.2, 0.9, 0.3, 1.25)] {
            assert_eq!(b.at(0.0), 0.0);
            assert_eq!(b.at(1.0), 1.0);
        }
    }

    #[test]
    fn linear_is_identity() {
        let l = Bezier::new(0.0, 0.0, 1.0, 1.0);
        for i in 0..=10 {
            let t = i as f32 / 10.0;
            assert!((l.at(t) - t).abs() < 1e-4);
        }
    }

    #[test]
    fn ease_matches_browser_values() {
        // Reference values of CSS `ease` (from the spec's curve).
        assert!((EASE.at(0.5) - 0.8024).abs() < 1e-3);
        assert!((EASE.at(0.25) - 0.4094).abs() < 1e-3);
    }

    #[test]
    fn overshoot_is_kept() {
        let pop = Bezier::new(0.2, 0.9, 0.3, 1.25);
        let peak = (1..100)
            .map(|i| pop.at(i as f32 / 100.0))
            .fold(0.0, f32::max);
        assert!(peak > 1.02, "peak {peak}");
    }
}
