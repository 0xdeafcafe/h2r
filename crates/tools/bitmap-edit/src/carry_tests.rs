use super::*;

const W: u32 = 16;

/// A picture where every pixel is another colour.
fn picture() -> Vec<u8> {
    (0..W * W).flat_map(|n| [(n % W * 16) as u8, (n / W * 16) as u8, 7, 255]).collect()
}

fn at(rgba: &[u8], x: u32, y: u32) -> [u8; 4] {
    let n = (y * W + x) as usize * 4;
    rgba[n..n + 4].try_into().unwrap()
}

/// The two triangles of a square, its corners put through `to`; in pixels.
fn square([x, y, s]: [f32; 3], to: impl Fn([f32; 2]) -> [f32; 2]) -> Vec<Moved> {
    let corners = [[x, y], [x + s, y], [x + s, y + s], [x, y + s]];
    let share = |p: [f32; 2]| p.map(|v| v / W as f32);
    [[0, 1, 2], [0, 2, 3]]
        .iter()
        .map(|t| Moved { was: t.map(|n| share(corners[n])), now: t.map(|n| share(to(corners[n]))) })
        .collect()
}

fn go(rgba: &[u8], moved: &[Moved], stay: &[[[f32; 2]; 3]], room: u32) -> Carried {
    carry(W, W, rgba, moved, stay, room, Holds::Colours).unwrap()
}

#[test]
fn a_move_by_whole_pixels_copies_them_and_leaves_what_was_there() {
    let was = picture();
    let done = go(&was, &square([1.0, 1.0, 4.0], |[x, y]| [x + 8.0, y + 6.0]), &[], 0);
    assert_eq!(done.kept, 0);
    for y in 0..W {
        for x in 0..W {
            let moved = (9..13).contains(&x) && (7..11).contains(&y);
            let from = if moved { at(&was, x - 8, y - 6) } else { at(&was, x, y) };
            assert_eq!(at(&done.rgba, x, y), from, "{x} {y}");
        }
    }
}

#[test]
fn past_an_edge_it_goes_round() {
    let was = picture();
    let done = go(&was, &square([1.0, 1.0, 4.0], |[x, y]| [x + 13.0, y]), &[], 0);
    assert_eq!(at(&done.rgba, 14, 1), at(&was, 1, 1));
    assert_eq!(at(&done.rgba, 0, 1), at(&was, 3, 1), "its third pixel is on the next copy");
}

#[test]
fn a_quarter_turn_and_a_mirror_are_exact() {
    let was = picture();
    let turned = go(&was, &square([0.0, 0.0, 4.0], |[x, y]| [12.0 - y, x + 8.0]), &[], 0);
    assert_eq!(at(&turned.rgba, 11, 8), at(&was, 0, 0));
    assert_eq!(at(&turned.rgba, 8, 11), at(&was, 3, 3));
    let over = go(&was, &square([0.0, 0.0, 4.0], |[x, y]| [12.0 - x, y]), &[], 0);
    assert_eq!(at(&over.rgba, 11, 2), at(&was, 0, 2));
}

#[test]
fn smaller_is_the_mean_of_what_it_shows() {
    let was = picture();
    let done = go(&was, &square([0.0, 0.0, 4.0], |[x, y]| [x * 0.5 + 8.0, y * 0.5]), &[], 0);
    assert_eq!(at(&done.rgba, 8, 0), [8, 8, 7, 255], "of 0 and 16 each way");
}

#[test]
fn what_other_faces_show_is_not_painted_over_nor_beside_them() {
    let was = picture();
    let their = square([10.0, 4.0, 4.0], |p| p);
    let stay: Vec<_> = their.iter().map(|m| m.was).collect();
    let done = go(&was, &square([0.0, 4.0, 4.0], |[x, y]| [x + 8.0, y]), &stay, 2);
    assert_eq!(done.kept, 8, "two columns of four");
    assert_eq!(at(&done.rgba, 9, 5), at(&was, 1, 5));
    assert_eq!(at(&done.rgba, 10, 5), at(&was, 10, 5));
    assert_eq!(at(&done.rgba, 7, 5), at(&was, 0, 5), "a ring round it has its nearest");
    assert_eq!(at(&done.rgba, 6, 5), at(&was, 0, 5));
    assert_eq!(at(&done.rgba, 5, 5), at(&was, 5, 5));
    assert_eq!(at(&done.rgba, 10, 3), at(&was, 10, 3), "not beside theirs");
}

#[test]
fn bumps_turn_with_the_face_and_go_over_with_a_mirror() {
    // One that leans to the right.
    let leans = [218u8, 128, 218, 255];
    let was: Vec<u8> = leans.repeat((W * W) as usize);
    let bumps = |moved: &[Moved]| at(&carry(W, W, &was, moved, &[], 0, Holds::Bumps).unwrap().rgba, 10, 10);
    let near = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2);
    let turned = bumps(&square([0.0, 0.0, 4.0], |[x, y]| [12.0 - y, x + 8.0]));
    assert!(near(turned, [128, 218, 218, 255]), "right goes down with a turn clockwise: {turned:?}");
    let over = bumps(&square([0.0, 0.0, 4.0], |[x, y]| [12.0 - x, y + 8.0]));
    assert!(near(over, [38, 128, 218, 255]), "{over:?}");
    assert_eq!(bumps(&square([0.0, 0.0, 4.0], |[x, y]| [x + 8.0, y + 8.0])), leans, "a move leaves them");
}

#[test]
fn a_table_gives_the_number_of_the_nearest_that_is_as_clear() {
    let mut table = [[0u8, 0, 0, 0]; 256];
    table[3] = [218, 128, 218, 255];
    table[4] = [128, 218, 218, 255];
    table[5] = [128, 218, 218, 0];
    let was = [3u8; 4].repeat((W * W) as usize);
    let turn = square([0.0, 0.0, 4.0], |[x, y]| [12.0 - y, x + 8.0]);
    let done = carry(W, W, &was, &turn, &[], 0, Holds::Table(&table)).unwrap();
    assert_eq!(at(&done.rgba, 10, 10), [4; 4]);
    assert_eq!(at(&done.rgba, 2, 2), [3; 4]);
    assert_eq!(nearest(&table, [128, 218, 218, 10]), 5);
}

#[test]
fn a_face_that_had_no_place_gets_the_colour_it_showed() {
    let was = picture();
    let spot = [2.5 / W as f32, 3.5 / W as f32];
    let mut moved = square([8.0, 8.0, 4.0], |p| p);
    moved.iter_mut().for_each(|m| m.was = [spot; 3]);
    let done = go(&was, &moved, &[], 0);
    assert_eq!(at(&done.rgba, 9, 9), at(&was, 2, 3));
}

#[test]
fn what_is_not_a_picture_or_a_place_is_refused() {
    assert!(carry(W, W, &[0; 8], &[], &[], 0, Holds::Colours).is_err());
    assert!(carry(W, W, &picture(), &[], &[], MAX_PAD + 1, Holds::Colours).is_err());
    let mut moved = square([0.0, 0.0, 4.0], |p| p);
    moved[0].now[0][0] = f32::NAN;
    assert!(carry(W, W, &picture(), &moved, &[], 0, Holds::Colours).is_err());
}
