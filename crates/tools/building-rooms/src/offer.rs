//! What fits an open edge, or begins a room.
//!
//! A search goes through the style's pieces a few at a time, the level's own
//! neighbour first, so there is something to show at once. Pieces that are
//! the same but for where they stood are one offer, with every way each goes
//! there: the wheel goes through them.

use std::collections::BTreeMap;

use building_kit::fit::{Ask, Refusal, Target, fit};
use building_kit::geom::{QUARTERS, Transform, add, scale};
use building_kit::{Grade, Library, Module, ModuleId, Role};

use crate::clash::is_blocked;
use crate::doc::Room;
use crate::stood::{EdgeKey, Stood, place_of};
use crate::{Error, Result};

/// Ways of one piece that are looked at, best first, and those one offer
/// has at most.
const LOOKED: usize = 6;
const WAYS: usize = 12;

/// One place a piece fits.
#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    pub module: ModuleId,
    pub at: Transform,
    /// How well it closes the edge; `None` when it begins a room.
    pub grade: Option<Grade>,
    /// How much of the edge it closes, from 0 to 1.
    pub covers: f32,
    /// Lower is better.
    pub score: f32,
}

/// One kind of piece, and the ways it goes there, best first.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    /// Into [`Library::kinds`].
    pub kind: usize,
    pub role: Role,
    pub ways: Vec<Way>,
}

/// What a kind's cards say: its role, and how it differs from most of them.
pub struct Names(Vec<String>);

impl Names {
    pub fn new(library: &Library) -> Names {
        let size = |kind: &building_kit::Kind| library.modules[kind.first].size();
        let mut sizes: BTreeMap<Role, [Vec<f32>; 3]> = BTreeMap::new();
        for kind in &library.kinds {
            let [x, y, z] = size(kind);
            let own = sizes.entry(library.modules[kind.first].role).or_default();
            own[0].push(x.max(y));
            own[1].push(x.min(y));
            own[2].push(z);
        }
        for own in sizes.values_mut().flatten() {
            own.sort_by(f32::total_cmp);
        }
        let mut alike: BTreeMap<String, usize> = BTreeMap::new();
        let name = library.kinds.iter().map(|kind| {
            let role = library.modules[kind.first].role;
            let [x, y, z] = size(kind);
            let word = word([x.max(y), x.min(y), z], &sizes[&role]);
            let what = match role {
                Role::Broken if z > 0.5 * x.max(y) => "Broken wall",
                Role::Broken => "Broken floor",
                _ => role.name(),
            };
            let name = word.map_or(what.to_string(), |word| format!("{what}, {word}"));
            let count = alike.entry(name.clone()).or_default();
            *count += 1;
            if *count > 1 { format!("{name} {count}") } else { name }
        });
        Names(name.collect())
    }

    pub fn of(&self, kind: usize) -> &str {
        self.0.get(kind).map_or("Piece", String::as_str)
    }
}

/// How a piece differs from the middle one of its role: half as much again,
/// or a third less.
fn word([long, deep, high]: [f32; 3], sizes: &[Vec<f32>; 3]) -> Option<&'static str> {
    let off = |own: f32, all: &Vec<f32>| own / all[all.len() / 2].max(0.05);
    let [long, deep, high] = [off(long, &sizes[0]), off(deep, &sizes[1]), off(high, &sizes[2])];
    let words = [
        (high, "tall"),
        (1.0 / high.max(1e-3), "low"),
        (long, "long"),
        (1.0 / long.max(1e-3), "short"),
        (deep, "deep"),
    ];
    let most = words.into_iter().max_by(|a, b| a.0.total_cmp(&b.0))?;
    (most.0 >= 1.5).then_some(most.1)
}

/// A search for what closes one edge.
pub struct Search {
    pub key: EdgeKey,
    target: Target,
    /// Places in the library, in the order they are tried.
    order: Vec<usize>,
    pub tried: usize,
    /// By kind.
    offers: BTreeMap<usize, Offer>,
    /// Pieces that close it and would run through what stands there.
    pub blocked: usize,
    nearest: Option<Refusal>,
}

impl Search {
    pub fn new(stood: &Stood, library: &Library, key: EdgeKey) -> Result<Search> {
        let target = stood.target(library, key)?;
        let own = target.had.as_ref().and_then(|(id, _)| library.module(id));
        let first = |m: &Module| {
            let is_alike = |test: fn(&Module, &Module) -> bool| own.is_some_and(|o| test(m, o));
            if is_alike(|a, b| a.id == b.id) {
                return 0;
            }
            if is_alike(|a, b| a.kind == b.kind) {
                return 1;
            }
            if is_alike(|a, b| a.role == b.role) { 2 } else { 3 }
        };
        let mut order: Vec<usize> = (0..library.modules.len()).collect();
        order.sort_by_key(|i| first(&library.modules[*i]));
        Ok(Search {
            key,
            target,
            order,
            tried: 0,
            offers: BTreeMap::new(),
            blocked: 0,
            nearest: None,
        })
    }

    pub fn of(&self) -> usize {
        self.order.len()
    }

    pub fn is_done(&self) -> bool {
        self.tried >= self.order.len()
    }

    /// Tries the next `count` pieces.
    pub fn step(&mut self, stood: &Stood, library: &Library, count: usize) {
        let to = (self.tried + count).min(self.order.len());
        for at in self.tried..to {
            let module = &library.modules[self.order[at]];
            match fit(&self.target, module, &library.style, &library.turns, &Ask::default()) {
                Ok(found) => {
                    let mut is_offered = false;
                    for own in found.into_iter().take(LOOKED) {
                        if is_blocked(stood, module, &own.at) {
                            continue;
                        }
                        is_offered = true;
                        self.keep(module, own);
                    }
                    self.blocked += usize::from(!is_offered);
                }
                Err(why) => {
                    if self.nearest.as_ref().is_none_or(|had| why.beats(had)) {
                        self.nearest = Some(why);
                    }
                }
            }
        }
        self.tried = to;
    }

    fn keep(&mut self, module: &Module, own: building_kit::Fit) {
        let offer = self.offers.entry(module.kind).or_insert_with(|| Offer {
            kind: module.kind,
            role: module.role,
            ways: Vec::new(),
        });
        // Two pieces of one kind stand alike: the first is enough.
        let is_same = |w: &Way| w.at.is_near(&own.at, 0.02);
        if offer.ways.iter().any(is_same) {
            return;
        }
        offer.ways.push(Way {
            module: own.module,
            at: own.at,
            grade: Some(own.grade),
            covers: own.covers,
            score: own.score,
        });
        offer.ways.sort_by(|a, b| a.score.total_cmp(&b.score));
        offer.ways.truncate(WAYS);
    }

    /// What was found so far, best first: the grade, then the score.
    pub fn offers(&self) -> Vec<Offer> {
        let mut out: Vec<Offer> = self.offers.values().cloned().collect();
        out.sort_by(|a, b| {
            let by = |o: &Offer| (o.ways[0].grade, o.ways[0].score);
            let ((a_grade, a_score), (b_grade, b_score)) = (by(a), by(b));
            a_grade.cmp(&b_grade).then(a_score.total_cmp(&b_score)).then(a.kind.cmp(&b.kind))
        });
        out
    }

    /// Why nothing fits, once all were tried.
    pub fn why_none(&self) -> Option<String> {
        if !self.is_done() || !self.offers.is_empty() {
            return None;
        }
        Some(match (self.blocked, &self.nearest) {
            (0, Some(why)) => format!("No piece of this style closes this edge. The nearest: {why}"),
            (0, None) => "This style has no pieces yet.".into(),
            (n, _) => format!("{n} pieces close this edge, and each would run through what stands there."),
        })
    }
}

/// Every kind of piece, standing in the middle of an empty room on its
/// floor. The largest of each role first.
pub fn begin(library: &Library, room: &Room, height: f32) -> Vec<Offer> {
    let middle = [room.middle[0], room.middle[1], room.floor as f32 * height];
    let is_kept = |m: &&Module| m.light != building_kit::Light::Panel;
    let first = library.kinds.iter().map(|k| &library.modules[k.first]);
    let mut own: Vec<&Module> = first.filter(is_kept).collect();
    let place = |r: Role| match r {
        Role::Floor => 0,
        Role::Wall => 1,
        Role::Doorway => 2,
        _ => 3,
    };
    own.sort_by(|a, b| {
        place(a.role).cmp(&place(b.role)).then(b.area.total_cmp(&a.area)).then(a.kind.cmp(&b.kind))
    });
    own.into_iter()
        .map(|m| Offer {
            kind: m.kind,
            role: m.role,
            ways: QUARTERS.map(|turn| standing(m, middle, turn)).to_vec(),
        })
        .collect()
}

fn standing(m: &Module, on: [f32; 3], turn: [f32; 2]) -> Way {
    let spin = Transform {
        turn,
        ..Transform::default()
    };
    let under = scale(add(m.bounds[0], m.bounds[1]), 0.5);
    let foot = spin.vector([under[0], under[1], m.bounds[0][2]]);
    Way {
        module: m.id.clone(),
        at: Transform {
            offset: [0, 1, 2].map(|k| on[k] - foot[k]),
            ..spin
        },
        grade: None,
        covers: 0.0,
        score: 0.0,
    }
}

/// The piece `way` stands, checked to be one of the library's.
pub(crate) fn module<'a>(library: &'a Library, way: &Way) -> Result<&'a Module> {
    place_of(library, &way.module).map(|i| &library.modules[i])
}

/// The way `by` further on, round and round.
pub fn turned(offer: &Offer, from: usize, by: i32) -> usize {
    let count = offer.ways.len().max(1) as i64;
    (from as i64 + i64::from(by)).rem_euclid(count) as usize
}

/// One offer of a list by its kind.
pub fn of_kind(offers: &[Offer], kind: usize) -> Result<&Offer> {
    offers.iter().find(|o| o.kind == kind).ok_or(Error::NoEdge)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{begun, had, library};

    #[test]
    fn the_levels_own_neighbour_comes_first_and_fits_exactly() {
        let library = library();
        let building = begun(&library);
        let stood = Stood::new(&building, &library).unwrap();
        let key = stood.open(&building)[0].key;
        let (id, at) = had(&stood.target(&library, key).unwrap());
        let mut search = Search::new(&stood, &library, key).unwrap();
        search.step(&stood, &library, 1);
        let offers = search.offers();
        assert_eq!(offers.len(), 1);
        let best = &offers[0].ways[0];
        assert_eq!((&best.module, best.grade), (&id, Some(Grade::Exact)));
        assert!(best.at.is_near(&at, 0.02), "{best:?}");
        search.step(&stood, &library, 1000);
        assert!(search.is_done() && search.why_none().is_none());
        assert!(!search.offers().is_empty());
    }

    #[test]
    fn a_room_begins_with_a_piece_on_its_floor() {
        let library = library();
        let mut building = Building::new("invented");
        building.set_floors(2).unwrap();
        let room = &building.rooms[1];
        let offers = begin(&library, room, building.floor_height);
        assert_eq!(offers.len(), library.kinds.len());
        for offer in &offers {
            assert_eq!(offer.ways.len(), 4);
            for way in &offer.ways {
                let m = library.module(&way.module).unwrap();
                let low = way.at.point(m.bounds[0])[2];
                assert!((low - building.floor_height).abs() < 1e-3, "{low}");
            }
        }
    }

    #[test]
    fn the_wheel_goes_round() {
        let library = library();
        let building = Building::new("invented");
        let offer = &begin(&library, &building.rooms[0], 3.0)[0];
        assert_eq!(turned(offer, 0, -1), 3);
        assert_eq!(turned(offer, 3, 1), 0);
        assert_eq!(turned(offer, 1, 1), 2);
    }

    #[test]
    fn no_two_kinds_have_one_name() {
        let library = library();
        let names = Names::new(&library);
        let mut all: Vec<&str> = (0..library.kinds.len()).map(|k| names.of(k)).collect();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), library.kinds.len());
        assert_eq!(names.of(9999), "Piece");
    }

    use crate::doc::Building;
}
