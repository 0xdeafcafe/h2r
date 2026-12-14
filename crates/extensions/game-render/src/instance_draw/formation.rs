//! Incursion's live route (Studio director/live/place). The patch set
//! identifies a handover even if we miss some of the subsequent gate cuts.
//! Neither a lighting revision nor an instance edit is a new destination.

use std::sync::{LazyLock, Mutex};

use native_render::bodies::InstanceGroup;
use timeline::host_clock::Instant;

fn place(id: &str) -> Option<(u8, &str)> {
    let (slot, name) = id.strip_prefix("live.")?.split_once('.')?;
    let [digit @ b'0'..=b'4'] = *slot.as_bytes() else {
        return None;
    };
    (!name.is_empty()).then_some((digit - b'0', name))
}

pub(super) fn ground(id: &str) -> Option<u8> {
    let (slot, name) = place(id)?;
    let (x, y) = name.strip_prefix("ground.")?.split_once('.')?;
    x.parse::<i32>().ok()?;
    y.parse::<i32>().ok()?;
    Some(slot)
}

pub(super) fn instance(id: &str) -> Option<u8> {
    let (slot, name) = place(id)?;
    // The outgoing webs belong to the previous place. Only these three
    // disposable faces take the next sweep, including the canyon's.
    if matches!(name, "web.0:0" | "web.1:0" | "web.2:0") {
        return (slot < 4).then_some(5 + slot);
    }
    (slot != 0).then_some(slot)
}

#[derive(Default)]
struct Tracker {
    generation: u64,
    present: u8,
    seen: u8,
    started: [Option<Instant>; 4],
}

impl Tracker {
    fn step(&mut self, generation: u64, present: u8, now: Instant) -> ([f32; 4], [f32; 4]) {
        if self.generation != generation {
            *self = Self {
                generation,
                ..Default::default()
            };
        }
        let added = present & !self.seen;
        self.seen |= present;
        let mut front = [0.; 4];
        let mut strength = [0.; 4];
        for (i, start) in self.started.iter_mut().enumerate() {
            let previous = 1u8 << i;
            let bit = previous << 1;
            // A populated first snapshot or a batch restore is a baseline.
            // Only a single addition to a visible predecessor can arm.
            if present & bit == 0 {
                *start = None;
            } else if added == bit && self.present & present & previous != 0 {
                *start = Some(now);
            }
            let Some(at) = *start else { continue };
            let t = now.duration_since(at).as_secs_f32();
            if t >= 2.0 {
                *start = None;
                continue;
            }
            let seam = 224. + 256. * i as f32;
            // Cross the three webs over six nominal 30 Hz ticks. Match
            // the initial road speed to the gate speed (70 wu/s).
            let u = ((t - 0.2) / 1.4).clamp(0., 1.);
            front[i] = seam - 14. * (1. - t / 0.2).max(0.) + u * (98. + 158. * u);
            strength[i] = smooth((2. - t) / 0.4);
        }
        self.present = present;
        (front, strength)
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

pub(super) fn frame<'a>(
    map: Option<&str>,
    patches: impl Iterator<Item = &'a str>,
    groups: &mut [InstanceGroup],
) {
    static TRACKER: LazyLock<Mutex<Tracker>> = LazyLock::new(Default::default);
    let mut tracker = TRACKER.lock().unwrap_or_else(|e| e.into_inner());
    if !agent::hot::region::is_incursion(map) {
        *tracker = Tracker::default();
        return;
    }
    let mask = patches
        .filter_map(ground)
        .fold(0u8, |bits, i| bits | (1 << i));
    let (front, strength) = tracker.step(
        render_bridge::native_map_work::generation(),
        mask,
        Instant::now(),
    );
    for group in groups {
        group.formation.front = front;
        group.formation.strength = strength;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn only_the_outgoing_webs_follow_the_next_destination() {
        assert_eq!(ground("live.0.ground.-1.-3"), Some(0));
        assert_eq!(ground("live.4.ground.31.0"), Some(4));
        for id in [
            "live.1.ground",
            "live.1.ground.7.0.old",
            "live.01.ground.7.0",
            "live.5.ground.0.0",
        ] {
            assert_eq!(ground(id), None);
        }
        for id in [
            "live.0.web.3:0",
            "live.0.web.0:1",
            "live.0.cut.6:0",
            "live.0.door.left:0",
            "other.1.web.1:0",
        ] {
            assert_eq!(instance(id), None);
        }
        for i in 0..4 {
            for j in 0..3 {
                assert_eq!(instance(&format!("live.{i}.web.{j}:0")), Some(5 + i));
            }
        }
        assert_eq!(instance("live.1.vault.6:0"), Some(1));
        assert_eq!(instance("live.4.terminal:0"), Some(4));
    }

    #[test]
    fn one_sweep_across_successive_cuts_then_a_soft_stop() {
        let start = Instant::now();
        let mut tracker = Tracker::default();
        assert_eq!(tracker.step(1, 1, start).1, [0.; 4]);
        let mut sample = |ms| tracker.step(1, 3, start + Duration::from_millis(ms));
        let (x, a) = sample(0);
        assert_eq!((x[0], a), (210., [1., 0., 0., 0.]));
        assert!((sample(67).0[0] - 214.69).abs() < 0.01);
        assert!((sample(133).0[0] - 219.31).abs() < 0.01);
        assert_eq!(sample(200).0[0], 224.);
        assert_eq!(sample(1600).0[0], 480.);
        assert!((sample(1800).1[0] - 0.5).abs() < 1e-5);
        assert_eq!(sample(2000).1, [0.; 4]);
        assert_eq!(sample(4000).1, [0.; 4]);
    }

    #[test]
    fn restores_reloads_and_reused_slots_stay_quiet() {
        let mut tracker = Tracker::default();
        let t = Instant::now();
        for (generation, mask) in [(1, 0), (1, 3), (1, 1), (1, 3), (1, 15), (2, 7)] {
            assert_eq!(tracker.step(generation, mask, t).1, [0.; 4]);
        }
        assert_eq!(tracker.step(2, 15, t).1, [0., 0., 1., 0.]);
        assert_eq!(tracker.step(2, 7, t).1, [0.; 4]);
        assert_eq!(tracker.step(2, 15, t).1, [0.; 4]);
        assert_eq!(tracker.step(2, 31, t).1, [0., 0., 0., 1.]);
        assert_eq!(tracker.step(3, 31, t).1, [0.; 4]);
    }
}
