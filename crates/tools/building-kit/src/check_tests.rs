use super::*;
use crate::fixtures::{Sketch, drawn, full_set, one_room};
use crate::generate;
use crate::geom::Transform;
use crate::modules::ModuleId;
use crate::plan::{Floor, Roof, Room};

/// `plan` with the pieces that fill it.
fn filled(mut plan: Plan, library: &Library) -> Plan {
    plan.pieces = generate(&plan, library).unwrap().placed;
    plan
}

fn found(plan: &Plan, library: &Library) -> Vec<Finding> {
    let found = check(plan, library, &Limits::default()).unwrap();
    for f in &found {
        assert!(f.says.ends_with('.') && f.at.iter().all(|x| x.is_finite()));
    }
    found
}

fn troubles(found: &[Finding]) -> Vec<Trouble> {
    let mut out: Vec<Trouble> = found.iter().map(|f| f.trouble).collect();
    out.dedup();
    out
}

fn way(between: [&str; 2], at: Vec2, width: f32) -> Doorway {
    Doorway {
        floor: 0,
        between: between.map(String::from),
        at,
        width,
        height: 2.0,
    }
}

/// A hall 10 by 7.5 with a way out.
fn hall() -> Plan {
    let mut plan = one_room(10.0, 7.5);
    plan.doorways
        .push(way(["Hall", "outside"], [3.25, 0.0], 1.5));
    plan
}

#[test]
fn a_room_that_is_whole_has_nothing_wrong() {
    let library = full_set();
    assert_eq!(found(&filled(hall(), &library), &library), []);
}

#[test]
fn a_piece_taken_away_leaves_a_gap() {
    let library = drawn(Sketch::plain_set);
    let mut plan = filled(one_room(10.0, 7.5), &library);
    let is_wall = |p: &crate::Placed| p.closes == "Ground floor, Hall, wall 3";
    let gone = plan.pieces.iter().position(is_wall).unwrap();
    plan.pieces.remove(gone);
    let found = found(&plan, &library);
    assert_eq!(troubles(&found), [Trouble::Gap]);
    let says = &found[0].says;
    assert!(
        says.starts_with("Ground floor, Hall, wall 3, has a gap "),
        "{says}"
    );
    assert!((found[0].at[1] - 7.5).abs() < 1e-3);
}

#[test]
fn a_doorway_must_be_there_and_let_a_person_through() {
    let library = full_set();
    let plan = filled(hall(), &library);
    let is_door = |p: &crate::Placed| p.closes.starts_with("Doorway");
    let door = plan.pieces.iter().position(is_door).unwrap();

    // Something stands across it.
    let mut blocked = plan.clone();
    let wall = plan.pieces.iter().find(|p| p.closes.contains("wall 1"));
    let mut wall = wall.unwrap().clone();
    let size = library.module(&wall.module).unwrap().size();
    let from = wall.at.offset[0];
    wall.at.offset[0] = 3.25;
    assert!(size[0].max(size[1]) >= 1.0 && from != 3.25);
    blocked.pieces.push(wall);
    let says = found(&blocked, &library);
    assert_eq!(troubles(&says), [Trouble::Doorway, Trouble::Unreachable]);
    assert!(
        says[0]
            .says
            .starts_with("The doorway between Hall and outside is")
    );
    assert_eq!(says[1].says, "Hall cannot be reached from outside.");

    // And nothing at all stands there: a person gets in, but not through a
    // doorway.
    let mut missing = plan.clone();
    missing.pieces.remove(door);
    let says = found(&missing, &library);
    assert!(says.iter().all(|f| f.trouble != Trouble::Unreachable));
    let door = says.iter().find(|f| f.trouble == Trouble::Doorway).unwrap();
    assert!(door.says.contains("is missing"), "{}", door.says);
    assert_eq!(door.at, [3.25, 0.0, 0.0]);

    // It is 1.5 wide.
    let wide = Limits {
        width: 1.6,
        ..Limits::default()
    };
    let says = check(&plan, &library, &wide).unwrap();
    assert_eq!(
        says[0].says,
        "The doorway between Hall and outside is 1.50 wide, and a person needs 1.60."
    );
    let tall = Limits {
        height: 2.5,
        ..Limits::default()
    };
    let says = check(&plan, &library, &tall).unwrap();
    assert!(says[0].says.contains("is blocked, or lower than the 2.50"));
}

#[test]
fn a_room_without_a_way_in_is_found() {
    let library = full_set();
    let mut plan = hall();
    plan.floors[0].rooms.push(Room {
        name: "Store".into(),
        outline: vec![[10.0, 0.0], [15.0, 0.0], [15.0, 7.5], [10.0, 7.5]],
        roof: Roof::Closed,
    });
    let says = found(&filled(plan.clone(), &library), &library);
    let shut: Vec<&str> = says
        .iter()
        .filter(|f| f.trouble == Trouble::Unreachable)
        .map(|f| f.says.as_str())
        .collect();
    assert_eq!(shut, ["Store cannot be reached from outside."]);

    plan.doorways
        .push(way(["Hall", "Store"], [10.0, 3.25], 1.5));
    let says = found(&filled(plan, &library), &library);
    assert!(
        says.iter().all(|f| f.trouble != Trouble::Unreachable),
        "{says:?}"
    );
}

fn upstairs() -> Plan {
    let mut plan = hall();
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

fn on_stairs(found: &[Finding]) -> Vec<&Finding> {
    found
        .iter()
        .filter(|f| matches!(f.trouble, Trouble::Stairs | Trouble::Unreachable))
        .collect()
}

#[test]
fn stairs_lead_up_unless_they_end_short_or_are_blocked() {
    let library = full_set();
    let plan = filled(upstairs(), &library);
    let stairs = plan
        .pieces
        .iter()
        .position(|p| p.closes.starts_with("Stairs"));
    let stairs = stairs.unwrap();
    // No slab is laid over them.
    let says = found(&plan, &library);
    assert!(on_stairs(&says).is_empty(), "{says:?}");

    let mut missing = plan.clone();
    missing.pieces.remove(stairs);
    let says = found(&missing, &library);
    let says: Vec<&str> = on_stairs(&says).iter().map(|f| f.says.as_str()).collect();
    assert_eq!(
        says,
        [
            "The stairs from Hall to Terrace are missing: none start there.",
            "Terrace cannot be reached from outside."
        ]
    );

    let mut low = plan.clone();
    let stairs = low
        .pieces
        .iter()
        .position(|p| p.closes.starts_with("Stairs"));
    low.pieces[stairs.unwrap()].at.offset[2] -= 0.5;
    let says = found(&low, &library);
    let short = &on_stairs(&says)[0].says;
    assert!(
        short.ends_with("they end 3.0 up, and the floor is 3.5 up."),
        "{short}"
    );

    // A slab half a unit over the middle steps.
    let mut under = plan.clone();
    let slab = plan
        .pieces
        .iter()
        .find(|p| p.closes.contains("Hall, floor"));
    let mut slab = slab.unwrap().clone();
    slab.at.offset = [4.5, 4.0, 2.25];
    under.pieces.push(slab);
    let says = found(&under, &library);
    let says = &on_stairs(&says)[0].says;
    assert!(
        says.contains("are blocked: there is less than 0.95"),
        "{says}"
    );
}

#[test]
fn a_wall_across_a_room_cuts_it_up() {
    let library = full_set();
    let mut plan = filled(hall(), &library);
    // The far wall again, 2.5 units from the doorway.
    let far = |p: &&crate::Placed| p.closes == "Ground floor, Hall, wall 3";
    let mut across: Vec<crate::Placed> = plan.pieces.iter().filter(far).cloned().collect();
    for p in &mut across {
        p.at.offset[1] -= 5.0;
    }
    let names: Vec<String> = across.iter().map(|p| p.module.to_string()).collect();
    plan.pieces.extend(across);
    let says = found(&plan, &library);
    assert_eq!(troubles(&says), [Trouble::Blocked], "{says:?}");
    let by = says[0]
        .says
        .strip_suffix(" stands between the doorway to outside and the rest of Hall.");
    assert!(
        by.is_some_and(|by| names.iter().any(|n| n == by)),
        "{}",
        says[0].says
    );
}

#[test]
fn a_piece_of_another_style_and_too_many_faces_are_found() {
    let library = full_set();
    let mut plan = filled(hall(), &library);
    let few = Limits {
        faces: 10,
        ..Limits::default()
    };
    let says = check(&plan, &library, &few).unwrap();
    assert_eq!(troubles(&says), [Trouble::Faces]);
    assert!(
        says[0].says.contains("faces, and may have 10."),
        "{}",
        says[0].says
    );

    plan.pieces.push(crate::Placed {
        module: ModuleId("lockout.m1".into()),
        at: Transform::default(),
        closes: String::new(),
        locked: false,
        lit: false,
    });
    let says = found(&plan, &library);
    assert_eq!(troubles(&says), [Trouble::OtherStyle]);
    assert_eq!(
        says[0].says,
        "lockout.m1 is not in Invented, and a building has one style."
    );
}

#[test]
fn a_triangle_is_cut_to_a_box() {
    let face = [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 4.0, 0.0]];
    let room = |low: f32, high: f32| [[f32::NEG_INFINITY, low, -1.0], [f32::INFINITY, high, 1.0]];
    assert_eq!(within(&face, &room(-1.0, 9.0)), Some([0.0, 4.0]));
    assert_eq!(within(&face, &room(1.0, 2.0)), Some([0.0, 3.0]));
    assert_eq!(within(&face, &room(5.0, 6.0)), None);
    assert!(crosses(&face, [1.0, 1.0], [-0.5, 0.5]));
    assert!(!crosses(&face, [3.0, 3.0], [-0.5, 0.5]) && !crosses(&face, [1.0, 1.0], [0.5, 1.0]));
}
