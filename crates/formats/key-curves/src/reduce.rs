//! Keys from samples, for a recorded take.

use crate::{Curve, Key, Problem, Value};

impl<V: Value> Curve<V> {
    /// A curve of straight lines through samples `step` apart, with as few
    /// keys as keep every part of every sample within `tolerance` of the
    /// line. The first and last samples are always keys, and every key is a
    /// sample. One pass, so a long take costs no more a sample than a short
    /// one.
    pub fn from_samples(
        from: f64,
        step: f64,
        samples: &[V],
        tolerance: V,
    ) -> Result<Self, Problem> {
        if step.is_nan() || step <= 0.0 {
            return Err(Problem::NotFinite { at: from });
        }
        let time = |i: usize| from + step * i as f64;
        let slope = |a: usize, b: usize, p: usize, off: f64| {
            (samples[b].part(p) + off - samples[a].part(p)) / (b - a) as f64
        };
        let mut picked = Vec::new();
        let mut anchor = 0;
        while anchor < samples.len() {
            picked.push(anchor);
            // For each part, the slopes that pass near enough to every
            // sample since the anchor. A sample whose own line is among
            // them can be the next key, and so can every sample before it.
            let mut reach = samples.len() - 1;
            for p in 0..V::PARTS {
                let off = tolerance.part(p).max(0.0);
                let (mut low, mut high) = (f64::NEG_INFINITY, f64::INFINITY);
                for i in anchor + 1..=reach {
                    let line = slope(anchor, i, p, 0.0);
                    if line < low || line > high {
                        reach = i - 1;
                        break;
                    }
                    low = low.max(slope(anchor, i, p, -off));
                    high = high.min(slope(anchor, i, p, off));
                }
            }
            if reach <= anchor {
                break;
            }
            anchor = reach;
        }
        Self::new(
            picked
                .into_iter()
                .map(|i| Key::new(time(i), samples[i]))
                .collect(),
        )
    }
}
