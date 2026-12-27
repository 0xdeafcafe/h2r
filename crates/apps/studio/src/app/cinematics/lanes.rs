//! A cutscene's camera setups (docs/apps/studio/cinematics.md): each shot's
//! `camera_set`, where its point stands and how long it lasts, for the
//! viewport's frustums and the stage. No UI.

use hs::cinematic::level::CameraPoint;
use hs::cinematic::{Event, Timeline};
use scenario_edit::geometry::Vec3;

use super::lens_at;

fn is(e: &Event, name: &str) -> bool {
    e.call.eq_ignore_ascii_case(name)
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
