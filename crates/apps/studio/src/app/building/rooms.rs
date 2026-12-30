//! The Building tool's other way to build (docs/apps/studio/building-tool.md,
//! "From single pieces"): one piece after another against the open edges of
//! rooms that have names. What a building is and what fits it are
//! `building_rooms`'s, the pieces `level_read::rooms`'s. The building in
//! hand, its file, Undo and its place in the level are the tool's own
//! ([`super`]), for either way.
//!
//! The pieces of a style are read a level at a time beside the window, so
//! there is something to build with as soon as the first is there. What fits
//! an edge is looked for in what a frame has over ([`App::poll_rooms`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use building_chunks::card::Card;
use building_chunks::{Frame, footing};
use building_kit::{Role, Style};
use building_rooms::doc::{Light, Sides};
use building_rooms::offer::{self, Offer};
use building_rooms::{Body, Building, Check, EdgeKey, OpenEdge, Search, State, Stood, Way, check, fill, put};
use level_read::rooms::Pieces;
use native_render::gpu::Image;
use scenario_edit::geometry::Vec3;
use scenario_edit::native_view::preview::Piece;

use super::job::{Progress, Say, Shown};
use super::{CARD, Kept, Names, picture};
use crate::app::App;
use crate::app::structure::StructureError::{self, Failed, Invalid, NoDocument, Refused};
use crate::app::world_tool::{BuildingView, WorldTool};

mod model;
#[cfg(feature = "native")]
#[path = "rooms/read.rs"]
mod read;
#[cfg(not(feature = "native"))]
#[path = "../browser/building_rooms.rs"]
mod read;
#[cfg(test)]
pub(crate) mod tests;

/// What a frame gives the search for what fits.
const SLICE: Duration = Duration::from_millis(5);
/// Pieces tried between two looks at the clock.
const TRIED: usize = 8;
/// Buildings "Show 12 more" makes.
pub(crate) const MORE: usize = 12;

/// A building of single pieces in hand, with all that is shown of it. It
/// never changes: a step makes another.
pub(crate) struct InRooms {
    pub building: Building,
    pub pieces: Arc<Pieces>,
    pub stood: Stood,
    pub body: Body,
    pub open: Vec<OpenEdge>,
    pub checks: Vec<Check>,
    pub frame: Frame,
    /// As [`super::InHand`]'s: its middle over 0,0 and +x its front.
    pub rims: Vec<Vec<Vec3>>,
    pub pads: Vec<Vec<Vec3>>,
}

impl InRooms {
    pub(crate) fn new(building: Building, pieces: Arc<Pieces>) -> Result<InRooms, String> {
        let library = &pieces.library;
        let stood = Stood::new(&building, library).map_err(|e| e.to_string())?;
        let body = Body::new(&building, &stood, library).map_err(|e| e.to_string())?;
        let (frame, foot) = if building.pieces.is_empty() {
            (Frame { middle: [0.0; 2], front: [1.0, 0.0] }, Default::default())
        } else {
            (body.frame(), footing(&body.mass))
        };
        let rings = |list: Vec<Vec<Vec3>>| -> Vec<Vec<Vec3>> {
            list.into_iter().map(|ring| ring.into_iter().map(|p| frame.point(p)).collect()).collect()
        };
        Ok(InRooms {
            open: stood.open(&building),
            checks: check::checks(&building, &stood, library, &body),

            rims: rings(foot.rims),
            pads: rings(foot.pads),
            frame,
            stood,
            body,
            pieces,
            building,
        })
    }

    /// Why it cannot stand in a level.
    pub(crate) fn wrong(&self) -> Option<String> {
        if self.building.pieces.is_empty() {
            return Some("Put a piece in a room first".into());
        }
        self.checks.iter().find(|c| c.state == State::Bad).map(|c| c.says.clone())
    }

    pub(crate) fn edge(&self, key: EdgeKey) -> Option<&OpenEdge> {
        self.open.iter().find(|e| e.key == key)
    }

    /// What the style's floors are made of, the most used first: what a
    /// room's floors can be built in.
    pub(crate) fn floor_materials(&self) -> Vec<&str> {
        const MOST: usize = 24;
        let library = &self.pieces.library;
        let floors: BTreeSet<&str> =
            library.modules.iter().filter(|m| m.role == Role::Floor).map(|m| m.materials[0].name.as_str()).collect();
        library.materials.iter().map(|(m, _)| m.name.as_str()).filter(|name| floors.contains(name)).take(MOST).collect()
    }

    fn has(&self, picked: Picked) -> bool {
        match picked {
            Picked::Room(id) => self.building.room(id).is_ok(),
            Picked::Piece(id) => self.building.piece(id).is_ok(),
            Picked::Edge(key) => self.edge(key).is_some(),
            Picked::Outside => true,
        }
    }

    /// Whether a piece is shown: all of them from outside, the chosen floor's
    /// without its roof from inside, and all up to that floor cut away.
    pub(crate) fn shows(&self, piece: u32, view: BuildingView, floor: usize) -> bool {
        let Some(stand) = self.stood.stand(piece) else { return false };
        let is_roof = self.pieces.library.modules[stand.module].role == Role::Roof;
        let own = stand.room.and_then(|r| self.building.room(r).ok()).map(|r| r.floor);
        match (view, own) {
            (BuildingView::Outside, _) => true,
            (BuildingView::Inside, own) => own == Some(floor) && !is_roof,
            (BuildingView::Cutaway, Some(own)) => own < floor || (own == floor && !is_roof),
            (BuildingView::Cutaway, None) => stand.middle()[2] < (floor + 1) as f32 * self.building.floor_height,
        }
    }


}

/// What is picked in the tree, or by a press on the building.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Picked {
    Room(u32),
    Outside,
    Edge(EdgeKey),
    Piece(u32),
}

/// What [`App::rooms_change`] does to the building in hand.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Change {
    Floors(usize),
    FloorHeight(f32),
    Sides(Sides),
    Broken(f32),
    Seed(u64),
    AddRoom(usize),
    RemoveRoom(u32),
    RenameRoom(u32, String),
    Size(u32, Vec3),
    /// The material its floors are built in, by name.
    Ground(u32, Option<String>),
    WaysIn(u32, u32),
    Light(u32, Light),
}

/// A piece in hand, where it would go.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InTheHand {
    /// Into `Library::kinds`.
    pub kind: usize,
    /// Which of its offer's ways.
    pub way: usize,
}

/// One building "Show 12 more" made.
pub(crate) struct More {
    pub hand: Arc<InRooms>,
    pub picture: Shown,
}

/// What is looked for: what closes an edge, or begins a room.
enum Looking {
    Edge(Box<Search>),
    Begun,
}

/// What a worker beside the window sends.
enum Came {
    /// All that is read of a style so far.
    Pieces(Pieces),
    Picture(String, Image),
    /// An open edge fewer, and how many are left.
    Filled(Result<Box<InRooms>, String>),
    More(Box<InRooms>),
    Failed(String),
}

/// A building to be opened, and its place in the map.
struct Waits {
    building: Building,
    names: Names,
    as_is: bool,
}

/// The state of building from single pieces.
#[derive(Default)]
pub(crate) struct Rooms {
    /// The pieces read last, and of which sources.
    pieces: Option<(Vec<PathBuf>, Arc<Pieces>)>,
    /// The style that is being read, and how many of its levels are there.
    style: Option<Style>,
    levels: [usize; 2],
    reading: Option<(Receiver<Came>, Say)>,
    painting: Option<(Receiver<Came>, Say)>,
    work: Option<(Receiver<Came>, Say)>,
    images: BTreeMap<String, Image>,
    picked: Option<Picked>,
    looking: Option<Looking>,
    offers: Vec<Offer>,
    piece: Option<InTheHand>,
    cards: BTreeMap<usize, Shown>,
    pub(crate) more: Vec<More>,
    /// The building to be opened once its pieces are there.
    waits: Option<Waits>,
    drawn: model::Drawn,
    problem: Option<String>,
}

impl Rooms {
    pub(crate) fn picked(&self) -> Option<Picked> {
        self.picked
    }

    pub(crate) fn offers(&self) -> &[Offer] {
        &self.offers
    }

    pub(crate) fn piece(&self) -> Option<&InTheHand> {
        self.piece.as_ref()
    }

    /// The way the piece in hand would go.
    pub(crate) fn way(&self) -> Option<&Way> {
        let piece = self.piece.as_ref()?;
        self.offers.iter().find(|o| o.kind == piece.kind)?.ways.get(piece.way)
    }

    /// Turns the piece in hand to the next way it goes there.
    pub(crate) fn turn(&mut self, by: i32) {
        let Some(piece) = &mut self.piece else { return };
        if let Ok(offer) = offer::of_kind(&self.offers, piece.kind) {
            piece.way = offer::turned(offer, piece.way, by);
        }
    }

    /// The lines of the piece in hand, as the building stands.
    pub(crate) fn piece_lines(&self) -> &[[Vec3; 2]] {
        self.drawn.lines()
    }

    /// How many of the style's levels are read, and how many it has.
    pub(crate) fn levels(&self) -> [usize; 2] {
        self.levels
    }

    pub(crate) fn pieces(&self) -> Option<&Arc<Pieces>> {
        self.pieces.as_ref().map(|(_, p)| p)
    }


    pub(crate) fn is_reading(&self) -> bool {
        self.reading.is_some()
    }

    /// How far filling or "Show 12 more" is.
    pub(crate) fn progress(&self) -> Option<Progress> {
        self.work.as_ref().map(|(_, say)| say.progress())
    }

    /// How many pieces were tried at the edge, of how many.
    pub(crate) fn tried(&self) -> Option<[usize; 2]> {
        match &self.looking {
            Some(Looking::Edge(search)) if !search.is_done() => Some([search.tried, search.of()]),
            _ => None,
        }
    }

    /// Why nothing is offered.
    pub(crate) fn why_none(&self) -> Option<String> {
        match &self.looking {
            Some(Looking::Edge(search)) => search.why_none(),
            _ => None,
        }
    }

    pub(crate) fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// Lets go of what was offered for another building.
    pub(super) fn let_go(&mut self) {
        (self.looking, self.piece) = (None, None);
        self.offers.clear();
        self.more.clear();
    }

    fn look(&mut self, hand: &InRooms) {
        self.let_go();
        match self.picked {
            Some(Picked::Edge(key)) => {
                let search = Search::new(&hand.stood, &hand.pieces.library, key);
                self.looking = search.ok().map(|s| Looking::Edge(Box::new(s)));
            }
            Some(Picked::Room(id)) if hand.building.count(Some(id)) == 0 => {
                let Ok(room) = hand.building.room(id) else { return };
                self.offers = offer::begin(&hand.pieces.library, room, hand.building.floor_height);
                self.looking = Some(Looking::Begun);
            }
            _ => {}
        }
        self.take_first();
    }

    /// The first offer comes in hand, so there is something to see.
    fn take_first(&mut self) {
        if self.piece.is_none() {
            self.piece = self.offers.first().map(|o| InTheHand { kind: o.kind, way: 0 });
        }
    }

    /// Goes on looking until `until`. Whether there is more to look at.
    fn search(&mut self, hand: &InRooms, until: Instant) -> bool {
        let Some(Looking::Edge(search)) = &mut self.looking else { return false };
        if search.is_done() {
            return false;
        }
        while !search.is_done() && Instant::now() < until {
            search.step(&hand.stood, &hand.pieces.library, TRIED);
        }
        self.offers = search.offers();
        let is_done = search.is_done();
        self.take_first();
        !is_done
    }
}

#[cfg_attr(test, heard_macro::heard(looks(rooms_card, rooms_drawn)))]
impl App {
    /// The building of single pieces in hand.
    fn rooms_hand(&self) -> Result<Arc<InRooms>, StructureError> {
        let hand = self.building.rooms().cloned();
        hand.ok_or_else(|| Refused("no building of single pieces is in hand: begin one, or open its file".into()))
    }

    /// The levels the tool waits for, the ones it needs first in front: a
    /// queue that gets levels ready goes by them.
    #[allow(dead_code, reason = "the queue that gets levels ready after launch asks for it")]
    pub(crate) fn building_wants(&self) -> Vec<String> {
        let rooms = &self.building.rooms;
        let Some(style) = rooms.style.as_ref().filter(|_| rooms.reading.is_some()) else { return Vec::new() };
        let has = rooms.pieces().map(|p| p.levels.as_slice()).unwrap_or_default();
        style.levels.iter().filter(|l| !has.contains(l)).cloned().collect()
    }

    /// Why nothing can be built from single pieces here.
    pub(crate) fn rooms_off(&self) -> Option<&'static str> {
        read::OFF
    }

    /// Begins a building of `style` with one empty room.
    pub(crate) fn rooms_begin(&mut self, style: Option<&str>) -> Result<(), StructureError> {
        self.building.free()?;
        let style = self.building_style(style)?;
        let name = self.building_free_name(&style.key);
        self.rooms_open(style.clone(), Building::new(&style.key), Names { name, ..Names::default() }, false)
    }

    /// Puts `building` in hand once a level of its style is read.
    /// `as_is` is whether the level has it built as its file says.
    pub(super) fn rooms_open(&mut self, style: Style, building: Building, names: Names, as_is: bool) -> Result<(), StructureError> {
        if let Some(why) = read::OFF {
            return Err(Refused(why.into()));
        }
        self.building.style = Some(style.key.clone());
        // What was said of the work before is not of this one.
        self.building.problem = None;
        let sources = self.halo2_sources();
        let rooms = &mut self.building.rooms;
        rooms.problem = None;
        let is_there = rooms.pieces.as_ref().is_some_and(|(of, p)| *of == sources && p.library.style.key == style.key);
        if !is_there {
            rooms.pieces = None;
            rooms.images.clear();
            rooms.cards.clear();
        }
        rooms.waits = Some(Waits { building, names, as_is });
        if !is_there && !(rooms.reading.is_some() && rooms.style.as_ref().is_some_and(|s| s.key == style.key)) {
            let disc = self.rooms_disc()?;
            let rooms = &mut self.building.rooms;
            (rooms.levels, rooms.style) = ([0, style.levels.len()], Some(style.clone()));
            rooms.reading = Some(read::pieces(disc, style).map_err(Failed)?);
        }
        self.rooms_take_waiting();
        Ok(())
    }

    /// The building that waited, once every piece it names is there.
    fn rooms_take_waiting(&mut self) {
        let rooms = &mut self.building.rooms;
        let (Some(waits), Some((_, pieces))) = (&rooms.waits, &rooms.pieces) else { return };
        let is_all = rooms.reading.is_none();
        let has_all = waits.building.pieces.iter().all(|p| pieces.library.module(&p.module).is_some());
        if !has_all && !is_all {
            return;
        }
        let pieces = pieces.clone();
        let Some(Waits { building, names, as_is }) = rooms.waits.take() else { return };
        match InRooms::new(building, pieces) {
            Ok(hand) => {
                let first = hand.building.rooms.first().map(|r| Picked::Room(r.id));
                let (hand, at) = (Kept::Pieces(Arc::new(hand)), names.at.filter(|_| as_is));
                self.building.take(hand.clone(), Some(names));
                self.building.unseen = true;
                self.building.stood = at.map(|at| (hand, at));
                self.rooms_look(first);
            }
            Err(why) => {
                self.building.rooms.problem = Some(why.clone());
                self.info(format!("the building: {why}"));
            }
        }
    }

    fn rooms_look(&mut self, picked: Option<Picked>) {
        let Some(hand) = self.building.rooms().cloned() else { return };
        self.building.rooms.picked = picked;
        self.building.rooms.look(&hand);
    }

    /// Picks a room, an edge or a piece: an edge's or an empty room's pieces
    /// are looked for.
    pub(crate) fn rooms_pick(&mut self, picked: Option<Picked>) -> Result<(), StructureError> {
        let hand = self.rooms_hand()?;
        if picked.is_some_and(|p| !hand.has(p)) {
            return Err(Invalid("the building has no such room, piece or open edge".into()));
        }
        self.rooms_look(picked);
        Ok(())
    }

    /// Takes the offered piece `kind` in hand.
    pub(crate) fn rooms_choose(&mut self, kind: usize, way: usize) -> Result<(), StructureError> {
        let rooms = &mut self.building.rooms;
        let offer = offer::of_kind(&rooms.offers, kind).map_err(|_| Invalid(format!("piece: {kind} is not among those that fit")))?;
        if way >= offer.ways.len() {
            return Err(Invalid(format!("way: the piece goes there {} ways", offer.ways.len())));
        }
        rooms.piece = Some(InTheHand { kind, way });
        Ok(())
    }

    /// Takes the next piece that fits in hand, or the one before.
    pub(crate) fn rooms_next(&mut self, by: i32) {
        let rooms = &mut self.building.rooms;
        let Some(piece) = &rooms.piece else { return };
        let at = rooms.offers.iter().position(|o| o.kind == piece.kind).unwrap_or(0) as i64;
        let count = rooms.offers.len().max(1) as i64;
        let next = rooms.offers.get((at + i64::from(by)).rem_euclid(count) as usize);
        rooms.piece = next.map(|o| InTheHand { kind: o.kind, way: 0 });
    }


    /// Why the piece in hand cannot be kept.
    pub(crate) fn rooms_keep_off(&self) -> Option<&'static str> {
        if self.building.is_busy() {
            return Some("Wait for the work that runs");
        }
        self.building.rooms.way().is_none().then_some("Pick an open edge or an empty room first")
    }

    /// Keeps the piece in hand where it is, and goes on to the next open
    /// edge of the room.
    pub(crate) fn rooms_keep(&mut self) -> Result<Vec<u32>, StructureError> {
        self.building.free()?;
        let hand = self.rooms_hand()?;
        let way = self.building.rooms.way().cloned();
        let way = way.ok_or_else(|| Refused("no piece is in hand: pick an open edge or an empty room first".into()))?;
        let from = match self.building.rooms.picked {
            Some(Picked::Room(id)) => Some(id),
            Some(Picked::Edge(key)) => hand.building.piece(key.piece).ok().and_then(|p| p.room),
            _ => None,
        };
        let mut building = hand.building.clone();
        let mut stood = Stood::new(&building, &hand.pieces.library).map_err(|e| Failed(e.to_string()))?;
        let put = put::put(&mut building, &mut stood, &hand.pieces.library, &way, from, false);
        let put = put.map_err(|e| Refused(e.to_string()))?;
        self.rooms_changed(building, &hand)?;
        let next = self.building.rooms().and_then(|h| h.open.iter().find(|e| e.room == from).or(h.open.first()).map(|e| e.key));
        self.rooms_look(next.map(Picked::Edge));
        Ok(put)
    }

    /// Takes a piece out of the building.
    pub(crate) fn rooms_take_away(&mut self, piece: u32) -> Result<(), StructureError> {
        self.building.free()?;
        let hand = self.rooms_hand()?;
        let mut building = hand.building.clone();
        put::take(&mut building, piece).map_err(|e| Invalid(e.to_string()))?;
        self.rooms_changed(building, &hand)?;
        self.rooms_look(None);
        Ok(())
    }

    /// Whether Delete is for a piece of the building, and not for what is
    /// selected in the level.
    pub(crate) fn rooms_have_delete(&self) -> bool {
        let is_piece = matches!(self.building.rooms.picked, Some(Picked::Piece(_)));
        is_piece && self.building.rooms().is_some() && self.world_tool() == WorldTool::Building
    }

    /// Changes the building's shape or one of its rooms. One undo step.
    pub(crate) fn rooms_change(&mut self, change: Change) -> Result<(), StructureError> {
        self.building.free()?;
        let hand = self.rooms_hand()?;
        if let Change::Ground(_, Some(name)) = &change
            && !hand.floor_materials().contains(&name.as_str())
        {
            return Err(Invalid(format!("ground: the style has no floors of {name:?}")));
        }
        let mut b = hand.building.clone();
        let mut picked = self.building.rooms.picked;
        let done = match change {
            Change::Floors(count) => b.set_floors(count),
            Change::FloorHeight(height) => {
                b.set_floor_height(height);
                Ok(())
            }
            Change::Sides(sides) => {
                b.sides = sides;
                Ok(())
            }
            Change::Broken(share) => {
                b.broken = share.clamp(0.0, 1.0);
                Ok(())
            }
            Change::Seed(seed) => {
                b.seed = seed;
                Ok(())
            }
            Change::AddRoom(floor) if floor >= b.floors.len() => Err(building_rooms::Error::Floors),
            Change::AddRoom(floor) => {
                picked = Some(Picked::Room(beside(&mut b, floor)));
                Ok(())
            }
            Change::RemoveRoom(room) => b.remove_room(room),
            Change::RenameRoom(room, name) => b.rename_room(room, &name),
            Change::Size(room, size) => b.room_mut(room).map(|r| {
                let [low, high] = building_rooms::doc::SIDE;
                r.size = size.map(|x| x.clamp(low, high));
            }).and_then(|()| fill::keep_to_room(&mut b, &hand.pieces.library, room).map(|_| ())),
            Change::Ground(room, ground) => b.room_mut(room).map(|r| r.ground = ground),
            Change::WaysIn(room, count) => b.room_mut(room).map(|r| r.ways_in = count.min(8)),
            Change::Light(room, light) => b.room_mut(room).map(|r| r.light = light),
        };
        done.map_err(|e| Invalid(e.to_string()))?;
        if b == hand.building {
            return Ok(());
        }
        self.rooms_changed(b, &hand)?;
        self.rooms_look_again(picked);
        Ok(())
    }

    /// Picks `picked` in what is in hand by now, or nothing once it is gone.
    fn rooms_look_again(&mut self, picked: Option<Picked>) {
        let Some(hand) = self.building.rooms() else { return };
        let picked = picked.filter(|p| hand.has(*p));
        self.rooms_look(picked);
    }

    /// After a step back or forth.
    pub(super) fn rooms_stepped(&mut self) {
        self.rooms_look_again(self.building.rooms.picked);
    }

    /// `building` takes the place of the one in hand.
    fn rooms_changed(&mut self, building: Building, hand: &InRooms) -> Result<(), StructureError> {
        let new = InRooms::new(building, hand.pieces.clone()).map_err(Refused)?;
        self.building.take(Kept::Pieces(Arc::new(new)), None);
        Ok(())
    }

    /// Why the open edges cannot be filled.
    pub(crate) fn rooms_fill_off(&self) -> Option<&'static str> {
        let Some(hand) = self.building.rooms() else { return Some("Begin a building first") };
        if self.building.is_busy() {
            return Some("Wait for the work that runs");
        }
        let has_own = hand.building.pieces.iter().any(|p| !p.filled);
        (!has_own).then_some("Put a first piece in a room, and filling goes on from it")
    }

    /// Closes the open edges with the building's seed.
    pub(crate) fn rooms_fill(&mut self) -> Result<(), StructureError> {
        if let Some(why) = self.rooms_fill_off() {
            return Err(Refused(why.into()));
        }
        let hand = self.rooms_hand()?;
        self.building.rooms.work = Some(read::fill(hand).map_err(Failed)?);
        Ok(())
    }

    /// Makes [`MORE`] buildings with other seeds round what a person put.
    pub(crate) fn rooms_more(&mut self) -> Result<(), StructureError> {
        if let Some(why) = self.rooms_fill_off() {
            return Err(Refused(why.into()));
        }
        let hand = self.rooms_hand()?;
        let rooms = &mut self.building.rooms;
        let last = rooms.more.iter().map(|m| m.hand.building.seed).max();
        let from = last.unwrap_or(hand.building.seed).wrapping_add(1);
        rooms.more.clear();
        rooms.work = Some(read::more(hand, from).map_err(Failed)?);
        Ok(())
    }

    /// Takes one of the buildings [`App::rooms_more`] made.
    pub(crate) fn rooms_open_more(&mut self, at: usize) -> Result<(), StructureError> {
        self.building.free()?;
        let more = self.building.rooms.more.get(at);
        let hand = more.map(|m| m.hand.clone()).ok_or_else(|| Invalid(format!("more: there is no building {at}")))?;
        let others = std::mem::take(&mut self.building.rooms.more);
        self.building.take(Kept::Pieces(hand), None);
        self.building.rooms.more = others;
        Ok(())
    }

    /// Ends filling. What it did is gone, and buildings made so far stay.
    pub(crate) fn rooms_stop(&mut self) -> bool {
        let Some((_, say)) = &self.building.rooms.work else { return false };
        say.stop();
        true
    }

    fn rooms_disc(&self) -> Result<read::Disc, StructureError> {
        self.rooms_source().ok_or_else(|| NoDocument("buildings are made of a Halo 2 disc's own pieces: open one, or its maps folder".into()))
    }

    /// Takes in what came, each frame, and goes on looking for what fits.
    pub(crate) fn poll_rooms(&mut self) {
        self.rooms_read();
        self.rooms_painted();
        self.rooms_worked();
        if let Some(hand) = self.building.rooms().cloned()
            && self.building.rooms.search(&hand, Instant::now() + SLICE)
        {
            crate::perf::keep_drawing("pieces that fit");
        }
    }

    /// Waits up to `long` for the pieces, what fits and what is made. False
    /// while something still runs.
    pub(crate) fn wait_rooms(&mut self, long: Duration) -> bool {
        let until = Instant::now() + long;
        loop {
            self.poll_rooms();
            let rooms = &self.building.rooms;
            let is_waited = rooms.waits.is_some() && rooms.reading.is_some();
            if !is_waited && rooms.work.is_none() && rooms.tried().is_none() {
                return true;
            }
            if Instant::now() >= until {
                return false;
            }
            if is_waited || rooms.work.is_some() {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    fn rooms_read(&mut self) {
        let Some((from, _)) = &self.building.rooms.reading else { return };
        let (all, is_over) = came(from);
        for one in all {
            match one {
                Came::Pieces(pieces) => {
                    let pieces = Arc::new(pieces);
                    let sources = self.halo2_sources();
                    let rooms = &mut self.building.rooms;
                    rooms.levels[0] = pieces.levels.len();
                    rooms.pieces = Some((sources, pieces.clone()));
                    rooms.cards.clear();
                    self.rooms_grew(pieces);
                }
                Came::Failed(why) => {
                    self.info(format!("the building's pieces: {why}"));
                    self.building.rooms.problem = Some(why);
                }
                _ => {}
            }
        }
        if is_over {
            self.building.rooms.reading = None;
            self.rooms_paint();
        }
        self.rooms_take_waiting();
    }

    /// More of the style's levels are there: the one in hand is offered
    /// theirs too. Not a step.
    fn rooms_grew(&mut self, pieces: Arc<Pieces>) {
        let Some(hand) = self.building.rooms().cloned() else { return };
        if hand.pieces.library.style.key != pieces.library.style.key {
            return;
        }
        if let Ok(new) = InRooms::new(hand.building.clone(), pieces) {
            self.building.swap(&Kept::Pieces(hand), Kept::Pieces(Arc::new(new)));
            self.rooms_look(self.building.rooms.picked);
        }
    }

    /// Reads what each material looks like, once the pieces are there.
    fn rooms_paint(&mut self) {
        let (Some(disc), Some(pieces)) = (self.rooms_source(), self.building.rooms.pieces().cloned()) else { return };
        match read::paint(disc, pieces) {
            Ok(painting) => self.building.rooms.painting = Some(painting),
            Err(why) => self.info(format!("the building's pictures: {why}")),
        }
    }

    fn rooms_painted(&mut self) {
        let Some((from, _)) = &self.building.rooms.painting else { return };
        let (all, is_over) = came(from);
        let rooms = &mut self.building.rooms;
        if !all.is_empty() {
            rooms.drawn.is_stale = true;
        }
        for one in all {
            if let Came::Picture(name, image) = one {
                rooms.images.insert(name, image);
            }
        }
        if is_over {
            rooms.painting = None;
        }
    }

    fn rooms_worked(&mut self) {
        let Some((from, _)) = &self.building.rooms.work else { return };
        let (all, is_over) = came(from);
        for one in all {
            match one {
                Came::Filled(Ok(hand)) => {
                    if !hand.open.is_empty() && hand.building.pieces.iter().all(|p| !p.filled) {
                        self.info("Fill open edges put nothing there: every piece that fits opens more than it closes. Put another piece there first, or try another seed".to_owned());
                    }
                    self.building.take(Kept::Pieces(Arc::from(hand)), None);
                    let next = self.building.rooms().and_then(|h| h.open.first()).map(|e| Picked::Edge(e.key));
                    self.rooms_look(next);
                }
                Came::More(hand) => {
                    let picture = portrait(&hand);
                    self.building.rooms.more.push(More { hand: Arc::from(hand), picture });
                }
                Came::Filled(Err(why)) | Came::Failed(why) => {
                    self.info(format!("the building: {why}"));
                    self.building.rooms.problem = Some(why);
                }
                Came::Pieces(_) | Came::Picture(..) => {}
            }
        }
        if is_over {
            self.building.rooms.work = None;
        } else {
            crate::perf::keep_drawing("filling a building");
        }
    }

    /// A kind of piece's picture, drawn once.
    pub(crate) fn rooms_card(&mut self, kind: usize) -> Shown {
        let rooms = &mut self.building.rooms;
        if let Some(had) = rooms.cards.get(&kind) {
            return had.clone();
        }
        let shown = model::card(rooms.pieces()?, kind);
        rooms.cards.insert(kind, shown.clone());
        shown
    }

    /// The building and the piece in hand as the picture shows them: textured,
    /// their middle over 0,0. `None` while there is nothing to see.
    pub(crate) fn rooms_drawn(&mut self) -> [Option<Arc<Piece>>; 2] {
        let Some(hand) = self.building.rooms().cloned() else { return [None, None] };
        let (view, floor) = (self.world.building_view, self.world.building_floor);
        let rooms = &mut self.building.rooms;
        let way = rooms.way().cloned();
        rooms.drawn.get(&hand, view, floor, way.as_ref(), &rooms.images)
    }
}

/// A new room beside the last one on its floor.
fn beside(b: &mut Building, floor: usize) -> u32 {
    let last = b.rooms.iter().rfind(|r| r.floor == floor).cloned();
    let Some(last) = last else { return b.add_room(floor, [0.0, 0.0], [8.0, 8.0, 3.0]) };
    let middle = [last.middle[0] + last.size[0], last.middle[1]];
    b.add_room(floor, middle, last.size)
}

/// What came of a worker, and whether it is over.
fn came(from: &Receiver<Came>) -> (Vec<Came>, bool) {
    let mut out = Vec::new();
    loop {
        match from.try_recv() {
            Ok(one) => out.push(one),
            Err(std::sync::mpsc::TryRecvError::Empty) => return (out, false),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => return (out, true),
        }
    }
}

/// A whole building's picture, as someone before it sees it.
fn portrait(hand: &InRooms) -> Shown {
    let colours: Vec<_> = hand.body.materials.iter().map(|m| hand.pieces.colours.get(&m.name).copied()).collect();
    picture(CARD, &Card { mass: &hand.body.mass, front: hand.frame.front, colours: &colours }.standing(CARD))
}
