//! Size the spare field from recently displayed camera moves. Only the
//! docked editor's IOSurface path feeds this controller.
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use agent_proto::picture::PictureCamera;
use scenario_edit::geometry::{dot, sub};

use crate::play::{camera::Pose, predict::DEPTH};

pub(crate) const MIN: f32 = 1.10;
pub(crate) const MAX: f32 = 1.60;
const COOLDOWN: Duration = Duration::from_secs(3);
const QUIET: Duration = Duration::from_secs(3);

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
    // Angular speed envelope in rad/s, including translation at the
    // predictor's depth. A turn's reversal shouldn't trigger a resize.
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
        MIN + self.steps as f32 * 0.1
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
            let rate = (turn + travel / DEPTH) / dt;
            self.speed = (self.speed * (-dt / 1.5).exp()).max(rate.min(4.));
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
        let speed = self.speed * (-age.as_secs_f32() / 1.5).exp();
        let angle = speed * self.latency.unwrap_or(0.);
        let need = required(half_y, aspect, angle);
        self.adjust(need, age, now);
    }

    fn adjust(&mut self, need: f32, age: Duration, now: Instant) {
        let scale = self.scale();
        let low = need < scale - 0.12;
        if !low {
            self.below = None;
        }
        let sustained =
            low && now.saturating_duration_since(*self.below.get_or_insert(now)) >= QUIET;
        if self
            .changed
            .is_some_and(|t| now.saturating_duration_since(t) < COOLDOWN)
        {
            return;
        }
        // Grow above a dead band. Shrink only after sustained lower
        // demand, or return to the minimum after three seconds at rest.
        let target = if age >= QUIET {
            MIN
        } else if need > scale + 0.04 || sustained {
            need
        } else {
            return;
        };
        let steps = ((target * 10.).ceil() - MIN * 10.).clamp(0., 5.) as u8;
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
    axis(half_y).max(axis(half_y * aspect)).clamp(MIN, MAX)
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
            // The first pose is superseded. Only the second one is taken.
            margin.sent(pose(0.), start);
            let sent = start + Duration::from_millis(50);
            let moved = pose(rate * 0.05);
            margin.sent(moved, sent);
            let taken = sent + Duration::from_millis(latency);
            margin.observe(1, frame(moved), taken, 0.525, 1.57);
            assert!(margin.pending.is_empty());
            assert!((margin.latency.unwrap() * 1000. - latency as f32).abs() < 0.1);
            margin.scale()
        };
        assert_eq!(run(30, 1.2), MIN);
        assert!(run(140, 1.2) > run(140, 0.4));
        assert!(run(140, 1.2) < run(240, 1.2));
        assert_eq!(run(240, 1.2), MAX);
    }

    #[test]
    fn world_camera_overscan_holds_through_reversals_and_shrinks_at_rest() {
        let start = Instant::now();
        let mut m = Margin::default();
        let mut demand = |need, ms, age| {
            m.adjust(
                need,
                Duration::from_millis(age),
                start + Duration::from_millis(ms),
            );
            m.scale()
        };
        let large = demand(1.46, 0, 0);
        assert!((large - 1.5).abs() < 1e-5);
        assert_eq!(demand(1.6, 2500, 0), large);
        assert_eq!(demand(1.53, 4000, 0), large);
        assert_eq!(demand(1.1, 4200, 0), large);
        assert_eq!(demand(1.46, 5400, 0), large);
        assert_eq!(demand(1.2, 5500, 0), large);
        assert_eq!(demand(1.2, 8400, 0), large);
        assert!(demand(1.2, 8600, 0) < large);
        assert_eq!(demand(1.2, 12000, 3300), MIN);
    }
}
