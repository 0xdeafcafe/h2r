use std::collections::BTreeSet;

use super::*;
use crate::fixtures::{GLASS, LAMP, OTHER_STONE, PANEL, ROCK, STONE, STYLE, Sketch, drawn};
use crate::geom::{length, sub};

fn of_role(library: &Library, role: Role) -> Vec<&Piece> {
    library.pieces.iter().filter(|p| p.role == role).collect()
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

/// A piece's size, smallest first.
fn sizes(p: &Piece) -> Vec3 {
    let mut s = p.size();
    s.sort_by(f32::total_cmp);
    s
}

fn is_size(p: &Piece, want: Vec3) -> bool {
    sizes(p).iter().zip(want).all(|(a, b)| near(*a, b))
}

#[test]
fn a_room_is_a_floor_a_roof_and_four_walls() {
    let room = drawn(|s| s.room([0.0, 8.0], [0.0, 6.0], [0.0, 3.0]));
    let counts = room.counts();
    assert_eq!(room.pieces.len(), 6);
    assert_eq!(
        (
            counts[&Role::Floor],
            counts[&Role::Roof],
            counts[&Role::Wall]
        ),
        (1, 1, 4)
    );
    assert_eq!(room.skipped, Skipped::default());
    assert!(is_size(of_role(&room, Role::Floor)[0], [0.0, 6.0, 8.0]));
    assert!(
        of_role(&room, Role::Wall)
            .iter()
            .all(|p| is_size(p, [0.0, 3.0, 8.0]) || is_size(p, [0.0, 3.0, 6.0]))
    );
}

#[test]
fn every_open_edge_is_measured_and_knows_what_stood_across_it() {
    let room = drawn(|s| s.room([0.0, 8.0], [0.0, 6.0], [0.0, 3.0]));
    for p in &room.pieces {
        assert_eq!(p.edges.len(), 4, "{:?}", p.role);
        for e in &p.edges {
            assert!(near(length(e.facing), 1.0) && near(length(e.normal), 1.0));
            assert_eq!(e.uvs.len() + 1, e.points.len());
            let b = e.beyond.as_ref().unwrap();
            assert_eq!(b.material, "plain_stone");
            assert_ne!(b.piece.as_ref(), Some(&p.id));
        }
    }
    let floor = of_role(&room, Role::Floor)[0];
    let wall = room
        .pieces
        .iter()
        .find(|p| p.role == Role::Wall && is_size(p, [0.0, 3.0, 8.0]))
        .unwrap();
    let foot = wall.edges.iter().find(|e| e.facing[2] < -0.9).unwrap();
    assert!(near(foot.length, 8.0) && near(foot.height, 0.0));
    let b = foot.beyond.as_ref().unwrap();
    assert_eq!(b.piece.as_ref(), Some(&floor.id));
    assert!(near(b.normal[2], 1.0));
    let stood = wall.placed.of(&b.at.unwrap());
    assert!(length(sub(stood.offset, floor.placed.offset)) < 1e-3);
    let side = wall.edges.iter().find(|e| e.facing[2].abs() < 0.1).unwrap();
    assert!(near(side.length, 3.0) && near(side.height, 3.0));
}

#[test]
fn a_ridge_joins_and_a_material_change_cuts() {
    let one = drawn(|s| s.block([0.0, 2.0], [0.0, 2.0], [0.0, 4.0], STONE));
    assert_eq!(one.pieces.len(), 1);
    assert_eq!(one.pieces[0].role, Role::Buttress);
    assert_eq!(one.pieces[0].edges.len(), 4);
    let two = drawn(|s| s.block([0.0, 2.0], [0.0, 2.0], [0.0, 4.0], OTHER_STONE));
    assert_eq!(two.pieces.len(), 2);
}

#[test]
fn a_room_opening_cuts_a_floor_that_runs_through_it() {
    let draw = |second: u32| {
        drawn(move |s| {
            s.floor([0.0, 4.0], [0.0, 6.0], 0.0, STONE);
            s.part = Part::Room(second);
            s.floor([4.0, 8.0], [0.0, 6.0], 0.0, STONE);
        })
    };
    assert_eq!(draw(0).pieces.len(), 1);
    let two = draw(1);
    assert_eq!(two.pieces.len(), 2);
    let meets = two.pieces[0]
        .edges
        .iter()
        .filter_map(|e| e.beyond.as_ref())
        .collect::<Vec<_>>();
    assert_eq!(meets.len(), 1);
    assert_eq!(meets[0].piece.as_ref(), Some(&two.pieces[1].id));
}

#[test]
fn a_patch_too_small_joins_the_piece_it_shares_most_edge_with() {
    let wall = drawn(|s| {
        for z in [[0.0, 1.0], [1.0, 3.0]] {
            s.wall_y(0.0, [0.0, 4.0], z, true, STONE);
            s.wall_y(0.0, [4.0, 4.1], z, true, OTHER_STONE);
        }
        s.wall_y(0.0, [4.1, 8.0], [0.0, 1.0], true, STONE);
    });
    assert_eq!(wall.pieces.len(), 2);
    let left = wall.pieces.iter().find(|p| p.materials.len() == 2).unwrap();
    assert!(near(left.area, 12.3));
    assert_eq!(left.materials[0].name, "plain_stone");
}

#[test]
fn a_patch_with_nothing_to_join_is_counted_not_kept() {
    let none = drawn(|s| s.floor([0.0, 0.5], [0.0, 0.5], 0.0, STONE));
    assert!(none.pieces.is_empty());
    assert_eq!(none.skipped.loose, 1);
}

#[test]
fn a_flight_of_steps_is_one_piece() {
    let four = drawn(|s| s.steps(4));
    assert_eq!(four.pieces.len(), 1);
    assert_eq!(four.pieces[0].role, Role::Stairs);
    // The foot, the head and the two stepped sides.
    let edges = &four.pieces[0].edges;
    assert_eq!(edges.len(), 4);
    assert_eq!(edges.iter().filter(|e| e.zigzags() >= 3).count(), 2);
    // Two steps are not a flight.
    let two = drawn(|s| s.steps(2));
    assert_eq!(two.pieces.len(), 2);
    assert!(two.pieces.iter().all(|p| p.role != Role::Stairs));
}

#[test]
fn a_doorway_keeps_its_jambs_and_goes_round_as_one_edge() {
    let wall = drawn(Sketch::doorway);
    assert_eq!(wall.pieces.len(), 1);
    let p = &wall.pieces[0];
    assert_eq!(p.role, Role::Doorway);
    let doors: Vec<_> = p.edges.iter().filter(|e| e.door.is_some()).collect();
    assert_eq!(doors.len(), 1);
    let door = doors[0].door.unwrap();
    assert!(near(door.width, 1.5) && near(door.height, 2.0));
    assert!(near(doors[0].length, 5.5) && near(doors[0].height, 2.0));
    // Both sides, the top, and four stretches of foot.
    assert_eq!(p.edges.len(), 8);
}

#[test]
fn the_back_of_a_niche_stays_with_its_wall() {
    let wall = drawn(|s| {
        let cells = [[0.0, 1.0], [1.0, 2.0], [2.0, 3.0]];
        for (i, x) in [[0.0, 3.0], [3.0, 5.0], [5.0, 8.0]].into_iter().enumerate() {
            for (k, z) in cells.into_iter().enumerate() {
                if (i, k) != (1, 1) {
                    s.wall_y(0.0, x, z, true, STONE);
                }
            }
        }
        s.wall_x(3.0, [-0.5, 0.0], cells[1], true, STONE);
        s.wall_x(5.0, [-0.5, 0.0], cells[1], false, STONE);
        s.floor([3.0, 5.0], [-0.5, 0.0], 1.0, STONE);
        s.ceiling([3.0, 5.0], [-0.5, 0.0], 2.0, STONE);
        s.wall_y(-0.5, [3.0, 5.0], cells[1], true, STONE);
    });
    assert_eq!(wall.pieces.len(), 1);
    assert_eq!(wall.pieces[0].role, Role::Wall);
    assert_eq!(wall.pieces[0].edges.len(), 4);
}

#[test]
fn an_object_stays_whole() {
    let draw = |part: Part| {
        drawn(move |s| {
            s.part = part;
            s.floor([0.0, 4.0], [0.0, 4.0], 0.0, STONE);
            s.wall_y(0.0, [0.0, 4.0], [0.0, 3.0], true, OTHER_STONE);
        })
    };
    assert_eq!(draw(Part::Room(0)).pieces.len(), 2);
    let object = draw(Part::Object(7));
    assert_eq!(object.pieces.len(), 1);
    assert_eq!(object.pieces[0].part, Part::Object(7));
}

#[test]
fn the_same_level_gives_the_same_pieces() {
    let mut sketch = Sketch::new();
    sketch.room([0.0, 8.0], [0.0, 6.0], [0.0, 3.0]);
    let first = sketch.library();
    assert_eq!(first.pieces, sketch.library().pieces);
    let names = |l: &Library| {
        l.pieces
            .iter()
            .map(|p| p.id.clone())
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(names(&first).len(), 6);
    assert!(first.pieces.iter().all(|p| first.get(&p.id) == Some(p)));

    // The names do not depend on the faces' order or on the rest of the level.
    let mut turned = sketch.structure.clone();
    turned.faces.reverse();
    let turned = Library::read(&STYLE, &[turned], &Settings::default()).unwrap();
    assert_eq!(names(&turned), names(&first));
    sketch.floor([50.0, 60.0], [0.0, 6.0], 0.0, STONE);
    let more = names(&sketch.library());
    assert!(more.is_superset(&names(&first)) && more.len() == 7);
}

#[test]
fn pieces_to_close_edges_with_are_those_of_the_whole_library() {
    let mut sketch = Sketch::new();
    sketch.room([0.0, 8.0], [0.0, 6.0], [0.0, 3.0]);
    sketch.floor([50.0, 60.0], [0.0, 6.0], 0.0, STONE);
    let whole = sketch.library();
    let structures = std::slice::from_ref(&sketch.structure);
    let only = Library::read_pieces(&STYLE, structures, &Settings::default()).unwrap();
    assert_eq!(only.pieces, whole.pieces);
    assert_eq!(only.materials, whole.materials);
    assert!(only.pieces.iter().all(|p| only.get(&p.id) == Some(p)));
    assert!(!whole.modules.is_empty());
    assert!(only.modules.is_empty() && only.kinds.is_empty());
}

#[test]
fn faces_wound_backwards_are_turned_by_their_normals() {
    let mut sketch = Sketch::new();
    sketch.room([0.0, 8.0], [0.0, 6.0], [0.0, 3.0]);
    let straight = sketch.library();
    for f in sketch.structure.faces.iter_mut().step_by(3) {
        f.corners.swap(1, 2);
    }
    assert_eq!(sketch.library().pieces, straight.pieces);
}

#[test]
fn a_piece_is_square_to_its_axes_and_knows_where_it_stood() {
    let mut sketch = Sketch::new();
    sketch.room([0.0, 8.0], [0.0, 6.0], [0.0, 3.0]);
    // Turned 36.9 degrees and moved.
    let turned = Transform {
        mirror: false,
        turn: [0.8, 0.6],
        offset: [100.0, -40.0, 7.0],
    };
    for c in sketch
        .structure
        .faces
        .iter_mut()
        .flat_map(|f| &mut f.corners)
    {
        c.position = turned.point(c.position);
        c.normal = turned.vector(c.normal);
    }
    let library = sketch.library();
    assert_eq!(library.pieces.len(), 6);
    for p in &library.pieces {
        assert!(
            [[0.0, 3.0, 8.0], [0.0, 3.0, 6.0], [0.0, 6.0, 8.0]]
                .iter()
                .any(|&s| is_size(p, s)),
            "{:?}",
            p.size()
        );
        assert!(near(p.bounds[0][2], 0.0));
        for f in &p.faces {
            let source = sketch.structure.faces[f.source as usize];
            for c in f.corners {
                let stood = p.placed.point(c.position);
                assert!(
                    source
                        .corners
                        .iter()
                        .any(|s| length(sub(s.position, stood)) < 1e-3)
                );
            }
        }
    }
}

#[test]
fn a_broken_edge_stays_one_edge() {
    let wall = drawn(|s| s.wall_to(0.5, &[3.0, 2.6, 3.0, 2.6, 3.0, 2.6, 3.0, 2.6, 3.0]));
    assert_eq!(wall.pieces.len(), 1);
    assert_eq!(wall.pieces[0].role, Role::Broken);
    assert_eq!(wall.pieces[0].edges.len(), 4);
    assert_eq!(
        wall.pieces[0].edges.iter().map(OpenEdge::zigzags).max(),
        Some(6)
    );
}

#[test]
fn rock_that_meets_stonework_is_a_ground_join_and_terrain_is_not_a_piece() {
    let library = drawn(|s| {
        s.wall_y(0.0, [0.0, 8.0], [0.0, 3.0], true, STONE);
        s.floor([0.0, 8.0], [0.0, 2.0], 0.0, ROCK);
        // A hillside, and a rock that meets nothing.
        s.floor([50.0, 90.0], [0.0, 40.0], 0.0, ROCK);
        s.floor([20.0, 24.0], [0.0, 4.0], 0.0, ROCK);
    });
    assert_eq!(library.pieces.len(), 2);
    assert_eq!(of_role(&library, Role::GroundJoin).len(), 1);
    assert_eq!(library.skipped.ground, 2);
}

#[test]
fn a_glowing_strip_is_told_from_a_lamp() {
    let library = drawn(|s| {
        s.floor([0.0, 4.0], [0.0, 0.2], 0.0, LAMP);
        s.floor([10.0, 10.8], [0.0, 0.8], 0.0, LAMP);
        s.floor([20.0, 24.0], [0.0, 4.0], 0.0, STONE);
    });
    let light: Vec<Light> = library.pieces.iter().map(|p| p.light).collect();
    assert_eq!(light, [Light::Strip, Light::Fixture, Light::None]);
}

#[test]
fn glass_flat_faces_and_other_builders_are_left_out() {
    let library = drawn(|s| {
        s.floor([0.0, 4.0], [0.0, 4.0], 0.0, GLASS);
        s.floor([10.0, 14.0], [0.0, 0.0], 0.0, STONE);
        s.floor([20.0, 24.0], [0.0, 4.0], 0.0, PANEL);
    });
    assert!(library.pieces.is_empty());
    assert_eq!(
        library.skipped,
        Skipped {
            clear: 2,
            flat: 2,
            other_style: 1,
            ..Skipped::default()
        }
    );
}

#[test]
fn a_level_of_another_style_and_a_missing_material_are_refused() {
    let mut sketch = Sketch::new();
    sketch.floor([0.0, 4.0], [0.0, 4.0], 0.0, 40);
    let read = |s: &Structure| {
        Library::read(&STYLE, std::slice::from_ref(s), &Settings::default()).unwrap_err()
    };
    let missing = read(&sketch.structure);
    assert_eq!(
        missing.to_string(),
        "face 0 uses material 40, and invented has 6"
    );
    sketch.structure.level = "elsewhere".into();
    assert_eq!(
        read(&sketch.structure).to_string(),
        "elsewhere is not a level of the Invented style"
    );
}
