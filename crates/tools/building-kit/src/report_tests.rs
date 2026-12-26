use super::*;
use crate::fixtures::{OTHER_STONE, ROCK, STONE, Sketch, drawn};

fn room() -> Library {
    drawn(|s| s.room([0.0, 8.0], [0.0, 6.0], [0.0, 3.0]))
}

fn report(library: &Library) -> Report {
    let tries = try_edges(library, &picks(library, usize::MAX));
    assert_eq!(tries.counted(), tries.asked);
    Report::new(library, tries)
}

#[test]
fn a_room_knows_and_finds_every_neighbour() {
    let r = report(&room());
    assert_eq!(r.pieces, 6);
    let known = Edges {
        known: 24,
        ..Edges::default()
    };
    assert_eq!(r.edges, known);
    let all_first = Tries {
        asked: 24,
        first: 24,
        ..Tries::default()
    };
    assert_eq!(r.tries, all_first);
    let roles: Vec<(Role, usize)> = r.roles.iter().map(|r| (r.role, r.count)).collect();
    assert_eq!(roles, [(Role::Wall, 4), (Role::Floor, 1), (Role::Roof, 1)]);
    assert_eq!(r.tees, Tees::default());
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

/// A floor 8 by `deep` with a wall 4 wide along half of its long side.
fn half_walled(deep: f32) -> Report {
    report(&drawn(|s| {
        s.floor([0.0, 4.0], [0.0, deep], 0.0, STONE);
        s.floor([4.0, 8.0], [0.0, deep], 0.0, STONE);
        s.wall_y(0.0, [0.0, 4.0], [0.0, 3.0], true, OTHER_STONE);
    }))
}

#[test]
fn a_neighbour_longer_than_the_edge_is_refused_and_says_why() {
    // From the wall, every side of the floor is too long.
    let r = half_walled(6.0);
    assert_eq!((r.tries.asked, r.tries.first), (2, 1));
    let too_long = BTreeMap::from([("too long".to_string(), 1)]);
    assert_eq!(r.tries.refused, too_long);
    let line = format!("    {:<23}1\n", "too long");
    assert!(r.to_string().contains(&line), "{r}");
}

#[test]
fn a_neighbour_that_fits_only_by_another_edge_is_counted_elsewhere() {
    // The floor's long side is too long for the wall; its short side fits,
    // a quarter turn from how it stood.
    let half = Tries {
        asked: 2,
        first: 1,
        elsewhere: 1,
        ..Tries::default()
    };
    assert_eq!(half_walled(4.0).tries, half);
}

#[test]
fn a_neighbour_at_an_odd_angle_is_counted_as_one() {
    let r = report(&drawn(|s| {
        s.wall_y(0.0, [0.0, 4.0], [0.0, 3.0], true, STONE);
        s.quad(
            [
                [7.2, -2.4, 0.0],
                [4.0, 0.0, 0.0],
                [4.0, 0.0, 3.0],
                [7.2, -2.4, 3.0],
            ],
            OTHER_STONE,
        );
    }));
    assert_eq!(r.edges.known, 2);
    let odd = BTreeMap::from([("stood at an odd angle".to_string(), 2)]);
    assert_eq!(r.tries.refused, odd);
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
    assert_eq!(r.edges.open, 12);
}

#[test]
fn picks_and_pictures_are_spread_and_never_repeat() {
    assert_eq!(spread(3, 10).collect::<Vec<_>>(), [0, 1, 2]);
    assert_eq!(spread(10, 2).collect::<Vec<_>>(), [2, 7]);
    assert_eq!(spread(0, 5).count(), 0);
    let library = room();
    assert_eq!(picks(&library, 5).len(), 5);

    let mut shown = typical(&library, 40);
    assert_eq!(library.pieces[shown[0]].role, Role::Wall);
    shown.sort_unstable();
    assert_eq!(shown, [0, 1, 2, 3, 4, 5]);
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
    let long = |i: usize| length(floors.pieces[i].size());
    assert!(shown.windows(2).all(|w| long(w[0]) <= long(w[1])));
}

#[test]
fn guesses_are_listed_with_their_area() {
    // "plain_stone" has no word for either kind; "rough_rock" has.
    let r = report(&drawn(|s| {
        s.floor([0.0, 4.0], [0.0, 4.0], 0.0, STONE);
        s.floor([10.0, 12.0], [0.0, 1.0], 0.0, ROCK);
    }));
    let guess = Guess {
        name: "plain_stone".into(),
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
        sum.add(&try_edges(&library, part));
    }
    assert_eq!(sum, try_edges(&library, &all));
}
