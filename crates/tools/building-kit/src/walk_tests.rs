use super::*;
use crate::fixtures::{box_stand, one_room};
use crate::need::needs;

fn doorway(at: Vec3) -> Entry {
    Entry {
        room: (0, 0),
        at,
        name: "the doorway to outside".into(),
    }
}

/// What cuts up a room 10 by 7.5 with a doorway in the middle of its first
/// wall, with `boxes` standing in it.
fn cut(boxes: &[[Vec3; 2]]) -> Option<Cut> {
    let plan = one_room(10.0, 7.5);
    let needs = needs(&plan);
    let stands: Vec<Stand> = boxes
        .iter()
        .map(|[low, high]| box_stand(&needs, *low, *high, ""))
        .collect();
    let entries = [doorway([5.0, 0.0, 0.0])];
    let grounds = grounds(&plan, &needs, &stands, &entries, &Limits::default());
    let mut cuts = cuts(&grounds, &entries);
    assert!(cuts.len() < 2);
    cuts.pop()
}

#[test]
fn an_empty_room_is_one_part() {
    let plan = one_room(10.0, 7.5);
    let ground = Ground::new(&plan, (0, 0), &needs(&plan), &[], &Limits::default());
    assert_eq!(ground.counts, [0, 80 * 60]);
    assert_eq!(ground.main, 1);
    assert_eq!(ground.part_at([5.0, 0.0, 0.0]), 1);
    // Too far from the room to be a way into it.
    assert_eq!(ground.part_at([5.0, -2.0, 0.0]), 0);
    assert_eq!(cut(&[]), None);
}

#[test]
fn a_wall_across_the_room_cuts_it_unless_a_person_gets_by() {
    let wall = |x: [f32; 2], z: [f32; 2]| [[x[0], 2.0, z[0]], [x[1], 2.2, z[1]]];
    let whole = Cut {
        entry: 0,
        by: Some(0),
    };
    assert_eq!(cut(&[wall([0.0, 10.0], [0.0, 3.0])]), Some(whole));
    // Low enough to get over, or high enough to go under.
    assert_eq!(cut(&[wall([0.0, 10.0], [0.0, 0.5])]), None);
    assert_eq!(cut(&[wall([0.0, 10.0], [1.0, 3.0])]), None);
    // A way through as wide as a person, and one that is not.
    let left = wall([0.0, 4.6], [0.0, 3.0]);
    assert_eq!(cut(&[left, wall([5.2, 10.0], [0.0, 3.0])]), None);
    let narrow = cut(&[left, wall([5.0, 10.0], [0.0, 3.0])]).unwrap();
    assert!(narrow.by.is_some());
}

#[test]
fn a_room_in_three_parts_is_cut_up_though_the_doorway_leads_to_the_largest() {
    let wall = |x: f32| [[x, 0.0, 0.0], [x + 0.01, 7.5, 3.0]];
    let found = cut(&[wall(3.0), wall(7.0)]).unwrap();
    assert_eq!(found.entry, 0);
    assert!(found.by.is_some());
    // One small part shut off is not the room cut up.
    assert_eq!(cut(&[wall(9.0)]), None);
}

#[test]
fn a_shape_is_near_what_is_in_it_and_beside_it() {
    let square = [
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 2.0, 0.0],
        [0.0, 2.0, 0.0],
    ];
    assert!(is_near(&square, [1.0, 1.0], 0.1));
    assert!(is_near(&square, [2.1, 1.0], 0.2) && !is_near(&square, [2.3, 1.0], 0.2));
    let line = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
    assert!(is_near(&line, [1.0, 0.1], 0.2));
    assert!(!is_near(&line, [1.0, 0.5], 0.2) && !is_near(&line, [3.0, 0.0], 0.2));
}
