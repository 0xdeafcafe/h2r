//! Filling: the open edges closed one after the other. What it puts there is
//! marked, so that another seed replaces it and what a person put stays. A
//! piece goes again, with all that was put on from it, where the building has
//! less open without them, so filling never leaves more open than it found.

use std::collections::{BTreeMap, BTreeSet};

use building_kit::fit::{Ask, fit};
use building_kit::geom::Vec3;
use building_kit::{Grade, Library, Module, Role};

use crate::clash::is_blocked;
use crate::doc::{Building, Light, Room, outside};
use crate::offer::Way;
use crate::put::put;
use crate::stood::{EdgeKey, OpenEdge, Stood, faces, place_of};
use crate::{Error, Result};

/// How far a piece may stand out of its room, in units.
const OUT: f32 = 0.6;
/// Of what fits an edge, this many are tried for whether they run through
/// something, best first.
const TRIED: usize = 24;
/// Pieces at most, so that filling ends.
const MOST: usize = 600;
/// What luck, a wanted doorway and a wanted broken piece count for, beside a
/// fit's own score (`building_kit::fit::Fit::score`).
const LUCK: f32 = 0.35;
const WANTED: f32 = 1.5;
/// What a piece that needs trim costs.
const TRIM: f32 = 0.5;
/// What a piece costs whose other edges would all be open: one that closes
/// two or three edges at once comes before one that opens as many.
const OPENS: f32 = 2.5;
/// Pieces may leave this much more open than they close, in units: a crack.
const SLACK: f32 = 0.3;

/// SplitMix64: the same draws on every machine.
struct Luck(u64);

impl Luck {
    /// From 0 up to 1.
    fn draw(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Filling a building, a piece at a time.
pub struct Filling {
    pub building: Building,
    stood: Stood,
    /// Edges nothing was found for.
    left: BTreeSet<EdgeKey>,
    /// The piece each was put on from.
    from: BTreeMap<u32, u32>,
    luck: Luck,
    is_tidying: bool,
    pub put: usize,
}

/// What one step did.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// It closed an edge.
    Put,
    /// Nothing fits that edge, and it stays open.
    Left,
    /// It took pieces away again that opened more than they closed.
    Took,
    Done,
}

impl Filling {
    /// Begins with what a person put there; what filling put before goes.
    pub fn new(building: &Building, library: &Library, seed: u64) -> Result<Filling> {
        let mut building = building.clone();
        building.seed = seed;
        building.pieces.retain(|p| !p.filled);
        building.forget_twins();
        if building.pieces.is_empty() {
            return Err(Error::NoEdge);
        }
        Ok(Filling {
            stood: Stood::new(&building, library)?,
            building,
            left: BTreeSet::new(),
            from: BTreeMap::new(),
            luck: Luck(seed),
            is_tidying: false,
            put: 0,
        })
    }

    /// How many edges are open.
    pub fn open(&self) -> usize {
        self.stood.open(&self.building).len()
    }

    /// What filling put on from a piece, with the piece itself and, while the
    /// sides match, their mirror images.
    fn on_from(&self, id: u32) -> BTreeSet<u32> {
        let has_twins = self.building.mirror().is_some();
        let (mut out, mut next) = (BTreeSet::new(), vec![id]);
        while let Some(id) = next.pop() {
            if !out.insert(id) {
                continue;
            }
            next.extend(self.from.iter().filter(|(_, from)| **from == id).map(|(own, _)| *own));
            next.extend(self.building.piece(id).ok().and_then(|p| p.twin).filter(|_| has_twins));
        }
        out
    }

    /// Takes away the filled pieces without which the least is open: one with
    /// all that was put on from it, or all of them.
    fn tidy(&mut self, library: &Library) -> bool {
        let filled = self.building.pieces.iter().filter(|p| p.filled).map(|p| p.id);
        let filled: BTreeSet<u32> = filled.collect();
        let mut groups: Vec<BTreeSet<u32>> = filled.iter().map(|id| self.on_from(*id)).collect();
        groups.push(filled);
        let held = self.stood.held();
        // Such a room has no roof, so the tops of its walls stay open.
        let is_under_sky = |of: usize| {
            let room = self.stood.stands[of].room.and_then(|id| self.building.room(id).ok());
            room.is_some_and(|r| r.light == Light::Sky)
        };
        let less_open = |group: &BTreeSet<u32>| -> f32 {
            let goes: Vec<bool> = self.stood.stands.iter().map(|s| group.contains(&s.id)).collect();
            let of = held.iter().map(|h| match (goes[h.of], h.by.is_empty()) {
                (true, true) if h.is_top && is_under_sky(h.of) => 0.0,
                (true, true) => h.length,
                (false, false) if h.by.iter().all(|i| goes[*i]) => -h.length,
                _ => 0.0,
            });
            of.sum()
        };
        let less = groups.into_iter().map(|g| (less_open(&g), g));
        let best = less.filter(|(less, _)| *less > SLACK).max_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, group)) = best else { return false };
        self.is_tidying = true;
        self.building.pieces.retain(|p| !group.contains(&p.id));
        self.building.forget_twins();
        match Stood::new(&self.building, library) {
            Ok(stood) => self.stood = stood,
            Err(_) => return false,
        }
        self.put = self.put.saturating_sub(group.len());
        true
    }

    /// Closes the next edge, or finds that nothing does. With no edge left to
    /// try, takes away what only opened more.
    pub fn step(&mut self, library: &Library) -> Step {
        let open = self.stood.open(&self.building);
        // Once it takes away, it puts nothing more there: it would go round.
        let next = open.iter().filter(|e| !self.is_tidying && !self.left.contains(&e.key));
        // From the ground up, so that walls stand before their roof.
        let next = next.min_by(|a, b| {
            a.middle[2].total_cmp(&b.middle[2]).then(a.key.cmp(&b.key))
        });
        let Some(edge) = next.filter(|_| self.building.pieces.len() < MOST) else {
            return if self.tidy(library) { Step::Took } else { Step::Done };
        };
        for way in self.ways(library, edge) {
            let put = put(&mut self.building, &mut self.stood, library, &way, edge.room, true);
            if let Ok(put) = put {
                self.from.extend(put.into_iter().map(|id| (id, edge.key.piece)));
                self.put += 1;
                return Step::Put;
            }
        }
        self.left.insert(edge.key);
        Step::Left
    }

    /// What closes an edge and stays in its room, best first.
    fn ways(&mut self, library: &Library, edge: &OpenEdge) -> Vec<Way> {
        let Ok(target) = self.stood.target(library, edge.key) else {
            return Vec::new();
        };
        let room = edge.room.and_then(|id| self.building.room(id).ok()).cloned();
        let wants_broken = self.luck.draw() < self.building.broken;
        let wants_door = room.as_ref().is_some_and(|r| self.doorways(library, r.id) < r.ways_in as usize);
        let mut found: Vec<(f32, &Module, Way)> = Vec::new();
        for module in &library.modules {
            let luck = LUCK * self.luck.draw();
            if module.role == Role::Lamp {
                continue;
            }
            let Ok(fits) = fit(&target, module, &library.style, &library.turns, &Ask::default()) else {
                continue;
            };
            let own = if (module.role == Role::Broken) == wants_broken { 0.0 } else { WANTED };
            let door = match module.role {
                Role::Doorway if wants_door => -WANTED,
                Role::Doorway => WANTED,
                _ => 0.0,
            };
            for f in fits.into_iter().take(4) {
                let trim = if f.grade == Grade::NeedsTrim { TRIM } else { 0.0 };
                let way = Way {
                    module: f.module,
                    at: f.at,
                    grade: Some(f.grade),
                    covers: f.covers,
                    score: f.score,
                };
                found.push((f.score + luck + own + door + trim, module, way));
            }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        let height = self.building.floor_height;
        let stays = |module: &Module, way: &Way| {
            room.as_ref().is_none_or(|r| stays_in(module, way, r, height))
        };
        let own = found.into_iter().filter(|(_, module, way)| stays(module, way));
        let clear = own.take(TRIED).filter(|(_, module, way)| !is_blocked(&self.stood, module, &way.at));
        let mut tried: Vec<(f32, Way)> = clear
            .map(|(score, _, way)| {
                let place = place_of(library, &way.module);
                let opens = place.map_or(1.0, |i| self.stood.would_leave(library, i, &way.at));
                (score + OPENS * opens, way)
            })
            .collect();
        tried.sort_by(|a, b| a.0.total_cmp(&b.0));
        tried.into_iter().map(|(_, way)| way).collect()
    }

    fn doorways(&self, library: &Library, room: u32) -> usize {
        let own = self.stood.stands.iter().filter(|s| s.room == Some(room));
        own.filter(|s| library.modules[s.module].role == Role::Doorway).count()
    }
}

/// Takes away what filling put in a room and no longer stays in it. Gives how
/// many went.
pub fn keep_to_room(building: &mut Building, library: &Library, room: u32) -> Result<usize> {
    let (own, height) = (building.room(room)?.clone(), building.floor_height);
    let before = building.pieces.len();
    building.pieces.retain(|p| {
        let way = || Way {
            module: p.module.clone(),
            at: p.at,
            grade: p.grade,
            covers: 0.0,
            score: 0.0,
        };
        let is_in = || library.module(&p.module).is_none_or(|m| stays_in(m, &way(), &own, height));
        !p.filled || p.room != Some(room) || is_in()
    });
    building.forget_twins();
    Ok(before - building.pieces.len())
}

/// Whether a piece stays in the room's box, and out of the gap in its roof.
fn stays_in(module: &Module, way: &Way, room: &Room, height: f32) -> bool {
    let bounds = room.bounds(height);
    let faces = faces(module, &way.at);
    let points = || faces.iter().flatten();
    if points().any(|p| outside(&bounds, *p) > OUT) {
        return false;
    }
    let is_roof = module.role == Role::Roof;
    match room.light {
        Light::Openings => true,
        Light::Sky => !is_roof,
        Light::RoofGap => {
            let [x, y] = room.middle;
            let over = |k: usize, at: f32| {
                let (low, high) = points().fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), p: &Vec3| {
                    (l.min(p[k]), h.max(p[k]))
                });
                low < at && at < high
            };
            !(is_roof && over(0, x) && over(1, y))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{begun, library};

    fn filled(building: &Building, library: &Library, seed: u64) -> Building {
        let mut filling = Filling::new(building, library, seed).unwrap();
        for _ in 0..200 {
            if filling.step(library) == Step::Done {
                return filling.building;
            }
        }
        panic!("filling does not end");
    }

    #[test]
    fn a_floor_gets_the_rest_of_its_room() {
        let library = library();
        let building = begun(&library);
        let before = Stood::new(&building, &library).unwrap().open(&building).len();
        let done = filled(&building, &library, 7);
        assert!(done.pieces.len() > building.pieces.len());
        let after = Stood::new(&done, &library).unwrap().open(&done).len();
        assert!(after < before, "{after} of {before} are still open");
        assert_eq!(done.pieces[0], building.pieces[0]);
        assert!(done.pieces[1..].iter().all(|p| p.filled && p.grade.is_some()));
        assert_eq!(done, filled(&building, &library, 7), "one seed, one building");
    }

    /// How much is open, by length.
    fn open(building: &Building, library: &Library) -> f32 {
        let stood = Stood::new(building, library).unwrap();
        stood.stands.iter().map(|s| s.open_and_closed()[0]).sum()
    }

    #[test]
    fn filling_leaves_no_more_open_than_it_found() {
        let library = library();
        for size in [[9.0, 7.0, 5.0], [9.0, 4.0, 5.0], [5.0, 7.0, 5.0], [9.0, 7.0, 3.0]] {
            for seed in 0..8 {
                let mut building = begun(&library);
                building.rooms[0].size = size;
                let done = filled(&building, &library, seed);
                let (before, after) = (open(&building, &library), open(&done, &library));
                assert!(after <= before + SLACK, "{size:?}, {seed}: {after} of {before}");
            }
        }
    }

    /// Pieces that close one another and nothing of the person's go together,
    /// though each has more closed than open.
    #[test]
    fn a_row_that_only_closes_itself_goes_as_one() {
        let library = library();
        let mut building = begun(&library);
        // Four walls and a roof, as filling puts them, far from the floor
        // they were put on from.
        let whole = filled(&building, &library, 7);
        assert!(whole.pieces.len() > 3, "the room closes");
        let mut filling = Filling::new(&building, &library, 7).unwrap();
        let first = building.pieces[0].id;
        let away = whole.pieces.iter().filter(|p| p.filled).cloned().map(|mut p| {
            p.at.offset[0] += 50.0;
            p
        });
        filling.building.pieces.extend(away.clone());
        filling.stood = Stood::new(&filling.building, &library).unwrap();
        let ids: Vec<u32> = away.map(|p| p.id).collect();
        filling.from = ids.iter().map(|id| (*id, if *id == ids[0] { first } else { ids[0] })).collect();
        filling.is_tidying = true;
        assert_eq!(filling.step(&library), Step::Took);
        assert_eq!(filling.building.pieces, building.pieces, "all of it went at once");
    }

    /// The tops of its walls are no reason to take them away.
    #[test]
    fn walls_stay_round_a_room_under_the_sky() {
        let library = library();
        let mut building = begun(&library);
        building.rooms[0].light = Light::Sky;
        let done = filled(&building, &library, 7);
        assert!(done.pieces.len() >= 5, "{} pieces", done.pieces.len());
    }

    #[test]
    fn another_seed_keeps_what_a_person_put() {
        let library = library();
        let building = begun(&library);
        let done = filled(&building, &library, 1);
        let again = filled(&done, &library, 2);
        assert_eq!(again.pieces[0], building.pieces[0]);
        assert_eq!(again.seed, 2);
    }

    #[test]
    fn nothing_is_put_out_of_the_room() {
        let library = library();
        let mut building = begun(&library);
        building.rooms[0].size[2] = 1.0;
        let done = filled(&building, &library, 1);
        assert_eq!(done.pieces.len(), 1, "every wall is higher than the room");
    }

    #[test]
    fn a_smaller_room_loses_what_filling_put_past_it() {
        let library = library();
        let building = begun(&library);
        let mut done = filled(&building, &library, 7);
        let room = done.rooms[0].id;
        assert_eq!(keep_to_room(&mut done, &library, room), Ok(0));
        done.rooms[0].size[2] = 1.0;
        assert!(keep_to_room(&mut done, &library, room).unwrap() > 0);
        assert_eq!(done.pieces, building.pieces);
    }

    #[test]
    fn an_empty_building_has_nothing_to_fill_from() {
        let library = library();
        assert!(Filling::new(&Building::new("invented"), &library, 1).is_err());
    }
}
