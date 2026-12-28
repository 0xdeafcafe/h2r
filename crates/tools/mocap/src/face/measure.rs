use glam::Vec2;
use serde::{Deserialize, Serialize};

use super::solve::{Sample, group};
use super::{Channel, FaceFrame, Observation, Region, Track};

const RELAX_SECONDS: f64 = 1.0;
pub const CALIBRATION_SECONDS: f64 = 2.0;
pub(super) const SEEN: f32 = 0.45;

#[derive(Clone, Debug, Default)]
struct Features {
    mouth: [f32; 4],
    brow: [f32; 2],
    eye: [f32; 2],
    gaze: [f32; 2],
    angles: [f32; 3],
    seen: [f32; 7],
}

/// Neutral reference from the first second, opening range from the second.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Calibration {
    neutral_mouth: [f32; 4],
    full_open: f32,
    brows: [f32; 2],
    eyes: [f32; 2],
    gaze: [f32; 2],
    angles: [f32; 3],
}

impl Calibration {
    pub const SECONDS: f64 = CALIBRATION_SECONDS;

    pub fn from_observations(observations: &[Observation], start: f64) -> Result<Self, String> {
        let between = |from: f64, to: f64| {
            observations
                .iter()
                .filter(move |o| o.time >= start + from && o.time < start + to)
                .filter_map(|o| o.face.as_ref().and_then(features))
                .collect::<Vec<_>>()
        };
        let relax = between(0.0, RELAX_SECONDS);
        let open = between(RELAX_SECONDS, CALIBRATION_SECONDS);
        let neutral_mouth = std::array::from_fn(|i| typical(&relax, 0, |f| f.mouth[i]));
        let full_open = percentile(
            open.iter()
                .filter(|f| f.seen[0] >= SEEN)
                .map(|f| f.mouth[0]),
            0.85,
        );
        let eyes = std::array::from_fn(|i| typical(&relax, 3 + i, |f| f.eye[i]));
        if relax.iter().filter(|f| f.seen[0] >= SEEN).count() < 3
            || open.iter().filter(|f| f.seen[0] >= SEEN).count() < 3
            || eyes.iter().any(|&eye| eye <= 0.03)
        {
            return Err(
                "Keep both eyes and your lips in view during the two seconds of calibration."
                    .into(),
            );
        }
        if full_open - neutral_mouth[0] < 0.055 {
            return Err(
                "Relax your lips for one second, then open your mouth wide for one second.".into(),
            );
        }
        Ok(Self {
            neutral_mouth,
            full_open,
            brows: std::array::from_fn(|i| typical(&relax, 1 + i, |f| f.brow[i])),
            eyes,
            gaze: std::array::from_fn(|i| typical(&relax, 5, |f| f.gaze[i])),
            angles: std::array::from_fn(|i| typical(&relax, 6, |f| f.angles[i])),
        })
    }

    pub fn measure(&self, face: &FaceFrame) -> Option<Sample> {
        let f = features(face)?;
        let [rest, width, top, bottom] = self.neutral_mouth;
        let range = self.full_open - rest;
        let mouth_open = ((f.mouth[0] - rest) / range).clamp(0.0, 1.0);
        let width_delta = (f.mouth[1] - width) / width.max(0.1);
        let closed = (mouth_open <= 0.045) as u8 as f32;
        let mut track = Track::default();
        for (channel, value) in [
            (Channel::Open, if closed > 0.0 { 0.0 } else { mouth_open }),
            (Channel::Wide, 2.8 * width_delta),
            (Channel::Pucker, -3.2 * width_delta),
            (Channel::Closed, closed),
            (Channel::UpperLip, (top - f.mouth[2]) / range * 2.0),
            (Channel::LowerLip, (f.mouth[3] - bottom) / range),
        ] {
            track.set(channel, value.clamp(0.0, 1.0));
        }
        for (i, (up, down, blink)) in [
            (
                Channel::LeftBrowUp,
                Channel::LeftBrowDown,
                Channel::LeftBlink,
            ),
            (
                Channel::RightBrowUp,
                Channel::RightBrowDown,
                Channel::RightBlink,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let brow = (f.brow[i] - self.brows[i]) * 8.0;
            track.set(up, brow.clamp(0.0, 1.0));
            track.set(down, (-brow).clamp(0.0, 1.0));
            let closed = (1.0 - f.eye[i] / self.eyes[i]).clamp(0.0, 1.0);
            track.set(blink, ((closed - 0.16) / 0.62).clamp(0.0, 1.0));
        }
        for (i, channel) in [Channel::LookX, Channel::LookY].into_iter().enumerate() {
            track.set(channel, ((f.gaze[i] - self.gaze[i]) * 4.0).clamp(-1.0, 1.0));
        }
        for (i, channel) in [Channel::Roll, Channel::Yaw, Channel::Pitch]
            .into_iter()
            .enumerate()
        {
            let (sin, cos) = (f.angles[i] - self.angles[i]).sin_cos();
            track.set(channel, sin.atan2(cos));
        }
        Some(Sample {
            track,
            confidence: f.seen,
            guessed: 0,
        })
    }
}

fn typical(frames: &[Features], group: usize, value: impl Fn(&Features) -> f32) -> f32 {
    percentile(
        frames.iter().filter(|f| f.seen[group] >= SEEN).map(value),
        0.5,
    )
}

fn percentile(values: impl Iterator<Item = f32>, at: f32) -> f32 {
    let mut values: Vec<_> = values.filter(|value| value.is_finite()).collect();
    values.sort_by(f32::total_cmp);
    values
        .get((values.len().saturating_sub(1) as f32 * at).round() as usize)
        .copied()
        .unwrap_or(0.0)
}

fn centre(region: &Region, project: &impl Fn([f32; 2]) -> Vec2) -> Option<Vec2> {
    let sum = region
        .points
        .iter()
        .map(|p| project(p.picture))
        .sum::<Vec2>();
    (!region.points.is_empty() && sum.is_finite()).then(|| sum / region.points.len() as f32)
}

fn extent(region: &Region, project: &impl Fn([f32; 2]) -> Vec2) -> Option<(Vec2, Vec2)> {
    let mut points = region
        .points
        .iter()
        .map(|p| project(p.picture))
        .filter(|p| p.is_finite());
    let first = points.next()?;
    Some(points.fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p))))
}

fn features(face: &FaceFrame) -> Option<Features> {
    let picture = |p: [f32; 2]| Vec2::new(p[0] * face.aspect, p[1]);
    let points = &face.points;
    let a = centre(&points.eyes[0], &picture)?;
    let b = centre(&points.eyes[1], &picture)?;
    let across = if a.x < b.x { b - a } else { a - b };
    let distance = across.length();
    if distance < 0.005 || !distance.is_finite() {
        return None;
    }
    let origin = (a + b) * 0.5;
    let axis = across / distance;
    let down = Vec2::new(-axis.y, axis.x);
    let aligned = |p| {
        let delta = picture(p) - origin;
        Vec2::new(delta.dot(axis), delta.dot(down)) / distance
    };
    let measure = |region: &Region| extent(region, &aligned);
    let mut f = Features::default();
    let yaw = face.angles[1].unwrap_or_default().abs();
    let visible = ((1.12 - yaw) / 0.46).clamp(0.0, 1.0);
    if let Some((inner_top, inner_bottom)) = measure(&points.inner_lips)
        && let Some((outer_top, outer_bottom)) = measure(&points.outer_lips)
    {
        let width = outer_bottom.x - outer_top.x;
        f.mouth = [
            inner_bottom.y - inner_top.y,
            width,
            inner_top.y,
            inner_bottom.y,
        ];
        if (0.18..=1.6).contains(&width) && outer_bottom.y > outer_top.y {
            f.seen[0] = visible
                * points
                    .inner_lips
                    .confidence
                    .min(points.outer_lips.confidence);
        }
    }
    let mut gaze = Vec2::ZERO;
    let mut gaze_weight = 0.0;
    for i in 0..2 {
        let Some((lo, hi)) = measure(&points.eyes[i]) else {
            continue;
        };
        let width = hi.x - lo.x;
        if width <= 0.05 {
            continue;
        }
        f.eye[i] = (hi.y - lo.y) / width;
        f.seen[3 + i] = visible * points.eyes[i].confidence;
        if let Some(brow) = centre(&points.brows[i], &aligned) {
            f.brow[i] = (lo.y + hi.y) * 0.5 - brow.y;
            f.seen[i + 1] = f.seen[i + 3].min(points.brows[i].confidence);
        }
        if let Some(pupil) = centre(&points.pupils[i], &aligned)
            && f.eye[i] > 0.09
        {
            let weight = f.seen[i + 3].min(points.pupils[i].confidence);
            gaze += (pupil - (hi + lo) * 0.5) * (weight / width);
            gaze_weight += weight;
        }
    }
    if gaze_weight > 0.0 {
        f.gaze = (gaze / gaze_weight).to_array();
        f.seen[5] = gaze_weight.min(1.0);
    }
    if let [Some(roll), Some(yaw), Some(pitch)] = face.angles
        && [roll, yaw, pitch].iter().all(|v| v.is_finite())
    {
        f.angles = [roll, yaw, pitch];
        f.seen[6] = points.all.confidence;
    }
    Some(f)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Overlay {
    /// Centre in the upright picture, with a top-left origin.
    pub position: [f32; 2],
    /// Roll, yaw, pitch in radians. A missing angle is carried from the previous frame.
    pub angles: [Option<f32>; 3],
    /// Fraction of picture height per unit of the supplied head dimensions.
    pub scale: f32,
}

/// A One Euro filter with a filtered derivative, in the track's units.
#[derive(Clone, Copy, Default)]
struct Euro {
    previous: Option<(f32, f32, f32)>,
}

impl Euro {
    fn push(&mut self, value: f32, dt: f32, min_cutoff: f32, beta: f32) -> f32 {
        let (raw, before, speed) = self.previous.unwrap_or((value, value, 0.0));
        let alpha = |cutoff| {
            let scaled = std::f32::consts::TAU * cutoff * dt;
            scaled / (1.0 + scaled)
        };
        let speed = speed + alpha(1.0) * ((value - raw) / dt - speed);
        let filtered = before + alpha(min_cutoff + beta * speed.abs()) * (value - before);
        self.previous = Some((value, filtered, speed));
        filtered
    }

    fn value(self) -> Option<f32> {
        self.previous.map(|(_, filtered, _)| filtered)
    }
}

/// Short, adaptive smoothing for the face controls and the preview placement.
#[derive(Default)]
pub struct Live {
    clock: Option<f64>,
    channels: [Euro; Channel::COUNT],
    placement: [Euro; 6],
    last: Option<Sample>,
}

impl Live {
    pub fn update(
        &mut self,
        face: &FaceFrame,
        calibration: Option<&Calibration>,
        head: [f32; 2],
    ) -> (Option<Sample>, Option<Overlay>) {
        if !face.time.is_finite() || self.clock.is_some_and(|t| face.time <= t) {
            return (None, None);
        }
        let dt = self.clock.map_or(1.0 / 30.0, |t| (face.time - t) as f32);
        if dt > 0.25 {
            *self = Self::default()
        }
        self.clock = Some(face.time);
        let dt = dt.clamp(1.0 / 240.0, 0.25);
        let motion = calibration
            .and_then(|calibration| calibration.measure(face))
            .map(|mut sample| {
                for channel in Channel::ALL {
                    let i = channel as usize;
                    if sample.confidence[group(channel)] < SEEN {
                        sample.guessed |= 1 << group(channel);
                        sample.track.set(
                            channel,
                            self.last
                                .as_ref()
                                .map_or(0.0, |last| last.track.get(channel)),
                        );
                        continue;
                    }
                    let value = sample.track.get(channel);
                    let quick = matches!(
                        channel,
                        Channel::Closed | Channel::LeftBlink | Channel::RightBlink
                    );
                    let filtered =
                        self.channels[i].push(value, dt, if quick { 12.0 } else { 4.0 }, 3.5);
                    sample.track.set(
                        channel,
                        if quick && value >= 0.8 {
                            value
                        } else {
                            filtered
                        },
                    );
                }
                sample.enforce_close();
                self.last = Some(sample.clone());
                sample
            });
        (motion, self.fit(face, head, dt))
    }

    fn fit(&mut self, face: &FaceFrame, head: [f32; 2], dt: f32) -> Option<Overlay> {
        if !head.iter().all(|v| v.is_finite() && *v > 0.0) {
            return None;
        }
        let [x, y, w, h] = face.bounds;
        if ![x, y, w, h, face.aspect].iter().all(|v| v.is_finite())
            || w <= 0.0
            || h <= 0.0
            || face.aspect <= 0.0
        {
            return None;
        }
        let picture = Vec2::from_array;
        let contour = extent(&face.points.contour, &picture);
        let centre = contour.map_or(x + w * 0.5, |(lo, hi)| (lo.x + hi.x) * 0.5);
        let size = (w * face.aspect / head[0]).max(h / head[1]);
        let smooth = |filter: &mut Euro, value| filter.push(value, dt, 3.0, 18.0);
        Some(Overlay {
            position: [
                smooth(&mut self.placement[0], centre.clamp(0.0, 1.0)),
                smooth(&mut self.placement[1], (y + h * 0.5).clamp(0.0, 1.0)),
            ],
            scale: smooth(&mut self.placement[2], size),
            angles: std::array::from_fn(|i| {
                let filter = &mut self.placement[3 + i];
                face.angles[i]
                    .filter(|a| a.is_finite())
                    .map(|angle| {
                        let before = filter.value().unwrap_or(angle);
                        let (sin, cos) = (angle - before).sin_cos();
                        smooth(filter, before + sin.atan2(cos))
                    })
                    .or_else(|| filter.value())
            }),
        })
    }
}
