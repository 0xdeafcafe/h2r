use super::*;
use crate::fixtures::{LAMP, OTHER_STONE, STONE, STYLE, Sketch, drawn};
use crate::group::Solid;

fn near(a: Vec3, b: Vec3) -> bool {
    length(sub(a, b)) < 1e-3
}

fn room() -> Library {
    drawn(|s| s.room([0.0, 8.0], [0.0, 6.0], [0.0, 3.0]))
}

fn of_role(library: &Library, role: Role) -> &Module {
    library.modules.iter().find(|m| m.role == role).unwrap()
}

/// The side of a floor that runs `long` along x from the origin, the floor
/// at +y.
fn floor_side(long: f32) -> Target {
    let segment = Segment {
        ends: [[0.0; 3], [long, 0.0, 0.0]],
        uvs: [[0.0; 2], [0.25 * long, 0.0]],
        normal: [0.0, 0.0, 1.0],
        met: None,
        material: 0,
    };
    Target {
        join: Join::new(vec![segment], Across::Open),
        materials: vec!["plain_stone".into()],
        turn: [1.0, 0.0],
        had: None,
    }
}

fn one(target: &Target, library: &Library, role: Role, ask: &Ask) -> Result<Vec<Fit>, Refusal> {
    fit(target, of_role(library, role), &STYLE, &library.turns, ask)
}

#[test]
fn the_levels_own_neighbour_comes_first_where_it_stood() {
    let room = room();
    for m in &room.modules {
        for (i, join) in m.joins.iter().enumerate() {
            let target = Target::of(m, i, &m.placed).unwrap();
            let found = fits(&target, &room, &Ask::default());
            let best = &found.ranked[0];
            let Across::Module { id, .. } = &join.across else {
                panic!("{:?} join {i} met nothing", m.role)
            };
            assert_eq!(&best.module, id, "{:?} join {i}", m.role);
            assert_eq!((best.grade, best.covers), (Grade::Exact, 1.0));
            let stood = room.module(id).unwrap().placed;
            assert!(best.at.is_near(&stood, 1e-3), "{best:?}");
        }
    }
}

#[test]
fn a_whole_end_section_meets_a_whole_end_section() {
    // Three bays of wall with a front, a back and a pilaster each.
    let library = drawn(|s| {
        for i in 0..3 {
            let a = 2.5 * i as f32;
            let high = [0.0, 3.0];
            s.wall_y(0.0, [a, a + 2.0], high, true, STONE);
            s.wall_x(a + 2.0, [0.0, 0.3], high, false, STONE);
            s.wall_y(0.3, [a + 2.0, a + 2.5], high, true, STONE);
            s.wall_x(a + 2.5, [0.0, 0.3], high, true, STONE);
            s.wall_y(-0.5, [a, a + 2.5], high, false, STONE);
        }
    });
    let thin = drawn(|s| {
        s.wall_y(0.0, [0.0, 4.0], [0.0, 3.0], true, STONE);
        s.wall_x(4.0, [0.0, 6.0], [0.0, 3.0], false, STONE);
    });
    let whole = Ask {
        whole: true,
        ..Ask::default()
    };
    let m = &library.modules[0];
    assert_eq!(m.solid, Solid::Thick);
    let next = m
        .joins
        .iter()
        .position(|j| matches!(j.across, Across::Module { .. }))
        .unwrap();
    let target = Target::of(m, next, &m.placed).unwrap();
    let found = fits(&target, &library, &whole);
    assert_eq!(found.ranked[0].grade, Grade::Exact);
    assert_eq!(found.ranked[0].module, target.had.clone().unwrap().0);
    // One line of a thin wall does not close both.
    for wall in &thin.modules {
        let why = fit(&target, wall, &STYLE, &library.turns, &whole).unwrap_err();
        assert!(!matches!(why, Refusal::OnlyMirrored), "{why}");
    }
}

#[test]
fn a_longer_join_is_refused_by_how_much() {
    let tall = drawn(|s| s.wall_y(0.0, [0.0, 8.0], [0.0, 5.0], true, STONE));
    let why = one(&floor_side(3.0), &tall, Role::Wall, &Ask::default()).unwrap_err();
    assert_eq!(why, Refusal::Longer { by: 23.0 });
    assert_eq!(why.to_string(), "Its edge is 23.00 units too long.");
}

#[test]
fn a_shorter_join_closes_part_of_it_from_either_end() {
    let small = drawn(|s| s.room([0.0, 3.0], [0.0, 3.0], [0.0, 3.0]));
    let target = floor_side(8.0);
    let found = one(&target, &small, Role::Floor, &Ask::default()).unwrap();
    assert!(found.iter().all(|f| (f.covers - 0.375).abs() < 1e-4));
    // The floor's origin is its middle: 1.5 in from one end or the other.
    let at = |x: f32| found.iter().any(|f| near(f.at.offset, [x, -1.5, 0.0]));
    assert!(at(1.5) && at(6.5), "{found:?}");
    let whole = Ask {
        whole: true,
        ..Ask::default()
    };
    let why = one(&target, &small, Role::Floor, &whole).unwrap_err();
    assert_eq!(why, Refusal::Shorter { by: 5.0 });
}

#[test]
fn a_module_is_mirrored_only_when_it_may_be() {
    // A wall whose top climbs one way, and what leans over it.
    let mut library = drawn(|s| {
        s.wall_to(2.0, &[2.0, 3.0]);
        s.quad(
            [
                [0.0, 0.0, 2.0],
                [0.0, 4.0, 2.0],
                [2.0, 4.0, 3.0],
                [2.0, 0.0, 3.0],
            ],
            STONE,
        );
    });
    let wall = of_role(&library, Role::Wall);
    let top = wall
        .joins
        .iter()
        .position(|j| matches!(j.across, Across::Module { .. }))
        .unwrap();
    let mirrored = Transform {
        mirror: true,
        ..Transform::default()
    };
    // The mirrored wall is a target like any other.
    let target = Target::of(wall, top, &mirrored).unwrap();
    let found = one(&target, &library, Role::Roof, &Ask::default()).unwrap();
    assert!(found.iter().all(|f| f.at.mirror));
    for m in &mut library.modules {
        m.mirrors = false;
    }
    assert_eq!(
        one(&target, &library, Role::Roof, &Ask::default()),
        Err(Refusal::OnlyMirrored)
    );
}

#[test]
fn between_equal_shapes_the_texture_that_runs_on_wins() {
    let library = drawn(|s| {
        for (x, material) in [(0.0, OTHER_STONE), (20.0, STONE)] {
            let (x, y, z) = ([x, x + 4.0], [0.0, 4.0], [0.0, 3.0]);
            s.floor(x, y, 0.0, material);
            s.wall_y(y[0], x, z, true, STONE);
            s.wall_y(y[1], x, z, false, STONE);
            s.wall_x(x[0], y, z, true, STONE);
            s.wall_x(x[1], y, z, false, STONE);
        }
    });
    let floors = Ask {
        roles: vec![Role::Floor],
        whole: true,
    };
    let found = fits(&floor_side(4.0), &library, &floors);
    let material = |f: &Fit| library.module(&f.module).unwrap().materials[0].name.clone();
    let best = &found.ranked[0];
    assert_eq!(material(best), "plain_stone");
    assert!(best.texture < 0.01, "{best:?}");
    let other = found.ranked.iter().find(|f| material(f) != "plain_stone");
    assert!((other.unwrap().texture - 1.0).abs() < 1e-3);
    // A person chooses between two floors, not between their sixteen places.
    assert_eq!(found.choices(&library).len(), 2);
}

#[test]
fn nothing_lies_back_over_the_standing_module() {
    // The room's ceiling, seen from below, would lie under the floor.
    let why = one(&floor_side(8.0), &room(), Role::Roof, &Ask::default());
    assert_eq!(why, Err(Refusal::FoldsBack));
}

/// Walls 4 long in a row, every other one turned by 3-4-5's angle.
fn bent(count: usize) -> Library {
    let mut sketch = Sketch::new();
    let mut p = [0.0, 0.0f32];
    for i in 0..count {
        let d = if i % 2 == 0 { [4.0, 0.0] } else { [3.2, 2.4] };
        let q = [p[0] + d[0], p[1] + d[1]];
        let [a, b] = [p, q].map(|p| [p[0], p[1], 0.0]);
        let up = |v: Vec3| [v[0], v[1], 3.0];
        sketch.quad([a, b, up(b), up(a)], STONE);
        p = q;
    }
    sketch.library()
}

#[test]
fn a_join_turns_by_the_angles_the_style_uses_and_no_others() {
    let finds_it = |library: &Library| {
        let m = &library.modules[0];
        let join = m
            .joins
            .iter()
            .position(|j| matches!(j.across, Across::Module { .. }))
            .unwrap();
        let target = Target::of(m, join, &m.placed).unwrap();
        let (id, stood) = target.had.clone().unwrap();
        fits(&target, library, &Ask::default())
            .ranked
            .iter()
            .any(|f| f.module == id && f.at.is_near(&stood, 0.01))
    };
    assert!(finds_it(&bent(4)));
    // Two walls at an angle do not make it one of the style's.
    assert!(!finds_it(&bent(2)));
}

#[test]
fn style_panels_and_roles_are_refused_first() {
    let library = drawn(|s| {
        s.wall_y(0.0, [0.0, 8.0], [0.0, 3.0], true, LAMP);
        s.floor([20.0, 24.0], [0.0, 4.0], 0.0, STONE);
    });
    let target = floor_side(8.0);
    let ask = Ask::default();
    let mut foreign = of_role(&library, Role::Floor).clone();
    foreign.level = "elsewhere".into();
    let why = fit(&target, &foreign, &STYLE, &library.turns, &ask).unwrap_err();
    assert_eq!(
        why.to_string(),
        "It is not Invented: it comes from elsewhere."
    );
    let lit = one(&target, &library, Role::Wall, &ask);
    assert_eq!(lit, Err(Refusal::Glows));
    let walls = Ask {
        roles: vec![Role::Wall],
        whole: false,
    };
    assert_eq!(
        one(&target, &library, Role::Floor, &walls),
        Err(Refusal::OtherRole { role: Role::Floor })
    );
}

#[test]
fn a_wall_with_a_glowing_strip_still_fits() {
    let library = drawn(|s| {
        s.wall_y(0.0, [0.0, 8.0], [0.0, 3.0], true, STONE);
        s.wall_y(0.0, [0.0, 8.0], [3.0, 3.2], true, LAMP);
        s.wall_x(8.0, [0.0, 6.0], [0.0, 3.0], false, STONE);
    });
    let short = library.modules.iter().find(|m| m.unlit.is_empty()).unwrap();
    let join = short
        .joins
        .iter()
        .position(|j| matches!(j.across, Across::Module { .. }))
        .unwrap();
    let target = Target::of(short, join, &short.placed).unwrap();
    let best = &fits(&target, &library, &Ask::default()).ranked[0];
    assert_eq!(library.module(&best.module).unwrap().light, Light::Strip);
}

#[test]
fn a_join_nothing_fits_stays_a_gap_with_the_nearest_reason() {
    let choice = drawn(|s| {
        s.floor([0.0, 9.0], [0.0, 9.0], 0.0, STONE);
        s.floor([20.0, 25.0], [0.0, 5.0], 0.0, STONE);
    });
    let found = fits(&floor_side(4.0), &choice, &Ask::default());
    assert!(found.ranked.is_empty() && found.choices(&choice).is_empty());
    assert_eq!(found.refused, BTreeMap::from([("too long", 2)]));
    let (id, why) = found.nearest.unwrap();
    let Refusal::Longer { by } = why else {
        panic!("{why}")
    };
    assert!((by - 16.0).abs() < 1e-3);
    assert!((choice.module(&id).unwrap().area - 25.0).abs() < 1e-3);
}

#[test]
fn the_same_question_gets_the_same_answer() {
    let room = room();
    let target = Target::of(&room.modules[2], 1, &room.modules[2].placed).unwrap();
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
        Refusal::Longer { by: 1.0 },
        Refusal::Shorter { by: 1.0 },
        Refusal::OtherWay,
        Refusal::Shape { worst: 0.3 },
        Refusal::FoldsBack,
        Refusal::OnlyMirrored,
    ];
    for why in all {
        let text = why.to_string();
        assert!(text.ends_with('.') && !text.contains('\u{2014}'), "{text}");
        assert!(!why.key().is_empty());
    }
}
