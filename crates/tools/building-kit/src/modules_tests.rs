use super::*;
use crate::fixtures::{LAMP, OTHER_STONE, PANEL, ROCK, STONE, STYLE, Sketch, drawn};
use crate::pieces::Library;

fn of_role(library: &Library, role: Role) -> Vec<&Module> {
    library.modules.iter().filter(|m| m.role == role).collect()
}

fn only(library: &Library) -> &Module {
    assert_eq!(library.modules.len(), 1, "{:?}", roles(library));
    &library.modules[0]
}

fn roles(library: &Library) -> Vec<Role> {
    let mut all: Vec<Role> = library.modules.iter().map(|m| m.role).collect();
    all.sort_by_key(|r| r.name());
    all
}

fn is_size(m: &Module, want: Vec3) -> bool {
    let size = m.size();
    (0..3).all(|k| (size[k] - want[k]).abs() < 1e-3)
}

/// The joins with a module across.
fn known(m: &Module) -> Vec<&Join> {
    m.joins
        .iter()
        .filter(|j| matches!(j.across, Across::Module { .. }))
        .collect()
}

/// Every face the level has of the style, in one module and one of its
/// surfaces.
fn holds_every_face(library: &Library, faces: usize) -> bool {
    let mut sources: Vec<u32> = Vec::new();
    for m in &library.modules {
        sources.extend(m.faces.iter().map(|f| f.source));
        let mut at = 0;
        for s in &m.surfaces {
            assert_eq!(s.faces.start, at);
            at = s.faces.end;
        }
        assert_eq!(at, m.faces.len());
    }
    sources.sort_unstable();
    sources == (0..faces as u32).collect::<Vec<_>>()
}

/// `count` bays of wall facing +y, each 2 wide with a pilaster half a unit
/// wide standing 0.3 out at its end.
fn pilasters(s: &mut Sketch, count: usize) {
    for i in 0..count {
        let (a, high) = (2.5 * i as f32, [0.0, 3.0]);
        let (b, c) = (a + 2.0, a + 2.5);
        s.wall_y(0.0, [a, b], high, true, STONE);
        s.wall_x(b, [0.0, 0.3], high, false, STONE);
        s.wall_y(0.3, [b, c], high, true, STONE);
        s.wall_x(c, [0.0, 0.3], high, true, STONE);
    }
}

#[test]
fn a_room_is_six_modules_each_joined_to_four() {
    let room = drawn(|s| s.room([0.0, 8.0], [0.0, 6.0], [0.0, 3.0]));
    let walls = [Role::Wall; 4];
    assert_eq!(
        roles(&room),
        [&[Role::Floor, Role::Roof][..], &walls].concat()
    );
    for m in &room.modules {
        assert_eq!((m.joins.len(), known(m).len()), (4, 4), "{:?}", m.role);
        // One side of a wall is not a wall with a body.
        assert_eq!(m.solid, Solid::Shell);
    }
    assert!(holds_every_face(&room, 12));
    // The long walls are one kind and the short ones another; the floor is
    // not the ceiling.
    assert_eq!(room.kinds.len(), 4);
    let mut times: Vec<usize> = room.kinds.iter().map(|k| k.times).collect();
    times.sort_unstable();
    assert_eq!(times, [1, 1, 2, 2]);
}

#[test]
fn a_wall_takes_the_back_near_behind_it() {
    let thick = |deep: f32| {
        drawn(move |s| {
            s.wall_y(0.0, [0.0, 8.0], [0.0, 3.0], true, STONE);
            s.wall_y(-deep, [0.0, 8.0], [0.0, 3.0], false, STONE);
        })
    };
    let wall = thick(0.5);
    let m = only(&wall);
    assert_eq!((m.role, m.solid), (Role::Wall, Solid::Thick));
    assert!(is_size(m, [8.0, 0.5, 3.0]) || is_size(m, [0.5, 8.0, 3.0]));
    assert_eq!(wall.grouping.backs, 1);

    let far = thick(5.0);
    assert_eq!(far.modules.len(), 2);
    assert!(far.modules.iter().all(|m| m.solid == Solid::BackTooFar));
}

#[test]
fn trim_a_cap_and_a_short_end_go_with_their_wall() {
    let library = drawn(|s| {
        s.wall_y(0.0, [0.0, 8.0], [0.0, 3.0], true, STONE);
        s.wall_y(0.0, [0.0, 8.0], [3.0, 3.2], true, OTHER_STONE);
        s.floor([0.0, 8.0], [-0.4, 0.0], 3.2, STONE);
        s.wall_x(8.0, [-0.4, 0.0], [0.0, 3.0], true, STONE);
    });
    let m = only(&library);
    assert_eq!((m.role, m.faces.len()), (Role::Wall, 8));
    assert!(m.surfaces.len() >= 2 && m.materials.len() == 2);
    assert_eq!(library.grouping.lone, 0);
    assert!(holds_every_face(&library, 8));
}

#[test]
fn two_long_walls_meet_at_a_corner() {
    let library = drawn(|s| {
        s.wall_y(0.0, [0.0, 8.0], [0.0, 3.0], false, STONE);
        s.wall_x(8.0, [0.0, 6.0], [0.0, 3.0], true, STONE);
    });
    assert_eq!(roles(&library), [Role::Wall; 2]);
    let [a, b] = [&library.modules[0], &library.modules[1]];
    let [join] = known(a)[..] else {
        panic!("{:?}", a.joins)
    };
    let Across::Module { id, at } = &join.across else {
        unreachable!()
    };
    assert_eq!(id, &b.id);
    assert!(a.placed.of(at).is_near(&b.placed, 1e-3));
    assert!((join.length - 3.0).abs() < 1e-3 && join.run < 1e-3);
    // The rest of its rim hangs together and meets nothing.
    assert_eq!((a.joins.len(), known(b).len()), (2, 1));
}

#[test]
fn a_wall_is_cut_between_the_bays_that_repeat() {
    let library = drawn(|s| pilasters(s, 4));
    assert_eq!(library.modules.len(), 4);
    assert_eq!(library.grouping.bay_cuts, 3);
    assert_eq!(library.kinds.len(), 1);
    assert_eq!((library.kinds[0].modules, library.kinds[0].times), (4, 4));
    assert!(library.modules.iter().all(|m| m.faces.len() == 8));
    assert!(holds_every_face(&library, 32));
}

#[test]
fn a_thick_walls_end_is_one_section() {
    let library = drawn(|s| {
        pilasters(s, 4);
        for i in 0..4 {
            let a = 2.5 * i as f32;
            s.wall_y(-0.5, [a, a + 2.5], [0.0, 3.0], false, STONE);
        }
    });
    assert_eq!(library.modules.len(), 4);
    assert!(library.modules.iter().all(|m| m.solid == Solid::Thick));
    let joins: Vec<&Join> = library.modules.iter().flat_map(known).collect();
    assert_eq!(joins.len(), 6);
    // The front's end and the back's.
    assert!(
        joins
            .iter()
            .all(|j| j.segments.len() == 2 && (j.length - 6.0).abs() < 1e-3)
    );
}

#[test]
fn a_doorway_is_one_module_with_its_reveal() {
    let library = drawn(|s| s.doorway());
    assert_eq!(roles(&library), [Role::Doorway, Role::Wall, Role::Wall]);
    let door = of_role(&library, Role::Doorway)[0];
    // Over the opening, both jambs and the head.
    assert_eq!(door.faces.len(), 8);
    assert!(is_size(door, [1.5, 0.5, 3.0]) || is_size(door, [0.5, 1.5, 3.0]));
    assert!(door.solid.has_body());
    let way = door.door.unwrap();
    assert_eq!((way.size.width, way.size.height), (1.5, 2.0));
    // Its sill lies where the portal's does.
    let sill = door.placed.point(way.sill);
    assert!(length(sub(sill, [3.75, -0.5, 0.0])) < 1e-3, "{sill:?}");
    assert!(door.placed.vector(way.through)[1].abs() > 0.999);
    assert_eq!(known(door).len(), 2);
    assert_eq!(library.grouping.door_cuts, 2);
}

#[test]
fn a_pier_is_whole_with_its_top() {
    let library = drawn(|s| s.block([0.0, 2.0], [0.0, 2.0], [0.0, 4.0], STONE));
    let m = only(&library);
    assert_eq!((m.role, m.solid), (Role::Buttress, Solid::Thick));
    assert_eq!((m.faces.len(), library.grouping.piers), (10, 1));
}

#[test]
fn a_block_closed_on_all_sides_is_closed() {
    let library = drawn(|s| {
        s.block([0.0, 2.0], [0.0, 2.0], [0.0, 4.0], STONE);
        s.ceiling([0.0, 2.0], [0.0, 2.0], 0.0, STONE);
    });
    let m = only(&library);
    assert_eq!((m.solid, m.joins.len()), (Solid::Closed, 0));
}

#[test]
fn a_slab_keeps_its_underside() {
    let library = drawn(|s| {
        s.floor([0.0, 12.0], [0.0, 3.0], 1.0, STONE);
        s.ceiling([0.0, 12.0], [0.0, 3.0], 0.5, STONE);
    });
    let m = only(&library);
    assert_eq!((m.role, m.solid), (Role::Bridge, Solid::Thick));
}

#[test]
fn a_floor_lies_square_however_its_triangles_run() {
    let library = drawn(|s| {
        s.floor([0.0, 4.0], [0.0, 4.0], 0.0, STONE);
        // The same turned by 3-4-5's angle.
        s.quad(
            [
                [20.0, 0.0, 0.0],
                [23.2, 2.4, 0.0],
                [20.8, 5.6, 0.0],
                [17.6, 3.2, 0.0],
            ],
            STONE,
        );
    });
    for m in &library.modules {
        assert!(is_size(m, [4.0, 4.0, 0.0]), "{:?}", m.size());
    }
    assert!(same_angle(library.modules[1].placed.turn, [0.8, 0.6]));
    assert_eq!(library.kinds.len(), 1);
}

#[test]
fn a_flight_of_stairs_keeps_its_side() {
    for side in [STONE, OTHER_STONE] {
        let library = drawn(|s| {
            s.steps(8);
            for i in 0..8 {
                let x = 0.5 * i as f32;
                let top = 0.25 * (i + 1) as f32;
                s.wall_y(0.0, [x, x + 0.5], [0.0, top], false, side);
            }
        });
        let m = only(&library);
        assert_eq!((m.role, m.faces.len()), (Role::Stairs, 48));
    }
}

#[test]
fn a_strip_joins_what_it_touches_or_is_counted() {
    let alone = drawn(|s| s.floor([0.0, 8.0], [0.0, 0.3], 0.0, STONE));
    assert!(alone.modules.is_empty());
    assert_eq!(alone.grouping.lone, 1);

    let lit = drawn(|s| {
        s.wall_y(0.0, [0.0, 8.0], [0.0, 3.0], true, STONE);
        s.wall_y(0.0, [0.0, 8.0], [3.0, 3.2], true, LAMP);
    });
    let m = only(&lit);
    assert_eq!((m.role, m.light), (Role::Wall, Light::Strip));
}

#[test]
fn a_glowing_strip_is_built_in_what_it_touches_most() {
    // The strip runs along the plain wall; a cap of the wall's other
    // material only touches the strip's end.
    let library = drawn(|s| {
        s.wall_y(0.0, [0.0, 8.0], [0.0, 3.0], true, STONE);
        s.wall_y(0.0, [0.0, 8.0], [3.0, 3.2], true, LAMP);
        s.wall_x(8.0, [-0.4, 0.0], [3.0, 3.2], true, OTHER_STONE);
    });
    let m = only(&library);
    assert_eq!((m.light, m.unlit.len()), (Light::Strip, 2));
    let named = |lit: bool| -> usize {
        (0..m.faces.len())
            .filter(|&f| m.material(f, lit).name == "lamp")
            .count()
    };
    assert_eq!((named(false), named(true)), (0, 2));
    for &face in m.unlit.keys() {
        assert_eq!(m.material(face as usize, false).name, "plain_stone");
    }
    // A join over the strip shows what is built.
    let lamp = m.materials.iter().position(|m| m.name == "lamp").unwrap();
    let mut segments = m.joins.iter().flat_map(|j| &j.segments);
    assert!(segments.all(|s| usize::from(s.material) != lamp));
}

#[test]
fn a_wide_strip_and_a_lamp_alone_are_panels_and_a_small_lamp_is_not() {
    let light = |high: f32| {
        let library = drawn(move |s| {
            s.wall_y(0.0, [0.0, 12.0], [0.0, 3.0], true, STONE);
            s.wall_y(0.0, [0.0, 12.0], [3.0, 3.0 + high], true, LAMP);
        });
        only(&library).light
    };
    assert_eq!((light(0.2), light(1.0)), (Light::Strip, Light::Panel));
    let alone = drawn(|s| s.floor([0.0, 1.5], [0.0, 1.5], 0.0, LAMP));
    assert_eq!(only(&alone).light, Light::Panel);

    let fitted = drawn(|s| {
        for (x, low) in [([0.0, 4.0], STONE), ([4.0, 5.0], LAMP), ([5.0, 9.0], STONE)] {
            s.wall_y(0.0, x, [0.0, 1.0], true, low);
            s.wall_y(0.0, x, [1.0, 3.0], true, STONE);
        }
    });
    let m = only(&fitted);
    assert_eq!((m.light, m.unlit.len()), (Light::Fixture, 0));
}

#[test]
fn an_object_is_one_module_as_often_as_it_is_placed() {
    let mut sketch = Sketch::new();
    sketch.part = Part::Object(5);
    sketch.block([0.0, 9.0], [0.0, 2.0], [0.0, 4.0], STONE);
    sketch.structure.times.insert(5, 7);
    let library = sketch.library();
    assert_eq!(only(&library).times, 7);
    assert_eq!((library.kinds[0].modules, library.kinds[0].times), (1, 7));
}

#[test]
fn ground_and_other_builders_are_across_a_join_and_in_no_module() {
    let library = drawn(|s| {
        s.wall_y(0.0, [0.0, 8.0], [0.0, 3.0], true, STONE);
        s.floor([0.0, 8.0], [0.0, 2.0], 0.0, ROCK);
        s.ceiling([0.0, 8.0], [0.0, 2.0], 3.0, PANEL);
    });
    let m = only(&library);
    let has = |across: Across| m.joins.iter().filter(|j| j.across == across).count();
    assert_eq!((has(Across::Ground), has(Across::LeftOut)), (1, 1));
    // Its two ends share no corner.
    assert_eq!(has(Across::Open), 2);
}

#[test]
fn an_angle_used_three_times_is_one_of_the_styles() {
    let walls = |count: usize| {
        drawn(move |s| {
            let mut p = [0.0, 0.0f32];
            for i in 0..count {
                let d = if i % 2 == 0 { [4.0, 0.0] } else { [3.2, 2.4] };
                let q = [p[0] + d[0], p[1] + d[1]];
                s.quad(
                    [
                        [p[0], p[1], 0.0],
                        [q[0], q[1], 0.0],
                        [q[0], q[1], 3.0],
                        [p[0], p[1], 3.0],
                    ],
                    STONE,
                );
                p = q;
            }
        })
    };
    let four = walls(4);
    assert_eq!(four.modules.len(), 4);
    // Turned the one way seen from one side and the other from the other.
    assert_eq!(four.turns.len(), 3);
    assert_eq!(four.turns[0].turn, [1.0, 0.0]);
    for turn in [[0.8, 0.6], [0.6, 0.8]] {
        assert!(
            four.turns
                .iter()
                .any(|t| same_angle(t.turn, turn) && t.joins == 3)
        );
    }
    assert_eq!(walls(3).turns.len(), 1);
}

#[test]
fn the_same_level_gives_the_same_modules() {
    let mut sketch = Sketch::new();
    sketch.room([0.0, 8.0], [0.0, 6.0], [0.0, 3.0]);
    let first = sketch.library();
    assert_eq!(first.modules, sketch.library().modules);
    assert!(first.modules.iter().all(|m| first.module(&m.id) == Some(m)));
    let names =
        |l: &Library| -> BTreeSet<ModuleId> { l.modules.iter().map(|m| m.id.clone()).collect() };
    let mut turned = sketch.structure.clone();
    turned.faces.reverse();
    let turned = Library::read(&STYLE, &[turned], &Settings::default()).unwrap();
    assert_eq!(names(&turned), names(&first));
}
