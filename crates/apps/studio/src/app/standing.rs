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
//! useless, and it is not written: `h2studio` asks before it writes
//! ([`App::structures_wanted`]), and the browser lets go of what the page
//! built ([`super::made_maps`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
#[cfg(feature = "native")]
use std::sync::mpsc;
use std::time::Duration;

use scenario_edit::Stood;
use scenario_edit::geometry::{self, Bounds, Camera, Vec3};
use starter_map::Kind;
use timeline::host_clock::Instant;
use starter_map::placed::{
    Add, Building, Change, HandFace, Handmade, Pack, Placed, Placements, Share, Sketch, Stand, Summary, keep_waiting, load_waiting,
};
use structure_pack::joining::{CutLine, cut_lines, rim_of};
use structure_pack::slice::Left;
use structure_pack::{Packed, Recipe, ThingKind};

pub(crate) mod blade;
pub(crate) mod count;
pub(crate) mod edges;
mod over;
#[cfg(feature = "native")]
mod packed;
pub(crate) mod slicing;

use super::shell::Page;
use super::App;
#[cfg(not(feature = "native"))]
use super::made_maps::Running;
#[cfg(feature = "native")]
use super::new_map::Running;
#[cfg(feature = "native")]
use super::ToolKind;
#[cfg(feature = "native")]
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
    /// Every one that is selected.
    RemovePicked,
    DuplicatePicked,
    /// Whether these of the things a game is played with come along.
    Played { id: u32, share: Share, on: bool },
    /// Whether a whole level stands with its ground and cliffs.
    Ground { id: u32, on: bool },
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
    /// What stands in the map is more than one can hold, and by how much. It
    /// is built once it fits.
    TooMuch(String),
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
    /// The faces of it that are solid.
    pub solids: Arc<Vec<Vec<Vec3>>>,
    /// The things in it that a game is played with, and where.
    pub things: Vec<(ThingKind, Vec3)>,
    /// The ways along the edges its cuts left open, the largest first.
    pub lines: Vec<CutLine>,
    /// Where the faces of one made by hand end.
    pub rim: Vec<[Vec3; 2]>,
    /// All of a whole level as it was read, while the pack has no cut of it.
    pub whole: Option<Arc<Packed>>,
}

impl From<Sketch> for Shape {
    fn from(s: Sketch) -> Shape {
        let [min, max] = s.bounds;
        Shape {
            bounds: Bounds { min, max },
            faces: Arc::new(s.faces),
            large: s.large,
            edges: s.edges,
            solids: Arc::default(),
            things: Vec::new(),
            lines: Vec::new(),
            rim: Vec::new(),
            whole: None,
        }
    }
}

impl Shape {
    fn of(packed: &Packed) -> Shape {
        let solids = packed.collision.solids.iter().map(|s| s.ring.clone()).collect();
        let played = packed.things.iter().filter(|t| Share::of(t.kind).is_some());
        Shape { solids: Arc::new(solids), things: played.map(|t| (t.kind, t.at)).collect(), ..Sketch::of(packed).into() }
    }

    /// What the cuts of `p` leave of this one.
    fn part(&self, p: &Placed) -> Shape {
        let faces = p.faces(self.faces.to_vec());
        let left = Left::new(&p.cuts);
        let things = self.things.iter().filter(|(_, at)| left.owns(*at));
        Shape {
            solids: Arc::new(p.rings(&self.solids)),
            things: things.map(|(kind, at)| (*kind, geometry::sub(*at, p.middle))).collect(),
            lines: cut_lines(p, &faces),
            ..Sketch::new(faces).into()
        }
    }

    /// How many of the things a game is played with it has of `share`.
    pub(crate) fn has(&self, share: Share) -> usize {
        self.things.iter().filter(|(kind, _)| Share::of(*kind) == Some(share)).count()
    }
}

/// What the pane says of something that stands in the map.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct About {
    /// The game or the level it is of, or who made it.
    pub from: String,
    /// It is a whole level, or a part of one.
    pub level: bool,
    pub sliced: bool,
    /// None while it is being read.
    pub size: Option<Vec3>,
    pub triangles: usize,
    pub solids: usize,
}

type Read = Option<Arc<Shape>>;
/// What reads a shape gives it, or why there is none.
type Answer = Result<Shape, String>;

enum Reading {
    #[cfg(feature = "native")]
    Coming(mpsc::Receiver<Answer>),
    /// None for one that the pack does not have.
    There(Read),
}

struct Step {
    serial: u64,
    label: String,
    before: Placements,
    after: Placements,
}

/// The ground, moved with the player's own buildings for a build that has not
/// written its map yet.
struct Ground {
    from: Placements,
    to: Placements,
    /// The sheet as that left it (`Sheet::rev`).
    rev: Option<u64>,
}

/// What the build's opening of the map puts back.
struct Back {
    /// None once somebody looked elsewhere in the map that opened.
    camera: Option<Camera>,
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
    /// A whole level that is carried over the map, shown where it would stand.
    coming: Option<(Recipe, Placed)>,
    /// What the map is built with.
    built: Placements,
    /// The two differ.
    waits: bool,
    steps: Vec<Step>,
    undone: Vec<Step>,
    pack: Option<Arc<Pack>>,
    /// By [`Placed::shape`]. What cuts left of a structure is made of all of
    /// it, so that is here too.
    shapes: BTreeMap<String, Reading>,
    /// Why whole levels did not read, by key.
    unread: BTreeMap<String, String>,
    count: Option<count::Count>,
    openings: Option<edges::Listed>,
    /// What bridges or fills an open edge, before it is kept.
    joining: Option<edges::Joining>,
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
    ground: Option<Ground>,
    /// The ground is opening or being changed, so that it cannot follow yet.
    ground_waits: bool,
    /// Those the level's renderer draws solid while the map is not built with
    /// them.
    pub(crate) solid: BTreeSet<u32>,
}

impl Standing {
    /// Nothing stands anywhere: another map, or none.
    fn leave(&mut self) {
        *self = Standing {
            seen: self.seen.take(),
            pack: self.pack.take(),
            shapes: std::mem::take(&mut self.shapes),
            unread: std::mem::take(&mut self.unread),
            took: self.took,
            ..Standing::default()
        };
    }

    /// Another map is called `name` now: where structures stand is read again,
    /// and no step is left.
    pub(super) fn forget(&mut self, name: &str) {
        if self.package.as_deref() == Some(name) {
            self.leave();
            self.seen = None;
        }
    }

    /// The camera was put somewhere: a map that was just built is not looked
    /// at from where it was before.
    pub(in crate::app) fn looked(&mut self) {
        if let Some(back) = &mut self.back {
            back.camera = None;
        }
    }

    /// The map came back built another way than was asked for here, by the
    /// rocks of the brush or the Building tool. What that changed holds in
    /// every step too, so that no undo takes it back. Whether there was any.
    fn take_in(&mut self, built: &Placements) -> bool {
        let same = |p: &Placed, q: &Placed| p.is_as(q) && p.stand() == q.stand();
        let put = built.placed.iter().filter(|p| !self.built.get(p.id).is_some_and(|q| same(p, q)));
        let put: Vec<u32> = put.map(|p| p.id).collect();
        let gone: Vec<u32> = self.built.placed.iter().map(|p| p.id).filter(|id| built.get(*id).is_none()).collect();
        if put.is_empty() && gone.is_empty() {
            return false;
        }
        // A number given out here meanwhile makes room for the map's.
        let taken: Vec<u32> = put.iter().copied().filter(|id| self.built.get(*id).is_none()).collect();
        let steps = self.steps.iter_mut().chain(&mut self.undone).flat_map(|s| [&mut s.before, &mut s.after]);
        let mut lists: Vec<&mut Placements> = steps.chain([&mut self.now]).collect();
        let last = lists.iter().flat_map(|all| &all.placed).chain(&built.placed).map(|p| p.id).max().unwrap_or(0);
        for all in &mut lists {
            for (id, free) in taken.iter().zip(last + 1..) {
                if let Some(p) = all.get_mut(*id) {
                    p.id = free;
                }
            }
            for id in &gone {
                all.remove(*id);
            }
            for id in &put {
                // It stands in `built`, with what it is.
                let _ = all.put(built, *id);
            }
        }
        true
    }

    pub(crate) fn shape(&self, key: &str) -> Option<&Arc<Shape>> {
        match self.shapes.get(key)? {
            Reading::There(shape) => shape.as_ref(),
            #[cfg(feature = "native")]
            Reading::Coming(_) => None,
        }
    }

    /// The shape of what is left of `p`.
    pub(crate) fn shape_of(&self, p: &Placed) -> Option<&Arc<Shape>> {
        self.shape(&p.shape())
    }

    /// The shapes the map needs and nobody has asked for, each with one that
    /// has it.
    fn unasked(&self) -> Vec<(String, Placed)> {
        let mut out: Vec<(String, Placed)> = Vec::new();
        let coming = self.coming.as_ref().map(|(_, p)| p);
        for p in self.now.placed.iter().chain(&self.built.placed).chain(coming) {
            for shape in [p.key.clone(), p.shape()] {
                if !self.shapes.contains_key(&shape) && out.iter().all(|(had, _)| *had != shape) {
                    out.push((shape, p.clone()));
                }
            }
        }
        out
    }

    /// Takes what a reader answered for `shape`. Why there is none is said
    /// once.
    fn answered(&mut self, shape: String, answer: Answer) -> Option<String> {
        self.stale = true;
        let (read, why) = match answer {
            Ok(read) => (Some(Arc::new(read)), None),
            Err(why) => (None, Some(why)),
        };
        if let Some(why) = &why {
            self.unread.insert(shape.clone(), why.clone());
        }
        self.shapes.insert(shape, Reading::There(read));
        why
    }

    pub(crate) fn get(&self, id: u32) -> Option<&Placed> {
        self.now.get(id)
    }

    fn recipe(&self, key: &str) -> Option<&Recipe> {
        let coming = self.coming.as_ref().map(|(recipe, _)| recipe).filter(|r| r.key == key);
        self.now.recipe(key).or_else(|| self.built.recipe(key)).or(coming)
    }

    /// What a whole level, what cuts left of anything, or a thing made by hand
    /// is. None for a structure or a building as it is.
    pub(crate) fn about(&self, id: u32) -> Option<About> {
        let p = self.get(id)?;
        let whole = self.recipe(&p.key).filter(|r| r.is_whole());
        let is_made = self.made_by_hand(&p.key).is_some();
        if whole.is_none() && !is_made && p.cuts.is_empty() {
            return None;
        }
        let shape = self.shape_of(p);
        let named = || self.now.name(&p.key).unwrap_or(&p.key).to_owned();
        Some(About {
            from: match whole {
                _ if is_made => "Made at open edges".into(),
                Some(whole) => game_of(&whole.level).into(),
                None => named(),
            },
            level: whole.is_some(),
            sliced: !p.cuts.is_empty(),
            size: shape.map(|s| geometry::sub(s.bounds.max, s.bounds.min)),
            triangles: shape.map_or(0, |s| s.faces.len()),
            solids: shape.map_or(0, |s| s.solids.len()),
        })
    }

    /// Whether number `id` is a whole level, or a part of one.
    pub(crate) fn is_level(&self, id: u32) -> bool {
        self.get(id).and_then(|p| self.recipe(&p.key)).is_some_and(Recipe::is_whole)
    }

    fn made_by_hand(&self, key: &str) -> Option<&Handmade> {
        self.now.made_by_hand(key).or_else(|| self.built.made_by_hand(key))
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

    /// What a person calls it: the second of a name is numbered.
    pub(crate) fn name(&self, p: &Placed) -> String {
        let of = |all: &Placements| all.get(p.id).filter(|q| q.key == p.key).and_then(|_| all.title(p.id));
        of(&self.now).or_else(|| of(&self.built)).unwrap_or_else(|| p.key.clone())
    }

    fn stood(&self, p: &Placed) -> Stood {
        let shape = self.shape_of(p);
        Stood {
            id: p.id,
            name: self.name(p),
            position: p.at,
            yaw: p.turn.to_radians(),
            bounds: shape.map_or(Bounds::EMPTY, |s| s.bounds),
            faces: shape.map(|s| s.faces.clone()).unwrap_or_default(),
        }
    }

    /// Whether the map was built with this one where it stands now.
    pub(crate) fn is_built(&self, s: &Stood) -> bool {
        let same = |p: &Placed| self.now.get(s.id).is_some_and(|q| q.is_as(p));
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
        if self.new_map_running().is_none() {
            self.ground_put_back();
        }
        self.follow_join();
        self.build_structures();
    }

    /// Reads where the structures of the open package stand when another one
    /// opens, or the same one anew.
    fn follow_structures(&mut self) {
        if self.structures_loading() {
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
        let mut more = false;
        if s.package.as_deref() == Some(&name) {
            more = s.take_in(&built);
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
        s.count = None;
        let back = s.back.take();
        if more {
            self.keep_structures();
        }
        self.read_shapes();
        self.show_structures();
        if let Some(back) = back {
            if let Some(camera) = back.camera {
                *self.session.camera_mut() = camera;
                #[cfg(feature = "native")]
                self.keep_level_camera();
            }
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
    /// that are in. The browser has no thread for it, so it reads one a frame.
    fn read_shapes(&mut self) {
        #[cfg(feature = "native")]
        self.take_shapes();
        if self.standing.unasked().is_empty() {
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
        let at_once = if cfg!(feature = "native") { usize::MAX } else { 1 };
        for (shape, p) in self.standing.unasked().into_iter().take(at_once) {
            // What cuts left waits for all of it.
            if shape != p.key && !matches!(self.standing.shapes.get(&p.key), Some(Reading::There(_))) {
                continue;
            }
            let read = self.shape_reader(&p, shape != p.key, pack.clone());
            self.standing.stale = true;
            #[cfg(feature = "native")]
            if self.aside() {
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(read());
                    super::new_map::wake();
                });
                self.standing.shapes.insert(shape, Reading::Coming(rx));
                continue;
            }
            let answer = read();
            self.shape_answered(shape, answer);
        }
        #[cfg(not(feature = "native"))]
        if !self.standing.unasked().is_empty() {
            crate::perf::keep_drawing("the structures' shapes");
        }
    }

    /// Takes the shapes that are in.
    #[cfg(feature = "native")]
    fn take_shapes(&mut self) {
        let mut came = Vec::new();
        for (shape, reading) in &self.standing.shapes {
            let Reading::Coming(rx) = reading else { continue };
            match rx.try_recv() {
                Ok(answer) => came.push((shape.clone(), answer)),
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => came.push((shape.clone(), Err("its reader stopped".into()))),
            }
        }
        for (shape, answer) in came {
            self.shape_answered(shape, answer);
        }
    }

    fn shape_answered(&mut self, shape: String, answer: Answer) {
        let is_whole = self.standing.recipe(&shape).is_some_and(Recipe::is_whole);
        // The pane says of a structure that the pack does not have it.
        let why = self.standing.answered(shape, answer).filter(|_| is_whole);
        if let Some(why) = why {
            self.error(format!("the level is not shown: {why}"));
        }
    }

    /// What reads the shape of `p`, or of all its structure when it is no
    /// `part`.
    fn shape_reader(&self, p: &Placed, part: bool, pack: Option<Arc<Pack>>) -> impl FnOnce() -> Answer + Send + use<> {
        let s = &self.standing;
        let own = s.now.building(&p.key).or_else(|| s.built.building(&p.key)).is_some();
        let made = s.made_by_hand(&p.key).cloned();
        let has = pack.as_ref().is_some_and(|pack| pack.index.get(&p.key).is_some());
        let whole = s.recipe(&p.key).filter(|r| r.is_whole() && !has).cloned();
        #[cfg(feature = "native")]
        let levels = whole.as_ref().map(|_| self.levels_here());
        let all = part.then(|| s.shape(&p.key).cloned());
        let (p, data) = (p.clone(), self.data_root());
        move || {
            if let Some(all) = all {
                return Ok(all.ok_or("all of it did not read")?.part(&p));
            }
            if let Some(made) = made {
                let shape = Shape::of(&made.packed());
                return Ok(Shape { rim: rim_of(&shape.faces), ..shape });
            }
            #[cfg(feature = "native")]
            if let (Some(whole), Some(levels)) = (&whole, levels) {
                let packed = levels.read(whole)?;
                let shape = Shape::of(&packed);
                return Ok(Shape { whole: Some(Arc::new(packed)), ..shape });
            }
            if whole.is_some() {
                return Err("the browser cuts no whole level yet".into());
            }
            let packed = match pack {
                _ if own => starter_map::placed::building(&data, &p.key),
                Some(pack) => pack.read(&p.key),
                None => return Err("there is no pack of structures".into()),
            };
            Ok(Shape::of(&packed.map_err(|e| e.to_string())?))
        }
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
        let coming = s.coming.as_ref().map(|(_, p)| p);
        let stood = shown.iter().chain(coming).map(|p| s.stood(p)).collect();
        self.session.stand(stood);
    }

    /// Shows the whole level `recipe` as it would stand at `at`, once it is
    /// read, or puts away the one shown.
    #[cfg(feature = "native")]
    fn show_coming(&mut self, coming: Option<(Recipe, Vec3)>) {
        // No structure of a map has the last number.
        let placed = |key: &str, at| Placed {
            id: u32::MAX,
            key: key.to_owned(),
            at,
            turn: 0.0,
            middle: [0.0; 3],
            played: false.into(),
            cuts: Vec::new(),
            things: Vec::new(),
        };
        let coming = coming.map(|(recipe, at)| (placed(&recipe.key, at), recipe)).map(|(p, recipe)| (recipe, p));
        if coming == self.standing.coming {
            return;
        }
        self.standing.coming = coming;
        self.read_shapes();
        self.show_structures();
    }

    /// Nothing is carried over the level any more.
    pub(crate) fn nothing_coming(&mut self) {
        #[cfg(feature = "native")]
        self.show_coming(None);
    }

    /// Why no structure can be stood, if none can.
    pub(crate) fn structures_off(&self) -> Option<&'static str> {
        if !self.structures_disc() {
            return Some("Open your Halo 2 disc first");
        }
        self.structures_shut()
    }

    /// Why nothing that stands in the open map can be changed, if it cannot.
    fn structures_shut(&self) -> Option<&'static str> {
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
        #[cfg(feature = "native")]
        if let Some(recipe) = self.whole_level(key, false)? {
            return self.stand_whole(recipe, at);
        }
        let pack = self.structure_shelf()?.ok_or("There is no pack of structures")?;
        let row = pack.index.get(key).ok_or_else(|| format!("the pack has no structure {key}"))?;
        let name = row.summary.recipe.name.clone();
        let turn = super::structure_shelf::facing(at, self.session.camera().eye());
        let seam = self.structure_seam(&pack, key, at, turn);
        let Stand { at, turn } = seam.as_ref().map_or(Stand { at, turn }, |seam| seam.stand);
        let change = Change { add: vec![Add { key: key.to_owned(), at, turn, played: false.into() }], ..Change::default() };
        let ids = self.change_structures(format!("stand {name}"), |all| all.change(&pack.index, &change))?;
        self.structure_shelf.picked = None;
        self.pick_structure(ids.first().copied());
        match seam {
            None => self.info(format!("{name} stands there: {}", self.stage().words())),
            Some(seam) => {
                let to = self.structure_name(seam.to)?;
                let outline = if seam.shut { "Their outlines match" } else { "Their outlines differ, so look for gaps round it" };
                self.info(format!("{name} joins {to} at {}. {outline}: {}", seam.opening, self.stage().words()));
            }
        }
        Ok(())
    }

    /// Stands a whole level with its middle at `at`, the way its own map has
    /// it, and selects it. It is shown once it is read, and cut into the pack
    /// when the map is built with it.
    #[cfg(feature = "native")]
    fn stand_whole(&mut self, recipe: Recipe, at: Vec3) -> Result<(), String> {
        let name = recipe.name.clone();
        let add = Add { key: recipe.key.clone(), at, turn: 0.0, played: false.into() };
        let change = Change { add: vec![add], wholes: vec![recipe], ..Change::default() };
        let nothing = starter_map::placed::Index::default();
        let ids = self.change_structures(format!("stand {name}"), |all| all.change(&nothing, &change))?;
        self.pick_structure(ids.first().copied());
        self.info(format!("{name} stands there: {}", self.stage().words()));
        Ok(())
    }

    /// What letting structure `key` go at `at` would do, as
    /// [`App::stand_structure`] does it.
    pub(crate) fn structure_coming(&mut self, key: &str, at: Vec3) -> Option<super::structure_shelf::Coming> {
        #[cfg(feature = "native")]
        if let Ok(Some(recipe)) = self.whole_level(key, false) {
            let name = recipe.name.clone();
            self.show_coming(Some((recipe, at)));
            let size = self.standing.shape(key).map(|s| geometry::sub(s.bounds.max, s.bounds.min));
            return Some(super::structure_shelf::Coming { name, joins: None, size });
        }
        let pack = self.structure_shelf().ok().flatten()?;
        let name = pack.index.get(key)?.summary.recipe.name.clone();
        let turn = super::structure_shelf::facing(at, self.session.camera().eye());
        let joins = self.structure_seam(&pack, key, at, turn).and_then(|seam| {
            let to = self.structure_name(seam.to).ok()?;
            Some((seam, to))
        });
        Some(super::structure_shelf::Coming { name, joins, size: None })
    }

    /// The opening of a structure of the map that `key`, let go at `at`,
    /// joins, unless joining is turned off.
    fn structure_seam(&mut self, pack: &Pack, key: &str, at: Vec3, turn: f32) -> Option<super::structure_shelf::Seam> {
        if self.structure_shelf.loose {
            return None;
        }
        // The pack has the openings of whole structures only.
        let whole = self.standing.now.placed.iter().filter(|p| p.cuts.is_empty());
        let standing: Vec<(u32, String, Stand)> = whole.map(|p| (p.id, p.key.clone(), p.stand())).collect();
        for of in standing.iter().map(|(_, of, _)| of.as_str()).chain([key]) {
            let joins = pack.index.get(of).is_some_and(|row| row.summary.joints > 0);
            if joins && !self.structure_shelf.ends.contains_key(of) {
                self.read_ends(pack, of);
            }
        }
        let ends = |of: &str| self.structure_shelf.ends.get(of).and_then(Option::as_deref);
        let there: Vec<_> = standing.iter().filter_map(|(id, of, stand)| Some((*id, *stand, ends(of)?))).collect();
        super::structure_shelf::seam(ends(key)?, &there, at, turn)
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
            StandAction::Remove(id) => self.remove_structures(&[id]),
            StandAction::Duplicate(id) => self.duplicate_structures(&[id]),
            StandAction::RemovePicked => self.remove_structures(&self.picked_structures()),
            StandAction::DuplicatePicked => self.duplicate_structures(&self.picked_structures()),
            StandAction::Played { id, share, on } => self.choose_played(id, share, on),
            StandAction::Ground { id, on } => self.choose_ground(id, on),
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

    /// The numbers of those that are selected, the last one picked first.
    pub(crate) fn picked_structures(&self) -> Vec<u32> {
        self.session.selected_stoods().map(|s| s.id).collect()
    }

    /// `ids` by name, or how many there are.
    fn structures_named(&self, ids: &[u32]) -> Result<String, String> {
        match ids {
            [] => Err("Select something that stands in the map first".into()),
            [one] => self.structure_name(*one),
            many => Ok(format!("{} things", many.len())),
        }
    }

    pub(super) fn remove_structures(&mut self, ids: &[u32]) -> Result<(), String> {
        let name = self.structures_named(ids)?;
        self.change_structures(format!("delete {name}"), |all| {
            for id in ids {
                all.remove(*id).ok_or_else(|| gone(*id))?;
            }
            Ok(())
        })?;
        self.info(format!("deleted {name}: {}", self.stage().words()));
        Ok(())
    }

    /// Puts another beside each and selects those.
    pub(super) fn duplicate_structures(&mut self, ids: &[u32]) -> Result<(), String> {
        let name = self.structures_named(ids)?;
        let there = self.session.stood();
        let of: Vec<&Stood> = ids.iter().map(|id| there.iter().find(|s| s.id == *id).ok_or_else(|| gone(*id))).collect::<Result<_, _>>()?;
        let deep = |s: &Stood| if s.bounds.is_empty() { 1.0 } else { s.bounds.max[1] - s.bounds.min[1] };
        // All go the same way, so that they stay as they are to each other.
        let by = of.iter().map(|s| (deep(s), s.vector([0.0, deep(s), 0.0]))).max_by(|a, b| a.0.total_cmp(&b.0));
        let by = by.map_or([0.0; 3], |(_, by)| by);
        let made = self.change_structures(format!("duplicate {name}"), |all| {
            let of = all.clone();
            let stand = |id: u32| of.get(id).map(Placed::stand).ok_or_else(|| gone(id));
            let another = |id: &u32| {
                let Stand { at, turn } = stand(*id)?;
                all.add_as(&of, *id, Stand { at: geometry::add(at, by), turn })
            };
            ids.iter().map(another).collect::<Result<Vec<u32>, String>>()
        })?;
        self.pick_structures(&made);
        self.info(format!("duplicated {name}: {}", self.stage().words()));
        Ok(())
    }

    /// Whether the things of `share` come along with number `id`.
    fn choose_played(&mut self, id: u32, share: Share, on: bool) -> Result<(), String> {
        let name = self.structure_name(id)?;
        let what = match share {
            Share::Weapons => "weapons and vehicles",
            Share::Starts => "player starts",
            Share::Flags => "flags and goals",
        };
        let verb = if on { "take along" } else { "leave out" };
        self.change_structures(format!("{verb} the {what} of {name}"), |all| {
            let p = all.get_mut(id).ok_or_else(|| gone(id))?;
            p.played = p.played.with(share, on);
            Ok(())
        })
    }

    /// Whether the ground, cliffs, plants and water of whole level `id` come
    /// along.
    #[cfg(feature = "native")]
    fn choose_ground(&mut self, id: u32, on: bool) -> Result<(), String> {
        let name = self.structure_name(id)?;
        let key = self.standing.get(id).map(|p| structure_pack::whole::key_with(&p.key, on)).ok_or_else(|| gone(id))?;
        let recipe = self.whole_level(&key, false)?.ok_or_else(|| format!("{name} is no whole level"))?;
        let verb = if on { "take along" } else { "leave out" };
        self.change_structures(format!("{verb} the ground of {name}"), |all| all.becomes(id, &recipe))
    }

    /// Whole levels aren't read in the browser, so none stands there.
    #[cfg(not(feature = "native"))]
    fn choose_ground(&mut self, _: u32, _: bool) -> Result<(), String> {
        Err("A whole level can't be changed in the browser. Open the map in ick on a computer.".into())
    }

    /// Stands `faces`, which are in the map, as one thing called `name`, and
    /// selects it: solid, each face wearing its own material, one undo step.
    /// What is made for the map by hand or by an assistant goes through here.
    pub(crate) fn stand_handmade(&mut self, name: &str, faces: &[HandFace]) -> Result<u32, String> {
        self.follow_structures();
        if let Some(why) = self.structures_shut() {
            return Err(why.to_owned());
        }
        let (made, stand) = Handmade::new(name, faces)?;
        let id = self.change_structures(format!("make {name}"), |all| Ok(all.add_handmade(&made, stand)))?;
        self.pick_structure(Some(id));
        self.info(format!("{name} stands there, {} faces: {}", made.faces.len(), self.stage().words()));
        Ok(id)
    }

    fn renew_structures(&mut self) -> Result<(), String> {
        let pack = self.structure_shelf()?.ok_or("There is no pack of structures")?;
        let change = Change { renew: true, ..Change::default() };
        self.change_structures("take the pack's cut".into(), |all| all.change(&pack.index, &change)).map(drop)
    }

    pub(crate) fn structure_name(&self, id: u32) -> Result<String, String> {
        let p = self.standing.get(id).ok_or_else(|| gone(id))?;
        Ok(self.standing.name(p))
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

    /// The handles were let go: the selected structures stand where they left
    /// them.
    pub(super) fn take_moved_structure(&mut self) {
        let Some(s) = self.session.selected_stood() else { return };
        let Some(p) = self.standing.get(s.id) else { return };
        let turns = |p: &Placed, yaw: f32| p.turn.to_radians() != yaw;
        if p.at == s.position && !turns(p, s.yaw) {
            return;
        }
        let verb = if p.at == s.position { "turn" } else { "move" };
        let went: Vec<(u32, Vec3, f32)> = self.session.selected_stoods().map(|s| (s.id, s.position, s.yaw)).collect();
        let ids: Vec<u32> = went.iter().map(|(id, ..)| *id).collect();
        let named = self.structures_named(&ids);
        let done = named.and_then(|name| self.change_structures(format!("{verb} {name}"), |all| {
            for (id, at, yaw) in went {
                let p = all.get_mut(id).ok_or_else(|| gone(id))?;
                p.at = at.map(|v| (v * FINE).round() / FINE);
                if turns(p, yaw) {
                    p.turn = whole_turn(yaw.to_degrees());
                }
            }
            Ok(())
        }));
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
        s.joining = None;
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

    /// The number and the label of each of those steps, the next one first.
    pub(super) fn structures_steps(&self, undo: bool) -> impl Iterator<Item = (u64, &str)> {
        let stack = if undo { &self.standing.steps } else { &self.standing.undone };
        stack.iter().rev().map(|s| (s.serial, s.label.as_str()))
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

    /// Whether the map has edits that building and opening it would lose. The
    /// browser's is with the maps it builds ([`super::made_maps`]).
    #[cfg(feature = "native")]
    pub(crate) fn structures_unsaved(&self) -> bool {
        self.tool_dirty(ToolKind::Scenario) || self.tool_dirty(ToolKind::Textures)
    }

    /// Why the map is not to be opened anew now.
    fn structures_rest(&self) -> Option<&'static str> {
        if self.front_page() != Page::World {
            return Some("The map is built once the World is in front again");
        }
        #[cfg(feature = "native")]
        if self.pairing.play_state == PlayState::Playing {
            return Some("The map is built once you stop playing");
        }
        // Opening the map anew would lose them.
        if self.place_tools.rocks.marks().next().is_some() {
            return Some("The map is built once the rocks that wait in it are built in, or cleared");
        }
        None
    }

    /// A drag, or a file being read or written, is in the way for a moment.
    fn structures_held(&self) -> bool {
        #[cfg(feature = "native")]
        if self.saves.busy() {
            return true;
        }
        self.place_tools.rocks.asked_for() || self.structures_loading() || self.session.in_gesture() || self.standing.dragging
    }

    #[cfg(feature = "native")]
    fn structures_loading(&self) -> bool {
        self.loads.busy()
    }

    /// The page reads a map elsewhere, and hands it over whole.
    #[cfg(not(feature = "native"))]
    fn structures_loading(&self) -> bool {
        false
    }

    /// Whether the disc is open that a map is built from.
    #[cfg(feature = "native")]
    fn structures_disc(&self) -> bool {
        self.source().is_some()
    }

    #[cfg(not(feature = "native"))]
    fn structures_disc(&self) -> bool {
        self.start.disc.is_some()
    }

    /// The structures the pack did not have are looked for again: more of it
    /// is there now.
    #[cfg(not(feature = "native"))]
    pub(super) fn structures_more(&mut self) {
        self.standing.shapes.retain(|_, r| !matches!(r, Reading::There(None)));
        self.standing.stale = true;
    }

    fn structures_building(&self) -> Option<&Running> {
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
        if let Some(over) = self.structures_over_limit() {
            return Stage::TooMuch(over);
        }
        if self.structures_unsaved() {
            return Stage::Unsaved;
        }
        if !self.structures_disc() {
            return Stage::Waits("The map is built once your Halo 2 disc is open");
        }
        if self.new_map_running().is_some() {
            return Stage::Waits("Another map is being built first");
        }
        if s.ground_waits {
            return Stage::Waits("The map is built once the ground has stopped changing");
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
        if !self.structures_disc() || self.structures_rest().is_some() || self.structures_unsaved() {
            return;
        }
        if s.changed.is_some_and(|at| at.elapsed() < SETTLE) {
            return crate::perf::keep_drawing("structures");
        }
        let (Some(name), built, now) = (s.package.clone(), s.built.clone(), s.now.clone()) else { return };
        self.standing.ground_waits = s.ground.is_some() || self.buildings_wait(&built, &now).is_some();
        if self.standing.ground_waits {
            return;
        }
        // Seconds of counting save minutes of a build that cannot end well.
        if now.has_whole_or_part() && !self.structures_fit() {
            return;
        }
        let kind = self.made_by_new_map(&name, "structures stand in").map(|(_, kind)| kind);
        let started = kind.map_err(|e| e.to_string()).and_then(|kind| self.build_standing(&name, kind, now));
        if let Err(why) = started {
            self.structures_failed(&name, why);
        }
    }

    /// Starts the build of the open map `name` with `to`. The ground is one of
    /// the map's documents, which the build reads, so it follows the player's
    /// own buildings first, and goes back when the build does not start.
    pub(super) fn build_standing(&mut self, name: &str, kind: Kind, to: Placements) -> Result<(), String> {
        if self.new_map_running().is_some() {
            return Err("a map is being built already".into());
        }
        self.ground_put_back();
        if self.standing.ground.is_some() {
            return Err("the ground is still changing".into());
        }
        let from = self.standing.built.clone();
        if let Some(why) = self.buildings_wait(&from, &to) {
            return Err(why);
        }
        if self.buildings_moved(&from, &to) {
            let rev = self.terrain.sheet().map(|s| s.rev());
            self.standing.ground = Some(Ground { from, to: to.clone(), rev });
        }
        let started = self.start_place_structures(name, kind, to);
        if started.is_err() {
            self.ground_put_back();
        }
        started
    }

    /// Opens the ground, when a build of the open map with `to` moves a
    /// building on it: a call has no frames to wait for that in.
    #[cfg(feature = "native")]
    pub(super) fn open_ground_for(&mut self, to: &Placements) {
        let from = self.standing.built.clone();
        if self.buildings_wait(&from, to).is_some() {
            while self.terrain.opening().is_some() {
                self.desk_mut().terrain_tick();
            }
        }
    }

    /// The build came to nothing: the ground goes back to where the map still
    /// has the buildings. While it is being changed itself it does so later.
    fn ground_put_back(&mut self) {
        if self.standing.ground.is_none() || self.terrain.busy() {
            return;
        }
        let Some(g) = self.standing.ground.take() else { return };
        if g.rev.is_some() && self.terrain.sheet().map(|s| s.rev()) == g.rev {
            self.desk_mut().terrain_undo_redo(true);
        } else {
            self.buildings_moved(&g.to, &g.from);
        }
    }

    /// Whether the map `name` built with `placed` is still to be written: it
    /// is opened anew then, so a map with edits would lose them. None while
    /// that cannot be said yet, unless someone `waits` for the answer.
    #[cfg(feature = "native")]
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

    /// Whether the open map `name` that the page built with `placed` is still
    /// the one to open: it was changed meanwhile, or has edits that opening it
    /// anew would lose.
    #[cfg(not(feature = "native"))]
    pub(super) fn structures_wanted(&self, name: &str, placed: &Placements) -> bool {
        self.opened_package() != Some(name) || self.standing.now.stands_as(placed) && !self.structures_unsaved()
    }

    /// Map `name` was built with `placed` in `secs` seconds. Whether it is
    /// open, so that it opens anew where it was seen from.
    pub(super) fn structures_built(&mut self, name: &str, placed: &Placements, secs: f32) -> bool {
        self.standing.took = Some(secs);
        if self.standing.package.as_deref() == Some(name) {
            self.standing.ground = None;
        }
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
            self.standing.back = Some(Back { camera: Some(*self.session.camera()), picked });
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
    #[cfg(feature = "native")]
    pub(crate) fn open_structures(&mut self, name: &str) -> Option<Placements> {
        self.follow_structures();
        (self.standing.package.as_deref() == Some(name)).then(|| self.standing.now.clone())
    }

    /// `placed` stand in the open map from here on: one undo step.
    #[cfg(feature = "native")]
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
            Stage::TooMuch(over) => format!("It is not built until it fits. {over}"),
            Stage::Unsaved => "The map is built again once its edits are saved".into(),
            Stage::Waits(why) => (*why).into(),
            Stage::Failed(why) => format!("The map was not built: {why}"),
        }
    }
}

/// The game of a level of the disc or of the store, by the level's name.
fn game_of(level: &str) -> &'static str {
    #[cfg(feature = "native")]
    if let Some((game, _)) = h1_store::key::split_map_name(level) {
        return game.label();
    }
    let _ = level;
    "Halo 2"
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

#[cfg(all(test, feature = "native"))]
#[path = "standing_tests.rs"]
pub(crate) mod tests;
