use super::*;
use crate::fixtures::one_room;

const TEMPLE: &str = "
version: 1
style: delta-stone
seed: 4117
floors:
  - name: Ground floor
    height: 4
    rooms:
      - name: Entrance
        outline: [[0, 0], [6, 0], [6, 5], [0, 5]]
      - name: Great hall
        outline: [[6, 0], [18, 0], [18, 10], [6, 10]]
        roof: gap
  - name: First floor
    height: 4
    rooms:
      - name: Terrace
        outline: [[6, 0], [18, 0], [18, 10], [6, 10]]
        roof: open
doorways:
  - floor: 0
    between: [Entrance, Great hall]
    at: [6, 2.5]
    width: 2
    height: 2.5
  - floor: 0
    between: [Entrance, outside]
    at: [3, 0]
    width: 2
    height: 2.5
stairs:
  - floor: 0
    from: Great hall
    to: Terrace
    at: [8, 5]
    toward: [1, 0]
weathering:
  weathered: 0.65
  collapsed: 0.2
pieces:
  - module: 05a_deltaapproach.m0123456789abcdef
    at:
      turn: [0, 1]
      offset: [6, 2.5, 0]
    closes: Doorway between Entrance and Great hall
    locked: true
";

fn temple() -> Plan {
    Plan::parse(TEMPLE).unwrap()
}

/// The sentence for a plan changed so that it cannot be built.
fn refused(change: impl FnOnce(&mut Plan)) -> String {
    let mut plan = temple();
    change(&mut plan);
    let why = plan.check().unwrap_err().to_string();
    assert!(why.ends_with('.') && !why.contains('\u{2014}'), "{why}");
    why
}

#[test]
fn a_plan_reads_and_writes_the_same() {
    let plan = temple();
    assert_eq!((plan.grid, plan.slab, plan.outside), (0.5, 0.5, true));
    assert_eq!(plan.floors[0].rooms[0].roof, Roof::Closed);
    assert!(plan.pieces[0].locked && !plan.pieces[0].lit);
    assert!(!plan.pieces[0].at.mirror);
    let text = plan.to_yaml().unwrap();
    assert_eq!(Plan::parse(&text).unwrap(), plan);
    assert_eq!(text, Plan::parse(&text).unwrap().to_yaml().unwrap());
    // What is off is not written.
    assert!(!text.contains("lit"));
}

#[test]
fn storeys_stand_on_each_other() {
    let plan = temple();
    assert_eq!([0, 1, 2].map(|f| plan.level(f)), [0.0, 4.0, 8.0]);
}

#[test]
fn a_word_it_does_not_know_is_refused() {
    let text = TEMPLE.replace("seed: 4117", "seed: 4117\nboxes: true");
    assert!(
        Plan::parse(&text)
            .unwrap_err()
            .to_string()
            .contains("boxes")
    );
}

#[test]
fn a_plan_that_cannot_be_built_says_why() {
    assert_eq!(
        refused(|p| p.floors[0].rooms[1].outline[0] = [5.0, 0.0]),
        "Entrance and Great hall overlap."
    );
    assert_eq!(
        refused(|p| p.doorways[0].at = [6.0, 7.0]),
        "The doorway at 6, 7 is not on a wall between Entrance and Great hall."
    );
    // A wall with a room behind it does not lead out.
    let out = refused(|p| p.doorways[1].at = [6.0, 2.5]);
    assert!(out.contains("between Entrance and outside"), "{out}");
    assert!(refused(|p| p.floors[0].rooms[0].outline[1] = [6.1, 0.0]).contains("grid of 0.5"));
    // Two corners the wrong way round.
    assert!(refused(|p| p.floors[1].rooms[0].outline.swap(1, 2)).contains("do not cross"));
    assert!(refused(|p| p.doorways[0].height = 3.8).contains("must fit a storey of 3.5"));
    assert!(refused(|p| p.stairs[0].to = "Cellar".into()).contains("one storey apart"));
    assert!(refused(|p| p.stairs[0].at = [3.0, 3.0]).contains("not in Great hall"));
    assert!(refused(|p| p.floors[0].rooms[1].name = "Entrance".into()).contains("no two the same"));
    assert!(refused(|p| p.weathering.collapsed = 2.0).contains("from 0 to 1"));
    assert!(refused(|p| p.floors.clear()).contains("no room"));
    assert!(refused(|p| p.version = 9).contains("version 9"));
}

#[test]
fn rooms_side_by_side_do_not_overlap_and_share_a_wall() {
    let plan = temple();
    let rooms = &plan.floors[0].rooms;
    let (a, b) = (rooms[0].sides(), rooms[1].sides());
    // Entrance's right side, 5 long, against the hall's left, 10 long.
    assert_eq!(a[1].shared(&b[3]), Some([0.0, 5.0]));
    assert_eq!(b[3].shared(&a[1]), Some([5.0, 10.0]));
    assert_eq!(a[0].shared(&b[0]), None);
}

#[test]
fn an_outline_may_run_either_way() {
    let mut plan = one_room(4.0, 3.0);
    let ring = plan.floors[0].rooms[0].ring();
    plan.floors[0].rooms[0].outline.reverse();
    assert!(plan.check().is_ok());
    let turned = plan.floors[0].rooms[0].ring();
    assert!(twice_area(&ring) > 0.0 && twice_area(&turned) > 0.0);
}

#[test]
fn a_point_is_in_a_polygon_or_not() {
    let l = [
        [0.0, 0.0],
        [4.0, 0.0],
        [4.0, 2.0],
        [2.0, 2.0],
        [2.0, 4.0],
        [0.0, 4.0],
    ];
    assert!(holds(&l, [1.0, 3.0]) && holds(&l, [3.0, 1.0]));
    assert!(!holds(&l, [3.0, 3.0]) && !holds(&l, [5.0, 1.0]));
}

/// A hall and a store beside it, a doorway between them.
fn hall_and_store() -> Plan {
    let mut plan = crate::fixtures::one_room(10.0, 7.5);
    plan.floors[0].rooms.push(Room {
        name: "Store".into(),
        outline: vec![[10.0, 0.0], [15.0, 0.0], [15.0, 7.5], [10.0, 7.5]],
        roof: Roof::Closed,
    });
    plan.doorways.push(Doorway {
        floor: 0,
        between: ["Hall".into(), "Store".into()],
        at: [10.0, 3.0],
        width: 1.5,
        height: 2.0,
    });
    plan
}

#[test]
fn a_wall_moves_with_the_room_behind_it_and_its_doorway() {
    let plan = hall_and_store();
    let moved = plan.move_wall(0, 0, 1, 2.0).unwrap();
    assert_eq!(
        moved.floors[0].rooms[0].outline,
        [[0.0, 0.0], [12.0, 0.0], [12.0, 7.5], [0.0, 7.5]]
    );
    assert_eq!(
        moved.floors[0].rooms[1].outline,
        [[12.0, 0.0], [15.0, 0.0], [15.0, 7.5], [12.0, 7.5]]
    );
    assert_eq!(moved.doorways[0].at, [12.0, 3.0]);
    assert_eq!(moved.move_wall(0, 0, 1, -2.0).unwrap(), plan);

    // The far wall is the hall's alone.
    let taller = plan.move_wall(0, 0, 2, 1.0).unwrap();
    assert_eq!(taller.floors[0].rooms[0].outline[2], [10.0, 8.5]);
    assert_eq!(taller.floors[0].rooms[1], plan.floors[0].rooms[1]);
    // Off the grid, and through the wall behind it.
    assert!(plan.move_wall(0, 0, 1, 0.3).is_err());
    assert!(plan.move_wall(0, 0, 1, 6.0).is_err());
    assert!(plan.move_wall(0, 0, 9, 1.0).is_err() && plan.move_wall(3, 0, 0, 1.0).is_err());
}
