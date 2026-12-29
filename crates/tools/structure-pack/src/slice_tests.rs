use std::collections::BTreeSet;

use super::*;
use crate::ThingKind;
use crate::fixtures::{everything, packed_whole, ring_area};
use crate::placed::{Add, Change, Placements};
use crate::{Index, Placed};

/// How far past the plane a corner may be: a face that ends on it is not
/// split.
const ON: f32 = 2e-3;

/// Upright ones square to the level and across it, one level, and one that
/// leans every way. In a map.
fn planes() -> [Plane; 5] {
    let plane = |at, normal| Plane { at, normal };
    [
        plane([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
        plane([1.0, 0.0, 0.0], [-3.0, 0.0, 0.0]),
        plane([2.0, 1.0, 0.0], [-20.5, 30.0, 0.0]),
        plane([0.0, 0.0, 1.5], [0.0, 0.0, 1.0]),
        plane([0.3, -0.7, 1.1], [0.4, -0.5, 0.6]),
    ]
}

fn shape(packed: &Packed) -> Vec<[Vec3; 3]> {
    packed.faces.iter().map(points).collect()
}

/// `whole` in a map, at `stand`.
fn placed(whole: &Packed, stand: Stand) -> Placements {
    let change = Change {
        add: vec![Add {
            key: whole.summary.recipe.key.clone(),
            at: stand.at,
            turn: stand.turn,
            played: true.into(),
        }],
        wholes: vec![whole.summary.recipe.clone()],
        ..Change::default()
    };
    let mut all = Placements::default();
    assert_eq!(all.change(&Index::default(), &change), Ok(vec![1]));
    all
}

/// Where the level has it: it stands on the height people walk at.
const THERE: Stand = Stand {
    at: [0.0, 0.0, 0.4],
    turn: 0.0,
};

fn drawn(p: &Packed) -> f32 {
    p.faces.iter().map(|f| ring_area(&points(f))).sum()
}

fn solid(p: &Packed) -> f32 {
    let solids = p.collision.solids.iter();
    solids.map(|s| ring_area(&s.ring)).sum()
}

fn things(p: &Placed, packed: &Packed) -> Vec<(ThingKind, [i32; 3])> {
    let stand = p.stand();
    let at = |at: Vec3| stand.point(at).map(|x| (x * 100.0).round() as i32);
    packed.things.iter().map(|t| (t.kind, at(t.at))).collect()
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3 * b.max(1.0)
}

#[test]
fn a_cut_leaves_nothing_on_the_wrong_side() {
    let whole = packed_whole(&everything());
    for plane in planes() {
        let mut all = placed(&whole, THERE);
        let new = all.slice(1, &plane, &shape(&whole)).unwrap().unwrap();
        let long = length(plane.normal);
        for (id, way) in [(1, 1.0), (new, -1.0)] {
            let p = all.get(id).unwrap();
            let (part, stand) = (p.of(&whole), p.stand());
            let is_there = |at: Vec3| {
                way * dot(sub(stand.point(at), plane.at), plane.normal) / long >= -ON
            };
            assert!(!part.faces.is_empty() && !part.collision.solids.is_empty());
            assert!(part.faces.iter().flat_map(points).all(is_there), "{plane:?}");
            let solids = part.collision.solids.iter();
            assert!(solids.flat_map(|s| s.ring.clone()).all(is_there), "{plane:?}");
            assert!(part.things.iter().all(|t| is_there(t.at)), "{plane:?}");
        }
    }
}

#[test]
fn the_two_parts_of_a_cut_add_up_to_the_whole() {
    let whole = packed_whole(&everything());
    for plane in planes() {
        let mut all = placed(&whole, THERE);
        let had = things(all.get(1).unwrap(), &whole);
        let new = all.slice(1, &plane, &shape(&whole)).unwrap().unwrap();
        assert_eq!((all.placed.len(), all.recipes.len()), (2, 1));
        let parts = [1, new].map(|id| all.get(id).unwrap());
        let [a, b] = parts.map(|p| p.of(&whole));
        assert!(near(drawn(&a) + drawn(&b), drawn(&whole)), "{plane:?}");
        assert!(near(solid(&a) + solid(&b), solid(&whole)), "{plane:?}");
        let mut both = things(parts[0], &a);
        both.extend(things(parts[1], &b));
        let sorted = |mut all: Vec<_>| {
            all.sort_unstable();
            all
        };
        assert_eq!(sorted(both), sorted(had), "{plane:?}");
        // What was split was split at the same places for both.
        let [_, _, _, far] = parts[0].cuts[0].plane;
        let normal: Vec3 = std::array::from_fn(|k| parts[0].cuts[0].plane[k]);
        let ends = |p: &Placed, packed: &Packed| -> BTreeSet<[i32; 3]> {
            let own = packed.faces.iter().flat_map(points).map(|q| add(q, p.middle));
            own.filter(|q| (dot(normal, *q) - far).abs() < 1e-4)
                .map(|q| q.map(|x| (x * 1000.0).round() as i32))
                .collect()
        };
        let (a, b) = (ends(parts[0], &a), ends(parts[1], &b));
        assert!(!a.is_empty());
        // One of them has what lies in the plane besides.
        assert!(b.is_subset(&a), "{plane:?}");
    }
}

#[test]
fn the_sides_of_a_cut_are_counted_before_it_is_made() {
    let whole = packed_whole(&everything());
    let all = placed(&whole, THERE);
    let faces = shape(&whole);
    for plane in planes() {
        let [front, behind] = plane.sides(&THERE, &faces);
        let is_there = |f: &&[Vec3; 3], way: f32| {
            let off = f.map(|p| way * dot(sub(THERE.point(p), plane.at), plane.normal));
            off.iter().any(|d| *d > 1e-3)
        };
        let count = |way: f32| faces.iter().filter(|f| is_there(f, way)).count();
        // One that lies in the plane is in front.
        assert!(front >= count(1.0) && front <= count(1.0) + 2, "{plane:?}");
        assert_eq!(behind, count(-1.0), "{plane:?}");
        assert!(front + behind >= faces.len());
    }
    let aside = Plane { at: [90.0, 0.0, 0.0], normal: [1.0, 0.0, 0.0] };
    assert_eq!(aside.sides(&all.get(1).unwrap().stand(), &faces), [0, faces.len()]);
}

#[test]
fn a_wall_in_the_plane_is_in_one_part_only() {
    let whole = packed_whole(&everything());
    let mut all = placed(&whole, THERE);
    let new = all.slice(1, &planes()[0], &shape(&whole)).unwrap().unwrap();
    let flat = |id: u32| {
        let p = all.get(id).unwrap();
        let faces = p.of(&whole).faces;
        let is_in = |f: &&Face| points(f).iter().all(|q| p.stand().point(*q)[0] == 1.0);
        faces.iter().filter(is_in).count()
    };
    assert_eq!((flat(1), flat(new)), (2, 0));
    let machines = |id: u32| {
        let things = all.get(id).unwrap().of(&whole).things;
        things.iter().filter(|t| t.kind == ThingKind::Machine).count()
    };
    assert_eq!((machines(1), machines(new)), (1, 0));
}

#[test]
fn a_part_is_cut_again_and_its_own_middle_moves_nothing() {
    let whole = packed_whole(&everything());
    let stand = Stand {
        at: [12.0, -7.5, 3.0],
        turn: 30.0,
    };
    let mut all = placed(&whole, stand);
    let level_with = Plane {
        at: [12.0, -7.5, 4.0],
        normal: [0.0, 0.0, 1.0],
    };
    let leaning = Plane {
        at: [13.0, -7.0, 3.0],
        normal: [1.0, 0.2, 0.3],
    };
    let shape = shape(&whole);
    let low = all.slice(1, &level_with, &shape).unwrap().unwrap();
    let last = all.slice(low, &leaning, &shape).unwrap().unwrap();
    assert_eq!(all.get(last).unwrap().cuts.len(), 2);
    let parts = [1, low, last].map(|id| all.get(id).unwrap());
    let sum: f32 = parts.iter().map(|p| drawn(&p.of(&whole))).sum();
    assert!(near(sum, drawn(&whole)));
    for p in parts {
        // All of it would stand where it did.
        let at = p.whole_stand();
        assert!(length(sub(at.at, stand.at)) < 1e-4 && at.turn == stand.turn);
        // It is held in its own middle.
        let part = p.of(&whole);
        let middle = middle_of(part.faces.iter().map(points), 0.0).unwrap();
        assert!(length(middle) < 0.2, "{middle:?}");
        // What is shown is what is built.
        let shown = p.faces(shape.clone());
        assert!(near(shown.iter().map(|f| ring_area(f)).sum(), drawn(&part)));
    }
}

#[test]
fn a_plane_that_misses_changes_nothing() {
    let whole = packed_whole(&everything());
    let mut all = placed(&whole, THERE);
    let before = all.clone();
    let aside = Plane {
        at: [50.0, 0.0, 0.0],
        normal: [1.0, 0.0, 0.0],
    };
    assert_eq!(all.slice(1, &aside, &shape(&whole)), Ok(None));
    let none = Plane {
        normal: [0.0; 3],
        ..aside
    };
    assert!(all.slice(1, &none, &shape(&whole)).is_err());
    assert!(all.slice(9, &aside, &shape(&whole)).is_err());
    assert_eq!(all, before);
}

#[test]
fn cuts_are_kept_with_the_map_and_no_geometry_is() {
    let whole = packed_whole(&everything());
    let mut all = placed(&whole, THERE);
    let shape = shape(&whole);
    all.slice(1, &planes()[4], &shape).unwrap().unwrap();
    let text = all.to_toml();
    assert_eq!(Placements::parse(&text), Ok(all.clone()), "{text}");
    assert!(text.contains("[[placed.cut]]") && text.len() < 2000);

    let mut other = all.clone();
    assert!(all.stands_as(&other));
    other.get_mut(2).unwrap().cuts[0].keep = Keep::Front;
    assert!(!all.stands_as(&other));
    assert_ne!(all.get(2).unwrap().shape(), other.get(2).unwrap().shape());
    let copy = other.add_as(&all, 2, THERE).unwrap();
    assert!(other.get(copy).unwrap().is_as(all.get(2).unwrap()));

    let wrong = text.replacen("plane = [", "plane = [9.0, 9.0, 9.0, 9.0] # [", 1);
    let why = Placements::parse(&wrong).unwrap_err();
    assert!(why.contains("a cut is a normal"), "{why}");
}

#[test]
fn what_is_whole_is_as_the_pack_has_it() {
    let whole = packed_whole(&everything());
    let mut all = placed(&whole, THERE);
    assert_eq!(all.get(1).unwrap().of(&whole), whole);
    let text = all.to_toml();
    assert!(!text.contains("cut]]") && !text.contains("middle"));

    // Only what a game is played with is a choice.
    all.get_mut(1).unwrap().played = false.into();
    assert!(!all.to_toml().contains("played"));
    let without = all.get(1).unwrap().of(&whole);
    assert_eq!((&without.faces, &without.collision), (&whole.faces, &whole.collision));
    let kinds: Vec<ThingKind> = without.things.iter().map(|t| t.kind).collect();
    assert_eq!(kinds, [ThingKind::Scenery, ThingKind::Light, ThingKind::Machine]);
}
