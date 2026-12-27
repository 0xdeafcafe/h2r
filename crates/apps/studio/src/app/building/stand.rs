//! Standing the building in hand in the open level
//! (docs/apps/studio/building-tool.md, "In Studio"): its file, the ground
//! round it, and the build of the map with it. All of that is one step of
//! the tool's Undo.

use std::path::PathBuf;
use std::sync::Arc;

use building_chunks::Form;
use ground_edit::{Join, Op};
use scenario_edit::geometry::Vec3;
use starter_map::placed::{self, Building, Placements};
use structure_pack::Stand;

use super::{InHand, Past, SUFFIX, Standing};
use crate::app::App;
use crate::app::structure::StructureError::{self, Failed, Invalid, Refused};

/// How far round a building the ground eases to its foot, in world units.
const BLEND: f32 = 3.0;
/// Why the level takes no edit while it is built.
const BUILDING: &str = "the building is being built into this level: it opens again when it is in";

/// One building stood in a map.
pub(super) struct Stood {
    map: String,
    id: u32,
    before: Placements,
    after: Placements,
    /// The number of the building in hand before this.
    stood: Option<u32>,
    ground: Option<Ground>,
}

/// What a placing did to the ground.
struct Ground {
    /// Its step there.
    step: String,
    ops: Vec<Op>,
    /// The joins the building had where it stood before.
    was: Vec<Join>,
}

/// The build under way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Placing {
    First,
    Undo,
    Redo,
}

/// A building that is being built into the map.
pub(crate) struct Placed {
    pub id: u32,
    pub file: PathBuf,
    /// Why the ground does not meet it, when it does not.
    pub apart: Option<String>,
}

fn prefix(id: u32) -> String {
    format!("building-{id}-")
}

/// The ground made to meet building `id`: a join for each way round it with a
/// floor of its own, and level ground under the rest.
fn meet(id: u32, stand: &Stand, rims: &[Vec<Vec3>], pads: &[Vec<Vec3>]) -> Vec<Op> {
    let join = |name: String, ring: &[Vec3]| Join { id: name, outline: ring.iter().map(|p| stand.point(*p)).collect(), blend: BLEND };
    let named = prefix(id);
    let mut out = Vec::new();
    for (n, ring) in rims.iter().enumerate() {
        out.push(Op::Join(join(format!("{named}{n}"), ring)));
    }
    for (n, ring) in pads.iter().enumerate() {
        // Letting go again closes the ground and leaves it level.
        let pad = join(format!("{named}pad-{n}"), ring);
        let id = pad.id.clone();
        out.extend([Op::Join(pad), Op::Unjoin { id }]);
    }
    out
}

/// Whether two lists stand the same structures in the same places.
fn is_same(a: &Placements, b: &Placements) -> bool {
    let one = |p: &structure_pack::Placed| (p.id, p.key.clone(), p.at, p.turn);
    a.placed.iter().map(one).eq(b.placed.iter().map(one))
}

/// `to`, with the things each structure brought to the map as it is.
fn with_things(to: &Placements, now: &Placements) -> Placements {
    let mut out = to.clone();
    for p in &mut out.placed {
        if let Some(had) = now.placed.iter().find(|n| n.id == p.id) {
            p.things.clone_from(&had.things);
        }
    }
    out
}

impl App {
    /// The joins the ground has with building `id`.
    fn joins_with(&self, id: u32) -> Vec<Join> {
        let named = prefix(id);
        let joins = self.terrain.sheet().map(|s| s.ground().joins()).unwrap_or_default();
        joins.iter().filter(|j| j.id.starts_with(&named)).cloned().collect()
    }

    /// The ground lets go of building `id`.
    fn let_go(&self, id: u32) -> Vec<Op> {
        self.joins_with(id).into_iter().map(|j| Op::Unjoin { id: j.id }).collect()
    }

    /// Whether the level has a ground sheet that can be changed now.
    fn ground_there(&mut self) -> Result<bool, StructureError> {
        let ready = self.desk_mut().terrain_ready();
        match ready {
            Ok(()) => Ok(true),
            Err(_) if self.terrain.sheet().is_none() && self.terrain.opening().is_none() && self.terrain.problem().is_none() => Ok(false),
            Err(why) => Err(Refused(why)),
        }
    }

    /// Why the building in hand cannot be stood in the level, if it cannot.
    pub(crate) fn building_place_off(&self) -> Option<String> {
        let Some(hand) = self.building.hand() else { return Some("Take a building in hand first".into()) };
        if let Some(why) = hand.wrong() {
            return Some(why);
        }
        if self.building.is_carried() {
            return Some("Press on the ground to put it down first".into());
        }
        self.replace_structure_off().map(str::to_owned)
    }

    /// Stands the building in hand in the open level: its middle at `at`, its
    /// front `turn` degrees from +x towards +y. With no `z` it stands on the
    /// level's ground. `over` is the building it takes the place of.
    ///
    /// The map is built again with it on a thread of its own, and opens as it
    /// is seen now.
    pub(crate) fn building_place(&mut self, at: [f32; 2], z: Option<f32>, turn: f32, over: Option<u32>) -> Result<Placed, StructureError> {
        self.building.free()?;
        let hand = self.building.in_hand()?.clone();
        if let Some(why) = hand.wrong() {
            return Err(Refused(why));
        }
        let map = self.opened_package().ok_or_else(|| Refused("open a map made by New map first".into()))?.to_owned();
        let (_, kind) = self.made_by_new_map(&map, "a building is built into")?;
        self.saved_before(&map, "a building is built in")?;
        if self.new_map_running().is_some() {
            return Err(Refused("a map is being built already: ask again when it is done".into()));
        }
        let disc = self.whole_disc().ok_or_else(|| Refused("a building's pictures are read off your Halo 2 disc: open it first".into()))?;
        let has_ground = self.ground_there()?;
        let z = z.or_else(|| self.terrain.on_ground(at).map(|p| p[2]));
        let z = z.ok_or_else(|| Invalid("at: give the height too, since no ground of the level's own is there".into()))?;
        let stand = Stand { at: [at[0], at[1], z], turn };

        let before = self.structures_placed(&map)?;
        let file = self.building_save(None, false)?;
        let name = self.building.name().to_owned();
        let building = Building { key: key_of(&name, &hand.form())?, name: name.clone(), file: file.file_name().unwrap_or_default().to_string_lossy().into_owned() };
        let mut after = before.clone();
        let id = after.add_building(&building, stand, over).map_err(Invalid)?;
        // The others have to be there; this one is about to be.
        let mut others = after.clone();
        others.placed.retain(|p| p.key != building.key);
        placed::in_the_pack(&self.data_root(), &others).map_err(|e| Refused(e.to_string()))?;

        let (ground, apart) = if has_ground {
            self.ground_meets(id, &name, &stand, &hand)
        } else {
            (None, Some("the level has no ground sheet to meet it".into()))
        };
        let doing = format!("building {name} into {map}...");
        let (key, to) = (building.key, after.clone());
        let started = self.start_map_work(&map, kind, doing, move |data, map, shared| {
            let (ready, held) = (&hand.ready, &hand.held);
            if !placed::has_building(data, &key) {
                let broke = |e: anyhow::Error| starter_map::Error::Structure(format!("{e:#}"));
                let dir = data.join(placed::BUILDINGS);
                let files = ready.textures(&disc, &dir, &ready.styled.materials_of(held)).map_err(broke)?;
                let standing = ready.styled.standing(held, &key, &name, &|m| files.get(&m).cloned());
                placed::keep_building(data, &standing.packed)?;
            }
            starter_map::place_structures(data, map, &to, shared)
        });
        if let Err(why) = started {
            if let Some(ground) = &ground {
                self.ground_back(id, ground);
            }
            return Err(Refused(why));
        }
        self.level_waits(&map);
        let stood = Stood { map: map.clone(), id, before, after, stood: self.building.stands(), ground };
        self.building.remember(Past::Stood(Box::new(stood)));
        self.building.map = Some(map);
        self.building.names.stands = Some(id);
        self.building.ghost = Some(stand);
        self.building.carried = false;
        self.building.stood = self.building.hand.clone().map(|hand| (hand, stand));
        self.building.placing = Some(Placing::First);
        Ok(Placed { id, file, apart })
    }

    /// Stands the building in hand where its ghost was put down, in the place
    /// of the one it is in the level already. The map's light is baked after.
    pub(crate) fn building_stand(&mut self) -> Result<Placed, StructureError> {
        let tool = &self.building;
        let at = tool.ghost.filter(|_| !tool.is_carried());
        let at = at.ok_or_else(|| Refused("press on the ground to put the building down first".into()))?;
        let over = tool.stands();
        let placed = self.building_place([at.at[0], at.at[1]], Some(at.at[2]), at.turn, over)?;
        self.bake_when_built();
        Ok(placed)
    }

    /// The level takes no edit until it opens again, seen as it is now.
    fn level_waits(&mut self, map: &str) {
        self.keep_view(map);
        self.session.hold(Some(BUILDING));
    }

    /// Makes the ground meet building `id` where it stands. When it cannot,
    /// it only lets go of where that stood before, and says why.
    fn ground_meets(&mut self, id: u32, name: &str, stand: &Stand, hand: &Arc<InHand>) -> (Option<Ground>, Option<String>) {
        let (was, free) = (self.joins_with(id), self.let_go(id));
        let step = format!("Stand {name}");
        let ops: Vec<Op> = free.iter().cloned().chain(meet(id, stand, &hand.rims, &hand.pads)).collect();
        let Err(why) = self.desk_mut().terrain_do(&step, ops.clone()) else {
            return (Some(Ground { step, ops, was }), None);
        };
        if free.is_empty() || self.desk_mut().terrain_do(&step, free.clone()).is_err() {
            return (None, Some(why));
        }
        (Some(Ground { step, ops: free, was }), Some(why))
    }

    /// The ground as it was before building `id` was stood.
    fn ground_back(&mut self, id: u32, ground: &Ground) {
        if self.terrain.sheet().and_then(|s| s.undo_name()) == Some(&*ground.step) {
            return self.desk_mut().terrain_undo_redo(true);
        }
        let ops: Vec<Op> = self.let_go(id).into_iter().chain(ground.was.iter().cloned().map(Op::Join)).collect();
        self.ground_does("Take a building away", ops);
    }

    /// The ground as it met building `id`.
    fn ground_on(&mut self, id: u32, ground: &Ground) {
        if self.terrain.sheet().and_then(|s| s.redo_name()) == Some(&*ground.step) {
            return self.desk_mut().terrain_undo_redo(false);
        }
        // What it let go of then may be gone by now.
        let meets = ground.ops.iter().filter(|op| !matches!(op, Op::Unjoin { id } if !id.contains("-pad-")));
        let ops: Vec<Op> = self.let_go(id).into_iter().chain(meets.cloned()).collect();
        self.ground_does(&ground.step, ops);
    }

    fn ground_does(&mut self, step: &str, ops: Vec<Op>) -> bool {
        if ops.is_empty() {
            return false;
        }
        match self.desk_mut().terrain_do(step, ops) {
            Ok(()) => true,
            Err(why) => {
                self.error(format!("the ground round the building stays as it is: {why}"));
                false
            }
        }
    }

    /// Why the ground cannot follow the buildings from where they stand in
    /// `from` to where they do in `to` yet: it opens, or is being changed.
    pub(in crate::app) fn buildings_wait(&mut self, from: &Placements, to: &Placements) -> Option<String> {
        let stand = |all: &Placements| -> Vec<(u32, Stand)> {
            all.placed.iter().filter(|p| all.building(&p.key).is_some()).map(|p| (p.id, p.stand())).collect()
        };
        if stand(from) == stand(to) {
            return None;
        }
        let why = self.ground_there().err()?;
        self.terrain.busy().then(|| why.to_string())
    }

    /// Buildings were moved, taken away or put back by hand or by
    /// `structure.place`: the ground lets go of them, and meets those that
    /// stand elsewhere now. Whether it did anything.
    pub(in crate::app) fn buildings_moved(&mut self, from: &Placements, to: &Placements) -> bool {
        if !matches!(self.ground_there(), Ok(true)) {
            return false;
        }
        let mut ops = Vec::new();
        let is_new = |p: &&structure_pack::Placed| to.building(&p.key).is_some() && from.get(p.id).is_none();
        let new: Vec<_> = to.placed.iter().filter(is_new).collect();
        for p in from.placed.iter().filter(|p| from.building(&p.key).is_some()) {
            let now = to.placed.iter().find(|n| n.id == p.id);
            if now.is_some_and(|n| n.stand() == p.stand()) {
                continue;
            }
            ops.extend(self.let_go(p.id));
            if let Some(now) = now {
                ops.extend(self.meets_again(now));
            }
        }
        for p in new {
            ops.extend(self.meets_again(p));
        }
        self.ground_does("Move a building", ops)
    }

    /// The ground made to meet the kept building `p` where it stands.
    fn meets_again(&mut self, p: &structure_pack::Placed) -> Vec<Op> {
        match placed::building(&self.data_root(), &p.key) {
            Ok(packed) => meet(p.id, &p.stand(), &packed.rims, &[]),
            Err(why) => {
                self.error(why.to_string());
                Vec::new()
            }
        }
    }

    /// Undo or Redo of a placing: the map is built again without it, or with
    /// it.
    pub(super) fn building_stand_again(&mut self, stood: Box<Stood>, undo: bool) -> Result<(), StructureError> {
        let done = self.stand_again(&stood, undo);
        let is_done = done.is_ok();
        if is_done {
            self.building.names.stands = if undo { stood.stood } else { Some(stood.id) };
            self.building.stood = None;
            self.building.placing = Some(if undo { Placing::Undo } else { Placing::Redo });
        }
        // One that could not start stays the next to take.
        let list = if undo == is_done { &mut self.building.undone } else { &mut self.building.past };
        list.push(Past::Stood(stood));
        done
    }

    fn stand_again(&mut self, stood: &Stood, undo: bool) -> Result<(), StructureError> {
        let map = &stood.map;
        if self.opened_package() != Some(map) {
            return Err(Refused(format!("the building stands in {map}: open that first")));
        }
        let (_, kind) = self.made_by_new_map(map, "a building is built into")?;
        self.saved_before(map, "the building is taken away")?;
        let (from, to) = if undo { (&stood.after, &stood.before) } else { (&stood.before, &stood.after) };
        let now = self.structures_placed(map)?;
        if !is_same(&now, from) {
            return Err(Refused("other structures were placed or moved since: take this one away with structure.place".into()));
        }
        let to = with_things(to, &now);
        placed::in_the_pack(&self.data_root(), &to).map_err(|e| Refused(e.to_string()))?;
        if self.new_map_running().is_some() {
            return Err(Refused("a map is being built already: ask again when it is done".into()));
        }
        self.ground_there()?;
        self.ground_step(stood, undo);
        // The level is held until it opens again, so nothing changes that the
        // build would have to ask about.
        let doing = format!("standing structures in {map}...");
        let started = self.start_map_work(map, kind, doing, move |data, map, shared| starter_map::place_structures(data, map, &to, shared));
        if let Err(why) = started {
            self.ground_step(stood, !undo);
            return Err(Refused(why));
        }
        self.level_waits(map);
        Ok(())
    }

    fn ground_step(&mut self, stood: &Stood, back: bool) {
        let Some(ground) = &stood.ground else { return };
        if back {
            self.ground_back(stood.id, ground);
        } else {
            self.ground_on(stood.id, ground);
        }
    }

    /// The map's build is over. When it failed the level is as it was, and so
    /// are the ground and the steps.
    pub(in crate::app) fn building_built(&mut self, done: bool) {
        let Some(way) = self.building.placing.take() else { return };
        if done {
            return;
        }
        self.session.hold(None);
        self.drop_view();
        let tool = &mut self.building;
        let list = if way == Placing::Undo { &mut tool.undone } else { &mut tool.past };
        let Some(Past::Stood(stood)) = list.pop() else { return };
        self.ground_step(&stood, way != Placing::Undo);
        self.building.names.stands = if way == Placing::Undo { Some(stood.id) } else { stood.stood };
        self.building.stood = None;
        match way {
            // It never stood.
            Placing::First => {}
            Placing::Undo => self.building.past.push(Past::Stood(stood)),
            Placing::Redo => self.building.undone.push(Past::Stood(stood)),
        }
    }

    /// Another level is about to be shown, `package` when it is one, or the
    /// same one again.
    pub(in crate::app) fn building_left(&mut self, package: Option<&str>) {
        self.building.left(package);
    }

    /// The building in hand was moved or taken away as a structure is, with
    /// the arrow tools or `structure.place`: the ghost goes with it, and one
    /// that is gone is no longer the map's.
    pub(super) fn follow_standing(&mut self) {
        if self.building.is_busy() {
            return;
        }
        let Some(id) = self.building.names.stands else {
            self.building.seen = None;
            return;
        };
        let now = self.standing.get(id).map(|p| p.stand());
        let was = self.building.seen.filter(|(of, _)| *of == id).map(|(_, at)| at);
        self.building.seen = now.map(|at| (id, at));
        let (Some(was), true) = (was, was != now) else { return };
        let tool = &mut self.building;
        match now {
            Some(at) => {
                if tool.ghost == Some(was) {
                    tool.ghost = Some(at);
                }
                if let Some((_, stood)) = &mut tool.stood {
                    *stood = at;
                }
            }
            None => (tool.names.stands, tool.stood) = (None, None),
        }
    }

    /// Where the open map has the building of the file `name`, the first of
    /// them. `form` is what the file says.
    pub(super) fn building_standing(&self, name: &str, form: &Form) -> Option<Standing> {
        let placed = self.structures_placed(self.opened_package()?).ok()?;
        let file = format!("{name}{SUFFIX}");
        let is_of = |key: &str| placed.building(key).is_some_and(|b| b.file == file);
        let one = placed.placed.iter().find(|p| is_of(&p.key))?;
        let as_is = key_of(name, form).is_ok_and(|key| key == one.key);
        Some(Standing { id: one.id, at: one.stand(), as_is })
    }
}

/// What the geometry of a building is kept under: its name, and what its file
/// says.
fn key_of(name: &str, form: &Form) -> Result<String, StructureError> {
    level_read::cutter::building_key(name, form).map_err(|e| Failed(e.to_string()))
}
