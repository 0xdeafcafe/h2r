use building_kit::Part;
use mesh_edit::math::{cross, length, sub};

use super::*;
use crate::along::Thing;
use crate::collide::{INVISIBLE, Solid};
use crate::fixtures::{GLASS, GROUND, STONE, Sketch};
use crate::level::placement;
use crate::recipe::Recipes;
use crate::{Proposal, Stand};

/// How far past the line a corner may be: a face that ends on it is not split.
const ON: f32 = 1e-3;

fn thing(kind: ThingKind, at: Vec3) -> Thing {
    Thing {
        kind,
        index: 0,
        tag: r"objects\it".into(),
        at,
        turn: [0.0; 3],
        scale: 1.0,
        fields: Vec::new(),
    }
}

/// Ground with a tree, a building, glass and a crate across the middle, a wall
/// along the middle, and walls nobody sees round it.
fn whole() -> Level {
    let mut s = Sketch::new();
    s.ground([-20.0, -16.0], [20.0, 16.0], 0.0);
    s.cuboid([-7.0, -5.0, -0.5], [9.0, 5.0, 4.0], STONE);
    let pane = [[-3.0, 0.1], [3.7, 0.1]].map(|[x, y]| [[x, y, 1.0], [x, y, 2.0]]);
    let [[a, b], [c, d]] = pane;
    s.quad([a, c, d, b], GLASS);
    // In the plane of a line along y at 1.
    s.quad(
        [
            [1.0, 6.0, 0.0],
            [1.0, 9.0, 0.0],
            [1.0, 9.0, 3.0],
            [1.0, 6.0, 3.0],
        ],
        STONE,
    );
    s.part = Part::Object(3);
    s.cuboid([0.5, -12.0, 0.0], [1.9, -10.0, 1.0], STONE);
    s.part = Part::Object(4);
    s.cuboid([-12.0, -12.0, -0.5], [-10.0, -10.0, 2.0], GROUND);
    let mut level = s.level();

    level.collision.materials = level
        .structure
        .materials
        .iter()
        .map(|m| m.name.clone())
        .collect();
    let faces = level.structure.faces.iter();
    level.collision.solids = faces
        .map(|f| Solid {
            ring: points(f).to_vec(),
            material: Some(f.material),
            flags: 0,
            placement: placement(f),
        })
        .collect();
    // Far from anything that is drawn.
    let unseen = [[-20.0, 15.0], [20.0, 15.0]].map(|[x, y]| [[x, y, 5.0], [x, y, 40.0]]);
    let [[a, b], [c, d]] = unseen;
    level.collision.solids.push(Solid {
        ring: vec![a, c, d, b],
        material: None,
        flags: INVISIBLE,
        placement: None,
    });
    level.things = vec![
        thing(ThingKind::Scenery, [-15.0, 14.0, 30.0]),
        thing(ThingKind::Light, [15.0, 0.0, 9.0]),
        thing(ThingKind::Start, [-8.0, 8.0, 0.2]),
        thing(ThingKind::Weapon, [8.0, 8.0, 0.4]),
        // On the line itself: it is one half's.
        thing(ThingKind::Machine, [1.0, 0.0, 0.0]),
    ];
    level.played = vec![[-8.0, 8.0, 0.2], [8.0, 8.0, 0.4]];
    level
}

const OF: Of<'static> = Of {
    level: "invented",
    title: "Invented",
    bsp: 0,
    style: Style::Human,
    ground: 0.25,
};

/// Along y at 1.
fn slice() -> Slice {
    Slice {
        line: [[1.0, -16.0], [1.0, 16.0]],
        keep: Keep::Left,
        from: None,
        to: None,
        played: false,
        covered: false,
    }
}

fn cut(level: &Level, slice: &Slice) -> Proposal {
    let mut p = Proposal::new(slice.recipe(&OF), Taken::default());
    assert_eq!(p.recipe.problems(), Vec::<String>::new());
    let library = building_kit::Library::of_modules(
        &building_kit::Style::new("invented", "Invented", &["invented"], &[]),
        Vec::new(),
    );
    p.close(level, &Words::default(), &library);
    p
}

fn ring_area(ring: &[Vec3]) -> f32 {
    let fan = (1..ring.len() - 1).map(|k| cross(sub(ring[k], ring[0]), sub(ring[k + 1], ring[0])));
    fan.map(|c| 0.5 * length(c)).sum()
}

fn drawn(p: &Proposal) -> f32 {
    p.taken.area
}

fn solid(p: &Proposal) -> f32 {
    let solids = &p.settled.collided.collision.solids;
    solids.iter().map(|s| ring_area(&s.ring)).sum()
}

/// Lines square to the level, across it, and written either way round.
fn lines() -> [[[f32; 2]; 2]; 4] {
    [
        [[1.0, -16.0], [1.0, 16.0]],
        [[1.0, 16.0], [1.0, -16.0]],
        [[-13.0, -9.0], [17.0, 11.5]],
        [[3.3, -2.0], [-2.1, 0.7]],
    ]
}

#[test]
fn a_straight_cut_leaves_nothing_on_the_wrong_side() {
    let level = whole();
    for line in lines() {
        for keep in [Keep::Left, Keep::Right] {
            let slice = Slice {
                line,
                keep,
                played: true,
                ..slice()
            };
            let p = cut(&level, &slice);
            let [a, b] = line;
            let long = (b[0] - a[0]).hypot(b[1] - a[1]);
            // How far to the left of the line, for someone who goes along it.
            let left = |p: Vec3| {
                let off = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
                off / long
            };
            let is_there = |p: Vec3| match keep {
                Keep::Left => left(p) >= -ON,
                Keep::Right => left(p) <= ON,
            };
            assert!(!p.taken.faces.is_empty());
            let faces = p.taken.faces.iter().flat_map(|f| points(&f.face));
            assert!(faces.into_iter().all(is_there), "{line:?} {keep:?}");
            let solids = p.settled.collided.collision.solids.iter();
            assert!(solids.flat_map(|s| s.ring.clone()).all(is_there));
            let things = p.settled.along.things.iter();
            assert!(things.map(|i| level.things[*i as usize].at).all(is_there));
        }
    }
}

#[test]
fn two_halves_by_one_line_add_up_to_the_whole() {
    let level = whole();
    let all: f32 = level
        .structure
        .faces
        .iter()
        .map(|f| ring_area(&points(f)))
        .sum();
    let stops: f32 = level
        .collision
        .solids
        .iter()
        .map(|s| ring_area(&s.ring))
        .sum();
    for line in lines() {
        let one = Slice {
            line,
            played: true,
            ..slice()
        };
        let halves = [one, one.other()].map(|s| cut(&level, &s));
        let [a, b] = halves.each_ref().map(drawn);
        assert!((a + b - all).abs() < 1e-3 * all, "{line:?}: {a} and {b} of {all}");
        let [a, b] = halves.each_ref().map(solid);
        assert!((a + b - stops).abs() < 1e-3 * stops, "{line:?}: {a} and {b} of {stops}");
        let things = halves.iter().flat_map(|p| p.settled.along.things.clone());
        let mut things: Vec<u32> = things.collect();
        things.sort_unstable();
        assert_eq!(things, [0, 1, 2, 3, 4], "{line:?}");
        // What was split was split at the same places for both.
        let ends = |p: &Proposal| -> BTreeSet<[u32; 3]> {
            let cuts = p.taken.cuts.iter().flat_map(|c| {
                let of = points(&p.taken.faces[c.face as usize].face);
                [of[usize::from(c.corner)], of[(usize::from(c.corner) + 1) % 3]]
            });
            cuts.map(|p| p.map(f32::to_bits)).collect()
        };
        assert!(!ends(&halves[0]).is_empty());
        assert_eq!(ends(&halves[0]), ends(&halves[1]), "{line:?}");
    }
}

#[test]
fn the_ground_and_all_that_stops_things_come_along() {
    let level = whole();
    let p = cut(&level, &slice());
    let is = |material: u16| {
        let faces = p.taken.faces.iter().filter(|f| f.face.material == material);
        faces.count()
    };
    assert!(is(GROUND) > 0 && is(GLASS) > 0 && is(STONE) > 0);
    // The rock is whole and the crate across the line is split.
    let of = |number: u32| -> f32 {
        let faces = p.taken.faces.iter();
        let faces = faces.filter(|f| placement(&f.face) == Some(number));
        faces.map(|f| ring_area(&points(&f.face))).sum()
    };
    assert_eq!(p.taken.placements, [3, 4]);
    assert!((of(4) - 28.0).abs() < 1e-3, "{}", of(4));
    assert!((of(3) - 5.0).abs() < 1e-3, "{}", of(3));
    // All of the ground's own, and the wall nobody sees though nothing that
    // is drawn is near it.
    let solids = &p.settled.collided.collision.solids;
    let names = &p.settled.collided.collision.materials;
    let ground = |s: &&Solid| s.material.is_some_and(|m| names[usize::from(m)].contains("ground"));
    let flat = |s: &&Solid| s.placement.is_none() && s.ring.iter().all(|p| p[2] == 0.0);
    let ground: f32 = solids.iter().filter(ground).filter(flat).map(|s| ring_area(&s.ring)).sum();
    assert!((ground - 21.0 * 32.0).abs() < 1e-2, "{ground}");
    let hidden: Vec<&Solid> = solids.iter().filter(|s| s.flags == INVISIBLE).collect();
    assert_eq!(hidden.len(), 1);
    assert!((ring_area(&hidden[0].ring) - 21.0 * 35.0).abs() < 1e-2);
    assert!(p.settled.collided.apart.is_empty());
}

#[test]
fn what_a_game_is_played_with_is_a_choice() {
    let level = whole();
    let kinds = |s: &Slice| Holds::of(&level, &s.recipe(&OF), &Words::default()).things;
    let without = kinds(&slice());
    assert_eq!(without, [(ThingKind::Scenery, 1), (ThingKind::Machine, 1)]);
    let with = Slice {
        played: true,
        ..slice()
    };
    let with = kinds(&with);
    assert!(with.contains(&(ThingKind::Start, 1)) && with.len() == 3);
}

#[test]
fn heights_end_a_half_and_its_edges_are_open() {
    let level = whole();
    let low = Slice {
        to: Some(1.5),
        ..slice()
    };
    let high = Slice {
        from: Some(1.5),
        to: None,
        ..low
    };
    let [low, high] = [low, high].map(|s| cut(&level, &s));
    assert!(low.taken.bounds[1][2] <= 1.5 + ON && high.taken.bounds[0][2] >= 1.5 - ON);
    let all = drawn(&cut(&level, &slice()));
    assert!((drawn(&low) + drawn(&high) - all).abs() < 1e-3 * all);
    for p in [low, high] {
        assert!(p.settled.closed.closed.is_empty() && p.settled.closed.left.is_empty());
        assert!(p.settled.joints.is_empty() && !p.taken.cuts.is_empty());
    }
}

#[test]
fn a_cut_that_is_to_be_covered_is() {
    let mut s = Sketch::new();
    s.cuboid([-7.0, -5.0, 0.0], [9.0, 5.0, 4.0], STONE);
    let level = s.level();
    let open = cut(&level, &slice());
    let covered = Slice {
        covered: true,
        ..slice()
    };
    let covered = cut(&level, &covered);
    assert_eq!(open.taken, covered.taken);
    assert_eq!(covered.settled.closed.closed.len(), 1);
    let patches = covered.settled.closed.closed.iter().flat_map(|(_, p)| p);
    let faces = patches.flat_map(|p| &p.faces);
    let area: f32 = faces.map(|f| ring_area(&points(&f.face))).sum();
    assert!((area - 40.0).abs() < 0.05, "{area}");
}

#[test]
fn a_half_is_written_and_read_and_the_same_cut_has_the_same_key() {
    let drawn = Slice {
        line: [[1.234_567, -16.0], [2.0, 16.0]],
        from: Some(-3.0),
        to: Some(8.25),
        played: true,
        covered: true,
        ..slice()
    };
    let recipe = drawn.recipe(&Of {
        level: "halo3_lockout",
        ..OF
    });
    assert!(recipe.key.starts_with("half-halo3-lockout-"));
    let mut text = String::from(
        "format = 1\n[[level]]\nname = \"halo3_lockout\"\ntitle = \"Invented\"\nstyle = \"human\"\n",
    );
    recipe.write(&mut text);
    let read = Recipes::parse(&text).unwrap();
    assert_eq!(read.structures, [recipe.clone()], "{text}");
    let json = serde_json::to_string(&recipe).unwrap();
    assert_eq!(serde_json::from_str::<Recipe>(&json).unwrap(), recipe);

    assert_eq!(drawn.recipe(&OF).key, drawn.recipe(&OF).key);
    let others = [
        drawn.other(),
        Slice {
            played: false,
            ..drawn
        },
        Slice {
            to: None,
            ..drawn
        },
        Slice {
            covered: false,
            ..drawn
        },
    ];
    for other in others {
        assert_ne!(other.recipe(&OF).key, drawn.recipe(&OF).key);
    }
    assert_eq!((slice().way(), slice().other().way()), ("west", "east"));
}

#[test]
fn a_line_with_no_length_and_a_second_volume_are_refused() {
    let mut recipe = slice().recipe(&OF);
    recipe.cut.push(recipe.cut[0].clone());
    assert!(recipe.problems()[0].contains("only volume"));
    let point = Slice {
        line: [[1.0, 1.0]; 2],
        ..slice()
    };
    assert!(point.recipe(&OF).problems()[0].contains("two places"));
    let upside_down = Slice {
        from: Some(4.0),
        to: Some(1.0),
        ..slice()
    };
    assert!(upside_down.recipe(&OF).problems()[0].contains("lower height"));
}

#[test]
fn a_half_stands_at_any_place_height_and_turn_as_it_was_cut() {
    let level = whole();
    let p = cut(&level, &slice());
    let packed = Packed::new(&level, &p, "Invented", &|_| None);
    let bytes = packed.encode();
    let read = Packed::decode(&bytes).unwrap();
    assert_eq!(read, packed);
    // Back where it was it is the level again, and anywhere else as large.
    let [low, high] = p.taken.bounds;
    let there = Stand {
        at: [0.5 * (low[0] + high[0]), 0.5 * (low[1] + high[1]), OF.ground],
        turn: 0.0,
    };
    for (was, is) in p.taken.faces.iter().zip(&packed.faces) {
        for (a, b) in points(&was.face).into_iter().zip(points(is)) {
            assert!(length(sub(a, there.point(b))) < 1e-4);
        }
    }
    let far = Stand {
        at: [120.0, -44.0, 31.5],
        turn: 37.0,
    };
    let moved = |f: &building_kit::Face| ring_area(&points(f).map(|p| far.point(p)));
    let moved: f32 = packed.faces.iter().map(moved).sum();
    assert!((moved - drawn(&p)).abs() < 1e-2 * moved);
    let holds = Holds::packed(&packed);
    let before = Holds::of(&level, &p.recipe, &Words::default());
    assert!((0..3).all(|k| (holds.size[k] - before.size[k]).abs() < 1e-3));
    assert_eq!(holds, Holds { size: holds.size, ..before });
    assert_eq!(holds.unseen_solids, 1);
}

#[test]
fn a_level_is_seen_from_above() {
    let level = whole();
    let seen = top(&level, &Words::default(), None);
    assert_eq!(seen.bounds, [[-20.0, -16.0, -0.5], [20.0, 16.0, 4.0]]);
    // The ground, the roof and the tops of the two objects.
    assert_eq!(seen.faces.len(), 8);
    assert_eq!(seen.faces[0].matter, Matter::Ground);
    assert_eq!(seen.faces[7].at[0][2], 4.0);
    let heights = seen.heights(40);
    assert_eq!((heights.across, heights.deep, heights.cell), (40, 32, 1.0));
    let at = |x: f32, y: f32| heights.at[(y + 16.0) as usize * 40 + (x + 20.0) as usize];
    assert_eq!((at(0.5, 0.5), at(-15.5, 0.5)), (Some(4.0), Some(0.0)));
    // Under the roof.
    let under = top(&level, &Words::default(), Some(3.0));
    assert_eq!(under.faces.len(), 6);
    assert_eq!(floor(&level), 0.4);
    assert_eq!(Slice::middle(seen.bounds).line, [[0.0, -16.0], [0.0, 16.0]]);
}

/// Its recipe has none of a half's words, objects come whole or not at all,
/// the ground stays, and what a game is played with changes nothing. The
/// example `same_cuts` of `level-read` holds every structure of a real pack
/// against its file, byte for byte.
#[test]
fn an_old_recipe_cuts_to_the_same_bytes() {
    let recipe = crate::fixtures::recipe(vec![Volume::Prism {
        prism: vec![[-14.0, -13.0], [1.0, -13.0], [1.0, 6.0], [-14.0, 6.0]],
        from: -1.0,
        to: 9.0,
    }]);
    let json = serde_json::to_string(&recipe).unwrap();
    let words = ["line", "keep\"", "played", "from\":null"];
    assert!(words.iter().all(|w| !json.contains(w)), "{json}");
    let packed = |level: &Level| {
        let library = building_kit::Library::of_modules(
            &building_kit::Style::new("invented", "Invented", &["invented"], &[]),
            Vec::new(),
        );
        let mut p = Proposal::new(recipe.clone(), Taken::default());
        p.close(level, &Words::default(), &library);
        (Packed::new(level, &p, "Invented", &|_| None).encode(), p)
    };
    let level = whole();
    let (bytes, p) = packed(&level);
    assert!(p.taken.placements.is_empty() && p.taken.straddling == [3]);
    let is_ground = |f: &crate::TakenFace| f.face.material == GROUND;
    assert!(p.taken.ground > 0 && !p.taken.faces.iter().any(is_ground));
    let mut without = level.clone();
    without.things.retain(|t| !t.kind.is_played());
    assert_eq!(packed(&without).0, bytes);
}
