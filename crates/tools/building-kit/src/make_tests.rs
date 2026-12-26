use super::*;
use crate::Trouble;
use crate::fixtures::{STONE, Sketch, drawn, full_set, one_room};
use crate::modules::ModuleId;
use crate::plan::{Floor, Roof, Room};

fn plain() -> Library {
    drawn(Sketch::plain_set)
}

fn roles(library: &Library, b: &Building, role: Role) -> usize {
    b.placed
        .iter()
        .filter(|p| library.module(&p.module).unwrap().role == role)
        .count()
}

#[test]
fn a_room_is_filled_with_pieces_that_met() {
    let library = plain();
    let b = generate(&one_room(10.0, 7.5), &library).unwrap();
    assert_eq!(b.gaps, []);
    // Four bays along each long wall and three along each short one, each
    // against the next as in the level.
    assert_eq!(roles(&library, &b, Role::Wall), 14);
    assert_eq!(b.seams, []);
    assert!(b.placed.iter().all(|p| !p.locked && !p.closes.is_empty()));
}

#[test]
fn a_seed_gives_one_building_and_others_differ() {
    let library = full_set();
    let mut plan = one_room(10.0, 7.5);
    let own = generate(&plan, &library).unwrap();
    assert_eq!(own, generate(&plan, &library).unwrap());
    let others = vary(&plan, &library, 3).unwrap();
    assert_eq!(others.len(), 3);
    for (i, (seed, b)) in others.iter().enumerate() {
        assert_ne!(b.placed, own.placed);
        assert!(others[..i].iter().all(|(_, o)| o.placed != b.placed));
        plan.seed = *seed;
        assert_eq!(&generate(&plan, &library).unwrap(), b);
    }
}

#[test]
fn what_no_piece_closes_is_a_gap() {
    // 7 is two bays and 2 more. Slabs run half a unit under the walls.
    let b = generate(&one_room(10.0, 7.0), &plain()).unwrap();
    let mut where_: Vec<&str> = b.gaps.iter().map(|g| g.closes.as_str()).collect();
    where_.sort_unstable();
    assert_eq!(
        where_,
        ["Ground floor, Hall, wall 2", "Ground floor, Hall, wall 4"]
    );
    for g in &b.gaps {
        // The side of a pier on the next wall may close the last of it.
        assert!(
            (1.5..=2.0).contains(&g.size[0]) && g.size[1] == 3.0,
            "{g:?}"
        );
        let end = " by 3.0, and the narrowest wall of Invented is 2.5.";
        assert!(
            g.why.starts_with("This is ") && g.why.ends_with(end),
            "{}",
            g.why
        );
    }
}

#[test]
fn a_pier_stands_over_a_gap() {
    let library = drawn(|s| {
        s.plain_set();
        s.block([0.0, 2.3], [0.0, 0.6], [0.0, 3.5], STONE);
    });
    let b = generate(&one_room(10.0, 7.0), &library).unwrap();
    assert_eq!(b.gaps, []);
    assert!(roles(&library, &b, Role::Buttress) >= 2);
}

fn with_doorway(at: Vec2, width: f32) -> Plan {
    let mut plan = one_room(10.0, 7.5);
    plan.doorways.push(Doorway {
        floor: 0,
        between: ["Hall".into(), "outside".into()],
        at,
        width,
        height: 2.0,
    });
    plan
}

#[test]
fn a_doorway_goes_where_it_is_asked_for() {
    let library = full_set();
    let b = generate(&with_doorway([3.25, 0.0], 1.5), &library).unwrap();
    let door = b
        .placed
        .iter()
        .find(|p| p.closes == "Doorway between Hall and outside")
        .unwrap();
    let way = library.module(&door.module).unwrap().door.unwrap();
    let sill = door.at.point(way.sill);
    assert!(
        (sill[0] - 3.25).abs() < 1e-3 && sill[2].abs() < 1e-3,
        "{sill:?}"
    );
    let wall: Vec<&Gap> = b
        .gaps
        .iter()
        .filter(|g| g.closes.contains("wall"))
        .collect();
    assert!(wall.is_empty(), "{wall:?}");
}

#[test]
fn a_doorway_no_piece_has_is_a_gap_that_says_so() {
    let b = generate(&with_doorway([5.0, 0.0], 3.0), &full_set()).unwrap();
    let gap = b
        .gaps
        .iter()
        .find(|g| g.closes.starts_with("Doorway"))
        .unwrap();
    assert_eq!(gap.size, [3.0, 2.0]);
    assert_eq!(
        (gap.outline[0], gap.outline[2]),
        ([3.5, 0.0, 0.0], [6.5, 0.0, 2.0])
    );
    assert_eq!(gap.at, [5.0, 0.0, 1.0]);
    assert!(
        gap.why.contains("The largest is 1.5 by 2.0."),
        "{}",
        gap.why
    );
}

#[test]
fn a_locked_piece_stays() {
    let library = full_set();
    let mut plan = one_room(10.0, 7.5);
    let mut pieces = generate(&plan, &library).unwrap().placed;
    let kept = pieces.len() / 2;
    pieces[kept].locked = true;
    plan.pieces = pieces;
    plan.seed = 99;
    let b = generate(&plan, &library).unwrap();
    assert_eq!(b.placed[0], plan.pieces[kept]);
    assert_eq!(b.placed.iter().filter(|p| p.locked).count(), 1);

    plan.pieces[kept].module = ModuleId("invented.m0".into());
    let why = generate(&plan, &library).unwrap_err().to_string();
    assert_eq!(why, "A locked piece, invented.m0, is not in Invented.");
}

#[test]
fn a_strip_turned_on_stays_on() {
    let library = plain();
    let mut plan = one_room(10.0, 7.5);
    plan.pieces = generate(&plan, &library).unwrap().placed;
    plan.pieces[3].lit = true;
    let b = generate(&plan, &library).unwrap();
    assert_eq!(b.placed, plan.pieces);
}

#[test]
fn a_roof_gap_stays_open() {
    let library = plain();
    let mut plan = one_room(10.0, 7.5);
    plan.floors[0].rooms[0].roof = Roof::Gap;
    let b = generate(&plan, &library).unwrap();
    // The middle 4 by 3.
    let over = |p: &Vec3| p[2] > 2.9 && (p[0] - 5.0).abs() < 1.9 && (p[1] - 3.75).abs() < 1.4;
    for p in &b.placed {
        let index = library.modules.iter().position(|m| m.id == p.module);
        let stand = Stand::new(&library, index.unwrap(), p.clone());
        let [low, high] = stand.bounds;
        let apart = high[0] < 3.2 || low[0] > 6.8 || high[1] < 2.4 || low[1] > 5.1;
        assert!(
            high[2] < 2.9 || stand.role == Role::Wall || apart,
            "{:?}",
            stand.bounds
        );
        assert!(!stand.faces.iter().flatten().any(over));
    }
}

#[test]
fn a_narrow_room_stays_open_to_walk_through() {
    // Bays with a pier that leaves less than a person's width in a room 2
    // wide.
    let mut set = Sketch::new();
    set.plain_set();
    set.doorway();
    let (high, y) = ([0.0, 3.0], 70.0);
    set.wall_y(y, [0.0, 2.0], high, true, STONE);
    set.wall_x(2.0, [y, y + 1.6], high, false, STONE);
    set.wall_y(y + 1.6, [2.0, 2.5], high, true, STONE);
    set.wall_x(2.5, [y, y + 1.6], high, true, STONE);
    set.wall_y(y - 0.5, [0.0, 2.5], high, false, STONE);
    let library = set.library();

    let mut plan = one_room(10.0, 2.0);
    plan.doorways.push(Doorway {
        floor: 0,
        between: ["Hall".into(), "outside".into()],
        at: [3.25, 0.0],
        width: 1.5,
        height: 2.0,
    });
    for seed in 0..12 {
        plan.seed = seed;
        plan.pieces = generate(&plan, &library).unwrap().placed;
        let found = crate::check(&plan, &library, &Limits::default()).unwrap();
        let shut = |t| matches!(t, Trouble::Blocked | Trouble::Crowded | Trouble::Doorway);
        let shut: Vec<_> = found.iter().filter(|f| shut(f.trouble)).collect();
        assert!(shut.is_empty(), "seed {seed}: {shut:?}");
    }
}

fn two_storeys(height: f32) -> Plan {
    let mut plan = one_room(10.0, 7.5);
    plan.floors[0].height = height;
    plan.floors.push(Floor {
        name: "First floor".into(),
        height: 3.5,
        rooms: vec![Room {
            name: "Terrace".into(),
            outline: plan.floors[0].rooms[0].outline.clone(),
            roof: Roof::Open,
        }],
    });
    plan.stairs.push(Stairs {
        floor: 0,
        from: "Hall".into(),
        to: "Terrace".into(),
        at: [1.0, 4.0],
        toward: [1.0, 0.0],
    });
    plan
}

#[test]
fn stairs_reach_the_next_storey_and_leave_it_open() {
    let library = full_set();
    let b = generate(&two_storeys(3.5), &library).unwrap();
    let stairs = b.placed.iter().find(|p| p.closes.starts_with("Stairs"));
    let stairs = stairs.unwrap();
    let forms = Forms::new(&library);
    let foot = forms.flights[0].foot;
    let foot = stairs.at.point([foot[0], foot[1], 0.0]);
    assert!(length(sub(foot, [1.0, 4.0, 0.0])) < 1e-3, "{foot:?}");
    // Nothing is asked for over the last steps, where a head would be.
    let over = |g: &Gap| (g.at[0] - 7.0).abs() < 0.5 && (g.at[1] - 4.0).abs() < 0.5;
    assert!(
        !b.gaps
            .iter()
            .any(|g| g.closes.contains("ceiling") && over(g))
    );
}

#[test]
fn stairs_that_do_not_reach_say_how_far_they_go() {
    let b = generate(&two_storeys(5.0), &full_set()).unwrap();
    let gap = b
        .gaps
        .iter()
        .find(|g| g.closes == "Stairs from Hall to Terrace")
        .unwrap();
    assert_eq!(
        gap.why,
        "No stairs of Invented climb 5.0 units. The nearest climb 3.5."
    );
}

#[test]
fn another_styles_plan_is_refused() {
    let mut plan = one_room(10.0, 7.5);
    plan.style = "delta-stone".into();
    let why = generate(&plan, &plain()).unwrap_err().to_string();
    assert_eq!(
        why,
        "The plan is for delta-stone, and these pieces are invented."
    );
}

#[test]
fn luck_is_even_and_the_same_each_time() {
    let all: Vec<f32> = (0..1000).map(|i| roll(&[7, i])).collect();
    assert!(all.iter().all(|x| (0.0..1.0).contains(x)));
    let mean = all.iter().sum::<f32>() / 1000.0;
    assert!((mean - 0.5).abs() < 0.05);
    assert_eq!(roll(&[7, 3]), all[3]);
    assert_ne!(roll(&[3, 7]), all[3]);
}
