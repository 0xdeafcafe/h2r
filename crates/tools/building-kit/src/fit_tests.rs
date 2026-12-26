use super::*;
use crate::fixtures::{LAMP, STONE, STYLE, Sketch, drawn};

fn near(a: Vec3, b: Vec3) -> bool {
    length(sub(a, b)) < 1e-3
}

/// The target a standing piece's edge is, the way across it asked for
/// strictly: straight on.
fn straight_on(library: &Library, piece: usize, edge: usize) -> Target {
    let p = &library.pieces[piece];
    let mut t = Target::of(p, edge, &p.placed).unwrap();
    t.want = Some(Want {
        facing: scale(t.facing, -1.0),
        normal: t.normal,
        strict: true,
    });
    t
}

fn edge_facing(piece: &Piece, way: Vec3) -> usize {
    piece
        .edges
        .iter()
        .position(|e| dot(e.facing, way) > 0.9)
        .unwrap()
}

#[test]
fn the_levels_own_neighbour_comes_first_where_it_stood() {
    let room = drawn(|s| s.room([0.0, 8.0], [0.0, 6.0], [0.0, 3.0]));
    for p in &room.pieces {
        for (i, e) in p.edges.iter().enumerate() {
            let target = Target::of(p, i, &p.placed).unwrap();
            let found = fits(&target, &room, &Ask::default());
            let best = &found.ranked[0];
            assert_eq!(
                Some(&best.piece),
                e.beyond.as_ref().unwrap().piece.as_ref(),
                "{:?} edge {i}",
                p.role
            );
            assert_eq!(best.grade, Grade::Exact);
            let stood = room.get(&best.piece).unwrap().placed;
            assert!(
                best.at.turn == stood.turn && !best.at.mirror && near(best.at.offset, stood.offset)
            );
        }
    }
}

#[test]
fn a_floor_goes_on_by_any_of_its_sides() {
    let floor = drawn(|s| s.floor([0.0, 4.0], [0.0, 4.0], 0.0, STONE));
    let p = &floor.pieces[0];
    let edge = edge_facing(p, [1.0, 0.0, 0.0]);
    let target = straight_on(&floor, 0, edge);
    let all = fit(&target, p, &STYLE, &Ask::default()).unwrap();
    assert_eq!(all.len(), 8);
    // However it is turned, it lies on the far side.
    assert!(
        all.iter().all(|f| near(f.at.offset, [6.0, 2.0, 0.0])),
        "{all:?}"
    );
    assert!(!all[0].at.mirror);

    let mut plain = p.clone();
    plain.mirrors = false;
    assert_eq!(
        fit(&target, &plain, &STYLE, &Ask::default()).unwrap().len(),
        4
    );
    plain.turns = false;
    assert_eq!(
        fit(&target, &plain, &STYLE, &Ask::default()).unwrap().len(),
        1
    );
}

#[test]
fn a_longer_edge_is_refused_by_how_much() {
    let floors = drawn(|s| {
        s.floor([0.0, 4.0], [0.0, 4.0], 0.0, STONE);
        s.floor([10.0, 16.0], [0.0, 6.0], 0.0, STONE);
    });
    let target = straight_on(&floors, 0, 0);
    let why = fit(&target, &floors.pieces[1], &STYLE, &Ask::default()).unwrap_err();
    assert_eq!(why, Refusal::Longer { by: 2.0 });
    assert_eq!(why.to_string(), "Its edge is 2.00 units too long.");
}

#[test]
fn a_shorter_edge_closes_part_of_it_from_either_end() {
    let floors = drawn(|s| {
        s.floor([0.0, 8.0], [0.0, 8.0], 0.0, STONE);
        s.floor([10.0, 13.0], [0.0, 3.0], 0.0, STONE);
    });
    let target = straight_on(&floors, 0, 0);
    let small = &floors.pieces[1];
    let found = fit(&target, small, &STYLE, &Ask::default()).unwrap();
    assert!(
        found
            .iter()
            .all(|f| f.covers == [0.0, 3.0] || f.covers == [5.0, 8.0])
    );
    assert!(found.iter().any(|f| f.covers[0] == 0.0) && found.iter().any(|f| f.covers[1] == 8.0));
    let whole = Ask {
        whole: true,
        ..Ask::default()
    };
    assert_eq!(
        fit(&target, small, &STYLE, &whole),
        Err(Refusal::Shorter { by: 5.0 })
    );
}

#[test]
fn a_piece_is_mirrored_only_when_it_may_be() {
    // A wall whose top climbs one way.
    let mut library = drawn(|s| s.wall_to(2.0, &[2.0, 3.0]));
    let target = Target {
        points: vec![[0.0; 3], [2.0, 0.0, 1.0]],
        uvs: Vec::new(),
        facing: [0.0, 0.0, -1.0],
        normal: [0.0, 1.0, 0.0],
        material: None,
        door: false,
        want: None,
        had: None,
    };
    let found = fit(&target, &library.pieces[0], &STYLE, &Ask::default()).unwrap();
    assert!(found.iter().all(|f| f.at.mirror));
    library.pieces[0].mirrors = false;
    assert_eq!(
        fit(&target, &library.pieces[0], &STYLE, &Ask::default()),
        Err(Refusal::OnlyMirrored)
    );
}

#[test]
fn a_mirrored_piece_is_a_target_like_any_other() {
    let room = drawn(|s| s.room([0.0, 8.0], [0.0, 6.0], [0.0, 3.0]));
    let wall = room.pieces.iter().find(|p| p.role == Role::Wall).unwrap();
    let at = Transform {
        mirror: true,
        ..Transform::default()
    };
    for i in 0..wall.edges.len() {
        let target = Target::of(wall, i, &at).unwrap();
        // The piece stays on the left: the way out is to the right.
        let along = sub(target.points[1], target.points[0]);
        assert!(dot(crate::geom::cross(along, target.normal), target.facing) > 0.0);
        assert!(!fits(&target, &room, &Ask::default()).ranked.is_empty());
    }
}

#[test]
fn a_broken_edge_meets_its_own_break_and_not_a_straight_one() {
    let library = drawn(|s| s.wall_to(0.5, &[3.0, 2.6, 3.0, 2.6, 3.0, 2.6, 3.0, 2.6, 3.0]));
    let broken = &library.pieces[0];
    let edge = &broken.edges[broken.edges.iter().position(|e| e.zigzags() > 0).unwrap()];
    // What stood above the break.
    let target = Target {
        points: edge.points.iter().rev().copied().collect(),
        uvs: Vec::new(),
        facing: scale(edge.facing, -1.0),
        normal: edge.normal,
        material: None,
        door: false,
        want: None,
        had: None,
    };
    let best = &fit(&target, broken, &STYLE, &Ask::default()).unwrap()[0];
    assert!(best.grade == Grade::Exact && near(best.at.offset, [0.0; 3]));
    let straight = drawn(|s| s.wall_to(4.0, &[3.0, 3.0]));
    let whole = Ask {
        whole: true,
        ..Ask::default()
    };
    assert!(fit(&target, &straight.pieces[0], &STYLE, &whole).is_err());
}

#[test]
fn an_edge_of_another_shape_is_refused_by_how_far_off_it_is() {
    let mut humped = drawn(|s| s.wall_to(2.0, &[3.0, 3.6, 3.0])).pieces.remove(0);
    humped.edges.retain(|e| e.facing[2] > 0.5);
    assert_eq!(humped.edges.len(), 1);
    let target = Target {
        points: vec![[0.0; 3], [4.0, 0.0, 0.0]],
        uvs: Vec::new(),
        facing: [0.0, 0.0, -1.0],
        normal: [0.0, 1.0, 0.0],
        material: None,
        door: false,
        want: None,
        had: None,
    };
    let why = fit(&target, &humped, &STYLE, &Ask::default()).unwrap_err();
    assert!(
        matches!(why, Refusal::Shape { worst } if worst > 0.25 && worst < 0.35),
        "{why:?}"
    );
}

#[test]
fn between_equal_shapes_the_texture_that_runs_on_wins() {
    let standing = drawn(|s| s.floor([0.0, 4.0], [0.0, 4.0], 0.0, STONE));
    let choice = drawn(|s| {
        // Half a repeat off, then in step.
        s.floor([12.0, 16.0], [2.0, 6.0], 0.0, STONE);
        s.floor([24.0, 28.0], [0.0, 4.0], 0.0, STONE);
    });
    let edge = edge_facing(&standing.pieces[0], [1.0, 0.0, 0.0]);
    let found = fits(&straight_on(&standing, 0, edge), &choice, &Ask::default()).ranked;
    assert_eq!(found[0].piece, choice.pieces[1].id);
    assert!(found[0].texture < 0.01);
    assert!(
        found
            .iter()
            .filter(|f| f.piece == choice.pieces[0].id)
            .all(|f| f.texture > 0.1)
    );
}

#[test]
fn nothing_lies_back_over_the_standing_piece() {
    let room = drawn(|s| s.room([0.0, 8.0], [0.0, 6.0], [0.0, 3.0]));
    for p in &room.pieces {
        for i in 0..p.edges.len() {
            let target = Target::of(p, i, &p.placed).unwrap();
            for f in fits(&target, &room, &Ask::default()).ranked {
                let edge = &room.get(&f.piece).unwrap().edges[f.edge];
                assert!(dot(f.at.vector(edge.facing), target.facing) <= FOLDS_BACK);
            }
        }
    }
}

#[test]
fn a_doorway_only_meets_a_doorway() {
    let door = drawn(Sketch::doorway);
    let wall = drawn(|s| s.wall_y(0.0, [0.0, 8.0], [0.0, 3.0], true, STONE));
    let p = &door.pieces[0];
    let edge = p.edges.iter().position(|e| e.door.is_some()).unwrap();
    let target = Target::of(p, edge, &p.placed).unwrap();
    let back = fit(&target, p, &STYLE, &Ask::default()).unwrap();
    assert!(
        back.iter()
            .all(|f| f.edge == edge && f.grade == Grade::Exact)
    );
    let refused = |t: &Target, p: &Piece| fit(t, p, &STYLE, &Ask::default()).unwrap_err();
    assert_eq!(
        refused(&target, &wall.pieces[0]),
        Refusal::Doorway { target: true }
    );
    let mut only_door = p.clone();
    only_door.edges.retain(|e| e.door.is_some());
    let plain = Target::of(&wall.pieces[0], 0, &Transform::default()).unwrap();
    assert_eq!(
        refused(&plain, &only_door),
        Refusal::Doorway { target: false }
    );
}

#[test]
fn style_strips_and_roles_are_refused_first() {
    let floors = drawn(|s| {
        s.floor([0.0, 4.0], [0.0, 4.0], 0.0, STONE);
        s.floor([10.0, 14.0], [0.0, 0.2], 0.0, LAMP);
    });
    let target = straight_on(&floors, 0, 0);
    let refused = |p: &Piece, ask: &Ask| fit(&target, p, &STYLE, ask).unwrap_err();
    let mut foreign = floors.pieces[0].clone();
    foreign.level = "elsewhere".into();
    assert_eq!(
        refused(&foreign, &Ask::default()).to_string(),
        "It is not Invented: it comes from elsewhere."
    );
    assert_eq!(refused(&floors.pieces[1], &Ask::default()), Refusal::Glows);
    let walls = Ask {
        roles: vec![Role::Wall],
        whole: false,
    };
    assert_eq!(
        refused(&floors.pieces[0], &walls),
        Refusal::OtherRole { role: Role::Floor }
    );
}

#[test]
fn an_edge_nothing_fits_stays_a_gap_with_the_nearest_reason() {
    let standing = drawn(|s| s.floor([0.0, 4.0], [0.0, 4.0], 0.0, STONE));
    let choice = drawn(|s| {
        s.floor([0.0, 9.0], [0.0, 9.0], 0.0, STONE);
        s.floor([20.0, 25.0], [0.0, 5.0], 0.0, STONE);
    });
    let found = fits(&straight_on(&standing, 0, 0), &choice, &Ask::default());
    assert!(found.ranked.is_empty());
    assert_eq!(found.refused, BTreeMap::from([("too long", 2)]));
    assert_eq!(
        found.nearest,
        Some((choice.pieces[1].id.clone(), Refusal::Longer { by: 1.0 }))
    );
}

#[test]
fn the_same_question_gets_the_same_answer() {
    let room = drawn(|s| s.room([0.0, 8.0], [0.0, 6.0], [0.0, 3.0]));
    let target = Target::of(&room.pieces[2], 1, &room.pieces[2].placed).unwrap();
    let first = fits(&target, &room, &Ask::default());
    assert!(first.ranked.len() > 1);
    assert_eq!(first, fits(&target, &room, &Ask::default()));
    assert!(first.ranked.windows(2).all(|p| p[0].score <= p[1].score));
}

#[test]
fn every_refusal_is_a_plain_sentence() {
    let all = [
        Refusal::OtherStyle {
            from: "elsewhere".into(),
            style: "Invented".into(),
        },
        Refusal::Glows,
        Refusal::OtherRole { role: Role::Wall },
        Refusal::Closed,
        Refusal::Doorway { target: true },
        Refusal::Doorway { target: false },
        Refusal::Longer { by: 1.0 },
        Refusal::Shorter { by: 1.0 },
        Refusal::OtherWay,
        Refusal::Shape { worst: 0.3 },
        Refusal::FoldsBack,
        Refusal::NotAsAsked,
        Refusal::OnlyMirrored,
        Refusal::OnlyTurned,
    ];
    for why in all {
        let text = why.to_string();
        assert!(text.ends_with('.') && !text.contains('\u{2014}'), "{text}");
        assert!(!why.key().is_empty());
    }
}
