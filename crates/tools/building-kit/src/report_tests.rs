use super::*;
use crate::fixtures::{LAMP, OTHER_STONE, ROCK, STONE, Sketch, drawn};

fn room() -> Library {
    drawn(|s| s.room([0.0, 8.0], [0.0, 6.0], [0.0, 3.0]))
}

fn report(library: &Library) -> Report {
    let tries = try_joins(library, &picks(library, usize::MAX));
    assert_eq!(tries.counted(), tries.asked);
    Report::new(library, tries)
}

#[test]
fn a_room_knows_and_finds_every_neighbour() {
    let r = report(&room());
    assert_eq!((r.surfaces, r.modules, r.unlit, r.glows), (6, 6, 0, 0));
    let known = Sides {
        known: 24,
        ..Sides::default()
    };
    assert_eq!(r.sides, known);
    assert_eq!((r.tries.asked, r.tries.first), (24, 24));
    // The other pair of walls fits wherever a wall does.
    assert!(r.tries.with_choice > 0 && r.tries.choices >= r.tries.with_choice);
    let roles: Vec<(Role, usize)> = r.roles.iter().map(|r| (r.role, r.count)).collect();
    assert_eq!(roles, [(Role::Wall, 4), (Role::Floor, 1), (Role::Roof, 1)]);
    assert_eq!(r.tees, Tees::default());
}

#[test]
fn repeats_and_bodies_are_counted() {
    let r = report(&room());
    assert_eq!((r.repeats.kinds, r.repeats.repeated), (4, 2));
    assert_eq!(r.repeats.modules, 4);
    // The larger of two that repeat as often comes first.
    let most = &r.repeats.most;
    assert_eq!((most.len(), most[0].times), (2, 2));
    assert!(length(most[0].size) > length(most[1].size));
    let shells = r.solids.iter().find(|s| s.solid == Solid::Shell).unwrap();
    assert_eq!(shells.modules, 6);
    assert!((shells.area - 1.0).abs() < 1e-5);
    assert!(r.roles.iter().all(|row| row.solid == 0));
}

/// Two walls side by side over one wall, all facing +y.
fn split_wall(s: &mut Sketch, below: u16) {
    s.wall_y(0.0, [0.0, 8.0], [0.0, 1.5], true, below);
    s.wall_y(0.0, [0.0, 3.0], [1.5, 3.0], true, STONE);
    s.wall_y(0.0, [3.0, 8.0], [1.5, 3.0], true, STONE);
}

#[test]
fn a_t_junction_that_cuts_a_wall_is_counted() {
    let tees = drawn(|s| split_wall(s, STONE)).tees;
    assert_eq!((tees.edges, tees.cuts), (2, 1));
    assert!((tees.length - 8.0).abs() < 1e-3 && (tees.cut_length - 8.0).abs() < 1e-3);
}

#[test]
fn a_t_junction_where_the_level_is_cut_anyway_cuts_nothing_more() {
    let materials = drawn(|s| split_wall(s, OTHER_STONE)).tees;
    assert_eq!((materials.edges, materials.cuts), (2, 0));
    // One floor edge under two walls' edges: a valley.
    let valley = drawn(|s| {
        s.floor([0.0, 8.0], [0.0, 4.0], 0.0, STONE);
        s.wall_y(0.0, [0.0, 3.0], [0.0, 3.0], true, STONE);
        s.wall_y(0.0, [3.0, 8.0], [0.0, 3.0], true, STONE);
    })
    .tees;
    assert_eq!((valley.edges, valley.cuts), (2, 0));
}

#[test]
fn t_junctions_are_found_far_from_the_origin_and_millimetres_off() {
    // At 900 units a world position is good to about 0.0001.
    let far = |off: f32| {
        drawn(move |s| {
            let y = 900.0;
            s.wall_y(y, [900.0, 908.0], [0.0, 1.5], true, STONE);
            s.wall_y(y + off, [900.0, 903.0], [1.5 + off, 3.0], true, STONE);
            s.wall_y(y + off, [903.0, 908.0], [1.5 + off, 3.0], true, STONE);
        })
        .tees
        .edges
    };
    assert_eq!(far(0.0), 2);
    // Two thousandths of a unit is 6 mm.
    assert_eq!(far(0.002), 2);
    assert_eq!(far(0.2), 0);
}

#[test]
fn strips_and_panels_are_counted_apart() {
    let r = report(&drawn(|s| {
        s.wall_y(0.0, [0.0, 8.0], [0.0, 3.0], true, STONE);
        s.wall_y(0.0, [0.0, 8.0], [3.0, 3.2], true, LAMP);
        s.floor([20.0, 26.0], [0.0, 2.0], 0.0, LAMP);
    }));
    assert_eq!((r.modules, r.unlit, r.glows), (2, 1, 1));
    let text = r.to_string();
    assert!(text.contains("  unlit strip     1\n") && text.contains("  refused, glows  1\n"));
}

/// Walls 4 long in a row, each at an angle of 3-4-5 to the last.
fn bent(count: usize) -> Report {
    report(&drawn(|s| {
        let mut p = [0.0, 0.0f32];
        for i in 0..count {
            let d = if i % 2 == 0 { [4.0, 0.0] } else { [3.2, 2.4] };
            let q = [p[0] + d[0], p[1] + d[1]];
            let [a, b] = [p, q].map(|p| [p[0], p[1], 0.0]);
            let up = |v: Vec3| [v[0], v[1], 3.0];
            s.quad([a, b, up(b), up(a)], STONE);
            p = q;
        }
    }))
}

#[test]
fn a_neighbour_at_an_angle_is_found_when_the_style_uses_it() {
    let four = bent(4);
    assert_eq!((four.tries.asked, four.tries.first), (6, 6));
    let two = bent(2);
    let odd = BTreeMap::from([("at an angle used once or twice".to_string(), 2)]);
    assert_eq!((two.tries.asked, &two.tries.refused), (2, &odd));
    let line = format!("    {:<32}2\n", "at an angle used once or twice");
    assert!(two.to_string().contains(&line), "{two}");
}

#[test]
fn sizes_are_the_smallest_middle_and_largest() {
    let r = report(&drawn(|s| {
        for (x, side) in [(0.0, 4.0), (20.0, 1.0), (40.0, 2.0)] {
            s.floor([x, x + side], [0.0, side], 0.0, STONE);
        }
    }));
    let floors = &r.roles[0];
    let square = |side: f32| [side, side, 0.0];
    assert_eq!((floors.role, floors.count), (Role::Floor, 3));
    assert_eq!(floors.smallest, square(1.0));
    assert_eq!(floors.middle, square(2.0));
    assert_eq!(floors.largest, square(4.0));
    // 16 of the 21 square units are in the largest.
    assert_eq!(floors.half_area, square(4.0));
    // A floor's rim hangs together: one join.
    assert_eq!(r.sides.open, 3);
}

#[test]
fn picks_and_pictures_are_spread_and_never_repeat() {
    assert_eq!(spread(3, 10).collect::<Vec<_>>(), [0, 1, 2]);
    assert_eq!(spread(10, 2).collect::<Vec<_>>(), [2, 7]);
    assert_eq!(spread(0, 5).count(), 0);
    let library = room();
    assert_eq!(picks(&library, 5).len(), 5);

    let mut shown = typical(&library, 40);
    assert_eq!(library.modules[shown[0]].role, Role::Wall);
    // No kind twice.
    let kinds = |shown: &[usize]| -> BTreeSet<usize> {
        shown.iter().map(|&i| library.modules[i].kind).collect()
    };
    assert_eq!((shown.len(), kinds(&shown).len()), (4, 4));
    shown = most_repeated(&library, 10);
    assert_eq!((shown.len(), kinds(&shown).len()), (2, 2));
}

#[test]
fn places_a_role_cannot_fill_go_to_the_others() {
    let floors = drawn(|s| {
        for i in 0..30 {
            let (x, long) = (10.0 * i as f32, 2.0 + 0.1 * i as f32);
            s.floor([x, x + long], [0.0, 2.0], 0.0, STONE);
        }
    });
    let shown = typical(&floors, 20);
    assert_eq!(shown.len(), 20);
    let long = |i: usize| length(floors.modules[i].size());
    assert!(shown.windows(2).all(|w| long(w[0]) <= long(w[1])));
}

#[test]
fn guesses_are_listed_with_their_area() {
    // "temple_plain" has no word for any kind; "rough_rock" has.
    let r = report(&drawn(|s| {
        s.floor([0.0, 4.0], [0.0, 4.0], 0.0, OTHER_STONE);
        s.floor([10.0, 12.0], [0.0, 1.0], 0.0, ROCK);
    }));
    let guess = Guess {
        name: "temple_plain".into(),
        kind: MaterialKind::Built,
        area: 16.0,
    };
    assert_eq!(r.guessed, [guess]);
}

#[test]
fn parts_of_a_count_add_up_to_the_whole() {
    let library = room();
    let all = picks(&library, usize::MAX);
    let mut sum = Tries::default();
    for part in all.chunks(7) {
        sum.add(&try_joins(&library, part));
    }
    assert_eq!(sum, try_joins(&library, &all));
}
