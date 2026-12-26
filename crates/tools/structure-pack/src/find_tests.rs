use building_kit::Part;
use pathfind::interior::Portal;

use super::*;
use crate::fixtures::{STONE, Sketch};

fn row() -> LevelRow {
    LevelRow {
        name: "in_vented".into(),
        title: "Invented".into(),
        style: Style::Forerunner,
        ground: Vec::new(),
        built: Vec::new(),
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
    assert!(found.proposals[0].recipe.note.contains("3 parts"));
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
fn a_roofed_room_is_cut_at_its_doorway_with_its_objects() {
    let mut s = Sketch::new();
    let door = room(&mut s, [0.0, 0.0, 0.0], [10.0, 8.0, 3.0], 0);
    s.part = Part::Object(2);
    s.cuboid([4.0, 4.0, 0.0], [5.0, 5.0, 1.0], STONE);
    let mut level = s.level();
    level.portals.push(door);
    // Wider than anything it may stand in, so only the room is left.
    let settings = Settings {
        widest: 5.0,
        whole: 5.0,
        ..Settings::default()
    };
    let found = find(&level, &row(), &settings);
    assert_eq!((found.proposals.len(), found.wide.len()), (1, 1));
    let r = &found.proposals[0].recipe;
    assert_eq!((r.kind, r.ground, r.front), (Kind::Room, 0.0, 0.0));
    assert_eq!(r.cut, [Volume::Rooms { rooms: vec![0] }]);
    assert_eq!(r.placements, Some(vec![2]));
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
    assert_eq!(choose(&mut proposals, 2), 2);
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
