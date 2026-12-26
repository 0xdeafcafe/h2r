use super::*;
use crate::fixtures::{box_stand, one_room};
use crate::need::needs;

const FIRST: &str = "Ground floor, Hall, wall 1";
const LAST: &str = "Ground floor, Hall, wall 4";

/// What two boxes from the floor up share in a room 10 by 7.5 whose first
/// wall is on y 0 and last on x 0.
fn shares(a: ([f32; 2], [f32; 2], &str), b: ([f32; 2], [f32; 2], &str)) -> Vec<Crowd> {
    let needs = needs(&one_room(10.0, 7.5));
    let stands = [a, b]
        .map(|(x, y, closes)| box_stand(&needs, [x[0], y[0], 0.0], [x[1], y[1], 3.0], closes));
    crowds(&needs, &stands)
}

#[test]
fn deep_piers_run_into_each_other_in_a_corner() {
    let found = shares(
        ([0.0, 1.0], [0.0, 1.5], FIRST),
        ([0.0, 1.5], [0.0, 1.0], LAST),
    );
    let [only] = &found[..] else {
        panic!("{found:?}")
    };
    assert_eq!(only.stands, [0, 1]);
    assert_eq!((only.at, only.size), ([0.5, 0.5, 0.25], [1.0, 1.0]));
}

#[test]
fn what_meets_in_a_corner_does_not() {
    // Pilasters of two walls.
    let small = shares(
        ([0.0, 0.5], [0.0, 0.3], FIRST),
        ([0.0, 0.3], [0.0, 0.5], LAST),
    );
    assert_eq!(small, []);
    // A deep pier beside a flat wall with a back, which stands behind it.
    let beside = shares(
        ([0.0, 0.5], [0.0, 1.5], FIRST),
        ([-0.5, 0.0], [0.0, 7.5], LAST),
    );
    assert_eq!(beside, []);
    // Two pieces of one wall are a seam's matter.
    let row = shares(
        ([0.0, 2.0], [0.0, 1.0], FIRST),
        ([1.0, 3.0], [0.0, 1.0], FIRST),
    );
    assert_eq!(row, []);
}

#[test]
fn a_piece_is_of_the_wall_it_was_put_there_for() {
    let needs = needs(&one_room(10.0, 7.5));
    let wall = |closes: &str| {
        // Its side covers more of the last wall than its front of the first.
        let pier = box_stand(&needs, [0.5, 0.0, 0.0], [1.0, 2.0, 3.0], closes);
        let names: Vec<&str> = pier.on.iter().map(|&n| needs[n].name.as_str()).collect();
        names.join(", ")
    };
    assert_eq!(wall(FIRST), FIRST);
    assert_eq!(wall("Moved by hand"), LAST);
}
