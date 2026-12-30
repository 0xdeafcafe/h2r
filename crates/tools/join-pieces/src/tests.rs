//! Two sides joined, on invented faces. Every answer is invented too.

use crate::build::pieces;
use crate::fixtures::*;
use crate::solid::is_closed;
use crate::*;

const ALL: Ticked = Ticked { picture: true, edges: true, around: Some(2.0), materials: true };
const NONE: Ticked = Ticked { picture: false, edges: false, around: None, materials: false };

/// A shape: `what`, `from`, `to`, `size`, `material`.
type Row<'a> = (&'a str, Vec3, Vec3, [f32; 2], &'a str);

/// An answer as a model writes one.
fn answer(shapes: &[Row<'_>]) -> String {
    let shapes: Vec<_> = shapes
        .iter()
        .map(|(what, from, to, size, material)| {
            serde_json::json!({
                "what": what, "from": from, "to": to, "size": size, "slope": 0, "material": material,
            })
        })
        .collect();
    serde_json::json!({"name": "A plain bridge", "shapes": shapes}).to_string()
}

const FLOOR_ACROSS: Row<'static> =
    ("floor", [0.0; 3], [8.0, 0.0, 0.0], [3.0, 0.2], "metal_floor");

fn is_near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

/// A side with every rough `area` of it, against one other side: each must
/// give what the first gives.
fn all_the_same(skins: [Skin; 2], areas: &[Area], other: &Area) -> Join {
    let first = joined(&skins, [&areas[0], other]).unwrap();
    for area in &areas[1..] {
        let join = joined(&skins, [area, other]).unwrap();
        assert_eq!(join, first, "{area:?}");
    }
    first
}

#[test]
fn a_rough_area_finds_the_whole_open_edge() {
    let faces = |list: &[u32]| Area { faces: list.to_vec(), ..Area::default() };
    let points = |list: &[Vec3]| Area { points: list.to_vec(), ..Area::default() };
    let areas = [
        // The edge itself.
        around([-0.1, -2.0, -0.1], [0.1, 2.0, 0.1]),
        // Far too big: all of the floor and the air round it.
        around([-6.0, -4.0, -2.0], [2.0, 4.0, 3.0]),
        // A small bit of it.
        around([-0.3, 0.4, -0.1], [0.1, 0.6, 0.1]),
        // Off to one side, and nearer another edge.
        around([-1.5, 1.4, -0.1], [-1.0, 1.9, 0.1]),
        // Nowhere near the edge.
        around([-3.5, -0.5, -0.1], [-3.2, 0.5, 0.1]),
        points(&[[-0.5, 0.0, 0.1]]),
        faces(&[30, 31]),
        faces(&(0..32).collect::<Vec<_>>()),
    ];
    let join = all_the_same(platforms(0.0), &areas, &around([7.0, -1.0, -1.0], [9.0, 1.0, 1.0]));
    let [first, second] = &join.lips;
    assert_eq!((first.kind, second.kind), (Kind::Edge, Kind::Edge));
    assert!(first.is_walkable && first.ceiling.is_none());
    assert_eq!(first.out, [1.0, 0.0, 0.0]);
    let mut ends = first.line;
    ends.sort_by(|a, b| a[1].total_cmp(&b[1]));
    assert_eq!(ends, [[0.0, -2.0, 0.0], [0.0, 2.0, 0.0]]);
    assert!(is_near(join.frame.length, 8.0) && is_near(join.frame.rise, 0.0));
}

#[test]
fn a_floor_with_no_cut_is_joined_at_its_side() {
    let mut a = skin();
    block(&mut a, [-4.0, -2.0, -1.0], [0.0, 2.0, 0.0]);
    let [_, b] = platforms(0.0);
    let areas = [
        // On its top, by the side.
        around([-0.5, -1.0, -0.1], [0.1, 1.0, 0.1]),
        // On the side under it.
        around([-0.1, -0.5, -0.8], [0.1, 0.5, -0.2]),
        // Round the whole of it.
        around([-6.0, -4.0, -3.0], [2.0, 4.0, 3.0]),
        // In the middle of its top.
        around([-2.2, -0.2, -0.1], [-1.8, 0.2, 0.1]),
    ];
    let join = all_the_same([a, b], &areas, &around([7.0, -1.0, -1.0], [9.0, 1.0, 1.0]));
    assert_eq!(join.lips[0].kind, Kind::Rim);
    assert!(join.is_walked() && is_near(join.frame.length, 8.0));
    assert!(join.straight().unwrap().ends.iter().all(Meets::is_met));
}

#[test]
fn a_wall_is_joined_level_with_the_other_side() {
    let mut house = skin();
    block(&mut house, [-4.0, -4.0, 0.0], [0.0, 4.0, 10.0]);
    let mut far = skin();
    floor(&mut far, [8.0, -2.0], [12.0, 2.0], 3.0);
    let areas = [
        around([-0.1, -1.0, 1.0], [0.1, 1.0, 2.0]),
        around([-0.1, 2.0, 6.0], [0.1, 2.2, 6.2]),
        around([-1.0, -5.0, -1.0], [1.0, 5.0, 11.0]),
    ];
    let join = all_the_same([house, far], &areas, &around([7.0, -1.0, 2.0], [9.0, 1.0, 4.0]));
    let wall = &join.lips[0];
    assert_eq!(wall.kind, Kind::Wall);
    assert!(wall.line.iter().all(|p| is_near(p[0], 0.0) && is_near(p[2], 3.0)));
    assert!(!join.is_walked(), "nobody walks through a wall");
    assert!(is_near(join.frame.rise, 0.0));
}

#[test]
fn open_ground_is_joined_where_the_area_is() {
    let mut ground = skin();
    quad(&mut ground, [[-90.0, -40.0, 0.0], [0.0, -40.0, 0.0], [0.0, 40.0, 0.0], [-90.0, 40.0, 0.0]], 0);
    let [_, b] = platforms(0.0);
    let area = around([-31.0, -1.0, -0.1], [-29.0, 1.0, 0.1]);
    let join = joined(&[ground, b], [&area, &around([7.0, -1.0, -1.0], [9.0, 1.0, 1.0])]).unwrap();
    assert_eq!(join.lips[0].kind, Kind::Ground);
    assert!(join.is_walked() && (join.frame.length - 38.0).abs() < 0.5, "{}", join.frame.length);
}

#[test]
fn a_round_floor_is_joined_on_the_near_side() {
    let [_, b] = platforms(0.0);
    let areas = [
        around([-3.2, -0.2, -0.1], [-2.8, 0.2, 0.1]),
        around([-6.2, -0.2, -0.1], [-5.8, 0.2, 0.1]),
        around([-7.0, -4.0, -1.0], [1.0, 4.0, 1.0]),
    ];
    let join = all_the_same([round([-3.0, 0.0], 3.0), b], &areas, &around([7.0, -1.0, -1.0], [9.0, 1.0, 1.0]));
    let lip = &join.lips[0];
    assert_eq!(lip.kind, Kind::Edge);
    assert!(lip.out[0] > 0.99 && lip.line.iter().all(|p| p[0] > -0.6), "{lip:?}");
}

#[test]
fn only_an_area_with_no_face_in_it_is_refused() {
    let skins = platforms(0.0);
    let (edge, air) = (around([-1.0, -1.0, -1.0], [0.0, 1.0, 1.0]), around([3.0, 0.0, 5.0], [4.0, 1.0, 6.0]));
    assert_eq!(joined(&skins, [&edge, &air]), Err(Problem::Nothing(1)));
    let none = joined(&skins, [&Area::default(), &air]).unwrap_err();
    assert_eq!((none.to_string().as_str(), none), ("Nothing to join to here", Problem::Nothing(0)));
    // A number that is no face of it.
    let gone = Area { faces: vec![9000], ..Area::default() };
    assert_eq!(joined(&skins, [&gone, &air]), Err(Problem::Nothing(0)));
}

#[test]
fn two_sides_that_meet_have_nothing_between_them() {
    let (mut a, mut b) = (skin(), skin());
    floor(&mut a, [-4.0, -2.0], [0.0, 2.0], 0.0);
    floor(&mut b, [0.0, -2.0], [4.0, 2.0], 0.0);
    let areas = [around([-0.5, -1.0, -1.0], [0.0, 1.0, 1.0]), around([0.0, -1.0, -1.0], [0.5, 1.0, 1.0])];
    let why = joined(&[a, b], [&areas[0], &areas[1]]).unwrap_err().to_string();
    assert_eq!(why, "Lockout and Blackout meet there already");
}

#[test]
fn the_frame_goes_from_edge_to_edge() {
    let join = across(2.0);
    let f = &join.frame;
    assert!(is_near(f.length, 8.0) && is_near(f.rise, 2.0));
    let [from, to] = [f.world([0.0; 3]), f.world([f.length, 0.0, f.rise])];
    assert!(is_near(from[0], 0.0) && is_near(from[2], 0.0));
    assert!(is_near(to[0], 8.0) && is_near(to[2], 2.0));
    for p in [[1.0, 2.0, 3.0], [-4.0, 0.5, 0.0]] {
        let back = f.world(f.local(p));
        assert!((0..3).all(|k| is_near(back[k], p[k])));
    }
    // y is to the left of a person who walks from the first to the second.
    assert!(f.vector([0.0, 1.0, 0.0])[1] > 0.99);
}

#[test]
fn a_good_answer_is_met_at_both_ends_closed_and_worn_at_the_levels_size() {
    let join = across(0.0);
    let made = join.read(&answer(&[FLOOR_ACROSS]), &ALL).unwrap();
    assert_eq!(made.answer.name, "A plain bridge");
    assert_eq!(made.materials, [FLOOR]);
    assert_eq!((made.faces.len(), made.solids.len()), (12, 6));
    for end in made.ends {
        assert!(end.is_met() && end.short == 0.0 && end.step == 0.0, "{end:?}");
    }
    let [min, max] = made.bounds();
    assert!(is_near(min[0], 0.0) && is_near(max[0], 8.0) && is_near(max[2], 0.0) && is_near(min[2], -0.2));
    let rings: Vec<_> = made.solids.iter().map(|(ring, _)| ring.clone()).collect();
    assert!(is_closed(&rings));
    // The level lays this picture twice in a unit.
    for face in &made.faces {
        let [a, b, c] = face.corners;
        let along = |p: &building_kit::Corner, q: &building_kit::Corner| {
            let far = (0..3).map(|k| (p.position[k] - q.position[k]).powi(2)).sum::<f32>().sqrt();
            let picture = (p.uv[0] - q.uv[0]).hypot(p.uv[1] - q.uv[1]);
            (picture - 2.0 * far).abs() < 1e-2
        };
        assert!(along(&a, &b) && along(&b, &c) && along(&c, &a), "{face:?}");
    }
    // As a model wraps one it was told not to wrap.
    let wrapped = format!("Here it is:\n```json\n{}\n```", answer(&[FLOOR_ACROSS]));
    assert_eq!(join.read(&wrapped, &ALL).unwrap(), made);
}

#[test]
fn what_is_left_at_an_end_is_a_number() {
    let join = across(0.0);
    let to = |x: f32| {
        let (what, from, _, size, material) = FLOOR_ACROSS;
        join.read(&answer(&[(what, from, [x, 0.0, 0.0], size, material)]), &ALL).unwrap()
    };
    let short = to(7.1);
    assert!(short.ends[0].is_met() && !short.ends[1].is_met());
    assert!(is_near(short.ends[1].short, 0.9), "{:?}", short.ends);
    // An end that nearly reaches is taken to the edge, and one past it cut.
    for x in [7.9, 8.0, 9.5] {
        let made = to(x);
        assert!(made.ends[1].is_met() && made.bounds()[1][0] <= 8.001, "{x}: {:?}", made.ends);
    }
}

#[test]
fn what_stops_short_is_filled_to_the_edge() {
    let join = across(0.4);
    let short = answer(&[("ramp", [0.0; 3], [7.1, 0.0, 0.3], [3.0, 0.2], "metal_floor")]);
    let short = join.read(&short, &ALL).unwrap();
    assert!(!short.ends[1].is_met());
    let filled = join.filled(&short).unwrap();
    assert!(filled.ends.iter().all(Meets::is_met), "{:?}", filled.ends);
    assert_eq!(filled.answer.shapes.len(), 2);
    assert_eq!(filled.answer.shapes[1].size, [3.0, 0.2], "as wide and as thick as what it goes on from");
    assert_eq!(join.filled(&filled).unwrap(), filled, "there is nothing left to fill");
}

#[test]
fn an_answer_that_cannot_be_used_says_why() {
    let join = across(0.0);
    let bar = |to: Vec3, material: &'static str| answer(&[("floor", [0.0; 3], to, [3.0, 0.2], material)]);
    let many = answer(&vec![FLOOR_ACROSS; MAX_SHAPES + 1]);
    let bad: [(String, &str); 9] = [
        ("I would rather not".into(), "not the JSON"),
        (r#"{"name": "x"}"#.into(), "no list of shapes"),
        (r#"{"name": "x", "shapes": []}"#.into(), "no shapes"),
        (answer(&[("door", [0.0; 3], [8.0, 0.0, 0.0], [3.0, 0.2], "metal_floor")]), "\"door\""),
        (r#"{"shapes": [{"what": "floor", "from": [0, 0], "to": [8, 0, 0], "size": [3, 1]}]}"#.into(), "three numbers for \"from\""),
        (many, "81 shapes, and 80 is the most"),
        (bar([8.0, 0.0, 0.0], "gold"), "\"gold\", which is not one of this level's materials"),
        (bar([40.0, 0.0, 0.0], "metal_floor"), "Shape 1, a floor, is out of bounds: x of \"to\" is 40.0"),
        (bar([0.001, 0.0, 0.0], "metal_floor"), "long"),
    ];
    for (text, said) in bad {
        let why = join.read(&text, &ALL).unwrap_err();
        assert!(why.contains(said), "{why}");
    }
    // With the names left out nobody is held to them.
    assert!(join.read(&bar([8.0, 0.0, 0.0], "gold"), &NONE).is_ok());
    assert!(Join::again("It has no shapes").starts_with("That cannot be used: It has no shapes."));
}

#[test]
fn a_person_can_walk_across_or_it_is_refused() {
    let join = across(0.0);
    let wall = |a: f32, b: f32| ("wall", [4.0, a, 0.0], [4.0, b, 0.0], [0.2, 2.0], "metal_floor");
    let refused = |shapes: &[Row<'_>]| join.read(&answer(shapes), &ALL).unwrap_err();

    let why = refused(&[FLOOR_ACROSS, wall(-3.0, 3.0)]);
    assert!(why.starts_with("A person gets 3.") && why.ends_with("shape 2, a wall, is in the way"), "{why}");
    assert!(join.read(&answer(&[FLOOR_ACROSS, wall(-2.0, -0.5), wall(0.5, 2.0)]), &ALL).is_ok(), "a doorway");

    let roof = ("roof", [0.0, 0.0, 0.5], [8.0, 0.0, 0.5], [3.0, 0.2], "metal_floor");
    assert_eq!(refused(&[FLOOR_ACROSS, roof]), "Shape 2, a roof, blocks the way in from Lockout");
    assert_eq!(refused(&[roof]), "There is no floor to walk on from Lockout to Blackout");

    let low = ("floor", [0.0, 0.0, -1.0], [8.0, 0.0, -1.0], [3.0, 0.2], "metal_floor");
    assert_eq!(refused(&[low]), "The floor is 1.0 below the edge of Lockout");

    let half = |from: f32, to: f32| ("floor", [from, 0.0, 0.0], [to, 0.0, 0.0], [3.0, 0.2], "metal_floor");
    assert!(refused(&[half(0.0, 3.0), half(5.0, 8.0)]).contains("the floor stops"));
}

#[test]
fn a_climb_is_walked_until_it_is_too_steep() {
    let made = across(2.0).straight().unwrap();
    assert_eq!(made.answer.shapes[0].what, What::Ramp);
    assert!(made.ends.iter().all(|e| e.is_met() && e.step == 0.0), "{:?}", made.ends);
    let why = across(9.0).straight().unwrap_err();
    assert_eq!(why, "Shape 1, a ramp, climbs at 48 degrees, and 45 is the most a person walks");
}

#[test]
fn straight_across_carries_on_what_both_sides_have() {
    let open = across(0.0).straight().unwrap();
    assert_eq!(open.answer.shapes.len(), 1);
    let join = corridors();
    assert!(join.lips.iter().all(|l| l.ceiling.is_some_and(|c| is_near(c, 2.0))), "{:?}", join.lips);
    let made = join.straight().unwrap();
    let whats: Vec<What> = made.answer.shapes.iter().map(|s| s.what).collect();
    assert_eq!(whats, [What::Floor, What::Wall, What::Wall, What::Roof]);
    assert_eq!(made.materials, [FLOOR, WALL], "each wears what its side does");
    assert!(made.ends.iter().all(Meets::is_met));
}

#[test]
fn a_window_opens_the_wall_it_is_in() {
    let join = corridors();
    let text = answer(&[
        FLOOR_ACROSS,
        ("wall", [0.0, -1.4, 0.0], [8.0, -1.4, 0.0], [0.2, 2.0], "metal_panel"),
        ("window", [2.0, -1.4, 0.5], [4.0, -1.4, 0.5], [0.05, 1.0], "blue_glass"),
    ]);
    let made = join.read(&text, &ALL).unwrap();
    assert_eq!(made.materials, [FLOOR, WALL, GLASS]);
    let all = pieces(&made.answer, &join.frame, &join.materials);
    let walls: Vec<_> = all.iter().filter(|p| p.what == What::Wall).collect();
    assert_eq!((all.len(), walls.len()), (6, 4));
    let volume: f32 = walls.iter().map(|p| p.solid.volume()).sum();
    assert!((volume - (8.0 * 0.2 * 2.0 - 2.0 * 0.2)).abs() < 1e-2, "{volume}");
    assert!(all.iter().all(|p| p.solid.volume() > 0.0 && is_closed(&p.solid.sides)));
}

#[test]
fn only_what_is_ticked_is_in_the_question() {
    let join = across(0.0);
    let bare = join.question("a wide bridge with rails", 0, &NONE);
    for there in ["a wide bridge with rails", APPROACHES[0], "x 8.00"] {
        assert!(bare.contains(there), "{there}\n{bare}");
    }
    let parts = ["The points of both edges", "Points of the level near them", "The picture", "metal_floor"];
    for part in parts {
        assert!(!bare.contains(part), "{part}\n{bare}");
        assert!(join.question("", 1, &ALL).contains(part), "{part}");
    }
    assert_eq!(join.counts(&NONE), Counts::default());
    assert!(join.points(&NONE).is_empty());
    let all = join.counts(&ALL);
    assert_eq!(join.points(&ALL).len(), all.edges + all.around);
    assert_eq!((all.edges, all.materials), (32, 1));
    assert!(join.counts(&Ticked { around: Some(1.0), ..ALL }).around < all.around);
    // Neither the files' names nor where in the level it is.
    assert!(!join.question("", 0, &ALL).contains("scenarios"));
    assert_eq!(join.schema(&ALL)["properties"]["shapes"]["items"]["properties"]["material"]["enum"][0], "metal_floor");
}

#[test]
fn no_more_points_go_than_the_most() {
    let dense = |from: f32| {
        let mut out = skin();
        for i in 0..10 {
            for j in 0..80 {
                let (x, y) = (from + 0.5 * i as f32, -20.0 + 0.5 * j as f32);
                quad(&mut out, [[x, y, 0.0], [x + 0.5, y, 0.0], [x + 0.5, y + 0.5, 0.0], [x, y + 0.5, 0.0]], 0);
            }
        }
        out
    };
    let areas = [around([-0.5, -1.0, -0.1], [0.1, 1.0, 0.1]), around([7.9, -1.0, -0.1], [8.5, 1.0, 0.1])];
    let join = joined(&[dense(-5.0), dense(8.0)], [&areas[0], &areas[1]]).unwrap();
    let most = Ticked { around: Some(500.0), ..ALL };
    let counts = join.counts(&most);
    assert_eq!((counts.edges, counts.around), (MAX_EDGE_POINTS, MAX_AROUND));
    let near = |p: &Vec3| (p[0] > -MAX_DISTANCE - 5.01 && p[0] < 13.01 + MAX_DISTANCE) && p[1].abs() < 20.01;
    assert!(join.points(&most).iter().all(near));
}
