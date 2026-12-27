//! Size the spare field from recently displayed camera moves. Only the
//! docked editor's shared-surface path feeds this controller.
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use agent_proto::picture::PictureCamera;
use scenario_edit::geometry::{dot, sub};

use crate::play::camera::Pose;

pub(crate) const MIN: f32 = 1.10;
pub(crate) const MAX: f32 = 1.30;
const COOLDOWN: Duration = Duration::from_secs(3);
const QUIET: Duration = Duration::from_secs(1);
// Cover at most the next 100 ms of a turn. A slow renderer should
// not keep buying more pixels for an ordinary pan.
const HORIZON: f32 = 0.1;

#[derive(Debug, Clone, Copy)]
struct Move {
    at: Instant,
    eye: [f32; 3],
    forward: [f32; 3],
}

#[derive(Debug, Default)]
pub(crate) struct Margin {
    pending: VecDeque<Move>,
    last: Option<Move>,
    frame: u64,
    latency: Option<f32>,
    // Smoothed turn rate in rad/s. Straight flight uses the base margin.
    speed: f32,
    changed: Option<Instant>,
    below: Option<Instant>,
    steps: u8,
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let v = sub(a, b);
    dot(v, v).sqrt()
}

impl Margin {
    pub(crate) fn scale(&self) -> f32 {
        // Add in tenths first: 1.1f32 + 0.2 rounds above 1.30.
        (MIN * 10. + f32::from(self.steps)) / 10.
    }

    pub(crate) fn sent(&mut self, pose: Pose, now: Instant) {
        let forward = pose.camera(1.).forward();
        let m = Move {
            at: now,
            eye: pose.eye,
            forward,
        };
        // Establish a reference on placement without timing the load.
        let Some(last) = self.last else {
            self.last = Some(m);
            return;
        };
        let dt = now.saturating_duration_since(last.at).as_secs_f32();
        let turn = 2. * (0.5 * distance(last.forward, forward)).min(1.).asin();
        let travel = distance(last.eye, pose.eye);
        // Do not count a lens-only placement or a teleport as a turn.
        if turn < 1e-5 && travel < 1e-5 {
            return;
        }
        if dt > 0.
            && dt < 0.5
            && turn <= crate::play::predict::MAX_TURN
            && travel <= crate::play::predict::MAX_MOVE
        {
            let rate = (turn / dt).min(4.);
            self.speed += (rate - self.speed) * (1. - (-dt / HORIZON).exp());
        } else {
            self.speed = 0.;
        }
        self.last = Some(m);
        if self.pending.len() >= 64 {
            self.pending.pop_front();
        }
        self.pending.push_back(m);
    }

    /// Match the newest pose that actually made it to the pane. Moves
    /// superseded on the wire or in the renderer have no latency sample.
    pub(crate) fn observe(
        &mut self,
        number: u64,
        camera: PictureCamera,
        now: Instant,
        half_y: f32,
        aspect: f32,
    ) {
        if self.frame != number {
            self.frame = number;
            if let Some(i) = self.pending.iter().rposition(|m| {
                distance(m.forward, camera.forward) < 1e-5
                    && distance(m.eye, camera.position) < 1e-4
            }) {
                let dt = now
                    .saturating_duration_since(self.pending[i].at)
                    .as_secs_f32();
                self.pending.drain(..=i);
                // Discard a stalled game or activation. Average the other
                // samples so a single hitch cannot keep growing the margin.
                if dt > 0. && dt < 0.5 {
                    self.latency = Some(self.latency.map_or(dt, |s| s + (dt - s) * 0.2));
                }
            }
        }
        let Some(last) = self.last else { return };
        let age = now.saturating_duration_since(last.at);
        let speed = self.speed * (-age.as_secs_f32() / HORIZON).exp();
        let angle = speed * self.latency.unwrap_or(0.).min(HORIZON);
        let need = required(half_y, aspect, angle);
        self.adjust(need, now);
    }

    fn adjust(&mut self, need: f32, now: Instant) {
        let steps = ((need.clamp(MIN, MAX) * 10.).ceil() - MIN * 10.) as u8;
        // Shrink once the next smaller size has covered a full second,
        // including brief reversals. Grow only beyond the dead band.
        if steps < self.steps {
            if now.saturating_duration_since(*self.below.get_or_insert(now)) < QUIET {
                return;
            }
        } else {
            self.below = None;
            if need <= self.scale() + 0.04 {
                return;
            }
        }
        if self
            .changed
            .is_some_and(|t| now.saturating_duration_since(t) < COOLDOWN)
        {
            return;
        }
        if steps != self.steps {
            self.steps = steps;
            self.changed = Some(now);
            self.below = None;
        }
    }
}

/// For half-field h, moving the edge by angle a takes
/// tan(h + a) / tan(h) times the original half-width. Cover either axis.
fn required(half_y: f32, aspect: f32, angle: f32) -> f32 {
    let t = angle.min(1.).tan();
    let axis = |h: f32| (1. + t / h) / (1. - h * t).max(0.01);
    axis(half_y).max(axis(half_y * aspect))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(yaw: f32) -> Pose {
        Pose {
            yaw,
            pitch: 0.,
            fov: 70.,
            eye: [0.; 3],
        }
    }

    fn frame(pose: Pose) -> PictureCamera {
        let c = pose.camera(1.57);
        PictureCamera {
            position: pose.eye,
            forward: c.forward(),
            up: c.basis()[2],
            fov: c.fov_y,
            near: 0.1,
            far: 500.,
        }
    }

    #[test]
    fn world_camera_overscan_tracks_matched_latency_and_recent_turn_rate() {
        let run = |latency: u64, rate: f32| {
            let start = Instant::now();
            let mut margin = Margin::default();
            margin.sent(pose(0.), start);
            let sent = start + Duration::from_millis(200);
            let moved = pose(rate * 0.2);
            margin.sent(moved, sent);
            // The camera is still turning as the older pose arrives.
            let taken = sent + Duration::from_millis(latency);
            let current = pose(rate * taken.duration_since(start).as_secs_f32());
            margin.sent(current, taken);
            margin.observe(1, frame(moved), taken, 0.525, 1.57);
            assert_eq!(margin.pending.len(), 1);
            assert!((margin.latency.unwrap() * 1000. - latency as f32).abs() < 0.1);
            margin.scale()
        };
        assert_eq!(run(30, 1.2), MIN);
        assert_eq!(run(100, 0.8), 1.20);
        assert_eq!(run(100, 1.2), MAX);
        assert_eq!(run(400, 0.4), MIN);
    }

    #[test]
    fn world_camera_overscan_never_exceeds_130_percent() {
        let start = Instant::now();
        for need in [1., 1.1, 1.14, 1.2, 1.21, 1.3, 1.31, 1.6, f32::MAX] {
            let mut margin = Margin::default();
            margin.adjust(need, start);
            assert!((1.10..=1.30).contains(&margin.scale()), "need {need}");
            if need > 1.2 {
                assert_eq!(margin.scale(), 1.30);
            }
        }
    }

    #[test]
    fn world_camera_overscan_settles_during_steady_flight_and_slow_panning() {
        let start = Instant::now();
        let mut m = Margin::default();
        let moving = |i: u64| {
            let t = i as f32 * 0.05;
            let mut p = pose(2. * t.min(0.5) + 0.2 * t);
            p.eye[0] = 12. * t;
            p
        };
        for i in 0..=100 {
            let now = start + Duration::from_millis(i * 50);
            m.sent(moving(i), now);
            if i > 4 {
                m.observe(i, frame(moving(i - 4)), now, 0.525, 1.57);
            }
            if i == 10 {
                assert_eq!(m.scale(), MAX);
            }
        }
        assert_eq!(m.scale(), MIN);
    }

    #[test]
    fn world_camera_overscan_holds_through_reversals_and_shrinks_one_step() {
        let start = Instant::now();
        let mut m = Margin::default();
        let mut demand = |need, ms| {
            m.adjust(need, start + Duration::from_millis(ms));
            m.scale()
        };
        assert_eq!(demand(1.25, 0), MAX);
        assert_eq!(demand(1.1, 500), MAX);
        assert_eq!(demand(1.1, 2500), MAX);
        assert_eq!(demand(1.25, 3000), MAX);
        assert_eq!(demand(1.1, 3100), MAX);
        assert_eq!(demand(1.25, 3800), MAX);
        assert_eq!(demand(1.18, 4000), MAX);
        assert_eq!(demand(1.18, 5000), 1.20);
        assert_eq!(demand(1.1, 6000), 1.20);
        assert_eq!(demand(1.1, 8000), MIN);
    }
}
