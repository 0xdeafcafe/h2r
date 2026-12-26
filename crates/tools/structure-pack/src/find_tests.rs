use building_kit::Part;
use pathfind::interior::Portal;

use super::*;
use crate::fixtures::{GLASS, STONE, Sketch};

fn row() -> LevelRow {
    LevelRow {
        name: "in_vented".into(),
        title: "Invented".into(),
        style: Style::Forerunner,
        ground: Vec::new(),
        built: Vec::new(),
        rock: Vec::new(),
    }
}

fn looked(sketch: Sketch) -> Found {
    find(&sketch.level(), &row(), &Settings::default())
}

/// The volume's outline and heights.
fn prism(p: &Proposal) -> (&[[f32; 2]], f32, f32) {
    match p.recipe.cut.as_slice() {
        [Volume::Prism { prism, from, to }] => (prism.as_slice(), *from, *to),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_building_on_open_ground_is_found_and_the_ground_is_not() {
    let mut s = Sketch::new();
    s.ground([-40.0, -40.0], [40.0, 40.0], 1.0);
    s.cuboid([10.0, 4.0, 0.0], [18.0, 10.0, 5.0], STONE);
    let found = looked(s);
    assert_eq!(found.proposals.len(), 1);
    let p = &found.proposals[0];
    assert_eq!(
        (p.recipe.kind, p.recipe.style),
        (Kind::Building, Style::Human)
    );
    // The ground met it at 1, though it goes down to 0.
    assert_eq!(p.recipe.ground, 1.0);
    assert_eq!((p.taken.faces.len(), p.taken.split), (12, 0));
    let (outline, from, to) = prism(p);
    assert!(outline.len() >= 4 && from < 0.0 && to > 5.0);
    // Three ways are as near the middle of the level as each other or
    // further; it faces square to a wall.
    assert_eq!(p.recipe.front.rem_euclid(90.0), 0.0);
    assert_eq!(found.materials[0].1, Matter::Ground);
}

#[test]
fn two_towers_and_the_bridge_between_them() {
    let mut s = Sketch::new();
    s.ground([-40.0, -40.0], [60.0, 40.0], 0.0);
    s.cuboid([0.0, 0.0, 0.0], [6.0, 6.0, 12.0], STONE);
    s.cuboid([20.0, 0.0, 0.0], [27.0, 6.0, 9.5], STONE);
    // A deck one and a half wide, three up.
    s.cuboid([6.0, 2.0, 3.0], [20.0, 3.5, 3.2], STONE);
    let found = looked(s);
    let kinds: Vec<Kind> = found.proposals.iter().map(|p| p.recipe.kind).collect();
    // The whole, and its parts.
    assert_eq!(
        kinds.iter().filter(|k| **k == Kind::Bridge).count(),
        1,
        "{kinds:?}"
    );
    assert_eq!(
        kinds.iter().filter(|k| **k == Kind::Tower).count(),
        1,
        "{kinds:?}"
    );
    assert_eq!(found.proposals.len(), 4, "{kinds:?}");
    let whole = Some(found.proposals[0].id);
    assert_eq!(found.proposals[0].of, None);
    assert!(found.proposals[1..].iter().all(|p| p.of == whole));
    let width = |p: &Proposal| p.taken.size()[0];
    assert!((width(&found.proposals[0]) - 27.0).abs() < 1e-3);
    let bridge = found
        .proposals
        .iter()
        .find(|p| p.recipe.kind == Kind::Bridge)
        .unwrap();
    assert!(
        width(bridge) > 9.0 && width(bridge) < 15.0,
        "{}",
        width(bridge)
    );
}

#[test]
fn the_same_building_twice_is_one_proposal() {
    let mut s = Sketch::new();
    s.ground([-40.0, -40.0], [40.0, 40.0], 0.0);
    s.cuboid([-30.0, 0.0, 0.0], [-22.0, 5.0, 4.0], STONE);
    // Turned a quarter.
    s.cuboid([22.0, 0.0, 0.0], [27.0, 8.0, 4.0], STONE);
    let found = looked(s);
    assert_eq!(found.proposals.len(), 1);
    assert_eq!(found.proposals[0].twins.len(), 1);
}

#[test]
fn paving_is_not_a_structure_and_a_kerb_is_too_small() {
    let mut s = Sketch::new();
    s.quad(
        [
            [0.0, 0.0, 0.0],
            [30.0, 0.0, 0.0],
            [30.0, 30.0, 0.0],
            [0.0, 30.0, 0.0],
        ],
        STONE,
    );
    s.cuboid([10.0, 10.0, 0.0], [11.0, 11.0, 1.5], STONE);
    let found = looked(s);
    assert_eq!((found.proposals.len(), found.small), (0, 1));
}

#[test]
fn placed_objects_near_each_other_are_one_mass() {
    let mut s = Sketch::new();
    s.ground([-40.0, -40.0], [40.0, 40.0], 0.0);
    for (number, x) in [(4, 0.0), (7, 3.2), (9, 20.0)] {
        s.part = Part::Object(number);
        s.cuboid([x, 0.0, 0.0], [x + 3.0, 4.0, 3.0], STONE);
    }
    let found = looked(s);
    let placements: Vec<Vec<u32>> = found
        .proposals
        .iter()
        .filter_map(|p| p.recipe.placements.clone())
        .collect();
    assert_eq!(placements, [vec![4, 7], vec![9]]);
    assert_eq!(found.proposals[0].taken.placements, [4, 7]);
}

/// A closed room seen from inside, with a doorway's portal in its +x wall.
fn room(s: &mut Sketch, low: Vec3, high: Vec3, number: u32) -> Portal {
    let [x, y, z] = low;
    let [u, v, w] = high;
    s.part = Part::Room(number);
    s.quad([[x, y, z], [u, y, z], [u, v, z], [x, v, z]], STONE);
    s.quad([[x, v, w], [u, v, w], [u, y, w], [x, y, w]], STONE);
    s.quad([[x, y, w], [u, y, w], [u, y, z], [x, y, z]], STONE);
    s.quad([[u, v, w], [x, v, w], [x, v, z], [u, v, z]], STONE);
    s.quad([[x, v, w], [x, y, w], [x, y, z], [x, v, z]], STONE);
    s.cluster([x, u, y, v, z, w], false);
    let (a, b) = (0.5 * (y + v) - 0.7, 0.5 * (y + v) + 0.7);
    Portal {
        clusters: [number as i16, -1],
        points: vec![[u, a, z], [u, b, z], [u, b, z + 1.2], [u, a, z + 1.2]],
    }
}

#[test]
fn proposals_are_numbered_and_the_small_ones_go_first() {
    let mut s = Sketch::new();
    s.ground([-60.0, -60.0], [60.0, 60.0], 0.0);
    for i in 0..4 {
        let (x, tall) = (-50.0 + 25.0 * i as f32, 3.0 + 1.5 * i as f32);
        s.cuboid([x, 0.0, 0.0], [x + 6.0, 6.0, tall], STONE);
    }
    let mut proposals = looked(s).proposals;
    assert_eq!(proposals.len(), 4);
    let left = choose(&mut proposals, 2);
    let tall: Vec<f32> = left.iter().map(|p| p.taken.size()[2]).collect();
    assert_eq!(
        tall,
        [4.5, 3.0],
        "what is left out is told, the largest first"
    );
    number(&mut proposals, &row());
    let kept: Vec<(&str, &str, f32)> = proposals
        .iter()
        .map(|p| {
            (
                p.recipe.key.as_str(),
                p.recipe.name.as_str(),
                p.taken.size()[2],
            )
        })
        .collect();
    let want = [
        ("in-vented-1", "Invented building 1", 6.0),
        ("in-vented-2", "Invented building 2", 7.5),
    ];
    assert_eq!(kept, want);
    // They are a file's rows, once there is a file round them.
    let file = crate::Recipes {
        format: crate::recipe::FORMAT,
        levels: vec![row()],
        structures: proposals.into_iter().map(|p| p.recipe).collect(),
    };
    assert_eq!(crate::Recipes::parse(&file.to_toml()), Ok(file));
}

#[test]
fn a_roofed_room_in_something_wide_is_a_part_of_it_with_its_objects() {
    let mut s = Sketch::new();
    let door = room(&mut s, [0.0, 0.0, 0.0], [10.0, 8.0, 3.0], 0);
    s.part = Part::Object(2);
    s.cuboid([4.0, 4.0, 0.0], [5.0, 5.0, 1.0], STONE);
    s.part = Part::Room(1);
    s.cuboid([10.0, 0.0, 0.0], [16.0, 8.0, 3.0], STONE);
    let mut level = s.level();
    level.portals.push(door);
    let settings = Settings {
        wide: 5.0,
        ..Settings::default()
    };
    let found = find(&level, &row(), &settings);
    let [whole, room] = found.proposals.as_slice() else {
        panic!("{:?}", found.proposals.len())
    };
    // It is one-sided from outside, but it is rooms.
    assert_eq!((whole.of, whole.backdrop), (None, None));
    let r = &room.recipe;
    assert_eq!(room.of, Some(whole.id));
    assert_eq!((r.kind, r.ground, r.front), (Kind::Room, 0.0, 0.0));
    assert_eq!(r.cut, [Volume::Rooms { rooms: vec![0] }]);
    assert_eq!(r.placements, Some(vec![2]));

    // In something no wider than a room may be, it is not told apart.
    let found = find(&level, &row(), &Settings::default());
    assert!(found.proposals.iter().all(|p| p.recipe.kind != Kind::Room));
}

/// How many parts something has, with those just like another.
fn parts(found: &Found, of: u32) -> usize {
    let parts = found.proposals.iter().filter(|p| p.of == Some(of));
    parts.map(|p| 1 + p.twins.len()).sum()
}

#[test]
fn a_drop_between_walkways_is_not_filled() {
    // Four platforms in the air at the corners of a square, and a walkway
    // along each side of it.
    let mut s = Sketch::new();
    for [x, y] in [[0.0, 0.0], [12.0, 0.0], [0.0, 12.0], [12.0, 12.0]] {
        s.cuboid([x, y, 10.0], [x + 5.0, y + 5.0, 13.0], STONE);
    }
    for y in [1.75, 13.75] {
        s.cuboid([5.0, y, 12.0], [12.0, y + 1.5, 12.2], STONE);
        s.cuboid([y, 5.0, 12.0], [y + 1.5, 12.0, 12.2], STONE);
    }
    let found = looked(s);
    let whole = &found.proposals[0];
    assert!((whole.taken.size()[0] - 17.0).abs() < 1e-3);
    assert_eq!(parts(&found, whole.id), 8);
    let bridges = found
        .proposals
        .iter()
        .filter(|p| p.recipe.kind == Kind::Bridge);
    assert_eq!(bridges.map(|p| 1 + p.twins.len()).sum::<usize>(), 4);
}

#[test]
fn something_wide_is_proposed_whole_and_in_its_parts() {
    let mut s = Sketch::new();
    s.ground([-60.0, -40.0], [90.0, 40.0], 0.0);
    s.cuboid([0.0, 0.0, 0.0], [30.0, 12.0, 6.0], STONE);
    s.cuboid([42.0, 0.0, 0.0], [76.0, 12.0, 8.0], STONE);
    // A wall between them that is narrow and passes over nothing.
    s.cuboid([30.0, 5.0, 0.0], [42.0, 6.5, 4.0], STONE);
    let found = looked(s);
    let kinds: Vec<Kind> = found.proposals.iter().map(|p| p.recipe.kind).collect();
    assert!((found.proposals[0].taken.size()[0] - 76.0).abs() < 1e-3);
    assert_eq!(parts(&found, found.proposals[0].id), 3, "{kinds:?}");
    assert!(kinds.contains(&Kind::Wall), "{kinds:?}");
    assert!(!kinds.contains(&Kind::Bridge), "{kinds:?}");
}

#[test]
fn neighbours_made_of_the_same_things_are_proposed_together() {
    let mut s = Sketch::new();
    s.ground([-60.0, -40.0], [90.0, 40.0], 0.0);
    s.cuboid([0.0, 0.0, 0.0], [10.0, 10.0, 6.0], STONE);
    s.cuboid([20.0, 0.0, 0.0], [30.0, 10.0, 9.0], STONE);
    s.cuboid([10.0, 4.0, 0.0], [20.0, 5.5, 4.0], STONE);
    // Joined on to them, of other stuff.
    s.cuboid([30.0, 4.0, 0.0], [40.0, 5.5, 4.0], GLASS);
    s.cuboid([40.0, 0.0, 0.0], [52.0, 12.0, 12.0], GLASS);
    let found = looked(s);
    let whole = found.proposals[0].id;
    let lot = found
        .proposals
        .iter()
        .find(|p| p.of == Some(whole) && parts(&found, p.id) == 3)
        .expect("the three of stone are together");
    let wide = lot.taken.size()[0];
    assert!((wide - 30.0).abs() < 1.5, "{wide}");
}

#[test]
fn a_shell_nobody_goes_in_is_backdrop_and_comes_last() {
    let mut s = Sketch::new();
    s.ground([-60.0, -60.0], [60.0, 60.0], 0.0);
    // A wall of one side, in lengths.
    for i in 0..10 {
        let x = -20.0 + 3.0 * i as f32;
        let at = |x: f32, z: f32| [x, 30.0, z];
        s.quad(
            [at(x, 0.0), at(x + 3.0, 0.0), at(x + 3.0, 9.0), at(x, 9.0)],
            STONE,
        );
    }
    s.cuboid([0.0, 0.0, 0.0], [8.0, 6.0, 5.0], STONE);
    let mut level = s.level();
    level.played = vec![[4.0, 3.0, 5.0], [-5.0, -5.0, 0.0]];
    let mut proposals = find(&level, &row(), &Settings::default()).proposals;
    assert_eq!(proposals.len(), 2);
    assert!(choose(&mut proposals, 5).is_empty());
    number(&mut proposals, &row());
    let keys: Vec<&str> = proposals.iter().map(|p| p.recipe.key.as_str()).collect();
    assert_eq!(keys, ["in-vented-1", "in-vented-backdrop-1"]);
    assert!(matches!(proposals[1].backdrop, Some(Backdrop::Shell(_))));
    assert_eq!(proposals[1].recipe.name, "Invented backdrop 1");

    // A place players start at, against it.
    level.played.push([0.0, 30.0, 1.0]);
    let found = find(&level, &row(), &Settings::default());
    assert!(found.proposals.iter().all(|p| p.backdrop.is_none()));

    // And with everywhere they go far from the building, that is one too.
    level.played = vec![[0.0, 30.0, 1.0]; FEW_PLACES];
    let near = Settings {
        far: 20.0,
        ..Settings::default()
    };
    let found = find(&level, &row(), &near);
    let far = found.proposals.iter().filter_map(|p| p.backdrop);
    assert_eq!(far.collect::<Vec<_>>(), [Backdrop::Far(24.0)]);
}

#[test]
fn a_part_is_numbered_under_its_whole() {
    let mut s = Sketch::new();
    s.ground([-40.0, -40.0], [60.0, 40.0], 0.0);
    s.cuboid([0.0, 0.0, 0.0], [6.0, 6.0, 12.0], STONE);
    s.cuboid([20.0, 0.0, 0.0], [27.0, 6.0, 9.5], STONE);
    s.cuboid([6.0, 2.0, 3.0], [20.0, 3.5, 3.2], STONE);
    s.cuboid([-30.0, 0.0, 0.0], [-20.0, 9.0, 5.0], STONE);
    let mut proposals = looked(s).proposals;
    // A thing kept has its parts, as many as there may be things.
    assert_eq!(choose(&mut proposals, 3).len(), 0);
    number(&mut proposals, &row());
    let whole = proposals
        .iter()
        .find(|p| p.of.is_none() && p.taken.size()[0] > 20.0);
    assert_eq!(whole.unwrap().recipe.note, "It has 3 parts.");
    let key = whole.unwrap().recipe.key.clone();
    let parts: Vec<(String, Option<String>)> = proposals
        .iter()
        .filter(|p| p.of.is_some())
        .map(|p| (p.recipe.key.clone(), p.recipe.part_of.clone()))
        .collect();
    let want: Vec<(String, Option<String>)> = (1..=3)
        .map(|i| (format!("{key}-{i}"), Some(key.clone())))
        .collect();
    assert_eq!(parts, want);
    let file = crate::Recipes {
        format: crate::recipe::FORMAT,
        levels: vec![row()],
        structures: proposals.into_iter().map(|p| p.recipe).collect(),
    };
    assert_eq!(crate::Recipes::parse(&file.to_toml()), Ok(file));
}

#[test]
fn a_rock_that_stands_is_a_structure_of_its_own() {
    let mut s = Sketch::new();
    s.ground([-40.0, -40.0], [60.0, 40.0], 0.0);
    s.cuboid([0.0, 0.0, 0.0], [8.0, 6.0, 5.0], STONE);
    // Against the building, and taller.
    s.cuboid([8.0, 0.0, 0.0], [16.0, 5.0, 9.0], GLASS);
    let row = LevelRow {
        rock: vec!["window_glass".into()],
        ..row()
    };
    let found = find(&s.level(), &row, &Settings::default());
    let made: Vec<(bool, Vec<u16>)> = found
        .proposals
        .iter()
        .map(|p| {
            let of: BTreeSet<u16> = p.taken.faces.iter().map(|f| f.face.material).collect();
            (p.recipe.kind == Kind::Rock, of.into_iter().collect())
        })
        .collect();
    assert_eq!(made, [(false, vec![STONE]), (true, vec![GLASS])]);
}

#[test]
fn a_sheet_that_hangs_on_a_building_is_backdrop() {
    let mut s = Sketch::new();
    s.ground([-40.0, -40.0], [40.0, 40.0], 0.0);
    s.cuboid([0.0, 0.0, 0.0], [8.0, 6.0, 5.0], STONE);
    // Up from the top of one wall, seen from the other side.
    s.quad(
        [
            [0.0, 6.0, 5.0],
            [8.0, 6.0, 5.0],
            [8.0, 6.0, 30.0],
            [0.0, 6.0, 30.0],
        ],
        STONE,
    );
    let mut level = s.level();
    level.played = vec![[4.0, 3.0, 0.0]; FEW_PLACES];
    let found = find(&level, &row(), &Settings::default());
    let [building, sheet] = found.proposals.as_slice() else {
        panic!("{:?}", found.proposals.len())
    };
    assert_eq!((building.backdrop, building.taken.faces.len()), (None, 12));
    assert_eq!(building.taken.size()[2], 5.0);
    assert_eq!(
        (sheet.backdrop, sheet.taken.faces.len()),
        (Some(Backdrop::Hangs), 2)
    );
}

#[test]
fn most_of_a_level_goes_by_the_levels_name() {
    let mut s = Sketch::new();
    s.ground([-40.0, -40.0], [60.0, 40.0], 0.0);
    s.cuboid([0.0, 0.0, 0.0], [20.0, 12.0, 6.0], STONE);
    s.cuboid([40.0, 0.0, 0.0], [46.0, 5.0, 4.0], STONE);
    let mut level = s.level();
    level.played = vec![[10.0, 6.0, 0.0]; FEW_PLACES];
    let named = |level: &Level| {
        let mut proposals = find(level, &row(), &Settings::default()).proposals;
        number(&mut proposals, &row());
        let names = proposals
            .into_iter()
            .map(|p| (p.recipe.kind, p.recipe.name));
        names.collect::<Vec<_>>()
    };
    let names = named(&level);
    assert_eq!(names[0], (Kind::Level, "Whole Invented".into()));
    assert_ne!(names[1].0, Kind::Level);
    // It is not, when players are mostly elsewhere.
    level.played[..5].fill([43.0, 2.0, 0.0]);
    assert!(named(&level).iter().all(|(kind, _)| *kind != Kind::Level));
}

#[test]
fn a_part_is_offered_only_when_it_stands_alone() {
    let mut s = Sketch::new();
    s.ground([-20.0, -20.0], [60.0, 40.0], 0.0);
    s.cuboid([0.0, 0.0, 0.0], [20.0, 12.0, 6.0], STONE);
    // A walkway off it.
    s.cuboid([20.0, 4.0, 3.0], [40.0, 5.5, 3.6], STONE);
    let (level, words) = (s.level(), Words::default());
    // Nothing to close a hole with.
    let style = building_kit::Style::new("invented", "Invented", &["invented"], &[]);
    let library = Library::read(&style, &[], &building_kit::Settings::default()).unwrap();
    let cut = |id: u32, of: Option<u32>, from: f32, to: f32| {
        let recipe = crate::fixtures::recipe(vec![Volume::Prism {
            prism: vec![[from, -1.0], [to, -1.0], [to, 13.0], [from, 13.0]],
            from: -1.0,
            to: 9.0,
        }]);
        let mut p = Proposal::new(recipe, Taken::default());
        (p.id, p.of) = (id, of);
        p.close(&level, &words, &library);
        p
    };
    // The whole, half of the building with the walkway, and the walkway's
    // far end.
    let mut proposals = vec![
        cut(1, None, -1.0, 41.0),
        cut(2, Some(1), 10.0, 41.0),
        cut(3, Some(2), 30.0, 41.0),
    ];
    let out = stand_alone(&mut proposals);
    let left: Vec<_> = proposals.iter().map(|p| (p.id, p.of)).collect();
    assert_eq!(left, [(1, None), (3, Some(1))]);
    let joints: Vec<_> = proposals[1].settled.joints.iter().map(|j| j.kind).collect();
    assert_eq!(joints, [JointKind::Doorway]);
    assert_eq!(out.len(), 1);
    assert_eq!(
        (out[0].0.id, out[0].1.as_str()),
        (2, "it is cut through the middle of a building")
    );
}
