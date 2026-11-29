//! A path as a curve: segments, the arc-length table and the frames.

use crate::bezier::Cubic;
use crate::recipe::{ControlPoint, PathError};
use crate::vec::{
    add, any_perp, cross, dot, is_finite, length, lerp, mul, perp, rotate_about, rotate_to, sub,
    unit, Vec3,
};

/// Samples per bezier segment in the arc-length table. Chord length of a
/// quarter circle at this density is within 1e-5 of the arc.
pub const SAMPLES_PER_SEGMENT: usize = 128;

/// The direction "up" starts from, and what an upright piece keeps.
pub const WORLD_UP: Vec3 = [0.0, 0.0, 1.0];

/// The frame of the path at one distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub position: Vec3,
    /// Unit tangent.
    pub forward: Vec3,
    /// Unit, perpendicular to `forward`, with the tilt applied.
    pub up: Vec3,
    /// Tilt applied to `up`, radians.
    pub tilt: f64,
    /// The per-point scale, interpolated.
    pub scale: f64,
}

impl Frame {
    /// `forward` crossed with `up`.
    pub fn right(&self) -> Vec3 {
        cross(self.forward, self.up)
    }
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    t: f64,
    s: f64,
    position: Vec3,
    tangent: Vec3,
    up: Vec3,
}

/// A built path: evaluate it by distance along the curve.
#[derive(Clone, Debug)]
pub struct Curve {
    segments: Vec<Cubic>,
    closed: bool,
    tilts: Vec<f64>,
    scales: Vec<f64>,
    samples: Vec<Sample>,
    starts: Vec<f64>,
    length: f64,
    twist: f64,
}

impl Curve {
    /// Builds the curve of `points`. Handles are offsets from their point.
    /// A closed path adds a segment from the last point to the first.
    pub fn new(points: &[ControlPoint], closed: bool) -> Result<Curve, PathError> {
        let n = points.len();
        if n < 2 {
            return Err(PathError::TooFewPoints { have: n });
        }
        for p in points {
            let ok = is_finite(p.position)
                && is_finite(p.handle_in)
                && is_finite(p.handle_out)
                && p.tilt.is_finite()
                && p.scale.is_finite();
            if !ok {
                return Err(PathError::NonFinite);
            }
        }
        let count = if closed { n } else { n - 1 };
        let mut segments = Vec::with_capacity(count);
        for i in 0..count {
            let a = &points[i];
            let b = &points[(i + 1) % n];
            segments.push(Cubic {
                p: [
                    a.position,
                    add(a.position, a.handle_out),
                    add(b.position, b.handle_in),
                    b.position,
                ],
            });
        }

        // The arc-length table: positions first, then tangents and frames.
        let per = SAMPLES_PER_SEGMENT + 1;
        let mut samples: Vec<Sample> = Vec::with_capacity(count * per);
        let mut starts = Vec::with_capacity(count);
        let mut s = 0.0;
        for seg in &segments {
            starts.push(s);
            let mut prev = seg.p[0];
            for k in 0..per {
                let t = k as f64 / SAMPLES_PER_SEGMENT as f64;
                let position = seg.point(t);
                if k > 0 {
                    s += length(sub(position, prev));
                }
                prev = position;
                samples.push(Sample {
                    t,
                    s,
                    position,
                    tangent: [0.0; 3],
                    up: [0.0; 3],
                });
            }
        }
        let total = s;
        if !(total > 1e-9) {
            return Err(PathError::ZeroLength);
        }

        // Tangents: the derivative, or the chord where the derivative
        // vanishes (a handle on its point).
        let mut last_tangent = [1.0, 0.0, 0.0];
        for i in 0..samples.len() {
            let seg = i / per;
            let k = i % per;
            let derived = unit(segments[seg].derivative(samples[i].t));
            let tangent = match derived {
                Some(t) => t,
                None => {
                    let chord = if k + 1 < per {
                        sub(samples[i + 1].position, samples[i].position)
                    } else {
                        sub(samples[i].position, samples[i - 1].position)
                    };
                    unit(chord).unwrap_or(last_tangent)
                }
            };
            samples[i].tangent = tangent;
            last_tangent = tangent;
        }

        // Rotation-minimising frames by double reflection.
        let t0 = samples[0].tangent;
        samples[0].up = perp(WORLD_UP, t0).unwrap_or_else(|| any_perp(t0));
        for i in 1..samples.len() {
            let a = samples[i - 1];
            let b = samples[i];
            let next = transport(a.up, a.position, a.tangent, b.position, b.tangent);
            samples[i].up = perp(next, b.tangent).unwrap_or_else(|| any_perp(b.tangent));
        }

        // A closed path ends where it began: spread the leftover twist over
        // its length so the last frame meets the first.
        let mut twist = 0.0;
        if closed {
            let first = samples[0];
            let last = samples[samples.len() - 1];
            let carried = rotate_to(last.up, last.tangent, first.tangent);
            let carried = perp(carried, first.tangent).unwrap_or(first.up);
            twist = dot(cross(first.up, carried), first.tangent).atan2(dot(first.up, carried));
            for sample in samples.iter_mut() {
                let turned = rotate_about(sample.up, sample.tangent, -twist * sample.s / total);
                sample.up = perp(turned, sample.tangent).unwrap_or(sample.up);
            }
        }

        Ok(Curve {
            segments,
            closed,
            tilts: points.iter().map(|p| p.tilt.to_radians()).collect(),
            scales: points.iter().map(|p| p.scale).collect(),
            samples,
            starts,
            length: total,
            twist,
        })
    }

    /// Total arc length, closing segment included.
    pub fn length(&self) -> f64 {
        self.length
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Number of bezier segments.
    pub fn segment_count(&self) -> usize {
        self.segments.len()
    }

    /// Twist the rotation-minimising frame gathered round a closed loop,
    /// radians, before it was spread out. Zero for an open path.
    pub fn loop_twist(&self) -> f64 {
        self.twist
    }

    /// The frame at distance `s` along the path. A closed path wraps; an
    /// open one clamps to its ends.
    pub fn frame_at(&self, s: f64) -> Frame {
        let n = self.tilts.len();
        let s = if self.closed {
            s.rem_euclid(self.length)
        } else {
            s.clamp(0.0, self.length)
        };
        let nseg = self.segments.len();
        let j = match self.starts.partition_point(|&a| a <= s) {
            0 => 0,
            k => (k - 1).min(nseg - 1),
        };
        let per = SAMPLES_PER_SEGMENT + 1;
        let slice = &self.samples[j * per..(j + 1) * per];
        let idx = slice
            .partition_point(|x| x.s <= s)
            .saturating_sub(1)
            .min(SAMPLES_PER_SEGMENT - 1);
        let a = &slice[idx];
        let b = &slice[idx + 1];
        let span = b.s - a.s;
        let f = if span > 1e-15 {
            ((s - a.s) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let t = a.t + (b.t - a.t) * f;
        let seg = &self.segments[j];
        let position = seg.point(t);
        let forward = unit(seg.derivative(t))
            .or_else(|| unit(lerp(a.tangent, b.tangent, f)))
            .unwrap_or(a.tangent);
        let carried = lerp(a.up, b.up, f);
        let base = perp(carried, forward)
            .or_else(|| perp(a.up, forward))
            .unwrap_or_else(|| any_perp(forward));

        let seg_end = if j + 1 < nseg {
            self.starts[j + 1]
        } else {
            self.length
        };
        let seg_len = seg_end - self.starts[j];
        let frac = if seg_len > 1e-15 {
            ((s - self.starts[j]) / seg_len).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (i0, i1) = (j % n, (j + 1) % n);
        let tilt = self.tilts[i0] + (self.tilts[i1] - self.tilts[i0]) * frac;
        let scale = self.scales[i0] + (self.scales[i1] - self.scales[i0]) * frac;
        Frame {
            position,
            forward,
            up: rotate_about(base, forward, tilt),
            tilt,
            scale,
        }
    }

    /// `count` frames at even arc length. An open path puts the first at
    /// its start and the last at its end (one frame sits in the middle); a
    /// closed one does not repeat its start.
    pub fn even_frames(&self, count: usize) -> Vec<Frame> {
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let s = if self.closed {
                self.length * i as f64 / count as f64
            } else if count == 1 {
                self.length * 0.5
            } else {
                self.length * i as f64 / (count - 1) as f64
            };
            out.push(self.frame_at(s));
        }
        out
    }
}

/// Carries the unit `up`, perpendicular to `t0` at `p0`, to `p1` with
/// tangent `t1` by two reflections (Wang et al., "Computation of rotation
/// minimizing frames"). Coincident points turn it by the shortest rotation
/// from `t0` to `t1`.
fn transport(up: Vec3, p0: Vec3, t0: Vec3, p1: Vec3, t1: Vec3) -> Vec3 {
    let v1 = sub(p1, p0);
    let c1 = dot(v1, v1);
    if c1 < 1e-20 {
        return rotate_to(up, t0, t1);
    }
    let r_l = sub(up, mul(v1, 2.0 / c1 * dot(v1, up)));
    let t_l = sub(t0, mul(v1, 2.0 / c1 * dot(v1, t0)));
    let v2 = sub(t1, t_l);
    let c2 = dot(v2, v2);
    if c2 < 1e-20 {
        return r_l;
    }
    sub(r_l, mul(v2, 2.0 / c2 * dot(v2, r_l)))
}
