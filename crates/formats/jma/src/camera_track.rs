//! Camera track (`trak`) control points (crates/formats/tag-defs-data/defs/trak.txt;
//! docs/apps/studio/camera-tracks.md): each point is the camera's offset
//! from the unit's camera marker in the unit's look frame (forward, left,
//! up) and an orientation, a pitch about the left axis. The engine finds
//! the camera's place by bisecting the track on each point's pitch (E:
//! `0x0023c980`, sampling `0x0023c300`), so the pitch must rise from the
//! first point to the last; every retail track runs from -90 degrees (the
//! camera above, looking down) to +90.
//!
//! - [`import`]: a camera node's frames in a [`Jma`] as points, one a
//!   frame in frame order, each the node's position and the pitch of its
//!   forward axis (yaw and roll dropped, and reported).
//! - [`flip`]: Halo 1's tracks, and Halo 2's `globals\default_unit_camera_track`
//!   (a copy of Halo 1's), store each orientation as the conjugate, so
//!   their pitch falls; the conjugates rise (as `h1_objects::rebuild::camera_track`
//!   converts them).
//! - [`check`]: what a track must hold: two points or more (nine to
//!   thirteen on every retail track), unit quaternions, a pitch that rises.

use std::ops::RangeInclusive;

use crate::{Jma, conj, normalise, rotate};

/// The point counts of every retail track (9 or 13 on Coagulation's 15).
pub const RETAIL_POINTS: RangeInclusive<usize> = 9..=13;

/// How far a quaternion's length may be from 1.
pub const UNIT_TOLERANCE: f32 = 1e-3;

/// One control point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    /// Forward, left, up, in world units from the camera marker.
    pub position: [f32; 3],
    /// `(i, j, k, w)`.
    pub orientation: [f32; 4],
}

impl Point {
    /// A point at `position` looking at `pitch` radians (up positive), its
    /// orientation in the retail form ([`pitch_orientation`]).
    pub fn at_pitch(position: [f32; 3], pitch: f32) -> Self {
        Point { position, orientation: pitch_orientation(pitch) }
    }

    /// The pitch the engine searches by, radians ([`elevation`]).
    pub fn pitch(&self) -> f32 {
        elevation(self.orientation)
    }
}

/// The elevation, radians, of the forward axis `(1, 0, 0)` turned by `q`:
/// `atan2(z, |xy|)`, as `h1_objects::rebuild::camera_elevation` and the
/// engine (`0x0023c300`, `0x0023c980`) take it.
pub fn elevation(q: [f32; 4]) -> f32 {
    let f = rotate(normalise(q), [1.0, 0.0, 0.0]);
    f[2].atan2(f[0].hypot(f[1]))
}

/// A pure pitch of `pitch` radians (up positive) as every retail track
/// writes one: `(0, sin(p/2), 0, -cos(p/2))`, `w` never above zero
/// (V: `camera\warthog_d_camera` holds `(0, -0.5, 0, -0.866)` at -60
/// degrees).
pub fn pitch_orientation(pitch: f32) -> [f32; 4] {
    let h = pitch * 0.5;
    [0.0, h.sin(), 0.0, -h.cos()]
}

/// Whether the pitch falls from the first point to the last.
pub fn falls(points: &[Point]) -> bool {
    match (points.first(), points.last()) {
        (Some(a), Some(b)) if points.len() > 1 => b.pitch() < a.pitch(),
        _ => false,
    }
}

/// Every orientation conjugated, the positions and order kept: a Halo 1
/// track (or Halo 2's default unit track) turned the way the engine reads
/// one (`h1_objects::rebuild::camera_track`).
pub fn flip(points: &[Point]) -> Vec<Point> {
    points.iter().map(|p| Point { position: p.position, orientation: conj(p.orientation) }).collect()
}

/// How bad a finding is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    /// The engine cannot use the track as it is.
    Error,
    /// Unlike every retail track; the engine may still use it.
    Warning,
}

impl Severity {
    pub fn id(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        }
    }
}

/// One thing [`check`] found.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub severity: Severity,
    /// `count`, `finite`, `unit`, `order`, `range`, `pitch_only` or
    /// `looks_down`.
    pub code: &'static str,
    /// The point it is about, if one.
    pub point: Option<usize>,
    pub why: String,
}

fn finding(severity: Severity, code: &'static str, point: Option<usize>, why: String) -> Finding {
    Finding { severity, code, point, why }
}

/// What a track must hold, and what every retail track holds.
pub fn check(points: &[Point]) -> Vec<Finding> {
    use Severity::{Error, Warning};
    let mut out = Vec::new();
    let n = points.len();
    if n < 2 {
        out.push(finding(Error, "count", None, format!("{n} points: a track needs two or more to span a pitch range")));
    } else if !RETAIL_POINTS.contains(&n) {
        out.push(finding(
            Warning,
            "count",
            None,
            format!("{n} points: every retail track holds {} to {}", RETAIL_POINTS.start(), RETAIL_POINTS.end()),
        ));
    }
    let mut finite = true;
    for (i, p) in points.iter().enumerate() {
        if p.position.iter().chain(&p.orientation).any(|v| !v.is_finite()) {
            out.push(finding(Error, "finite", Some(i), format!("point {i} holds a value that is not a finite number")));
            finite = false;
            continue;
        }
        let len = p.orientation.iter().map(|v| v * v).sum::<f32>().sqrt();
        if (len - 1.0).abs() > UNIT_TOLERANCE {
            out.push(finding(
                Error,
                "unit",
                Some(i),
                format!("point {i}'s orientation is {len:.4} long, not a unit quaternion"),
            ));
        } else {
            let [x, _, z, _] = p.orientation;
            if x.abs() > UNIT_TOLERANCE || z.abs() > UNIT_TOLERANCE {
                out.push(finding(
                    Warning,
                    "pitch_only",
                    Some(i),
                    format!("point {i} turns about more than the left axis: every retail point is a pitch alone"),
                ));
            }
        }
    }
    if !finite || n < 2 {
        return out;
    }
    let pitch: Vec<f32> = points.iter().map(Point::pitch).collect();
    for i in 1..n {
        if pitch[i] <= pitch[i - 1] {
            out.push(finding(
                Error,
                "order",
                Some(i),
                format!(
                    "the pitch does not rise from point {} ({:.1}) to point {i} ({:.1}): the camera's search assumes it rises{}",
                    i - 1,
                    pitch[i - 1].to_degrees(),
                    pitch[i].to_degrees(),
                    if falls(points) { "; this track falls throughout, as a Halo 1 track does: flip it" } else { "" }
                ),
            ));
        }
    }
    let (lo, hi) = (pitch[0].to_degrees(), pitch[n - 1].to_degrees());
    if lo > -89.0 || hi < 89.0 {
        out.push(finding(
            Warning,
            "range",
            None,
            format!("the pitch runs {lo:.1} to {hi:.1} degrees: every retail track runs -90 to +90"),
        ));
    }
    // The camera above the marker looks down: the lowest pitch sits
    // higher than the highest pitch (V: every retail track).
    let low = pitch.iter().enumerate().min_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i).unwrap_or(0);
    let high = pitch.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i).unwrap_or(0);
    if points[low].position[2] < points[high].position[2] {
        out.push(finding(
            Warning,
            "looks_down",
            None,
            format!(
                "the camera looking down (point {low}) sits below the one looking up (point {high}): on every retail track it is above; the pitch's sign may be reversed"
            ),
        ));
    }
    out
}

/// Whether `findings` hold an error.
pub fn has_error(findings: &[Finding]) -> bool {
    findings.iter().any(|f| f.severity == Severity::Error)
}

/// What [`import`] reads from a JMA.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImportOptions {
    /// The camera node, case-blind. Default: the one node whose name holds
    /// `camera`, else the only node.
    pub node: Option<String>,
    /// The node standing for the camera marker: the offsets and pitch are
    /// taken in its frame. Default: the model's origin.
    pub marker: Option<String>,
    /// The frames that become points, in this order. Default: every frame.
    pub frames: Option<Vec<usize>>,
    /// Read the stored rotations as conjugates. Default: [`Jma::conjugated`].
    pub conjugate: Option<bool>,
}

/// A camera's frames as control points.
#[derive(Clone, Debug, PartialEq)]
pub struct Imported {
    /// One a frame, the pitch rising.
    pub points: Vec<Point>,
    pub node: String,
    pub marker: Option<String>,
    /// The frame each point came from, in the points' order.
    pub frames: Vec<usize>,
    /// The frames ran from up to down and were turned round.
    pub reversed: bool,
    /// The rotations were read as conjugates.
    pub conjugated: bool,
    /// Frames whose camera also turned in yaw or roll, with the larger of
    /// the two in degrees; a point keeps the pitch alone.
    pub dropped: Vec<(usize, f32)>,
}

/// Yaw or roll below this, in degrees, is not reported.
const DROP_DEGREES: f32 = 0.5;

/// A camera node's frames as [`camera_frames`] reads them.
#[derive(Clone, Debug, PartialEq)]
pub struct Frames {
    pub node: String,
    pub marker: Option<String>,
    /// The frames read, in this order.
    pub frames: Vec<usize>,
    /// The rotations were read as conjugates.
    pub conjugated: bool,
    /// One a frame: the node's position (world units, in the marker's
    /// frame when one is named) and the rotation it turns by.
    pub poses: Vec<([f32; 3], [f32; 4])>,
}

/// The camera node's frames as [`ImportOptions`] picks them: its position
/// and rotation at each, in the marker's frame when one is named. Both
/// [`import`] (a camera track's points) and a cinematic's animation shot
/// read a JMA through this.
pub fn camera_frames(jma: &Jma, o: &ImportOptions) -> Result<Frames, String> {
    let names = || jma.nodes.iter().map(|n| n.name.as_str()).collect::<Vec<_>>().join(", ");
    let node = match &o.node {
        Some(name) => jma.node(name).ok_or_else(|| format!("no node {name:?} (nodes: {})", names()))?,
        None => {
            let cams: Vec<usize> =
                (0..jma.nodes.len()).filter(|&i| jma.nodes[i].name.to_ascii_lowercase().contains("camera")).collect();
            match (cams.as_slice(), jma.nodes.len()) {
                ([one], _) => *one,
                (_, 1) => 0,
                _ => return Err(format!("name the camera node (nodes: {})", names())),
            }
        }
    };
    let marker = match &o.marker {
        Some(name) => Some(jma.node(name).ok_or_else(|| format!("no marker node {name:?} (nodes: {})", names()))?),
        None => None,
    };
    if marker == Some(node) {
        return Err("the camera node cannot be its own marker".into());
    }
    let frames = match &o.frames {
        Some(list) => list.clone(),
        None => (0..jma.frames.len()).collect(),
    };
    if let Some(&bad) = frames.iter().find(|&&f| f >= jma.frames.len()) {
        return Err(format!("frame {bad}: the file has {} frames", jma.frames.len()));
    }
    if frames.is_empty() {
        return Err("the file has no frames".into());
    }
    let conjugate = o.conjugate.unwrap_or_else(|| jma.conjugated());
    let poses = frames
        .iter()
        .map(|&f| {
            let (mut position, mut rotation) = jma.model(f, node, conjugate);
            if let Some(m) = marker {
                let (mp, mr) = jma.model(f, m, conjugate);
                let back = conj(mr);
                position = rotate(back, [position[0] - mp[0], position[1] - mp[1], position[2] - mp[2]]);
                rotation = normalise(crate::mul(back, rotation));
            }
            (position, rotation)
        })
        .collect();
    Ok(Frames {
        node: jma.nodes[node].name.clone(),
        marker: marker.map(|m| jma.nodes[m].name.clone()),
        frames,
        conjugated: conjugate,
        poses,
    })
}

/// The yaw, pitch and roll (radians, as a placement or a camera point
/// holds them: `Rz(yaw) · Ry(−pitch) · Rx(roll)`) of a rotation whose
/// forward axis is +x and left axis +y.
pub fn yaw_pitch_roll(rotation: [f32; 4]) -> [f32; 3] {
    let forward = rotate(rotation, [1.0, 0.0, 0.0]);
    let left = rotate(rotation, [0.0, 1.0, 0.0]);
    let yaw = forward[1].atan2(forward[0]);
    let pitch = forward[2].clamp(-1.0, 1.0).asin();
    // The left and up axes before the roll: Rz(yaw) · Ry(−pitch) of +y and +z.
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let level = [-sy, cy, 0.0];
    let up = [-cy * sp, -sy * sp, cp];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    [yaw, pitch, dot(left, up).atan2(dot(left, level))]
}

/// The camera node's frames as control points: one a frame, its position
/// (world units, in the marker's frame when one is named) and the pitch of
/// its forward axis. Frames whose pitch falls are turned round so it
/// rises.
pub fn import(jma: &Jma, o: &ImportOptions) -> Result<Imported, String> {
    let read = camera_frames(jma, o)?;
    let mut frames = read.frames;
    let mut points = Vec::with_capacity(frames.len());
    let mut dropped = Vec::new();
    for (&f, &(position, rotation)) in frames.iter().zip(&read.poses) {
        let forward = rotate(rotation, [1.0, 0.0, 0.0]);
        let pitch = forward[2].atan2(forward[0].hypot(forward[1]));
        // Straight up or down the forward axis has no heading.
        let level = forward[0].hypot(forward[1]);
        let yaw = if level > 1e-3 { forward[1].atan2(forward[0]).to_degrees().abs() } else { 0.0 };
        let left = rotate(rotation, [0.0, 1.0, 0.0]);
        let roll = left[2].clamp(-1.0, 1.0).asin().to_degrees().abs();
        let off = yaw.max(roll);
        if off > DROP_DEGREES {
            dropped.push((f, off));
        }
        points.push(Point::at_pitch(position, pitch));
    }
    let reversed = falls(&points);
    if reversed {
        points.reverse();
        frames.reverse();
    }
    Ok(Imported {
        points,
        node: read.node,
        marker: read.marker,
        frames,
        reversed,
        conjugated: read.conjugated,
        dropped,
    })
}
