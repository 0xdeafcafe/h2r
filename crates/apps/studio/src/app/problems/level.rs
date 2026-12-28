//! Navigation and repairs for level checks. A row is a snapshot. Re-read the
//! placement before acting, since deletion can give its number to another one.
use super::{App, Problem, Severity};
use crate::app::light_bake::{Bsps, TIERS};
use crate::app::light_queue::{DEFAULT_MEMORY, Plan, Scope};
use crate::app::playtest_static::{self, Kind};
use crate::app::bsp_areas::AreaAction;
use crate::app::frame::plural;
use crate::app::{Action, shell::Dest};
use scenario_edit::scenario::PlacementId;
use scenario_edit::{BlockKind, Session};

const START: BlockKind = BlockKind::StartingLocations;
const SCENERY: BlockKind = BlockKind::Scenery;
pub(crate) const AREA: &str = "level.placements";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Target {
    Start(usize),
    Pair(usize, usize),
    /// A finding of the level check, by its place in the report.
    Gap(usize),
    /// A way down with no way back up, by its place in the report's notes.
    Trap(usize),
    /// One BSP's baked light.
    Area(u16),
    Lighting,
}

impl Target {
    pub(crate) fn of(p: &Problem) -> Option<Self> {
        if p.area != AREA {
            return None;
        }
        let mut parts = p.code.split('.');
        let kind = parts.next()?;
        let i: usize = parts.next()?.parse().ok()?;
        match kind {
            "start" => Some(Self::Start(i)),
            "pair" => Some(Self::Pair(i, parts.next()?.parse().ok()?)),
            "gap" => Some(Self::Gap(i)),
            "trap" => Some(Self::Trap(i)),
            "area" => Some(Self::Area(u16::try_from(i).ok()?)),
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

/// Whether player start `i` is as the level's source has it.
fn start_as_source(s: &Session, i: usize) -> bool {
    let Some(block) = s.scenario().map(|s| s.block(START)) else { return false };
    let Some(PlacementId::Source(was)) = block.placement_id(i) else { return false };
    block.source_entries().get(was).map(Vec::as_slice) == block.entry(i)
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Whether the open level is one of the disc's, edited or not, and not
    /// a package's own. What the game shipped with is no problem to put
    /// right, so the list has only what the edits brought.
    pub(super) fn is_disc_level(&self) -> bool {
        self.session.package_dir().is_none()
    }

    /// What the squad checks say of the level that they don't say of it as
    /// the disc has it: a thing moved from one bad place to another is new.
    pub(super) fn new_encounter_findings(&mut self) -> std::collections::HashSet<String> {
        if !self.session.encounters().is_some_and(|state| state.is_modified()) {
            return Default::default();
        }
        let own = self.session.audit_source_encounters();
        self.encounter_findings().iter().filter(|f| !own.contains(f)).map(|f| f.message.clone()).collect()
    }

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
        let map = s.map_name().unwrap_or("Level");
        // Which BSP a place is in, where the level has several.
        let area = |at: [f32; 3]| {
            let level = s.collision().filter(|c| c.bsps.len() > 1)?;
            Some(self.areas.rendered.name_of(u16::try_from(level.locate(at, None)?.bsp).ok()?))
        };
        let within = |area: Option<String>| area.map_or_else(|| map.to_owned(), |area| format!("{map}, {area}"));
        let mut rows = Vec::new();
        let mut add = |code, message, severity, target| rows.push(Problem {
            source: "check", area: AREA.into(), code, message, severity, target,
            asset: None, tool: None, field: None, at: None, path: None,
        });
        for i in (0..scenario.block(START).len()).filter(|&i| !self.is_disc_level() || !start_as_source(s, i)) {
            if let Some(at) = position(s, i).filter(|p| blocked(s, *p)) {
                add(format!("start.{i}.{:x}.{:x}.{:x}", at[0].to_bits(), at[1].to_bits(), at[2].to_bits()),
                    format!("Player start {i} is inside a wall"), Severity::Error, within(area(at)));
            }
        }
        if self.light_bake_custom_map().is_some() {
            let (auto, several) = (&self.light_bake.auto, self.light_bake.auto.bsps() > 1);
            let old = auto.out_of_date();
            // The whole level, with nothing known of which lights: one row.
            let each = old.iter().any(|(_, lights)| lights.is_some()) || !old.is_empty() && old.len() < auto.bsps();
            for (bsp, lights) in old.into_iter().filter(|_| each) {
                let place = within(several.then(|| self.areas.rendered.name_of(bsp)));
                let (words, severity) = match lights {
                    Some(n) => (format!("{} changed since the last bake", plural(n, "light", "lights")), Severity::Warning),
                    None => ("The baked light here is out of date".to_owned(), Severity::Note),
                };
                add(format!("area.{bsp}"), words, severity, place);
            }
            if !each && self.lightmaps_stale().is_some() {
                add("light.0".into(), "The level lighting needs another bake".into(), Severity::Note, map.to_owned());
            }
        }
        let mut names = std::collections::HashMap::new();
        for i in 0..scenario.block(SCENERY).len() {
            if let Some(name) = scenario.script_name(SCENERY, i).filter(|s| !s.is_empty())
                && let Some(j) = names.insert(name.to_lowercase(), i) {
                add(format!("pair.{j}.{i}"), format!("Two scenery pieces use the name {name}"), Severity::Note, map.to_owned());
            }
        }
        if let Some(Ok(report)) = &self.readiness.report {
            for (i, p) in report.problems.iter().enumerate() {
                if matches!(p.kind, Kind::Unreachable | Kind::Island) && let Some(at) = p.at {
                    add(format!("gap.{i}"), p.plain.clone(), Severity::Note, within(area(at)));
                }
            }
            // Many a level has these by design, so the check keeps them as notes.
            for (i, p) in report.info.iter().enumerate().filter(|(_, p)| p.is_drop()) {
                let Some(at) = p.at else { continue };
                let words = area(at).map_or_else(|| "No way back up on foot".to_owned(), |area| format!("No way back up from {area} on foot"));
                add(format!("trap.{i}"), words, Severity::Note, within(area(at)));
            }
        }
        rows
    }

    /// The row's link where it puts something right: the start is moved, the
    /// BSP's light is baked.
    pub(in crate::app) fn repair_problem(&mut self, p: &Problem) {
        if p.area == super::unpackaged::AREA {
            return self.package_changed_tag(p);
        }
        self.show_placement_problem(p, true);
    }

    pub(in crate::app) fn show_placement_problem(&mut self, p: &Problem, repair: bool) {
        let target = Target::of(p);
        // A light more changed leaves it the same area to bake.
        let same = |now: &Problem| now.code == p.code && (now.message == p.message || matches!(target, Some(Target::Area(_))));
        if !self.placement_problems().iter().any(same) {
            return self.error("The level has changed. Check again before using this finding".to_owned());
        }
        if repair && let Some(Target::Area(bsp)) = target {
            return self.bake_area(bsp);
        }
        if let Err(why) = self.go(Dest::Level) {
            return self.error(why);
        }
        match target {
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
            Some(Target::Trap(i)) => {
                let at = self.readiness.report.as_ref().and_then(|r| r.as_ref().ok()).and_then(|r| r.info.get(i)?.at);
                if let Some(at) = at {
                    let to = crate::camera::frame_sphere(self.session.camera(), at, playtest_static::FOCUS_RADIUS);
                    *self.session.camera_mut() = to;
                }
                return;
            }
            Some(Target::Area(bsp)) => {
                if self.light_bake.auto.bsps() > 1 {
                    self.run(Action::Area(AreaAction::Render(bsp)));
                }
                return;
            }
            Some(Target::Lighting) => {
                self.light_bake.dialog.scope = Scope::Current;
                self.light_bake.dialog.all_bsps = true;
                self.light_bake.dialog.setup = true;
                return self.open_tool_page(crate::app::shell::LinkPage::GenerateLightmaps);
            }
            None => return,
        }
        self.run(Action::FocusSelected);
    }

    /// Bakes one BSP's light, as **Bake this area** of the light page does.
    fn bake_area(&mut self, bsp: u16) {
        let Some(map) = self.light_bake_custom_map() else {
            return self.error("The light of this level can't be baked".to_owned());
        };
        let tier = self.light_bake.pick_tier.min(TIERS.len() - 1);
        let plan = Plan { maps: vec![map.clone()], bsps: Bsps::One(bsp), tier: TIERS[tier].into(), memory: DEFAULT_MEMORY.into(), skip_up_to_date: false };
        let place = if self.light_bake.auto.bsps() > 1 { self.areas.rendered.name_of(bsp) } else { map };
        match self.light_queue_start(plan) {
            Ok(_) => self.info(format!("Baking the light of {place}. Output shows how far it is")),
            Err(why) => self.error(why),
        }
    }
}

#[test]
fn shoulder_clips_a_wall_but_the_floor_and_a_near_miss_do_not() {
    let wall = [[0.0, -2.0, 0.0], [0.0, 2.0, 0.0], [0.0, 2.0, 3.0], [0.0, -2.0, 3.0]];
    assert!(crosses(&wall, [0.1, 0.0, 0.0]));
    assert!(!crosses(&wall, [0.3, 0.0, 0.0]));
    assert!(!crosses(&wall, [0.0, 0.0, 3.0]));
}
