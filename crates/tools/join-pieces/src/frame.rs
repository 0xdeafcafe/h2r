//! The frame a connection is made in: laid from one edge to the other, so
//! that where it meets each is a number.

use mesh_edit::math::{Vec3, add, cross, dot, normalize, scale, sub};
use serde::Serialize;

use crate::lip::{Kind, Lip};

/// The least and the most between the two sides.
const NEAREST: f32 = 0.3;
const FARTHEST: f32 = 100.0;
/// How far from the end of an edge the middle of a connection stays, when
/// the edge is long enough.
const CORNER: f32 = 1.0;
/// The most an edge may turn from square, as x over y.
const SKEW: f32 = 2.0;

/// One side's edge, in the frame.
#[derive(Copy, Clone, Debug, PartialEq, Serialize)]
pub struct End {
    pub kind: Kind,
    /// Where it crosses y 0, and how much further along it is a unit to the
    /// left.
    pub x: f32,
    pub skew: f32,
    /// From its right end to its left.
    pub y: [f32; 2],
    /// Its height where it crosses y 0.
    pub z: f32,
    pub is_walkable: bool,
    /// How high over it its opening is closed.
    pub ceiling: Option<f32>,
}

/// x goes from the first side to the second, y to the left and z up.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    origin: Vec3,
    along: Vec3,
    left: Vec3,
    /// Level, from the first edge to the second.
    pub length: f32,
    /// How much higher the second is.
    pub rise: f32,
    pub ends: [End; 2],
}

/// Why nothing can be laid between two sides.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum NoFrame {
    Touching,
    /// How far one is above the other.
    Above(f32),
    /// How far apart they are.
    Far(f32),
}

/// Of a level line, the place nearest `p` that is not in a corner of it.
fn beside([a, b]: [Vec3; 2], p: Vec3) -> Vec3 {
    let along = [b[0] - a[0], b[1] - a[1], 0.0];
    let long = dot(along, along).sqrt();
    if long < 1e-6 {
        return a;
    }
    let keep = (CORNER / long).min(0.5);
    let share = dot([p[0] - a[0], p[1] - a[1], 0.0], along) / (long * long);
    add(a, scale(sub(b, a), share.clamp(keep, 1.0 - keep)))
}

fn long([a, b]: [Vec3; 2]) -> f32 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

impl Frame {
    pub(crate) fn new(lips: [&Lip; 2]) -> Result<Frame, NoFrame> {
        let lines = lips.map(|l| l.line);
        // From the middle of the shorter to the nearest of the longer.
        let short = usize::from(long(lines[1]) < long(lines[0]));
        let mut at = lines.map(|[a, b]| scale(add(a, b), 0.5));
        for _ in 0..8 {
            at[1 - short] = beside(lines[1 - short], at[short]);
            at[short] = beside(lines[short], at[1 - short]);
        }
        let [from, to] = at;
        let length = long([from, to]);
        let rise = to[2] - from[2];
        if length < NEAREST {
            return Err(if rise.abs() < NEAREST { NoFrame::Touching } else { NoFrame::Above(rise.abs()) });
        }
        if length > FARTHEST {
            return Err(NoFrame::Far(length));
        }
        let along = normalize([to[0] - from[0], to[1] - from[1], 0.0]);
        let mut frame = Frame {
            origin: from,
            along,
            left: cross([0.0, 0.0, 1.0], along),
            length,
            rise,
            ends: lips.map(|l| End {
                kind: l.kind,
                x: 0.0,
                skew: 0.0,
                y: [0.0; 2],
                z: 0.0,
                is_walkable: l.is_walkable,
                ceiling: l.ceiling,
            }),
        };
        for (k, line) in lines.into_iter().enumerate() {
            let [a, b] = line.map(|p| frame.local(p));
            let across = b[1] - a[1];
            let end = &mut frame.ends[k];
            // An edge that runs the way itself does is met square.
            if across.abs() > 0.2 * long([a, b]) {
                end.skew = ((b[0] - a[0]) / across).clamp(-SKEW, SKEW);
            }
            end.x = [0.0, length][k];
            end.z = [0.0, rise][k];
            end.y = [a[1].min(b[1]), a[1].max(b[1])];
        }
        Ok(frame)
    }

    /// A place of the map, in the frame.
    pub fn local(&self, p: Vec3) -> Vec3 {
        let p = sub(p, self.origin);
        [dot(p, self.along), dot(p, self.left), p[2]]
    }

    /// A direction of the frame, in the map.
    pub fn vector(&self, v: Vec3) -> Vec3 {
        add(add(scale(self.along, v[0]), scale(self.left, v[1])), [0.0, 0.0, v[2]])
    }

    /// A place of the frame, in the map.
    pub fn world(&self, p: Vec3) -> Vec3 {
        add(self.origin, self.vector(p))
    }

    /// How far inside the edge of side `end` a place of the frame is, along
    /// x. Under 0 it is past it.
    pub(crate) fn inside(&self, end: usize, p: Vec3) -> f32 {
        let e = &self.ends[end];
        let line = e.x + e.skew * p[1];
        if end == 0 { p[0] - line } else { line - p[0] }
    }

    /// The upright plane at the edge of side `end`: the way in, of length 1,
    /// and how far along that it is.
    pub(crate) fn plane(&self, end: usize) -> (Vec3, f32) {
        let e = &self.ends[end];
        let sign = if end == 0 { 1.0 } else { -1.0 };
        let long = 1.0f32.hypot(e.skew);
        ([sign / long, -sign * e.skew / long, 0.0], sign * e.x / long)
    }

    /// From the right to the left of what both edges have opposite each
    /// other, a little of the narrower one when that is nothing.
    pub fn shared(&self) -> [f32; 2] {
        let [a, b] = self.ends.map(|e| e.y);
        let (least, most) = (a[0].max(b[0]), a[1].min(b[1]));
        if most - least >= 0.6 { [least, most] } else { [-0.5, 0.5] }
    }

    /// A box a connection stays in.
    pub(crate) fn bounds(&self) -> [Vec3; 2] {
        let [a, b] = self.ends.map(|e| e.y);
        let (right, left) = (a[0].min(b[0]).max(-12.0), a[1].max(b[1]).min(12.0));
        let (low, high) = (self.rise.min(0.0), self.rise.max(0.0));
        // An edge that is not square reaches past where it crosses y 0.
        let past = |e: &End| [e.x, e.x + e.skew * e.y[0].max(-12.0), e.x + e.skew * e.y[1].min(12.0)];
        let first = past(&self.ends[0]).into_iter().fold(0.0, f32::min);
        let last = past(&self.ends[1]).into_iter().fold(self.length, f32::max);
        [[first - 2.0, right - 4.0, low - 16.0], [last + 2.0, left + 4.0, high + 16.0]]
    }
}
