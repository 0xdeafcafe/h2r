//! The Encounters editor (docs/apps/studio/encounters.md): what is
//! selected, the armed place tool, Fill's settings, and the commands the
//! panel, the viewport and `encounters.*` share.
//!
//! The document is the scenario session's
//! ([`scenario_edit::encounters`]): every command is
//! [`scenario_edit::Session::edit_encounters`], so it is one step of the
//! map's own undo, and a drag (the gizmo, a scrubbed number) is one step
//! until [`EncounterAction::EndGesture`].
use scenario_edit::encounters::{AreaSet, EncounterState, Encounters, Limits, Target, Val, position_at};
use scenario_edit::geometry::Vec3;

use super::App;
use crate::viewport::desk::Desk;
use crate::viewport::scatter::{self, Amount, Region, Spec, Yaw};

/// What a click on the level adds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placing {
    /// A squad, with its first starting location.
    Squad,
    /// A starting location of the selected squad.
    Start,
    /// A firing position in the selected area.
    Position,
}

/// Where Fill puts its points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FillSource {
    /// On the pathfinding's floor sectors when the level has any round the
    /// area, else on the ground.
    #[default]
    Auto,
    /// On the pathfinding's floor sectors only: every point is one an
    /// actor can stand on.
    Sectors,
    /// On the level's ground (Scatter's points).
    Ground,
}

impl Placing {
    pub fn name(self) -> &'static str {
        match self {
            Placing::Squad => "squad",
            Placing::Start => "start",
            Placing::Position => "position",
        }
    }

    /// What a click adds once `to` is selected: what is picked says what
    /// goes with it.
    fn after(self, to: Option<Target>) -> Placing {
        match (self, to) {
            (_, Some(Target::Squad(_) | Target::Start(..))) => Placing::Start,
            (_, Some(Target::Area(..) | Target::Position(..))) => Placing::Position,
            // There is no squad for it to go to.
            (Placing::Start, _) => Placing::Squad,
            (as_it_was, _) => as_it_was,
        }
    }
}

impl FillSource {
    pub fn name(self) -> &'static str {
        match self {
            FillSource::Auto => "auto",
            FillSource::Sectors => "sectors",
            FillSource::Ground => "ground",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        [FillSource::Auto, FillSource::Sectors, FillSource::Ground].into_iter().find(|f| f.name() == s)
    }
}

/// Fill's settings: how many firing positions, how far apart, where, and
/// the seed of the next run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fill {
    pub count: usize,
    pub spacing: f32,
    pub seed: u64,
    pub source: FillSource,
}

impl Default for Fill {
    fn default() -> Self {
        Self { count: 8, spacing: 1.5, seed: 1, source: FillSource::Auto }
    }
}

/// The last check's findings and the state they were made of.
#[derive(Clone, Debug, Default)]
pub struct CheckCache {
    /// The map, its placement revision (every edit and undo moves it) and
    /// its pathfinding's sector count the findings are for.
    pub key: Option<(u64, u64, usize)>,
    pub findings: Vec<scenario_edit::encounters::Finding>,
}

/// The Encounters editor's state.
#[derive(Default)]
pub struct EncountersTool {
    pub selected: Option<Target>,
    /// The Squads pane's filter.
    pub search: String,
    pub placing: Option<Placing>,
    pub fill: Fill,
    /// The last check ([`App::encounter_findings`]).
    pub check: CheckCache,
    /// The paired game's actors, drawn while on (`app::encounters_live`).
    pub live: crate::app::encounters_live::Live,
    /// The merge key of the drag in progress.
    gesture: Option<u64>,
    /// The world the selection was made in: a new map clears it.
    world: Option<u64>,
}

/// A command of the Encounters editor.
#[derive(Clone, Debug, PartialEq)]
pub enum EncounterAction {
    Select(Option<Target>),
    /// Set fields of one element, as one undo step.
    Set { target: Target, fields: Vec<(String, Val)> },
    /// One frame of a drag: merged with the rest of it into one step.
    Gesture { target: Target, fields: Vec<(String, Val)> },
    EndGesture,
    /// A squad with one starting location at `at`, facing `yaw`. With a
    /// `character` (a tag of the map) it is of that, else it is like the
    /// selected squad.
    PlaceSquad { name: Option<String>, character: Option<String>, at: Vec3, yaw: f32 },
    /// A starting location for squad `squad` at `at`, facing `yaw`.
    AddStart { squad: usize, at: Vec3, yaw: f32 },
    /// A firing position in area `area` of zone `zone`.
    AddPosition { zone: usize, area: usize, at: Vec3 },
    /// Firing positions over area `area`'s ground ([`Fill`]).
    Fill { zone: usize, area: usize },
    /// Send an order's squads to one more area, in its primary or
    /// secondary set.
    AddOrderArea { order: usize, set: AreaSet, zone: usize, area: usize, kind: u16 },
    /// Take entry `index` off an order's set.
    RemoveOrderArea { order: usize, set: AreaSet, index: usize },
    /// Bind the firing positions of a zone (or every zone) to the
    /// pathfinding sectors they stand on.
    Bind { zone: Option<usize> },
    Remove(Target),
    AddSquad { name: String },
    AddZone { name: String },
    AddArea { zone: usize, name: String },
    /// Bring the camera round to an element.
    Frame(Target),
    /// Rest a spawn or firing position on the level below it.
    Ground(Target),
    Arm(Option<Placing>),
    /// Start or stop reading the paired game's actors.
    Live(bool),
}

/// Why a command did not happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The request is wrong: an element that is not there, a value of the
    /// wrong kind.
    Params(String),
    /// The request is fine and the editor will not: no map, growth off,
    /// the map's own squads.
    Refused(String),
}

impl Refusal {
    pub fn message(&self) -> &str {
        match self {
            Refusal::Params(m) | Refusal::Refused(m) => m,
        }
    }
}

impl From<scenario_edit::Error> for Refusal {
    fn from(e: scenario_edit::Error) -> Self {
        use scenario_edit::Error as E;
        match e {
            E::Value(..) | E::NoField(_) | E::NoEntry(..) => Refusal::Params(e.to_string()),
            _ => Refusal::Refused(e.to_string()),
        }
    }
}

/// The name `prefix_<n>` with the first `n` none of `taken` has, ignoring
/// case.
pub fn fresh_name(prefix: &str, taken: impl Iterator<Item = String>) -> String {
    let taken: Vec<String> = taken.collect();
    (0..)
        .map(|n| format!("{prefix}_{n}"))
        .find(|n| !taken.iter().any(|t| t.eq_ignore_ascii_case(n)))
        .expect("a free name")
}

/// Why `target` can't be taken out.
pub fn removal_off(state: &EncounterState, target: Target) -> Option<&'static str> {
    match target {
        Target::Position(..) => None,
        Target::Squad(s) => (s < state.source.squads.len()).then_some("The map's own squads stay: scripts name them by their place"),
        Target::Start(s, i) => {
            let own = state.source.squads.get(s).is_some_and(|q| i < q.starts.len());
            (state.scripted && own).then_some("The map's scripts may name this squad's members by their place")
        }
        _ => Some("Only squads, their members and firing points are taken out here"),
    }
}

/// The zone with the firing position nearest `at` in its structure.
fn nearest_zone(e: &Encounters, at: Vec3, bsp_at: impl Fn(Vec3) -> Option<usize>) -> Option<usize> {
    let bsp = bsp_at(at)?;
    let bsp_at = &bsp_at;
    let far = |p: Vec3| (0..3).map(|k| (p[k] - at[k]).powi(2)).sum::<f32>();
    let all = e.zones.iter().enumerate().flat_map(|(index, zone)| {
        let fixed = scenario_edit::encounters::audit::zone_bsp(&zone.raw);
        zone.positions.iter().filter_map(move |raw| {
            let point = position_at(raw);
            let owner = fixed.or_else(|| bsp_at(point));
            (owner == Some(bsp)).then(|| (index, far(point)))
        })
    });
    all.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(z, _)| z)
}

/// A squad says how many of its members come out at each difficulty. One
/// that used all `before` of them uses all it has.
fn all_used(e: &mut Encounters, squad: usize, before: usize, limits: &Limits) -> scenario_edit::Result<()> {
    let target = Target::Squad(squad);
    let count = e.squad(squad)?.starts.len();
    for field in ["normal_count", "legendary_count"] {
        if e.get(target, field)? == Val::Int(before as i64) {
            e.set(target, field, Val::Int(count as i64), limits)?;
        }
    }
    Ok(())
}

/// The yaw of a spawn placed at `at` from a camera at `eye`: facing away
/// from the camera, across the level's plane.
pub fn yaw_from(eye: Vec3, at: Vec3) -> f32 {
    let (dx, dy) = (at[0] - eye[0], at[1] - eye[1]);
    if dx.hypot(dy) < 1e-4 { 0.0 } else { dy.atan2(dx) }
}

/// Fill's area on the level: a disc round the area's firing positions
/// (or `fallback` when it has none), reaching `spacing` past the
/// farthest, at least 4 world units across.
pub fn fill_region(points: &[Vec3], fallback: Vec3, spacing: f32) -> Region {
    let centre = if points.is_empty() {
        fallback
    } else {
        let n = points.len() as f32;
        std::array::from_fn(|k| points.iter().map(|p| p[k]).sum::<f32>() / n)
    };
    let far = points
        .iter()
        .map(|p| (p[0] - centre[0]).hypot(p[1] - centre[1]))
        .fold(0.0f32, f32::max);
    let radius = (far + spacing).max(4.0);
    Region::Circle { center: centre, radius, height: radius.max(6.0) }
}

impl EncountersTool {
    /// Whether a drag of an encounter is under way.
    pub fn in_gesture(&self) -> bool {
        self.gesture.is_some()
    }
}

impl<'a> Desk<'a> {
    /// Whether the Encounters tab is the level's editor.
    pub(crate) fn encounters_open(&self) -> bool {
        self.level_tab == Some(super::level_tab::LevelTab::Encounters)
    }

    /// What is selected while the squads are what is worked on: the keys
    /// that go to, drop and take out the selection go by it.
    pub(crate) fn encounter_in_hand(&self) -> Option<Target> {
        self.encounter_selected().filter(|_| self.encounters_open())
    }

    /// The selection, if it still names an element of the open map.
    pub(crate) fn encounter_selected(&self) -> Option<Target> {
        let target = self.encounters.selected?;
        let state = self.session.encounters()?;
        (self.encounters.world == Some(self.session.world_rev()) && state.now.raw(target).is_some())
            .then_some(target)
    }

    /// The last check's findings, while they still describe the map as it
    /// is (the viewport draws them; it does not make them).
    pub(crate) fn encounter_findings_current(&self) -> Option<&'a [scenario_edit::encounters::Finding]> {
        let sectors = self.session.pathfinding().map_or(0, |n| n.sectors.len());
        let key = (self.session.world_rev(), self.session.placement_rev(), sectors);
        (self.encounters.check.key == Some(key)).then_some(&self.encounters.check.findings[..])
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(crate) fn run_encounter(&mut self, action: EncounterAction) {
        if let Err(r) = self.encounter_apply(action) {
            self.error(format!("Encounters: {}", r.message()));
        }
    }

    /// Run `action`. Answers the element it made or selected, if any.
    pub fn encounter_apply(&mut self, action: EncounterAction) -> Result<Option<Target>, Refusal> {
        if self.encounters.world != Some(self.session.world_rev()) {
            self.encounters.world = Some(self.session.world_rev());
            self.encounters.selected = None;
            self.encounters.gesture = None;
        }
        if self.session.encounters().is_none() {
            return Err(Refusal::Refused("open a level to edit its encounters".into()));
        }
        let made = match action {
            EncounterAction::Select(target) => {
                if let Some(t) = target
                    && self.session.encounters().and_then(|s| s.now.raw(t)).is_none()
                {
                    return Err(Refusal::Params(format!("no {} there", t.kind())));
                }
                self.encounter_end_gesture();
                self.encounter_pick(target);
                return Ok(target);
            }
            EncounterAction::Set { target, fields } => {
                self.encounter_end_gesture();
                self.encounter_set(target, &fields, None)?;
                return Ok(Some(target));
            }
            EncounterAction::Gesture { target, fields } => {
                let key = match self.encounters.gesture {
                    Some(k) => k,
                    None => {
                        let k = self.session.new_key();
                        self.encounters.gesture = Some(k);
                        k
                    }
                };
                self.encounter_set(target, &fields, Some(key))?;
                return Ok(Some(target));
            }
            EncounterAction::EndGesture => {
                self.encounter_end_gesture();
                return Ok(None);
            }
            EncounterAction::PlaceSquad { name, character, at, yaw } => {
                self.encounter_end_gesture();
                Target::Start(self.encounter_place_squad(name, character.as_deref(), at, yaw)?, 0)
            }
            EncounterAction::AddStart { squad, at, yaw } => {
                let i = self.session.edit_encounters("add spawn", None, |e, limits| {
                    let i = e.add_start(squad, at, yaw)?;
                    all_used(e, squad, i, &limits)?;
                    Ok(i)
                })?;
                Target::Start(squad, i)
            }
            EncounterAction::AddPosition { zone, area, at } => {
                let on = self.session.locate_firing_position(zone, at);
                let i = self.session.edit_encounters("add firing position", None, |e, _| {
                    let i = e.add_position(zone, area, at)?;
                    e.put_sector(zone, i, on.as_ref())?;
                    Ok(i)
                })?;
                Target::Position(zone, i)
            }
            EncounterAction::Fill { zone, area } => {
                let added = self.encounter_fill(zone, area)?;
                match added.last() {
                    Some(&p) => Target::Position(zone, p),
                    None => return Ok(None),
                }
            }
            EncounterAction::AddOrderArea { order, set, zone, area, kind } => {
                self.encounter_end_gesture();
                self.session.edit_encounters(&format!("send order to area ({})", set.name()), None, |e, _| {
                    e.add_order_area(order, set, zone, area, kind)
                })?;
                Target::Order(order)
            }
            EncounterAction::RemoveOrderArea { order, set, index } => {
                self.encounter_end_gesture();
                self.session.edit_encounters(&format!("take area off order ({})", set.name()), None, |e, _| {
                    e.remove_order_area(order, set, index)
                })?;
                Target::Order(order)
            }
            EncounterAction::Bind { zone } => {
                self.encounter_end_gesture();
                let r = self.session.bind_firing_positions(zone, None)?;
                self.info(format!(
                    "Bind: {} bound, {} already on their sector, {} on no sector",
                    r.bound,
                    r.kept,
                    r.missed.len()
                ));
                return Ok(zone.map(Target::Zone));
            }
            EncounterAction::Remove(target) => {
                self.encounter_remove(target)?;
                // A squad stays picked as its members go.
                let left = match target {
                    Target::Start(squad, _) => Some(Target::Squad(squad)),
                    _ => None,
                };
                self.encounter_pick(left);
                return Ok(None);
            }
            EncounterAction::AddSquad { name } => {
                Target::Squad(self.session.edit_encounters("add squad", None, |e, _| e.add_squad(&name))?)
            }
            EncounterAction::AddZone { name } => {
                Target::Zone(self.session.edit_encounters("add zone", None, |e, _| e.add_zone(&name))?)
            }
            EncounterAction::AddArea { zone, name } => {
                Target::Area(zone, self.session.edit_encounters("add area", None, |e, _| e.add_area(zone, &name))?)
            }
            EncounterAction::Frame(target) => {
                let at = self
                    .encounter_point(target)
                    .ok_or_else(|| Refusal::Params(format!("no {} there, or it has no place", target.kind())))?;
                self.session.camera_mut().target = at;
                // The camera went to it, not away: its structure stays.
                if self.encounters.selected == Some(target) {
                    self.note_encounter_pick();
                }
                return Ok(Some(target));
            }
            EncounterAction::Ground(target) => {
                let at = self.encounter_point(target).ok_or_else(|| Refusal::Params(format!("no {} there", target.kind())))?;
                if !matches!(target, Target::Start(..) | Target::Position(..)) {
                    return Err(Refusal::Params("only a spawn or a firing position rests on the ground".into()));
                }
                let ground = self
                    .session
                    .ground_below(at)
                    .ok_or_else(|| Refusal::Refused("there is no level below it".into()))?;
                self.encounter_end_gesture();
                self.encounter_set(target, &[("position".into(), Val::Vec3(ground))], None)?;
                return Ok(Some(target));
            }
            EncounterAction::Arm(placing) => {
                self.encounters.placing = placing;
                return Ok(None);
            }
            EncounterAction::Live(on) => {
                if on {
                    let endpoint = crate::app::encounters_live::paired_endpoint(self.pairing.published.as_ref())
                        .map_err(Refusal::Refused)?;
                    self.encounters.live.start(endpoint);
                } else {
                    self.encounters.live.stop();
                }
                return Ok(None);
            }
        };
        self.encounter_pick(Some(made));
        Ok(Some(made))
    }

    /// Why the level takes no more squads.
    pub(crate) fn squad_growth_off(&self) -> Option<String> {
        let Some(state) = self.session.encounters() else { return Some("open a level first".into()) };
        if let Some(why) = &state.error {
            return Some(format!("the level's squads could not be read: {why}"));
        }
        (!self.session.allow_growth() && !state.grows(&state.now)).then(|| scenario_edit::GROWTH_OFF.to_owned())
    }

    /// Select, and what a click adds follows what is selected.
    fn encounter_pick(&mut self, target: Option<Target>) {
        self.encounters.selected = target;
        self.note_encounter_pick();
        self.encounters.placing = self.encounters.placing.map(|p| p.after(target));
    }

    /// A squad of one at `at`, as one undo step. It takes its character,
    /// weapons, team, group and order from the selected squad, or is
    /// `character`, and it starts in the zone nearest to it.
    fn encounter_place_squad(&mut self, name: Option<String>, character: Option<&str>, at: Vec3, yaw: f32) -> Result<usize, Refusal> {
        const LIKE: [&str; 6] = ["character", "initial_weapon", "initial_secondary_weapon", "team", "squad_group", "initial_order"];
        let like = match self.desk().encounter_selected() {
            Some(Target::Squad(s) | Target::Start(s, _)) if character.is_none() => Some(s),
            _ => None,
        };
        // A character the map's palette lacks goes in with the squad.
        let key = self.session.new_key();
        let own = character.map(|tag| self.session.add_encounter_character(tag, Some(key))).transpose()?;
        let zone = self.session.encounters().and_then(|state| nearest_zone(&state.now, at, |point| {
            self.session.collision()?.locate(point, self.session.current_bsp()).map(|hit| hit.bsp)
        }));
        let made = self.session.edit_encounters("add squad", Some(key), |e, limits| {
            let name = name.unwrap_or_else(|| fresh_name("squad", e.ai_names()));
            let made = e.add_squad(&name)?;
            let squad = Target::Squad(made);
            match like {
                Some(like) => {
                    for field in LIKE {
                        let value = e.get(Target::Squad(like), field)?;
                        e.set(squad, field, value, &limits)?;
                    }
                }
                // With no character it would not come out at all.
                None if own.is_some() || limits.characters > 0 => {
                    e.set(squad, "character", Val::Int(own.unwrap_or(0) as i64), &limits)?;
                }
                None => {}
            }
            if let Some(zone) = zone {
                e.set(squad, "initial_zone", Val::Int(zone as i64), &limits)?;
            }
            e.add_start(made, at, yaw)?;
            Ok(made)
        });
        self.session.seal();
        Ok(made?)
    }

    /// Where an element is: a spawn's or a position's place, an area's
    /// mean, a squad's spawns' centre, a zone's positions' centre, an
    /// order's first area.
    pub fn encounter_point(&self, target: Target) -> Option<Vec3> {
        use scenario_edit::encounters as enc;
        let e = &self.session.encounters()?.now;
        let centre = |points: Vec<Vec3>| {
            let n = points.len() as f32;
            (n > 0.0).then(|| std::array::from_fn(|k| points.iter().map(|p| p[k]).sum::<f32>() / n))
        };
        match target {
            Target::Start(..) => e.raw(target).map(enc::start_position),
            Target::Position(..) => e.raw(target).map(enc::position_at),
            Target::Squad(s) => e.squads.get(s)?.centre(),
            Target::Area(z, a) => {
                let zone = e.zones.get(z)?;
                centre(zone.area_positions(a).into_iter().map(|p| enc::position_at(&zone.positions[p])).collect())
                    .or_else(|| zone.area_mean(a))
            }
            Target::Zone(z) => centre(e.zones.get(z)?.positions.iter().map(|p| enc::position_at(p)).collect()),
            Target::Order(o) => {
                let r = e.orders.get(o)?.primary.first()?;
                let zone = e.zones.get(usize::try_from(r.zone).ok()?)?;
                zone.area_mean(usize::try_from(r.area).ok()?)
            }
            Target::Group(g) => centre(
                e.squads.iter().filter(|s| s.group() as i64 == g as i64).filter_map(|s| s.centre()).collect(),
            ),
        }
    }

    fn encounter_end_gesture(&mut self) {
        if self.encounters.gesture.take().is_some() {
            self.session.seal();
        }
    }

    /// Set fields of one element. A firing position that moves is bound
    /// to the sector it lands on, in the same step.
    fn encounter_set(&mut self, target: Target, fields: &[(String, Val)], merge: Option<u64>) -> Result<(), Refusal> {
        let label = match fields {
            [(name, _)] => format!("set {} {name}", target.kind()),
            _ => format!("set {}", target.kind()),
        };
        let bind = match target {
            Target::Position(z, p) => fields
                .iter()
                .find_map(|(n, v)| match (n.as_str(), v) {
                    ("position", Val::Vec3(at)) => Some(*at),
                    _ => None,
                })
                .map(|at| (z, p, self.session.locate_firing_position(z, at))),
            _ => None,
        };
        self.session.edit_encounters(&label, merge, |e, limits| {
            for (name, value) in fields {
                e.set(target, name, value.clone(), &limits)?;
            }
            if let Some((z, p, on)) = &bind {
                e.put_sector(*z, *p, on.as_ref())?;
            }
            Ok(())
        })?;
        Ok(())
    }

    /// The encounter checks for the map as it is now, made again only
    /// after an edit ([`scenario_edit::encounters::audit`]).
    pub fn encounter_findings(&mut self) -> &[scenario_edit::encounters::Finding] {
        let sectors = self.session.pathfinding().map_or(0, |n| n.sectors.len());
        let key = (self.session.world_rev(), self.session.placement_rev(), sectors);
        // A drag changes the map every frame: check once it ends.
        let dragging = self.encounters.gesture.is_some() && self.encounters.check.key.is_some();
        if self.encounters.check.key != Some(key) && !dragging {
            self.encounters.check.findings = self.session.audit_encounters();
            self.encounters.check.key = Some(key);
        }
        &self.encounters.check.findings
    }

    fn encounter_remove(&mut self, target: Target) -> Result<(), Refusal> {
        let label = format!("remove {}", target.kind());
        self.session.edit_encounters(&label, None, |e, limits| match target {
            Target::Start(s, i) => {
                let count = e.squad(s)?.starts.len();
                e.remove_start(s, i)?;
                all_used(e, s, count, &limits)
            }
            Target::Position(z, p) => e.remove_position(z, p),
            Target::Squad(i) => e.remove_squad(i),
            _ => Err(scenario_edit::Error::Refused(
                "only squads, starting locations and firing positions are removed here",
            )),
        })?;
        Ok(())
    }

    /// Fill area `area` of zone `zone` with firing positions on the
    /// ground round it (Scatter's points, [`fill_region`]), as one step.
    /// Answers where they landed in the zone.
    fn encounter_fill(&mut self, zone: usize, area: usize) -> Result<Vec<usize>, Refusal> {
        let state = self.session.encounters().ok_or_else(|| Refusal::Refused("no level is open".into()))?;
        let z = state.now.zone(zone)?;
        if area >= z.areas.len() {
            return Err(Refusal::Params(format!("zone {zone} has no area {area}")));
        }
        let all: Vec<Vec3> = z.positions.iter().map(|p| scenario_edit::encounters::position_at(p)).collect();
        let mine: Vec<Vec3> = z.area_positions(area).into_iter().map(|p| all[p]).collect();
        let fill = self.encounters.fill;
        let region = fill_region(&mine, self.session.camera().target, fill.spacing);
        if fill.source != FillSource::Ground
            && let Some(points) = self.encounter_sector_points(zone, &region, &all, fill)
        {
            let binds: Vec<_> = points.iter().map(|&p| self.session.locate_firing_position(zone, p)).collect();
            let added = self.session.edit_encounters("fill area", None, |e, _| {
                let added = e.add_positions(zone, area, &points)?;
                for (&i, on) in added.iter().zip(&binds) {
                    e.put_sector(zone, i, on.as_ref())?;
                }
                Ok(added)
            })?;
            self.encounters.fill.seed = scatter::reroll(fill.seed);
            if added.len() < fill.count {
                self.info(format!("Fill: {} of {} fit on the pathfinding round the area", added.len(), fill.count));
            }
            return Ok(added);
        }
        if fill.source == FillSource::Sectors {
            return Err(Refusal::Refused("no pathfinding floor round the area to fill".into()));
        }
        let spec = Spec {
            amount: Amount::Count(fill.count.clamp(1, scatter::MAX_POINTS)),
            spacing: fill.spacing.max(0.0),
            yaw: Yaw::Fixed(0.0),
            scale_jitter: 0.0,
            align: false,
            ground: true,
            avoid: fill.spacing.max(0.0),
            seed: fill.seed,
        };
        let made = scatter::scatter(&spec, &region, self.session.world().0, &all);
        if made.points.is_empty() {
            return Err(Refusal::Refused(
                made.short().unwrap_or_else(|| "no ground round the area to fill".into()),
            ));
        }
        let points: Vec<Vec3> = made.points.iter().map(|p| p.at).collect();
        let binds: Vec<_> = points.iter().map(|&p| self.session.locate_firing_position(zone, p)).collect();
        let added = self.session.edit_encounters("fill area", None, |e, _| {
            let added = e.add_positions(zone, area, &points)?;
            for (&i, on) in added.iter().zip(&binds) {
                e.put_sector(zone, i, on.as_ref())?;
            }
            Ok(added)
        })?;
        self.encounters.fill.seed = scatter::reroll(fill.seed);
        if let Some(why) = made.short() {
            self.info(format!("Fill: {why}"));
        }
        Ok(added)
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Fill's points on the pathfinding's floor sectors in `region`, kept
    /// `spacing` from the zone's positions: `None` when none fit.
    fn encounter_sector_points(&self, zone: usize, region: &Region, all: &[Vec3], fill: Fill) -> Option<Vec<Vec3>> {
        let nav = self.session.pathfinding().filter(|n| !n.is_empty())?;
        let Region::Circle { center, radius, height } = *region else { return None };
        let bsp = self
            .session
            .encounters()?
            .now
            .zones
            .get(zone)
            .and_then(|z| scenario_edit::encounters::audit::zone_bsp(&z.raw))
            .or(self.session.current_bsp());
        let step = (fill.spacing / 2.0).max(scenario_edit::nav_view::MIN_STEP);
        let candidates: Vec<Vec3> = nav.floor_points(center, radius, height, step, bsp).into_iter().map(|(p, _)| p).collect();
        let picked = scenario_edit::nav_view::pick_spaced(
            &candidates,
            all,
            fill.count.clamp(1, scatter::MAX_POINTS),
            fill.spacing.max(0.0),
            fill.seed,
        );
        (!picked.is_empty()).then_some(picked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_name_skips_the_taken_ones() {
        let taken = ["squad_0".to_owned(), "squad_1".to_owned(), "x".to_owned()];
        assert_eq!(fresh_name("squad", taken.into_iter()), "squad_2");
    }

    #[test]
    fn a_placed_spawn_faces_away_from_the_camera() {
        assert_eq!(yaw_from([0.0, 0.0, 5.0], [10.0, 0.0, 0.0]), 0.0);
        let y = yaw_from([0.0, 0.0, 5.0], [0.0, 10.0, 0.0]);
        assert!((y - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
        assert_eq!(yaw_from([1.0, 1.0, 9.0], [1.0, 1.0, 0.0]), 0.0, "straight down: no way to face");
    }

    #[test]
    fn fill_covers_the_area_and_a_little_round_it() {
        let Region::Circle { center, radius, .. } =
            fill_region(&[[0.0, 0.0, 1.0], [10.0, 0.0, 1.0]], [99.0; 3], 2.0)
        else {
            panic!("a disc");
        };
        assert_eq!(center, [5.0, 0.0, 1.0]);
        assert_eq!(radius, 7.0);
        let Region::Circle { center, radius, .. } = fill_region(&[], [3.0, 4.0, 5.0], 1.0) else {
            panic!("a disc");
        };
        assert_eq!((center, radius), ([3.0, 4.0, 5.0], 4.0), "an empty area fills round the camera's target");
    }
}
