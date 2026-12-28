use glam::{Quat, Vec3};

use crate::rig::{Fitted, HUMAN_HEIGHT, Joints, METRES_PER_WORLD_UNIT, Rig, game_axes};
use crate::{
    Clean, FPS, Fix, Foot, Frame, Guess, JOINTS, Joint, Map, Plant, Pose, Skeleton, Solved, Take,
};

const STEP: f64 = 1.0 / FPS as f64;
pub(super) const ROOT: usize = JOINTS;
const POINTS: usize = JOINTS + 1;
const MAX_FRAMES: usize = i16::MAX as usize;

pub(super) type Points = [Option<Vec3>; POINTS];

#[derive(Clone)]
pub(super) struct Sample {
    pub time: f64,
    pub points: Points,
}

fn observed(frame: &Frame) -> Points {
    std::array::from_fn(|point| {
        let local = point != ROOT;
        let index = if local { point } else { Joint::Root as usize };
        let value = game_axes(if local {
            frame.joints[index]
        } else {
            frame.root
        });
        (value.is_finite() && frame.seen[index] > 0.0 && frame.seen[index].is_finite())
            .then_some(value)
    })
}

fn joints(points: &Points) -> &Joints {
    points
        .first_chunk::<JOINTS>()
        .expect("a sample contains all joint slots")
}

fn seconds(a: f64, b: f64) -> f32 {
    (b - a) as f32
}

pub(super) fn weight(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn interpolate(track: &[(f64, Vec3)], time: f64) -> Option<Vec3> {
    let after = track.partition_point(|point| point.0 < time);
    match (after.checked_sub(1).map(|i| track[i]), track.get(after)) {
        (Some((a, first)), Some(&(b, last))) => {
            Some(first.lerp(last, (seconds(a, time) / seconds(a, b)).clamp(0.0, 1.0)))
        }
        (Some((_, point)), None) | (None, Some(&(_, point))) => Some(point),
        (None, None) => None,
    }
}

fn sample_interval(frames: &[Sample]) -> f64 {
    let mut widths: Vec<_> = frames
        .windows(2)
        .map(|pair| pair[1].time - pair[0].time)
        .collect();
    widths.sort_by(f64::total_cmp);
    widths
        .get(widths.len().saturating_sub(1) / 2)
        .copied()
        .unwrap_or(STEP)
}

fn gaps(frames: &[Sample], start: f64, end: f64, interval: f64) -> Vec<Guess> {
    let threshold = (interval * 2.5).max(0.12);
    let mut guesses = Vec::new();
    for part in Joint::ALL {
        let mut missing = None::<(f64, f64)>;
        let mut previous = None::<f64>;
        let mut report = |gap: (f64, f64)| {
            let from = gap.0.max(start);
            let to = gap.1.min(end);
            if from <= to {
                guesses.push(Guess { part, from, to });
            }
        };
        for frame in frames {
            if let Some(time) = previous
                && frame.time - time > threshold
            {
                let left = time + interval;
                let right = frame.time - interval;
                let gap = missing.get_or_insert((left, right));
                gap.1 = right;
            }
            if frame.points[part as usize].is_none() {
                let gap = missing.get_or_insert((frame.time, frame.time));
                gap.1 = frame.time;
            } else if let Some(gap) = missing.take() {
                report(gap);
            }
            previous = Some(frame.time);
        }
        if let Some(gap) = missing {
            report(gap);
        }
    }
    guesses.sort_by(|a, b| a.from.total_cmp(&b.from).then(a.part.cmp(&b.part)));
    guesses
}

fn cutoffs(clean: &Clean) -> [f32; POINTS] {
    use Joint::*;
    std::array::from_fn(|point| {
        let strength = match Joint::ALL.get(point) {
            Some(CenterHead | TopHead) => clean.smooth_head,
            Some(
                LeftShoulder | LeftElbow | LeftWrist | RightShoulder | RightElbow | RightWrist,
            ) => clean.smooth_arms,
            _ => clean.smooth_body,
        };
        if strength.is_finite() && strength > 0.0 {
            0.85 + 14.0 * (1.0 - strength.clamp(0.0, 1.0)).powi(3)
        } else {
            f32::INFINITY
        }
    })
}

fn alpha(dt: f32, cutoff: f32) -> f32 {
    let tau = 1.0 / (std::f32::consts::TAU * cutoff);
    dt / (dt + tau)
}

/// Apply the same low pass in both directions. The matched passes avoid
/// moving a gesture's peak earlier or later on the timeline.
fn smooth(samples: &mut [Sample], clean: &Clean) {
    let cutoffs = cutoffs(clean);
    let speeds: Vec<[f32; POINTS]> = (0..samples.len())
        .map(|i| {
            let lo = &samples[i.saturating_sub(1)].points;
            let hi = &samples[(i + 1).min(samples.len() - 1)].points;
            std::array::from_fn(|j| {
                lo[j]
                    .zip(hi[j])
                    .map_or(0.0, |(a, b)| a.distance(b) * FPS as f32 / 2.0)
            })
        })
        .collect();
    for reverse in [false, true] {
        let mut previous = [None::<Vec3>; POINTS];
        for step in 0..samples.len() {
            let index = if reverse {
                samples.len() - step - 1
            } else {
                step
            };
            for (p, value) in samples[index].points.iter_mut().enumerate() {
                if let Some((old, new)) = previous[p].zip(*value) {
                    let cutoff = cutoffs[p]
                        + if clean.keep_snap {
                            4.0 * speeds[index][p]
                        } else {
                            0.0
                        };
                    *value = Some(old.lerp(new, alpha(STEP as f32, cutoff)));
                }
                previous[p] = *value;
            }
        }
    }
}

/// Whether a person said the guess is right, or put the joint where it goes.
fn looked_at(guess: &Guess, clean: &Clean, interval: f64) -> bool {
    let settled = |s: &Guess| s.part == guess.part && s.from <= guess.to && guess.from <= s.to;
    let near = guess.from - interval..=guess.to + interval;
    clean.settled.iter().any(settled) || clean.fixes.iter().any(|f| f.part == guess.part && near.contains(&f.at))
}

/// Where each point of a take was seen, or was put by hand, and the part of
/// the take that is kept.
pub(super) struct Tracks {
    frames: Vec<Sample>,
    interval: f64,
    start: f64,
    end: f64,
    points: [Vec<(f64, Vec3)>; POINTS],
}

impl Tracks {
    fn at(&self, time: f64) -> Points {
        std::array::from_fn(|point| interpolate(&self.points[point], time))
    }

    /// One sample a frame of the game over the part that is kept, with every
    /// gap filled from its two sides.
    pub fn samples(&self) -> Vec<Sample> {
        let count = ((self.end - self.start) * FPS as f64 - 1e-7).ceil() as usize;
        (0..count)
            .map(|i| self.start + i as f64 * STEP)
            .map(|time| Sample {
                time,
                points: self.at(time),
            })
            .collect()
    }
}

/// `None` for a take with nobody in it, or with nothing left of it.
pub(super) fn tracks(take: &Take, clean: &Clean) -> Option<Tracks> {
    let mut frames: Vec<_> = take
        .frames
        .iter()
        .filter(|frame| frame.time.is_finite())
        .map(|frame| Sample {
            time: frame.time,
            points: observed(frame),
        })
        .collect();
    frames.sort_by(|a, b| a.time.total_cmp(&b.time));
    frames.dedup_by(|a, b| a.time == b.time);
    let (first, last) = (frames.first()?.time, frames.last()?.time);
    // PTS names the start of each sample. Infer the final sample's
    // duration from the input cadence, since Frame only carries PTS.
    let interval = sample_interval(&frames);
    let source_end = last + interval;
    let trim = |at: Option<f64>| at.filter(|x| x.is_finite());
    let start = trim(clean.trim_start).unwrap_or(first).max(first);
    let end = trim(clean.trim_end).unwrap_or(source_end).min(source_end);
    let count = ((end - start) * FPS as f64 - 1e-7).ceil();
    if !(1.0..=MAX_FRAMES as f64).contains(&count) {
        return None;
    }
    let mut points: [Vec<_>; POINTS] = std::array::from_fn(|point| {
        frames
            .iter()
            .filter_map(|frame| Some((frame.time, frame.points[point]?)))
            .collect()
    });
    for fix in &clean.fixes {
        let to = game_axes(fix.to);
        if !fix.at.is_finite() || !to.is_finite() {
            continue;
        }
        let track = &mut points[fix.part as usize];
        let by_hand = |at: f64| clean.fixes.iter().any(|f| f.part == fix.part && f.at == at);
        track.retain(|(at, _)| (at - fix.at).abs() >= Fix::NEAR || by_hand(*at) && *at != fix.at);
        let place = track.partition_point(|(at, _)| *at < fix.at);
        track.insert(place, (fix.at, to));
    }
    if points[..JOINTS].iter().all(Vec::is_empty) {
        return None;
    }
    Some(Tracks {
        frames,
        interval,
        start,
        end,
        points,
    })
}

pub(super) fn smoothed(tracks: &Tracks, clean: &Clean) -> Vec<Sample> {
    let mut samples = tracks.samples();
    smooth(&mut samples, clean);
    samples
}

/// Where each joint is at `time`, seen, guessed or put by hand, before any
/// smoothing: hip-relative metres in a frame's axes.
pub fn joints_at(take: &Take, clean: &Clean, time: f64) -> [Option<[f32; 3]>; JOINTS] {
    let points = tracks(take, clean).map(|tracks| tracks.at(time));
    std::array::from_fn(|joint| points.as_ref()?[joint].map(|p| [p.y, p.z, p.x]))
}

/// How far a foot slides over the floor while it is down, at the most, in
/// metres in the game. `from` is the source time of the first frame. `None`
/// when no foot is ever down.
pub fn sliding(solved: &Solved, from: f64, skeleton: &Skeleton, map: &Map) -> Option<f32> {
    let rig = Rig::new(skeleton, map);
    let poses: Vec<Fitted> = solved.root.iter().zip(&solved.rotations).map(|(root, turns)| Fitted::new(*root, turns)).collect();
    let frame = |time: f64| ((time - from) * FPS as f64).round().clamp(0.0, poses.len() as f64) as usize;
    let slide = |plant: &Plant| {
        // One that is held comes to rest over its first frames.
        let ease = if plant.hold { plant.ease as usize } else { 0 };
        let (first, last) = (frame(plant.from) + ease, (frame(plant.to) + 1).min(poses.len()).saturating_sub(ease));
        let feet: Vec<Vec3> = poses.get(first..last)?.iter().filter_map(|pose| Some(rig.foot(pose, plant.foot)?.0)).collect();
        let rest = *feet.get(feet.len() / 2)?;
        Some(feet.iter().map(|p| (p.x - rest.x).hypot(p.y - rest.y)).fold(0.0, f32::max) * METRES_PER_WORLD_UNIT)
    };
    solved.plants.iter().filter_map(slide).reduce(f32::max)
}

/// Repair visible-joint gaps, smooth the take, fit its fixed-length rig and
/// bake parent-local rotations at 30 Hz. Root offsets are in rig units and
/// use the target skeleton's +X forward, +Y left and +Z up basis.
pub fn solve(take: &Take, clean: &Clean, skeleton: &Skeleton, map: &Map) -> Solved {
    let mut out = Solved {
        name: take.name.clone(),
        fps: FPS,
        root: Vec::new(),
        rotations: Vec::new(),
        guesses: Vec::new(),
        plants: Vec::new(),
    };
    let Some(tracks) = tracks(take, clean) else {
        return out;
    };
    let (start, end) = (tracks.start, tracks.end);
    out.guesses = gaps(&tracks.frames, start, end, tracks.interval);
    out.guesses.retain(|guess| !looked_at(guess, clean, tracks.interval));
    let samples = smoothed(&tracks, clean);

    let rig = Rig::new(skeleton, map);
    let origin = samples[0].points[ROOT].unwrap_or_default();
    let scale = rig.scale(take.height);
    let mut poses: Vec<_> = samples
        .iter()
        .map(|sample| {
            let offset = sample.points[ROOT].map_or(Vec3::ZERO, |root| (root - origin) * scale);
            rig.fit(joints(&sample.points), offset, clean)
        })
        .collect();

    if clean.looping {
        join(&mut poses, clean.join);
    }
    let final_time = samples.last().map_or(start, |sample| sample.time);
    out.plants = clean
        .plants
        .clone()
        .unwrap_or_else(|| detect_plants(&samples));
    out.plants.retain_mut(|plant| {
        if !plant.from.is_finite() || !plant.to.is_finite() {
            return false;
        }
        plant.from = plant.from.max(start);
        plant.to = plant.to.min(final_time);
        plant.from <= plant.to
    });
    out.plants.sort_by(|a, b| a.from.total_cmp(&b.from));
    hold_plants(&rig, &mut poses, &samples, &out.plants, clean);
    for pose in poses {
        out.root.push(pose.root.to_array());
        out.rotations
            .push(pose.rotations.into_iter().map(|q| q.to_array()).collect());
    }
    out
}

fn join(poses: &mut [Fitted], frames: u32) {
    let overlap = (frames as usize).min(poses.len().saturating_sub(1));
    if overlap == 0 {
        return;
    }
    let (first, tail) = poses.split_at_mut(poses.len() - overlap);
    for (i, pose) in tail.iter_mut().enumerate() {
        let mix = weight((i + 1) as f32 / overlap as f32);
        pose.root = pose.root.lerp(first[0].root, mix);
        for (q, target) in pose.rotations.iter_mut().zip(&first[0].rotations) {
            *q = q.slerp(*target, mix).normalize();
        }
    }
}

fn foot_point(sample: &Sample, foot: Foot) -> Option<Vec3> {
    let ankle = match foot {
        Foot::Left => Joint::LeftAnkle,
        Foot::Right => Joint::RightAnkle,
    };
    Some(sample.points[ankle as usize]? + sample.points[ROOT].unwrap_or_default())
}

fn detect_plants(samples: &[Sample]) -> Vec<Plant> {
    let points = |foot| samples.iter().map(move |sample| foot_point(sample, foot));
    let mut heights: Vec<_> = [Foot::Left, Foot::Right]
        .into_iter()
        .flat_map(points)
        .flatten()
        .map(|point| point.z)
        .collect();
    if heights.is_empty() {
        return Vec::new();
    }
    heights.sort_by(f32::total_cmp);
    // A lower quantile discounts single-frame downward tracking spikes.
    let floor = heights[heights.len() / 20];
    let mut contacts = Vec::new();
    for foot in [Foot::Left, Foot::Right] {
        let positions: Vec<_> = points(foot).collect();
        let mut start = None;
        for i in 0..=samples.len() {
            let held = start.is_some();
            let planted = positions.get(i).copied().flatten().is_some_and(|position| {
                let lo = i.saturating_sub(1);
                let hi = (i + 1).min(samples.len() - 1);
                let dt = ((hi - lo).max(1) as f32) / FPS as f32;
                let speed = positions[lo]
                    .zip(positions[hi])
                    .map_or(f32::INFINITY, |(a, b)| a.distance(b) / dt);
                let (height, max_speed) = if held { (0.075, 0.30) } else { (0.045, 0.18) };
                position.z <= floor + height && speed <= max_speed
            });
            match (planted, start) {
                (true, None) => start = Some(i),
                (false, Some(from)) => {
                    if i - from >= 3 {
                        contacts.push(Plant {
                            foot,
                            from: samples[from].time,
                            to: samples[i - 1].time,
                            ..Plant::default()
                        });
                    }
                    start = None;
                }
                _ => {}
            }
        }
    }
    contacts
}

fn hold_plants(
    rig: &Rig,
    poses: &mut [Fitted],
    samples: &[Sample],
    plants: &[Plant],
    clean: &Clean,
) {
    let anchors: Vec<_> = plants
        .iter()
        .filter(|plant| plant.hold)
        .filter_map(|plant| {
            let first = samples.partition_point(|sample| sample.time + 1e-7 < plant.from);
            let last = samples
                .partition_point(|sample| sample.time <= plant.to + 1e-7)
                .checked_sub(1)?;
            if first > last {
                return None;
            }
            let middle = first + (last - first) / 2;
            let settle = first.saturating_add(plant.ease as usize).min(middle);
            let (target, rotation) = rig.foot(poses.get(settle)?, plant.foot)?;
            Some((
                plant.foot,
                first,
                last,
                plant.ease.min((last - first) as u32 / 2),
                target,
                rotation,
            ))
        })
        .collect();
    let mut active: Vec<(Foot, Vec3, Quat, f32)> = Vec::with_capacity(2);
    for (i, pose) in poses.iter_mut().enumerate() {
        active.clear();
        for &(foot, first, last, ease, target, rotation) in &anchors {
            if i < first || i > last {
                continue;
            }
            let distance = (i - first).min(last - i);
            let amount = if ease == 0 {
                1.0
            } else {
                weight(distance as f32 / ease as f32)
            };
            if amount <= 0.0 {
                continue;
            }
            if let Some(old) = active.iter_mut().find(|old| old.0 == foot) {
                if old.3 < amount {
                    *old = (foot, target, rotation, amount);
                }
            } else {
                active.push((foot, target, rotation, amount));
            }
        }
        rig.lock_feet(pose, &active, clean);
    }
}

#[derive(Clone, Copy)]
struct Filter {
    raw: Vec3,
    value: Vec3,
    speed: Vec3,
    time: f64,
}

impl Filter {
    fn new(raw: Vec3, time: f64) -> Self {
        Self {
            raw,
            value: raw,
            speed: Vec3::ZERO,
            time,
        }
    }

    fn step(&mut self, raw: Vec3, time: f64) {
        let dt = seconds(self.time, time);
        if !(0.0..=0.5).contains(&dt) || dt == 0.0 {
            *self = Self::new(raw, time);
            return;
        }
        self.speed = self.speed.lerp((raw - self.raw) / dt, alpha(dt, 1.0));
        self.value = self
            .value
            .lerp(raw, alpha(dt, 1.25 + 2.5 * self.speed.length()));
        self.raw = raw;
        self.time = time;
    }
}

pub struct Live {
    rig: Rig,
    filtered: [Option<Filter>; POINTS],
    origin: Option<Vec3>,
    height: f32,
}

impl Live {
    pub fn new(skeleton: Skeleton, map: Map) -> Self {
        Self {
            rig: Rig::new(&skeleton, &map),
            filtered: [None; POINTS],
            origin: None,
            height: HUMAN_HEIGHT,
        }
    }

    /// Use the actor's height for root displacement in the live preview.
    pub fn set_height(&mut self, height: f32) {
        self.height = height;
    }

    /// One Euro filters work from source time. An occluded joint holds its
    /// previous pose until a measurement arrives again.
    pub fn step(&mut self, frame: &Frame) -> Pose {
        if frame.time.is_finite() {
            for (slot, raw) in self.filtered.iter_mut().zip(observed(frame)) {
                if let Some(raw) = raw {
                    if let Some(filter) = slot {
                        filter.step(raw, frame.time);
                    } else {
                        *slot = Some(Filter::new(raw, frame.time));
                    }
                }
            }
        }
        let points = self
            .filtered
            .map(|filter| filter.map(|filter| filter.value));
        let root = points[ROOT].map_or(Vec3::ZERO, |root| {
            (root - *self.origin.get_or_insert(root)) * self.rig.scale(self.height)
        });
        let pose = self.rig.fit(
            joints(&points),
            root,
            &Clean {
                stay_on_spot: false,
                ..Clean::default()
            },
        );
        Pose {
            root: pose.root.to_array(),
            rotations: pose.rotations.into_iter().map(|q| q.to_array()).collect(),
        }
    }
}
