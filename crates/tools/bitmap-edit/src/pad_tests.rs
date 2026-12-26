use super::*;

#[test]
fn a_pixel_beside_known_ones_stands_for_the_nearest() {
    let mut known = vec![false; 8];
    known[1] = true;
    known[6] = true;
    let home = homes(8, 1, &known, 2, false);
    assert_eq!(home, [1, 1, 1, 1, 6, 6, 6, 6]);
    let near = homes(8, 1, &known, 1, false);
    assert_eq!(near, [1, 1, 1, NONE, NONE, 6, 6, 6]);
    assert_eq!(homes(4, 1, &[false; 4], 3, false), [NONE; 4]);
}

#[test]
fn edges_meet_when_the_picture_tiles() {
    let known = [true, false, false, false, false, false];
    assert_eq!(homes(6, 1, &known, 1, true), [0, 0, NONE, NONE, NONE, 0]);
    assert_eq!(apart(6, 1, 5, 0, true), (1, 0));
    assert_eq!(apart(6, 1, 0, 5, true), (-1, 0));
    assert_eq!(apart(6, 1, 5, 0, false), (-5, 0));
}

#[test]
fn clear_pixels_take_the_colour_beside_them_and_stay_clear() {
    let mut px: Vec<u8> = [
        [200u8, 10, 10, 255],
        [0, 0, 0, 0],
        [0, 0, 0, 0],
        [0, 0, 0, 0],
    ]
    .concat();
    spread_colour(4, 1, &mut px, 2).unwrap();
    assert_eq!(px[4..8], [200, 10, 10, 0]);
    assert_eq!(px[8..12], [200, 10, 10, 0]);
    assert_eq!(px[12..], [0, 0, 0, 0], "past the rings");
    assert_eq!(px[..4], [200, 10, 10, 255]);
    assert!(spread_colour(4, 2, &mut px, 2).is_err());
}
