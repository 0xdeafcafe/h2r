//! The ready-made structures of the open map as they are moved by hand
//! (docs/apps/studio/structure-pack.md, "Moved by hand"): where each is to
//! stand, the undo steps of it, and the build that follows.
//!
//! ```text
//! a drop, the gizmo, the pane ──> now ──> placing.toml, the session (`Session::stand`)
//!                                  │
//!                                  └─ settled, saved ──> the map built again ──> it opens anew ──> built
//! ```
//!
//! A change shows at once, and the map is built with it once no other has
//! come for a moment and the map has no unsaved edits: the build opens the
//! map anew. One that is made while the map is being built makes that build
//! useless, and it is not written ([`App::structures_wanted`]).

use std::collections::BTreeMap;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use scenario_edit::Stood;
use scenario_edit::geometry::{self, Bounds, Camera, Vec3};
use starter_map::placed::{Add, Building, Change, Pack, Placed, Placements, Sketch, Stand, Summary, keep_waiting, load_waiting, read_building};

use super::shell::Page;
use super::{App, ToolKind};
use crate::play::warm::PlayState;

/// How long after the last change the map is built again.
const SETTLE: Duration = Duration::from_millis(1200);
/// Places and turns are kept to this part of a unit and of a degree.
const FINE: f32 = 1000.0;
const NO_MAP: &str = "Open a map made by New map first";

/// What the pane of a structure asks for ([`super::Action::Stand`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StandAction {
    /// A number of it is dragged or typed: one undo step until
    /// [`StandAction::Release`].
    Drag { id: u32, at: Vec3, turn: f32 },
    Release,
    Remove(u32),
    Duplicate(u32),
    /// Take the pack's cut of every structure that stands in the map.
    Renew,
    /// Build the map again after a build that failed.
    Retry,
}

/// Where the map is against where its structures are to stand.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Stage {
    /// Every structure is where the map was built with it.
    Built,
    /// It is built as soon as no other change comes.
    Soon,
    /// The build is under way, for this many seconds. `again` says that
    /// another follows it, with what changed since.
    Building { secs: f32, again: bool },
    /// The map has edits to save first.
    Unsaved,
    /// Something else is in the way.
    Waits(&'static str),
    /// Why the last build was not written.
    Failed(String),
}

/// A structure as the World shows it, in its own space.
#[derive(Debug)]
pub(crate) struct Shape {
    pub bounds: Bounds,
    pub faces: Arc<Vec<[Vec3; 3]>>,
    pub large: Vec<[Vec3; 3]>,
    pub edges: Vec<[Vec3; 2]>,
}

impl From<Sketch> for Shape {
    fn from(s: Sketch) -> Shape {
        let [min, max] = s.bounds;
        Shape { bounds: Bounds { min, max }, faces: Arc::new(s.faces), large: s.large, edges: s.edges }
    }
}

type Read = Option<Arc<Shape>>;

enum Reading {
    Coming(mpsc::Receiver<Read>),
    /// None for one that the pack does not have.
    There(Read),
}

struct Step {
    serial: u64,
    label: String,
    before: Placements,
    after: Placements,
}

/// What the build's opening of the map puts back.
struct Back {
    camera: Camera,
    picked: Option<u32>,
}

/// The structures of the open map.
#[derive(Default)]
pub(crate) struct Standing {
    /// What was open when the map's lists were last read: the package, the
    /// level's revision, and Forge mode, which shows none of them.
    seen: Option<(Option<String>, u64, bool)>,
    /// The open package, when New map made it.
    package: Option<String>,
    now: Placements,
    /// What the map is built with.
    built: Placements,
    /// The two differ.
    waits: bool,
    steps: Vec<Step>,
    undone: Vec<Step>,
    pack: Option<Arc<Pack>>,
    shapes: BTreeMap<String, Reading>,
    changed: Option<Instant>,
    failed: Option<String>,
    /// How many seconds the last build took.
    took: Option<f32>,
    /// A number of the pane is held.
    dragging: bool,
    /// The question to save was put away, until the next change.
    put_away: bool,
    /// The session does not have `now` yet.
    stale: bool,
    back: Option<Back>,
}

impl Standing {
    /// Nothing stands anywhere: another map, or none.
    fn leave(&mut self) {
        *self = Standing {
            seen: self.seen.take(),
            pack: self.pack.take(),
            shapes: std::mem::take(&mut self.shapes),
            took: self.took,
            ..Standing::default()
        };
    }

    /// The map came back built with more than was asked for here, as the
    /// rocks of the brush are: those stand in every step too, so that no undo
    /// takes them away.
    fn take_in(&mut self, built: &Placements) {
        let known = |p: &&Placed| !self.built.get(p.id).is_some_and(|q| q.key == p.key);
        let more: Vec<Placed> = built.placed.iter().filter(known).cloned().collect();
        let steps = self.steps.iter_mut().chain(&mut self.undone).flat_map(|s| [&mut s.before, &mut s.after]);
        for all in steps.chain([&mut self.now]) {
            for p in &more {
                let Ok(id) = all.add_as(built, p.id, p.stand()) else { continue };
                // Under its own number, if nothing here has it.
                if all.get(p.id).is_none()
                    && let Some(added) = all.get_mut(id)
                {
                    added.id = p.id;
                }
            }
        }
    }

    pub(crate) fn shape(&self, key: &str) -> Option<&Arc<Shape>> {
        match self.shapes.get(key)? {
            Reading::There(shape) => shape.as_ref(),
            Reading::Coming(_) => None,
        }
    }

    pub(crate) fn get(&self, id: u32) -> Option<&Placed> {
        self.now.get(id)
    }

    /// What the pack says of it, once a shape of the map was read from it.
    pub(crate) fn summary(&self, id: u32) -> Option<&Summary> {
        let row = self.pack.as_ref()?.index.get(&self.get(id)?.key)?;
        Some(&row.summary)
    }

    /// The building it is, when the Building tool made it.
    pub(crate) fn building(&self, id: u32) -> Option<&Building> {
        self.now.building(&self.get(id)?.key)
    }

    /// What a person calls it.
    pub(crate) fn name<'a>(&'a self, p: &'a Placed) -> &'a str {
        self.now.name(&p.key).or_else(|| self.built.name(&p.key)).unwrap_or(&p.key)
    }

    fn stood(&self, p: &Placed) -> Stood {
        let shape = self.shape(&p.key);
        Stood {
            id: p.id,
            name: self.name(p).to_owned(),
            position: p.at,
            yaw: p.turn.to_radians(),
            bounds: shape.map_or(Bounds::EMPTY, |s| s.bounds),
            faces: shape.map(|s| s.faces.clone()).unwrap_or_default(),
        }
    }

    /// Whether the map was built with this one where it stands now.
    pub(crate) fn is_built(&self, s: &Stood) -> bool {
        let same = |p: &Placed| self.now.get(s.id).is_some_and(|q| q.key == p.key);
        self.built.get(s.id).is_some_and(|p| same(p) && p.at == s.position && p.turn.to_radians() == s.yaw)
    }

    /// Where the map still has a structure that `shown` has elsewhere or not
    /// at all.
    pub(crate) fn left(&self, shown: &[Stood]) -> Vec<Stood> {
        let stays = |p: &&Placed| shown.iter().any(|s| s.id == p.id && self.is_built(s));
        self.built.placed.iter().filter(|p| !stays(p)).map(|p| self.stood(p)).collect()
    }

    /// The pack cuts one of them another way than the map has it.
    fn outdated(&self) -> bool {
        let Some(pack) = &self.pack else { return false };
        self.now.recipes.iter().any(|r| pack.index.get(&r.key).is_some_and(|row| !row.summary.recipe.cuts_as(r)))
    }
}

impl App {
    /// Each frame, once a level that was read and a map that was built are in.
    pub(crate) fn poll_structures(&mut self) {
        self.follow_structures();
        self.read_shapes();
        if self.standing.stale {
            self.show_structures();
        }
        self.build_structures();
    }

    /// Reads where the structures of the open package stand when another one
    /// opens, or the same one anew.
    fn follow_structures(&mut self) {
        if self.loads.busy() {
            return;
        }
        let (open, rev, forge) = (self.opened_package(), self.session.world_rev(), self.forge_mode_on());
        if matches!(&self.standing.seen, Some((p, r, f)) if p.as_deref() == open && *r == rev && *f == forge) {
            return;
        }
        self.standing.seen = Some((open.map(str::to_owned), rev, forge));
        let Some(name) = self.structure_package() else {
            self.standing.leave();
            return self.session.stand(Vec::new());
        };
        let (built, waiting) = match self.read_standing(&name) {
            Ok(read) => read,
            Err(why) => {
                self.standing.leave();
                self.session.stand(Vec::new());
                return self.error(why);
            }
        };
        let s = &mut self.standing;
        if s.package.as_deref() == Some(&name) {
            s.take_in(&built);
        } else {
            s.leave();
            s.package = Some(name);
            s.now = waiting.unwrap_or_else(|| built.clone());
        }
        s.waits = !s.now.stands_as(&built);
        if !s.waits {
            s.now = built.clone();
        }
        s.built = built;
        // One the pack did not have may be there since.
        s.shapes.retain(|_, r| !matches!(r, Reading::There(None)));
        let back = s.back.take();
        self.read_shapes();
        self.show_structures();
        if let Some(back) = back {
            *self.session.camera_mut() = back.camera;
            self.keep_level_camera();
            if back.picked.is_some() {
                self.pick_structure(back.picked);
            }
        }
    }

    /// What map `name` is built with, and what it waits for.
    fn read_standing(&self, name: &str) -> Result<(Placements, Option<Placements>), String> {
        let built = self.structures_placed(name).map_err(|e| e.to_string())?;
        let dir = self.structure_package_dir(name).map_err(|e| e.to_string())?;
        Ok((built, load_waiting(&dir, name).map_err(|e| e.to_string())?))
    }

    /// Starts reading the structures that stand in the map and takes those
    /// that are in.
    fn read_shapes(&mut self) {
        for reading in self.standing.shapes.values_mut() {
            let Reading::Coming(rx) = reading else { continue };
            let shape = match rx.try_recv() {
                Ok(shape) => shape,
                Err(mpsc::TryRecvError::Empty) => continue,
                Err(mpsc::TryRecvError::Disconnected) => None,
            };
            *reading = Reading::There(shape);
            self.standing.stale = true;
        }
        let missing = |s: &Standing| -> Vec<String> {
            let all = s.now.placed.iter().chain(&s.built.placed).map(|p| &p.key);
            all.filter(|key| !s.shapes.contains_key(*key)).cloned().collect()
        };
        if missing(&self.standing).is_empty() {
            return;
        }
        let pack = self.structure_shelf().ok().flatten();
        let same = match (&pack, &self.standing.pack) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        if !same {
            self.standing.shapes.clear();
            self.standing.pack = pack.clone();
        }
        let (aside, data) = (self.aside(), self.data_root());
        for key in missing(&self.standing) {
            let s = &self.standing;
            let own = s.now.building(&key).or_else(|| s.built.building(&key)).is_some();
            let (pack, data, of) = (pack.clone().filter(|_| !own), data.clone(), key.clone());
            let read = move || -> Read {
                let packed = match pack {
                    Some(pack) => pack.read(&of),
                    None if own => read_building(&data, &of),
                    None => return None,
                };
                Some(Arc::new(Sketch::of(&packed.ok()?).into()))
            };
            let reading = if aside {
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(read());
                    super::new_map::wake();
                });
                Reading::Coming(rx)
            } else {
                Reading::There(read())
            };
            self.standing.shapes.insert(key, reading);
        }
        self.standing.stale = true;
    }

    /// Gives the session where each stands, but not under a drag: it has the
    /// newer place.
    fn show_structures(&mut self) {
        self.standing.stale = self.session.in_gesture();
        if self.standing.stale {
            return;
        }
        let s = &self.standing;
        let shown: &[Placed] = if self.forge_mode_on() { &[] } else { s.now.placed.as_slice() };
        let stood = shown.iter().map(|p| s.stood(p)).collect();
        self.session.stand(stood);
    }

    /// Why no structure can be stood, if none can.
    pub(crate) fn structures_off(&self) -> Option<&'static str> {
        if self.source().is_none() {
            return Some("Open your Halo 2 disc first");
        }
        if self.forge_mode_on() {
            return Some("Turn Forge mode off first");
        }
        self.standing.package.is_none().then_some(NO_MAP)
    }

    /// Stands structure `key` of the pack in the open map with its middle at
    /// `at`, its front to the camera, and selects it.
    pub(crate) fn stand_structure(&mut self, key: &str, at: Vec3) -> Result<(), String> {
        self.follow_structures();
        if let Some(why) = self.structures_off() {
            return Err(why.to_owned());
        }
        let pack = self.structure_shelf()?.ok_or("There is no pack of structures")?;
        let row = pack.index.get(key).ok_or_else(|| format!("the pack has no structure {key}"))?;
        let name = row.summary.recipe.name.clone();
        let turn = super::structure_shelf::facing(at, self.session.camera().eye());
        let change = Change { add: vec![Add { key: key.to_owned(), at, turn }], ..Change::default() };
        let ids = self.change_structures(format!("stand {name}"), |all| all.change(&pack.index, &change))?;
        self.pick_structure(ids.first().copied());
        self.info(format!("{name} stands there: {}", self.stage().words()));
        Ok(())
    }

    pub(super) fn run_stand(&mut self, action: StandAction) {
        let done = match action {
            StandAction::Drag { id, at, turn } => self.drag_structure(id, at, turn),
            StandAction::Release => {
                if std::mem::take(&mut self.standing.dragging) {
                    self.keep_structures();
                }
                Ok(())
            }
            StandAction::Remove(id) => self.remove_structure(id),
            StandAction::Duplicate(id) => self.duplicate_structure(id),
            StandAction::Renew => self.renew_structures(),
            StandAction::Retry => {
                (self.standing.failed, self.standing.changed) = (None, None);
                Ok(())
            }
        };
        if let Err(why) = done {
            self.error(why);
        }
    }

    pub(super) fn remove_structure(&mut self, id: u32) -> Result<(), String> {
        let name = self.structure_name(id)?;
        self.change_structures(format!("delete {name}"), |all| all.remove(id).map(drop).ok_or_else(|| gone(id)))?;
        self.info(format!("deleted {name}: {}", self.stage().words()));
        Ok(())
    }

    /// Puts another beside it and selects that one.
    pub(super) fn duplicate_structure(&mut self, id: u32) -> Result<(), String> {
        let name = self.structure_name(id)?;
        let s = self.session.stood().iter().find(|s| s.id == id).ok_or_else(|| gone(id))?;
        let deep = if s.bounds.is_empty() { 1.0 } else { s.bounds.max[1] - s.bounds.min[1] };
        let at = geometry::add(s.position, s.vector([0.0, deep, 0.0]));
        let made = self.change_structures(format!("duplicate {name}"), |all| {
            let of = all.clone();
            let turn = of.get(id).ok_or_else(|| gone(id))?.turn;
            all.add_as(&of, id, Stand { at, turn })
        })?;
        self.pick_structure(Some(made));
        self.info(format!("duplicated {name}: {}", self.stage().words()));
        Ok(())
    }

    fn renew_structures(&mut self) -> Result<(), String> {
        let pack = self.structure_shelf()?.ok_or("There is no pack of structures")?;
        let change = Change { renew: true, ..Change::default() };
        self.change_structures("take the pack's cut".into(), |all| all.change(&pack.index, &change)).map(drop)
    }

    fn structure_name(&self, id: u32) -> Result<String, String> {
        let p = self.standing.get(id).ok_or_else(|| gone(id))?;
        Ok(self.standing.name(p).to_owned())
    }

    /// One step of a number held in the pane.
    fn drag_structure(&mut self, id: u32, at: Vec3, turn: f32) -> Result<(), String> {
        if !at.iter().chain([&turn]).all(|x| x.is_finite()) {
            return Err("a place and a turn are numbers".into());
        }
        let turn = whole_turn(turn);
        if !self.standing.dragging {
            let name = self.structure_name(id)?;
            self.change_structures(format!("move {name}"), |_| Ok(()))?;
            self.standing.dragging = true;
        }
        let s = &mut self.standing;
        let p = s.now.get_mut(id).ok_or_else(|| gone(id))?;
        (p.at, p.turn) = (at, turn);
        if let Some(step) = s.steps.last_mut() {
            step.after = s.now.clone();
        }
        self.structures_changed();
        Ok(())
    }

    /// The handles were let go: the selected structure stands where they left
    /// it.
    pub(super) fn take_moved_structure(&mut self) {
        let Some(s) = self.session.selected_stood() else { return };
        let (id, at, yaw) = (s.id, s.position, s.yaw);
        let Some(p) = self.standing.get(id) else { return };
        let turned = p.turn.to_radians() != yaw;
        if p.at == at && !turned {
            return;
        }
        let verb = if p.at == at { "turn" } else { "move" };
        let label = format!("{verb} {}", self.standing.name(p));
        let done = self.change_structures(label, |all| {
            let p = all.get_mut(id).ok_or_else(|| gone(id))?;
            p.at = at.map(|v| (v * FINE).round() / FINE);
            if turned {
                p.turn = whole_turn(yaw.to_degrees());
            }
            Ok(())
        });
        if let Err(why) = done {
            self.error(why);
        }
    }

    /// Makes one change of where they stand: one undo step.
    fn change_structures<T>(&mut self, label: String, edit: impl FnOnce(&mut Placements) -> Result<T, String>) -> Result<T, String> {
        if self.standing.package.is_none() {
            return Err(NO_MAP.into());
        }
        let mut after = self.standing.now.clone();
        let made = edit(&mut after)?;
        let serial = self.tags.next_step();
        let s = &mut self.standing;
        let before = std::mem::replace(&mut s.now, after.clone());
        s.steps.push(Step { serial, label, before, after });
        s.undone.clear();
        s.dragging = false;
        self.structures_changed();
        Ok(made)
    }

    /// What follows every change, an undone one too.
    fn structures_changed(&mut self) {
        let s = &mut self.standing;
        s.waits = !s.now.stands_as(&s.built);
        s.changed = Some(Instant::now());
        s.failed = None;
        s.put_away = false;
        self.keep_structures();
        self.read_shapes();
        self.show_structures();
    }

    /// Keeps what the map waits for, so that closing it loses nothing.
    fn keep_structures(&mut self) {
        let s = &self.standing;
        let Some(name) = s.package.as_deref().filter(|_| !s.dragging) else { return };
        let kept = self.structure_package_dir(name).map_err(|e| e.to_string());
        let kept = kept.and_then(|dir| keep_waiting(&dir, name, s.waits.then_some(&s.now)).map_err(|e| e.to_string()));
        if let Err(why) = kept {
            self.error(why);
        }
    }

    /// The number of the step Undo would take of them.
    pub(super) fn structures_newest(&self) -> Option<u64> {
        self.standing.steps.last().map(|s| s.serial)
    }

    /// And Redo, when no step after `floor` came between.
    pub(super) fn structures_undone(&self, floor: u64) -> Option<u64> {
        self.standing.undone.last().map(|s| s.serial).filter(|serial| *serial > floor)
    }

    /// Takes that step, and gives its label.
    pub(super) fn structures_step(&mut self, undo: bool) -> Option<String> {
        let s = &mut self.standing;
        s.dragging = false;
        let step = if undo { s.steps.pop() } else { s.undone.pop() }?;
        s.now = if undo { step.before.clone() } else { step.after.clone() };
        let label = step.label.clone();
        if undo { s.undone.push(step) } else { s.steps.push(step) }
        self.structures_changed();
        Some(label)
    }

    /// Whether the map has edits that building and opening it would lose.
    pub(crate) fn structures_unsaved(&self) -> bool {
        self.tool_dirty(ToolKind::Scenario) || self.tool_dirty(ToolKind::Textures)
    }

    /// Why the map is not to be opened anew now.
    fn structures_rest(&self) -> Option<&'static str> {
        if self.front_page() != Page::World {
            return Some("The map is built once the World is in front again");
        }
        if self.pairing.play_state == PlayState::Playing {
            return Some("The map is built once you stop playing");
        }
        // Opening the map anew would lose them.
        let rocks = self.place_tools.rocks.marks().next().is_some();
        rocks.then_some("The map is built once the rocks that wait in it are built in, or cleared")
    }

    /// A drag, or a file being read or written, is in the way for a moment.
    fn structures_held(&self) -> bool {
        self.loads.busy() || self.saves.busy() || self.place_tools.rocks.asked_for() || self.session.in_gesture() || self.standing.dragging
    }

    fn structures_building(&self) -> Option<&super::new_map::Running> {
        self.new_map_running().filter(|r| r.structures.is_some() && Some(r.title.as_str()) == self.standing.package.as_deref())
    }

    /// Where the map is against its structures.
    pub(crate) fn stage(&self) -> Stage {
        let s = &self.standing;
        if let Some(why) = &s.failed {
            return Stage::Failed(why.clone());
        }
        if let Some(r) = self.structures_building() {
            let again = r.structures.as_ref().is_some_and(|b| !b.placed.stands_as(&s.now));
            return Stage::Building { secs: r.started.elapsed().as_secs_f32(), again };
        }
        if !s.waits {
            return Stage::Built;
        }
        if self.structures_unsaved() {
            return Stage::Unsaved;
        }
        if self.source().is_none() {
            return Stage::Waits("The map is built once your Halo 2 disc is open");
        }
        if self.new_map_running().is_some() {
            return Stage::Waits("Another map is being built first");
        }
        self.structures_rest().map_or(Stage::Soon, Stage::Waits)
    }

    /// How long the last build took, in seconds.
    pub(crate) fn structures_took(&self) -> Option<f32> {
        self.standing.took
    }

    /// Whether a build that failed may do better with the pack's own cut.
    pub(crate) fn structures_outdated(&self) -> bool {
        self.standing.outdated()
    }

    /// Whether to ask for the map to be saved, so that it can be built.
    pub(crate) fn structures_ask(&self) -> bool {
        self.standing.waits && !self.standing.put_away && !self.standing.dragging && self.stage() == Stage::Unsaved
    }

    pub(crate) fn structures_put_away(&mut self) {
        self.standing.put_away = true;
    }

    pub(crate) fn structure_dragged(&self) -> bool {
        self.standing.dragging
    }

    /// Starts the build once nothing is in its way.
    fn build_structures(&mut self) {
        let s = &self.standing;
        if !s.waits || s.failed.is_some() || self.new_map_running().is_some() || self.structures_held() {
            return;
        }
        if self.source().is_none() || self.structures_rest().is_some() || self.structures_unsaved() {
            return;
        }
        if s.changed.is_some_and(|at| at.elapsed() < SETTLE) {
            return crate::perf::keep_drawing("structures");
        }
        let (Some(name), now) = (s.package.clone(), s.now.clone()) else { return };
        let kind = self.made_by_new_map(&name, "structures stand in").map(|(_, kind)| kind);
        let started = kind.map_err(|e| e.to_string()).and_then(|kind| self.start_place_structures(&name, kind, now));
        if let Err(why) = started {
            self.structures_failed(&name, why);
        }
    }

    /// Whether the map `name` built with `placed` is still to be written: it
    /// is opened anew then, so a map with edits would lose them. None while
    /// that cannot be said yet, unless someone `waits` for the answer.
    pub(super) fn structures_wanted(&self, name: &str, placed: &Placements, waits: bool) -> Option<bool> {
        if !waits && self.structures_held() {
            return None;
        }
        if self.opened_package() != Some(name) {
            return Some(true);
        }
        if !self.standing.now.stands_as(placed) || self.structures_unsaved() {
            return Some(false);
        }
        (waits || self.structures_rest().is_none()).then_some(true)
    }

    /// Map `name` was built with `placed` in `secs` seconds. Whether it is
    /// open, so that it opens anew where it was seen from.
    pub(super) fn structures_built(&mut self, name: &str, placed: &Placements, secs: f32) -> bool {
        self.standing.took = Some(secs);
        let dir = self.structure_package_dir(name).map_err(|e| e.to_string());
        let done = dir.and_then(|dir| {
            let waiting = load_waiting(&dir, name).map_err(|e| e.to_string())?;
            match waiting.is_some_and(|w| w.stands_as(placed)) {
                true => keep_waiting(&dir, name, None).map_err(|e| e.to_string()),
                false => Ok(()),
            }
        });
        if let Err(why) = done {
            self.error(why);
        }
        let open = self.opened_package() == Some(name);
        if open {
            if self.standing.package.as_deref() == Some(name) {
                self.standing.built = placed.clone();
            }
            let picked = self.session.selected_stood().map(|s| s.id);
            self.standing.back = Some(Back { camera: *self.session.camera(), picked });
        }
        open
    }

    pub(super) fn structures_failed(&mut self, name: &str, why: String) {
        self.error(format!("{name} was not built with its structures: {why}"));
        if self.standing.package.as_deref() == Some(name) {
            self.standing.failed = Some(why);
        }
    }

    /// Where the structures of package `name` are to stand, built or not, when
    /// it is the open one.
    pub(super) fn open_structures(&mut self, name: &str) -> Option<Placements> {
        self.follow_structures();
        (self.standing.package.as_deref() == Some(name)).then(|| self.standing.now.clone())
    }

    /// `placed` stand in the open map from here on: one undo step.
    pub(super) fn set_structures(&mut self, placed: Placements) -> Result<(), String> {
        self.change_structures("place structures".into(), |all| {
            *all = placed;
            Ok(())
        })
    }
}

impl Stage {
    /// What is happening, for the pane and the log.
    pub(crate) fn words(&self) -> String {
        match self {
            Stage::Built => "It is built into the map".into(),
            Stage::Soon => "The map is built again in a moment".into(),
            Stage::Building { secs, again: false } => format!("Building the map again, {secs:.0} s"),
            Stage::Building { secs, again: true } => format!("Building the map again, {secs:.0} s. It is built once more with what changed since"),
            Stage::Unsaved => "The map is built again once its edits are saved".into(),
            Stage::Waits(why) => (*why).into(),
            Stage::Failed(why) => format!("The map was not built: {why}"),
        }
    }
}

fn gone(id: u32) -> String {
    format!("no structure {id} stands in the map")
}

/// `turn` degrees from 0 up to 360.
fn whole_turn(turn: f32) -> f32 {
    let turn = (turn * FINE).round() / FINE;
    // Adding nothing turns -0 to 0.
    turn.rem_euclid(360.0) + 0.0
}

#[cfg(test)]
#[path = "standing_tests.rs"]
mod tests;
