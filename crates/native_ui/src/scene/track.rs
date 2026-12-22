//! CSS keyframe animations as data, so the same numbers drive both the
//! compositor (DirectComposition animations: Windows moves the layers, the
//! app draws nothing) and the offscreen check renders (evaluated at a time).
//!
//! Only what the scene uses: piecewise-linear keyframes (the page's
//! `steps(N)` with N ≈ 24 a second reads as linear), looping, optionally
//! `alternate`.

use windows::Win32::Graphics::DirectComposition::{IDCompositionAnimation, IDCompositionDevice};
use windows::core::Result;

#[derive(Debug, Clone)]
pub(crate) struct Track {
    /// One pass, seconds.
    pub period: f64,
    /// `animation-direction: alternate` (there and back = 2 periods).
    pub alternate: bool,
    /// (offset 0..1 of the period, value)
    pub keys: Vec<(f64, f32)>,
}

impl Track {
    pub fn new(period: f64, alternate: bool, keys: &[(f64, f32)]) -> Self {
        Self {
            period,
            alternate,
            keys: keys.to_vec(),
        }
    }

    /// The same value all the time.
    pub fn still(v: f32) -> Self {
        Self::new(1.0, false, &[(0.0, v), (1.0, v)])
    }

    /// From `a` to `b` over `period`, back and forth.
    pub fn swing(period: f64, a: f32, b: f32) -> Self {
        Self::new(period, true, &[(0.0, a), (1.0, b)])
    }

    fn at_offset(&self, f: f64) -> f32 {
        let k = &self.keys;
        if f <= k[0].0 {
            return k[0].1;
        }
        for w in k.windows(2) {
            let ((t0, v0), (t1, v1)) = (w[0], w[1]);
            if f <= t1 {
                let u = if t1 > t0 { (f - t0) / (t1 - t0) } else { 1.0 };
                return v0 + (v1 - v0) * u as f32;
            }
        }
        k[k.len() - 1].1
    }

    /// Value `t` seconds after the animation started.
    pub fn at(&self, t: f64) -> f32 {
        let t = t.max(0.0);
        if self.alternate {
            let cycle = t % (2.0 * self.period);
            let f = if cycle <= self.period {
                cycle / self.period
            } else {
                2.0 - cycle / self.period
            };
            self.at_offset(f)
        } else {
            self.at_offset((t % self.period) / self.period)
        }
    }

    pub fn is_still(&self) -> bool {
        self.keys.iter().all(|&(_, v)| v == self.keys[0].1)
    }

    /// A DirectComposition animation of this track, already `elapsed`
    /// seconds in (so a re-committed scene carries on where it was). The
    /// whole loop is described once and repeated by the compositor.
    pub fn animation(
        &self,
        dev: &IDCompositionDevice,
        elapsed: f64,
    ) -> Result<IDCompositionAnimation> {
        unsafe {
            let a = dev.CreateAnimation()?;
            let full = if self.alternate {
                2.0 * self.period
            } else {
                self.period
            };
            // One full loop of segments, starting at `elapsed` into it.
            let mut segs: Vec<(f64, f64, f32, f32)> = Vec::new(); // (start, end, v0, v1) in loop time
            let mut push = |t0: f64, t1: f64, v0: f32, v1: f32| segs.push((t0, t1, v0, v1));
            for w in self.keys.windows(2) {
                let ((o0, v0), (o1, v1)) = (w[0], w[1]);
                push(o0 * self.period, o1 * self.period, v0, v1);
            }
            if self.alternate {
                for w in self.keys.windows(2).rev() {
                    let ((o0, v0), (o1, v1)) = (w[0], w[1]);
                    push((2.0 - o1) * self.period, (2.0 - o0) * self.period, v1, v0);
                }
            }
            let phase = elapsed.max(0.0) % full;
            // Rotate the loop so it starts at `phase`: the tail first, then
            // the head, then repeat that whole rotated loop.
            let mut offset = 0.0;
            let add = |t0: f64, t1: f64, v0: f32, v1: f32, offset: &mut f64| -> Result<()> {
                if t1 <= t0 {
                    return Ok(());
                }
                let slope = (v1 - v0) / (t1 - t0) as f32;
                a.AddCubic(*offset, v0, slope, 0.0, 0.0)?;
                *offset += t1 - t0;
                Ok(())
            };
            for &(t0, t1, v0, v1) in &segs {
                if t1 <= phase {
                    continue;
                }
                let s = t0.max(phase);
                let vs = v0 + (v1 - v0) * ((s - t0) / (t1 - t0)) as f32;
                add(s, t1, vs, v1, &mut offset)?;
            }
            for &(t0, t1, v0, v1) in &segs {
                if t0 >= phase {
                    break;
                }
                let e = t1.min(phase);
                let ve = v0 + (v1 - v0) * ((e - t0) / (t1 - t0)) as f32;
                add(t0, e, v0, ve, &mut offset)?;
            }
            a.AddRepeat(full, full)?;
            Ok(a)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Track;

    #[test]
    fn evaluates_like_css() {
        let s = Track::swing(10.0, 0.0, 1.0);
        assert_eq!(s.at(0.0), 0.0);
        assert!((s.at(5.0) - 0.5).abs() < 1e-6);
        assert!((s.at(10.0) - 1.0).abs() < 1e-6);
        assert!((s.at(15.0) - 0.5).abs() < 1e-6);
        assert!((s.at(20.0) - 0.0).abs() < 1e-6);
        let loop4 = Track::new(
            8.0,
            false,
            &[(0.0, 0.0), (0.25, 4.0), (0.5, 0.0), (1.0, 8.0)],
        );
        assert!((loop4.at(1.0) - 2.0).abs() < 1e-6);
        assert!((loop4.at(3.0) - 2.0).abs() < 1e-6);
        assert!((loop4.at(6.0) - 4.0).abs() < 1e-6);
        assert!((loop4.at(9.0) - 2.0).abs() < 1e-6);
    }
}
