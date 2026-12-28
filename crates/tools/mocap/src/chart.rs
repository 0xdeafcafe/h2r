//! What a take does, as lines and lengths to draw: how each part of the body
//! moves before and after cleaning up, how busy it is, and where the action
//! is.

use glam::Vec3;

use crate::motion::{Points, ROOT, Sample, smoothed, tracks};
use crate::{Clean, FPS, Frame, Joint, Take};

/// Parts of the body that share a line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Group {
    Travel,
    Head,
    LeftArm,
    RightArm,
    Arms,
    Body,
    Legs,
}

impl Group {
    fn joints(self) -> &'static [Joint] {
        use Joint::*;
        match self {
            Self::Travel => &[Root],
            Self::Head => &[CenterHead, TopHead],
            Self::LeftArm => &[LeftElbow, LeftWrist],
            Self::RightArm => &[RightElbow, RightWrist],
            Self::Arms => &[LeftElbow, LeftWrist, RightElbow, RightWrist],
            Self::Body => &[Spine, CenterShoulder, LeftHip, RightHip],
            Self::Legs => &[LeftKnee, LeftAnkle, RightKnee, RightAnkle],
        }
    }

    /// What is drawn of it, in metres: how far he went from where he began,
    /// how far his head leans, how high a hand is over his hips, how high
    /// his hips and knees are.
    fn value(self, points: &Points, origin: Vec3) -> Option<f32> {
        let at = |joint: Joint| points[joint as usize];
        let flat = |v: Vec3| v.x.hypot(v.y);
        let root = points[ROOT];
        match self {
            Self::Travel => Some(flat(root? - origin)),
            Self::Head => {
                let top = at(Joint::TopHead).or(at(Joint::CenterHead))?;
                Some(flat(top - at(Joint::CenterShoulder)?))
            }
            Self::LeftArm => Some(at(Joint::LeftWrist)?.z),
            Self::RightArm => Some(at(Joint::RightWrist)?.z),
            Self::Arms => Some((at(Joint::LeftWrist)?.z + at(Joint::RightWrist)?.z) * 0.5),
            Self::Body | Self::Legs => {
                let knees = (at(Joint::LeftKnee)?.z + at(Joint::RightKnee)?.z) * 0.5;
                Some(root.unwrap_or_default().z + knees * 0.5)
            }
        }
    }
}

/// One group's line as the camera saw it and as it is cleaned up. Each point
/// is a source time in seconds and a height, 0 to 1, on one scale for both.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    pub group: Group,
    pub before: Vec<[f32; 2]>,
    pub after: Vec<[f32; 2]>,
    /// The least and the most of both, in metres.
    pub range: [f32; 2],
}

/// The least a line spans, in metres, so that standing still looks still.
const LEAST: f32 = 0.05;

/// The lines of `groups` over the whole take, whatever part of it is kept.
pub fn curves(take: &Take, clean: &Clean, groups: &[Group]) -> Vec<Curve> {
    let whole = Clean { trim_start: None, trim_end: None, ..clean.clone() };
    let raw = tracks(take, &Clean { fixes: Vec::new(), ..whole.clone() });
    let (Some(raw), Some(fixed)) = (raw, tracks(take, &whole)) else {
        return Vec::new();
    };
    let (before, after) = (raw.samples(), smoothed(&fixed, &whole));
    let origin = |samples: &[Sample]| samples.first().and_then(|s| s.points[ROOT]).unwrap_or_default();
    groups
        .iter()
        .map(|&group| {
            let line = |samples: &[Sample]| -> Vec<[f32; 2]> {
                let from = origin(samples);
                samples.iter().filter_map(|s| Some([s.time as f32, group.value(&s.points, from)?])).collect()
            };
            let (mut before, mut after) = (line(&before), line(&after));
            let (low, high) = before
                .iter()
                .chain(&after)
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), p| (a.min(p[1]), b.max(p[1])));
            let span = (high - low).max(LEAST);
            let foot = (low + high - span) * 0.5;
            for p in before.iter_mut().chain(&mut after) {
                p[1] = ((p[1] - foot) / span).clamp(0.0, 1.0);
            }
            let range = if low <= high { [low, high] } else { [0.0; 2] };
            Curve { group, before, after, range }
        })
        .collect()
}

/// How fast a joint goes for its group to be as busy as is drawn, in metres
/// a second.
const BUSY: f32 = 2.0;

/// How busy a group is at each frame, 0 to 1.
pub fn busy(frames: &[Frame], group: Group) -> Vec<f32> {
    let speed = |now: &Frame, before: &Frame| {
        let dt = (now.time - before.time) as f32;
        if dt.is_nan() || dt <= 0.0 {
            return 0.0;
        }
        let place = |f: &Frame, j: Joint| {
            let root = Vec3::from_array(f.root);
            if j == Joint::Root { root } else { root + Vec3::from_array(f.joints[j as usize]) }
        };
        let seen = |j: &&Joint| now.seen[**j as usize] > 0.0 && before.seen[**j as usize] > 0.0;
        let fastest = group.joints().iter().filter(seen).map(|&j| place(now, j).distance(place(before, j)) / dt);
        (fastest.fold(0.0, f32::max) / BUSY).clamp(0.0, 1.0)
    };
    (0..frames.len()).map(|n| if n == 0 { 0.0 } else { speed(&frames[n], &frames[n - 1]) }).collect()
}

/// How far a joint goes from where it stood for something to have begun, in
/// metres.
const BEGUN: f32 = 0.10;
/// What is kept either side of the action, in seconds.
const ROOM: f64 = 0.2;

/// When what the person does begins and ends, in source seconds, with a
/// little either side. `None` when they stand still all the way through.
pub fn action(take: &Take) -> Option<[f64; 2]> {
    let settled = Clean { trim_start: None, trim_end: None, ..Clean::default() };
    let tracks = tracks(take, &settled)?;
    let samples = smoothed(&tracks, &settled);
    let away = |a: &Points, b: &Points| {
        let root = |p: &Points| p[ROOT].unwrap_or_default();
        Joint::ALL.iter().any(|&j| {
            let (a, b) = (a[j as usize].map(|p| p + root(a)), b[j as usize].map(|p| p + root(b)));
            a.zip(b).is_some_and(|(a, b)| a.distance(b) > BEGUN)
        })
    };
    let (first, last) = (samples.first()?, samples.last()?);
    let begins = samples.iter().find(|s| away(&s.points, &first.points))?.time;
    let ends = samples.iter().rev().find(|s| away(&s.points, &last.points))?.time;
    let from = (begins - ROOM).max(first.time);
    let to = (ends.max(begins) + ROOM).min(last.time + 1.0 / f64::from(FPS));
    (to > from).then_some([from, to])
}
