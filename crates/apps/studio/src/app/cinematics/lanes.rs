//! The Camera track's property lanes and camera setups
//! (docs/apps/studio/cinematics.md, "Camera lanes" and "Step out"): what
//! the camera's position, rotation, lens and the screen's fade are at any
//! tick of a cutscene, sampled for the lanes' inline curves; the keys the
//! script sets on each, with how the value gets from one to the next; and
//! each shot's camera setup, for the step-out view's frustums. No UI.
//!
//! | Lane | Value | Keys |
//! |---|---|---|
//! | Position | the camera's x, y and z ([`pose_at`]) | each `camera_set` |
//! | Rotation | its yaw, pitch and roll | each `camera_set` |
//! | Lens | the field of view, degrees ([`lens_at`]) | each `camera_set_field_of_view` |
//! | Fade | 0 clear to 1 black ([`fade_at`]) | each `fade_out` and `fade_in` |

use hs::cinematic::level::CameraPoint;
use hs::cinematic::{Event, Timeline};
use scenario_edit::geometry::Vec3;

use super::{lens_at, pose_at};

/// One property lane of the Camera track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    Position,
    Rotation,
    Lens,
    Fade,
}

impl Lane {
    pub const ALL: [Lane; 4] = [Lane::Position, Lane::Rotation, Lane::Lens, Lane::Fade];

    pub fn name(self) -> &'static str {
        match self {
            Lane::Position => "Position",
            Lane::Rotation => "Rotation",
            Lane::Lens => "Lens",
            Lane::Fade => "Fade",
        }
    }

    /// How many values the lane draws: three for a position or a rotation.
    pub fn width(self) -> usize {
        match self {
            Lane::Position | Lane::Rotation => 3,
            Lane::Lens | Lane::Fade => 1,
        }
    }
}

/// How a key's value gets to the next: held (a cut), along a line (a
/// timed move), or eased.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ease {
    Hold,
    Linear,
    Smooth,
}

/// A key on a lane: its tick and how it leaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub lane: Lane,
    pub tick: u32,
    pub ease: Ease,
    /// The ticks its move takes (0 for a cut).
    pub ticks: u32,
}

fn is(e: &Event, name: &str) -> bool {
    e.call.eq_ignore_ascii_case(name)
}

/// How black the screen is at `tick`, 0 clear to 1 black: a `fade_out`
/// goes to 1 over its ticks, a `fade_in` back to 0 (from whatever the
/// last fade left).
pub fn fade_at(timeline: &Timeline, tick: u32) -> f32 {
    // (from, to, start, ticks): the fade running from `from` to `to`.
    let at = |(from, to, start, ticks): (f32, f32, u32, u32), t: u32| {
        let gone = t.saturating_sub(start);
        if ticks == 0 || gone >= ticks { to } else { from + (to - from) * gone as f32 / ticks as f32 }
    };
    let mut run = (0.0_f32, 0.0_f32, 0, 0);
    for e in timeline.events.iter().filter(|e| e.tick <= tick) {
        let to = if is(e, "fade_out") {
            1.0
        } else if is(e, "fade_in") {
            0.0
        } else {
            continue;
        };
        run = (at(run, e.tick), to, e.tick, e.ticks.unwrap_or(0));
    }
    at(run, tick)
}

/// The values of `lane` at `tick`: none where the camera has no pose.
pub fn value_at(lane: Lane, timeline: &Timeline, points: &[CameraPoint], tick: u32) -> Option<Vec<f32>> {
    match lane {
        Lane::Position => pose_at(timeline, points, tick).map(|p| p.position.to_vec()),
        Lane::Rotation => pose_at(timeline, points, tick).map(|p| p.orientation.iter().map(|r| r.to_degrees()).collect()),
        Lane::Lens => Some(vec![lens_at(timeline, tick)]),
        Lane::Fade => Some(vec![fade_at(timeline, tick)]),
    }
}

/// The keys the script sets on each lane, in tick order.
pub fn keys(timeline: &Timeline) -> Vec<Key> {
    let mut out = Vec::new();
    for e in &timeline.events {
        let ticks = e.ticks.unwrap_or(0);
        let ease = if ticks == 0 { Ease::Hold } else { Ease::Smooth };
        if is(e, "camera_set") {
            // The game eases a camera's move; Studio draws it straight.
            out.push(Key { lane: Lane::Position, tick: e.tick, ease, ticks });
            out.push(Key { lane: Lane::Rotation, tick: e.tick, ease, ticks });
        } else if is(e, "camera_set_field_of_view") {
            let ease = if ticks == 0 { Ease::Hold } else { Ease::Linear };
            out.push(Key { lane: Lane::Lens, tick: e.tick, ease, ticks });
        } else if is(e, "fade_out") || is(e, "fade_in") {
            let ease = if ticks == 0 { Ease::Hold } else { Ease::Linear };
            out.push(Key { lane: Lane::Fade, tick: e.tick, ease, ticks });
        }
    }
    out.sort_by_key(|k| k.tick);
    out
}

/// A lane's values at `samples` ticks, and the low and high of each
/// value over them (a flat value gets a range of one either side, so it
/// draws across the middle). A tick with no value is `None`.
pub struct Sampled {
    pub at: Vec<(u32, Option<Vec<f32>>)>,
    pub range: Vec<(f32, f32)>,
}

pub fn sample(lane: Lane, timeline: &Timeline, points: &[CameraPoint], samples: &[u32]) -> Sampled {
    let at: Vec<(u32, Option<Vec<f32>>)> = samples.iter().map(|&t| (t, value_at(lane, timeline, points, t))).collect();
    let mut range = vec![(f32::INFINITY, f32::NEG_INFINITY); lane.width()];
    for v in at.iter().filter_map(|(_, v)| v.as_ref()) {
        for (r, x) in range.iter_mut().zip(v) {
            if x.is_finite() {
                *r = (r.0.min(*x), r.1.max(*x));
            }
        }
    }
    for r in &mut range {
        if !r.0.is_finite() {
            *r = (0.0, 1.0);
        } else if r.1 - r.0 < 1e-4 {
            *r = (r.0 - 1.0, r.1 + 1.0);
        }
    }
    if lane == Lane::Fade {
        range = vec![(0.0, 1.0)];
    }
    Sampled { at, range }
}

/// Where `v` sits between `lo` (0) and `hi` (1).
pub fn share(v: f32, (lo, hi): (f32, f32)) -> f32 {
    if hi - lo <= 0.0 || !v.is_finite() { 0.5 } else { ((v - lo) / (hi - lo)).clamp(0.0, 1.0) }
}

/// One camera setup of a cutscene: a shot's `camera_set`, its point and
/// where it stands, from its tick to the next shot's.
#[derive(Clone, Debug, PartialEq)]
pub struct Setup {
    pub tick: u32,
    pub end: u32,
    pub name: String,
    pub position: Vec3,
    pub orientation: Vec3,
    /// The lens at its tick, degrees.
    pub lens: f32,
}

/// Every camera setup of `timeline` over `points`, in order; a
/// `camera_set` to a point the map does not have gives none.
pub fn setups(timeline: &Timeline, points: &[CameraPoint]) -> Vec<Setup> {
    let sets: Vec<&Event> = timeline.events.iter().filter(|e| is(e, "camera_set")).collect();
    sets.iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let name = e.subject()?;
            let p = points.iter().find(|p| p.name.eq_ignore_ascii_case(name))?;
            let end = sets.get(i + 1).map_or(timeline.ticks.max(e.tick), |n| n.tick);
            Some(Setup {
                tick: e.tick,
                end,
                name: p.name.clone(),
                position: p.position,
                orientation: p.orientation,
                lens: lens_at(timeline, e.tick),
            })
        })
        .collect()
}

/// The setup live at `tick`: the last that starts at or before it.
pub fn active(setups: &[Setup], tick: u32) -> Option<usize> {
    setups.iter().rposition(|s| s.tick <= tick)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hs::cinematic::Track;

    fn event(tick: u32, call: &str, args: &[&str], ticks: Option<u32>) -> Event {
        Event {
            tick,
            track: Track::Camera,
            call: call.into(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            ticks,
            span: (0, 0),
            after_open: false,
        }
    }

    fn point(name: &str, x: f32) -> CameraPoint {
        CameraPoint { name: name.into(), position: [x, 0.0, 0.0], orientation: [0.0; 3] }
    }

    #[test]
    fn a_fade_runs_over_its_ticks_and_back() {
        let t = Timeline {
            events: vec![event(30, "fade_out", &["0", "0", "0", "30"], Some(30)), event(90, "fade_in", &["0", "0", "0", "10"], Some(10))],
            ticks: 120,
            open: 0,
        };
        assert_eq!(fade_at(&t, 0), 0.0);
        assert!((fade_at(&t, 45) - 0.5).abs() < 1e-6);
        assert_eq!(fade_at(&t, 60), 1.0);
        assert!((fade_at(&t, 95) - 0.5).abs() < 1e-6);
        assert_eq!(fade_at(&t, 100), 0.0);
    }

    #[test]
    fn keys_say_how_each_lane_moves() {
        let t = Timeline {
            events: vec![
                event(0, "camera_set", &["a", "0"], Some(0)),
                event(30, "camera_set", &["b", "60"], Some(60)),
                event(40, "camera_set_field_of_view", &["50", "15"], Some(15)),
                event(50, "fade_out", &["0", "0", "0", "0"], Some(0)),
            ],
            ticks: 120,
            open: 0,
        };
        let k = keys(&t);
        let of = |lane| k.iter().filter(|k| k.lane == lane).map(|k| (k.tick, k.ease)).collect::<Vec<_>>();
        assert_eq!(of(Lane::Position), [(0, Ease::Hold), (30, Ease::Smooth)]);
        assert_eq!(of(Lane::Rotation), [(0, Ease::Hold), (30, Ease::Smooth)]);
        assert_eq!(of(Lane::Lens), [(40, Ease::Linear)]);
        assert_eq!(of(Lane::Fade), [(50, Ease::Hold)]);
    }

    #[test]
    fn a_lane_samples_into_its_own_range() {
        let t = Timeline {
            events: vec![event(0, "camera_set", &["a", "0"], Some(0)), event(30, "camera_set", &["b", "30"], Some(30))],
            ticks: 90,
            open: 0,
        };
        let points = [point("a", 0.0), point("b", 10.0)];
        let s = sample(Lane::Position, &t, &points, &[0, 45, 60, 90]);
        assert_eq!(s.range.len(), 3);
        assert_eq!(s.range[0], (0.0, 10.0));
        // y and z never move: a flat range either side.
        assert_eq!(s.range[1], (-1.0, 1.0));
        let x = s.at[1].1.as_ref().map(|v| v[0]).unwrap_or(f32::NAN);
        assert!((share(x, s.range[0]) - 0.5).abs() < 1e-5);
        assert_eq!(sample(Lane::Fade, &t, &points, &[0]).range, [(0.0, 1.0)]);
        assert_eq!(share(3.0, (3.0, 3.0)), 0.5);
    }

    #[test]
    fn each_shot_is_a_setup_until_the_next() {
        let t = Timeline {
            events: vec![
                event(0, "camera_set", &["a", "0"], Some(0)),
                event(30, "camera_set", &["gone", "0"], Some(0)),
                event(60, "camera_set", &["b", "0"], Some(0)),
            ],
            ticks: 100,
            open: 0,
        };
        let points = [point("a", 0.0), point("b", 10.0)];
        let s = setups(&t, &points);
        let spans: Vec<_> = s.iter().map(|s| (s.name.as_str(), s.tick, s.end)).collect();
        assert_eq!(spans, [("a", 0, 30), ("b", 60, 100)]);
        assert_eq!(active(&s, 0), Some(0));
        assert_eq!(active(&s, 59), Some(0));
        assert_eq!(active(&s, 75), Some(1));
        assert_eq!(active(&[], 75), None);
    }
}
