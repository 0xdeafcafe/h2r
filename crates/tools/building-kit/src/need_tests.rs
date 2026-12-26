use super::*;
use crate::fixtures::one_room;

fn square(x: [f32; 2], z: [f32; 2], y: f32, towards: bool) -> [Stood; 2] {
    let [a, b] = if towards { [x[1], x[0]] } else { x };
    let p = [[a, y, z[0]], [b, y, z[0]], [b, y, z[1]], [a, y, z[1]]];
    [[p[0], p[1], p[2]], [p[0], p[2], p[3]]]
}

#[test]
fn a_room_needs_its_walls_a_floor_and_a_ceiling() {
    let mut plan = one_room(4.0, 3.0);
    let inside = needs(&plan);
    let names: Vec<&str> = inside.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names[0], "Ground floor, Hall, wall 1");
    assert_eq!(
        names[4..],
        ["Ground floor, Hall, floor", "Ground floor, Hall, ceiling"]
    );
    let areas: Vec<f32> = inside
        .iter()
        .map(|n| n.cells.count() as f32 * CELL * CELL)
        .collect();
    assert_eq!(areas, [12.0, 9.0, 12.0, 9.0, 12.0, 12.0]);
    assert_eq!(inside[5].origin[2], 3.0);

    // From outside there is the slab's edge too, and the top.
    plan.outside = true;
    let all = needs(&plan);
    assert_eq!(all.iter().filter(|n| n.outside).count(), 5);
    let wall = all
        .iter()
        .find(|n| n.outside && n.what == What::Wall)
        .unwrap();
    assert_eq!((wall.size, wall.out), ([4.0, 3.5], [0.0, -1.0, 0.0]));
    let top = all
        .iter()
        .find(|n| n.outside && n.what == What::Floor)
        .unwrap();
    assert_eq!(top.origin[2], 3.5);
}

#[test]
fn a_wall_between_rooms_is_not_seen_from_outside() {
    let mut plan = one_room(4.0, 3.0);
    plan.outside = true;
    let mut other = plan.floors[0].rooms[0].clone();
    other.name = "Side".into();
    other.outline = vec![[4.0, 1.0], [6.0, 1.0], [6.0, 3.0], [4.0, 3.0]];
    plan.floors[0].rooms.push(other);
    plan.check().unwrap();
    let all = needs(&plan);
    let of = |name: &str| all.iter().find(|n| n.name == name);
    // The hall's right wall shows only its first unit.
    let right = of("Ground floor, Hall, wall 2 from outside").unwrap();
    assert_eq!(right.cells.count(), 4 * 14);
    let [x, y, _] = right.point([2.9, 0.0, 0.0]);
    assert!((x - 4.0).abs() < 1e-5 && (y - 0.1).abs() < 1e-5);
    assert!(right.cells.get(11, 0) && !right.cells.get(0, 0));
    assert!(of("Ground floor, Side, wall 4 from outside").is_none());
}

#[test]
fn a_roof_may_be_open_or_have_a_gap() {
    let mut plan = one_room(10.0, 10.0);
    plan.floors[0].rooms[0].roof = Roof::Open;
    assert!(needs(&plan).iter().all(|n| n.what != What::Ceiling));
    plan.floors[0].rooms[0].roof = Roof::Gap;
    let all = needs(&plan);
    let roof = all.iter().find(|n| n.what == What::Ceiling).unwrap();
    assert_eq!(roof.cells.count(), 40 * 40 - 16 * 16);
    assert!(!roof.cells.get(20, 20) && roof.cells.get(2, 20));
}

#[test]
fn only_faces_near_a_sheet_that_look_out_of_it_close_it() {
    let plan = one_room(4.0, 3.0);
    let wall = &needs(&plan)[0];
    assert_eq!(wall.out, [0.0, 1.0, 0.0]);
    let closed = |faces: &[Stood]| {
        let mut on = wall.sheet();
        wall.draw(faces, &mut on);
        on.count()
    };
    let (x, z) = ([0.0, 2.0], [0.0, 3.0]);
    assert_eq!(closed(&square(x, z, 0.0, true)), 8 * 12);
    // Its back, one a little in front, and one across the room.
    assert_eq!(closed(&square(x, z, 0.0, false)), 0);
    assert_eq!(closed(&square(x, z, 0.8, true)), 8 * 12);
    assert_eq!(closed(&square(x, z, 2.9, true)), 0);
}

#[test]
fn a_way_through_need_not_be_closed() {
    let plan = one_room(4.0, 3.0);
    let mut wall = needs(&plan).swap_remove(0);
    wall.open_way([1.0, 0.0], [2.5, 2.0]);
    assert_eq!(wall.cells.count(), 16 * 12 - 6 * 8);
    assert!(wall.is_in_way([0.0, 0.0], [1.5, 3.0]));
    assert!(!wall.is_in_way([0.0, 0.0], [1.0, 3.0]) && !wall.is_in_way([0.0, 2.0], [4.0, 3.0]));
}
