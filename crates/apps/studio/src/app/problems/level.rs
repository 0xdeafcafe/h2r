//! Navigation and repairs for level checks. A row is a snapshot. Re-read the
//! placement before acting, since deletion can give its number to another one.
use super::{App, Problem, Severity};
use crate::app::{Action, playtest_static::Kind, shell::Dest};
use scenario_edit::{BlockKind, Session};

const START: BlockKind = BlockKind::StartingLocations;
const SCENERY: BlockKind = BlockKind::Scenery;
pub(crate) const AREA: &str = "level.placements";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Target {
    Start(usize),
    Pair(usize, usize),
    Gap(usize),
    Lighting,
}

impl Target {
    pub(crate) fn of(p: &Problem) -> Option<Self> {
        if p.area != AREA {
            return None;
        }
        let mut parts = p.code.split('.');
        let kind = parts.next()?;
        let i = parts.next()?.parse().ok()?;
        match kind {
            "start" => Some(Self::Start(i)),
            "pair" => Some(Self::Pair(i, parts.next()?.parse().ok()?)),
            "gap" => Some(Self::Gap(i)),
            "light" => Some(Self::Lighting),
            _ => None,
        }
    }
}

fn position(s: &Session, i: usize) -> Option<[f32; 3]> {
    s.scenario()?.get(START, i, "position").ok()?.as_vec3()
}

// Clip the collision polygon against a standing player's clearance box.
// Checking only the centre ray misses a wall brushing one shoulder.
fn crosses(ring: &[[f32; 3]], at: [f32; 3]) -> bool {
    let lo = [at[0] - 0.12, at[1] - 0.12, at[2] + 0.10];
    let hi = [at[0] + 0.12, at[1] + 0.12, at[2] + 0.72];
    for axis in 0..3 {
        if ring.iter().all(|p| p[axis] < lo[axis]) || ring.iter().all(|p| p[axis] > hi[axis]) {
            return false;
        }
    }
    let mut points = ring.to_vec();
    for axis in 0..3 {
        for (limit, sign) in [(lo[axis], 1.0), (hi[axis], -1.0)] {
            let Some(mut a) = points.last().copied() else { return false };
            let mut out = Vec::new();
            for b in points {
                let inside = |p: [f32; 3]| (p[axis] - limit) * sign >= 0.0;
                if inside(a) != inside(b) {
                    let t = (limit - a[axis]) / (b[axis] - a[axis]);
                    out.push(std::array::from_fn(|k| a[k] + t * (b[k] - a[k])));
                }
                if inside(b) {
                    out.push(b);
                }
                a = b;
            }
            points = out;
        }
    }
    !points.is_empty()
}

fn blocked(s: &Session, at: [f32; 3]) -> bool {
    s.collision().is_some_and(|c| c.surfaces.iter().any(|f| crosses(&f.ring, at)))
}

fn clear_spot(s: &Session, i: usize) -> Option<[f32; 3]> {
    let [x, y, z] = position(s, i)?;
    let c = s.collision()?;
    if !c.errors.is_empty() || c.surfaces.is_empty() {
        return None;
    }
    let objects = s.placed_object_shapes();
    let starts = s.scenario()?.block(START).len();
    for ring in 1..=6 {
        let r = ring as f32 * 0.25;
        for n in 0..16 {
            let (dy, dx) = (n as f32 * std::f32::consts::TAU / 16.0).sin_cos();
            let Some((mut p, normal)) = s.ground_hit_below([x + dx*r, y + dy*r, z]) else { continue };
            if normal[2] < 0.75 || (p[2] - z).abs() > 0.45 {
                continue;
            }
            p[2] += 0.04;
            let near = |q: [f32; 3], radius: f32| {
                (p[0] - q[0]).hypot(p[1] - q[1]) <= radius + 0.18 && (p[2] + 0.36 - q[2]).abs() <= radius + 0.4
            };
            if !blocked(s, p) && !objects.iter().any(|o| near(o.center, o.radius))
                && !(0..starts).any(|j| i != j && position(s, j).is_some_and(|q| near(q, 0.18))) {
                return Some(p);
            }
        }
    }
    None
}

impl App {
    /// A position near a real start that the placement check can diagnose.
    pub(crate) fn problem_start_position(&self, index: usize) -> Option<[f32; 3]> {
        let session = &self.session;
        let at = position(session, index)?;
        if blocked(session, at) {
            return Some(at);
        }
        let distance = |p: &[f32; 3]| (0..3).map(|k| (p[k] - at[k]).powi(2)).sum::<f32>();
        session.collision()?.surfaces.iter()
            .filter(|wall| wall.ring.len() >= 3 && wall.normal()[2].abs() < 0.3)
            .filter_map(|wall| {
                let [x, y, z] = wall.center();
                let start = [x, y, z - 0.4];
                crosses(&wall.ring, start).then_some(start)
            })
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
    }

    pub(super) fn placement_problems(&self) -> Vec<Problem> {
        let s = &self.session;
        let Some(scenario) = s.scenario() else { return Vec::new() };
        let mut rows = Vec::new();
        let mut add = |code, message, severity| rows.push(Problem {
            source: "check", area: AREA.into(), code, message, severity,
            target: s.map_name().unwrap_or("Level").into(),
            asset: None, tool: None, field: None, at: None, path: None,
        });
        for i in 0..scenario.block(START).len() {
            if let Some(at) = position(s, i).filter(|p| blocked(s, *p)) {
                add(format!("start.{i}.{:x}.{:x}.{:x}", at[0].to_bits(), at[1].to_bits(), at[2].to_bits()),
                    format!("Player start {i} intersects the level"), Severity::Error);
            }
        }
        if self.lightmaps_stale().is_some() && self.light_bake_custom_map().is_some() {
            add("light.0".into(), "The level lighting needs another bake".into(), Severity::Note);
        }
        let mut names = std::collections::HashMap::new();
        for i in 0..scenario.block(SCENERY).len() {
            if let Some(name) = scenario.script_name(SCENERY, i).filter(|s| !s.is_empty())
                && let Some(j) = names.insert(name.to_lowercase(), i) {
                add(format!("pair.{j}.{i}"), format!("Two scenery pieces use the name {name}"), Severity::Note);
            }
        }
        if let Some(Ok(report)) = &self.readiness.report {
            for (i, p) in report.problems.iter().enumerate() {
                if matches!(p.kind, Kind::Unreachable | Kind::Island | Kind::OneWay) && p.at.is_some() {
                    add(format!("gap.{i}"), p.plain.clone(), Severity::Note);
                }
            }
        }
        rows
    }

    pub(in crate::app) fn show_placement_problem(&mut self, p: &Problem, repair: bool) {
        if !self.placement_problems().contains(p) {
            return self.error("The level has changed. Check again before using this finding".to_owned());
        }
        if let Err(why) = self.go(Dest::Level) {
            return self.error(why);
        }
        match Target::of(p) {
            Some(Target::Start(i)) => {
                self.run(Action::Select(Some((START, i))));
                if repair {
                    if let Some(position) = clear_spot(&self.session, i) {
                        self.run(Action::MovePlacement { block: START, index: i, position, ypr: None });
                        self.recheck_readiness();
                    } else {
                        self.notice("No clear floor nearby. Drag the selected start onto open ground".to_owned());
                    }
                    let rows = self.placement_problems();
                    self.problems.replace_rows(AREA, rows);
                }
            }
            Some(Target::Pair(a,b)) => self.run(Action::SelectMany(vec![(SCENERY,a),(SCENERY,b)])),
            Some(Target::Gap(i)) => return self.readiness_go(i),
            Some(Target::Lighting) => {
                self.light_bake.dialog.scope = crate::app::light_queue::Scope::Current;
                self.light_bake.dialog.all_bsps = true;
                self.light_bake.dialog.setup = true;
                return self.open_tool_page(crate::app::shell::LinkPage::GenerateLightmaps);
            }
            None => return,
        }
        self.run(Action::FocusSelected);
    }
}

#[test]
fn shoulder_clips_a_wall_but_the_floor_and_a_near_miss_do_not() {
    let wall = [[0.0, -2.0, 0.0], [0.0, 2.0, 0.0], [0.0, 2.0, 3.0], [0.0, -2.0, 3.0]];
    assert!(crosses(&wall, [0.1, 0.0, 0.0]));
    assert!(!crosses(&wall, [0.3, 0.0, 0.0]));
    assert!(!crosses(&wall, [0.0, 0.0, 3.0]));
}
