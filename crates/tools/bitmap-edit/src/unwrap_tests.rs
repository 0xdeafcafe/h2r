use super::*;

const HALF: f32 = 0.5;

fn face(n: u32, at: [[f32; 3]; 3], uv: [[f32; 2]; 3]) -> Face {
    Face {
        name: FaceName {
            section: 0,
            face: n,
        },
        material: 0,
        at,
        uv,
    }
}

/// Two triangles of a square `wide` across at `x`, its picture's corner at
/// `uv` and `on` of it across, as the faces `names`.
fn square(names: [u32; 2], x: f32, wide: f32, uv: [f32; 2], on: f32) -> [Face; 2] {
    let at = |i: f32, j: f32| [x + i * wide, j * wide, 0.0];
    let to = |i: f32, j: f32| [uv[0] + i * on, uv[1] + j * on];
    [
        face(
            names[0],
            [at(0.0, 0.0), at(1.0, 0.0), at(1.0, 1.0)],
            [to(0.0, 0.0), to(1.0, 0.0), to(1.0, 1.0)],
        ),
        face(
            names[1],
            [at(0.0, 0.0), at(1.0, 1.0), at(0.0, 1.0)],
            [to(0.0, 0.0), to(1.0, 1.0), to(0.0, 1.0)],
        ),
    ]
}

#[test]
fn a_piece_ends_where_its_edge_lies_elsewhere_on_the_picture() {
    let mut faces = square([0, 1], 0.0, 1.0, [0.0, 0.0], HALF).to_vec();
    faces.extend(square([2, 3], 1.0, 1.0, [HALF, HALF], HALF));
    // The diagonal is the last side of the first half and the first of the
    // second. The squares meet on the model alone.
    let ends = Unwrap::new(faces).ends();
    assert_eq!(ends, [[true, true, false], [false, true, true]].repeat(2));
}

#[test]
fn faces_that_share_an_edge_on_both_are_one_piece() {
    let mut faces = square([0, 1], 0.0, 1.0, [0.0, 0.0], HALF).to_vec();
    // Beside it on the model, somewhere else on the picture.
    faces.extend(square([2, 3], 1.0, 1.0, [HALF, HALF], HALF));
    let u = Unwrap::new(faces);
    assert_eq!(u.pieces(), 2);
    assert_eq!(u.piece(1).collect::<Vec<_>>(), [2, 3]);
    assert_eq!((u.piece_of(1), u.piece_of(9)), (Some(0), None));
    assert_eq!(u.outline(0, Lines::Faces, Lay::OnPicture).len(), 10);
    assert_eq!(u.outline(0, Lines::Pieces, Lay::OnPicture).len(), 8);
    assert_eq!(u.piece_outline(1, Lay::OnPicture).len(), 4);
    assert!(u.outline(7, Lines::Faces, Lay::OnPicture).is_empty());
}

#[test]
fn a_place_on_the_picture_finds_its_face() {
    let mut faces = square([0, 1], 0.0, 1.0, [0.0, 0.0], HALF).to_vec();
    faces.extend(square([2, 3], 1.0, 1.0, [HALF, HALF], HALF));
    let u = Unwrap::new(faces);
    assert_eq!(u.at([0.4, 0.1], 0), Some(0));
    assert_eq!(u.at([0.1, 0.4], 0), Some(1));
    assert_eq!(u.at([0.6, 0.9], 0), Some(3));
    assert_eq!(u.at([0.9, 0.1], 0), None);
    assert_eq!(u.at([0.4, 0.1], 1), None);
    assert_eq!(
        u.index_of(FaceName {
            section: 0,
            face: 2
        }),
        Some(2)
    );
}

#[test]
fn a_picture_that_repeats_is_the_same_place_on_every_copy() {
    // Three pictures across, from the second on.
    let u = Unwrap::new(square([0, 1], 0.0, 1.0, [1.0, -2.0], 3.0).to_vec());
    for p in [[0.5, 0.5], [0.01, 0.99], [0.99, 0.01]] {
        assert_eq!(u.all_at(p, 0).count(), 2, "{p:?}");
    }
    let one = Unwrap::new(square([0, 1], 0.0, 1.0, [4.0, 7.0], 1.0).to_vec());
    let on = |lay| one.outline(0, Lines::Pieces, lay);
    assert!(
        on(Lay::OnPicture)
            .iter()
            .flatten()
            .flatten()
            .all(|v| (0.0..=1.0).contains(v))
    );
    assert!(
        on(Lay::AsItIs)
            .iter()
            .flatten()
            .all(|p| p[0] >= 4.0 && p[1] >= 7.0)
    );
}

#[test]
fn a_cut_parts_faces_that_lie_side_by_side() {
    let at = |[x, y]: [f32; 2]| [x, y, 0.0];
    let face = |n: u32, c: [[f32; 2]; 3]| Face { name: FaceName { section: 0, face: n }, material: 0, at: c.map(at), uv: c };
    let faces = vec![face(0, [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]]), face(1, [[0.0, 0.0], [1.0, 1.0], [0.0, 1.0]])];
    let whole = Unwrap::new(faces.clone());
    assert_eq!((whole.pieces(), whole.outline(0, Lines::Pieces, Lay::AsItIs).len()), (1, 4));
    let name = |face| FaceName { section: 0, face };
    let cut = Unwrap::cut(faces, &[(name(0), 2), (name(1), 0)].into_iter().collect());
    assert_eq!(cut.pieces(), 2);
    assert_eq!(cut.outline(0, Lines::Pieces, Lay::AsItIs).len(), 5, "the cut is drawn once");
    assert_eq!(cut.ends(), [[true; 3]; 2]);
}

#[test]
fn a_piece_over_more_copies_than_one_has_no_lines_inside_it() {
    // The picture twice each way: each half lies on a copy of its own.
    let u = Unwrap::new(square([0, 1], 0.0, 1.0, [0.0, 0.0], 2.0).to_vec());
    assert_eq!(u.pieces(), 1);
    for lay in [Lay::OnPicture, Lay::AsItIs] {
        assert_eq!(u.piece_outline(0, lay).len(), 4);
        assert_eq!(u.outline(0, Lines::Pieces, lay).len(), 4);
        assert_eq!(u.face_outline(0, lay).len(), 3);
    }
}

#[test]
fn triangles_of_one_name_are_one_face() {
    let u = Unwrap::new(square([5, 5], 0.0, 1.0, [0.0, 0.0], 1.0).to_vec());
    let lines = u.face_outline(1, Lay::OnPicture);
    assert_eq!(lines.len(), 4, "the line across it is not drawn: {lines:?}");
    assert_eq!(u.outline(0, Lines::Faces, Lay::OnPicture).len(), 4);
    assert!(u.face_outline(9, Lay::OnPicture).is_empty());
}

#[test]
fn a_mirrored_half_is_drawn_once_and_found_with_the_other() {
    let mut faces = square([0, 1], 0.0, 1.0, [0.0, 0.0], 1.0).to_vec();
    faces.extend(square([2, 3], -5.0, 1.0, [0.0, 0.0], 1.0));
    let u = Unwrap::new(faces);
    assert_eq!(u.outline(0, Lines::Pieces, Lay::OnPicture).len(), 4);
    assert_eq!(u.all_at([0.9, 0.1], 0).collect::<Vec<_>>(), [0, 2]);
}

#[test]
fn a_stretch_is_beside_the_usual() {
    let even = Unwrap::new(square([0, 1], 0.0, 1.0, [0.0, 0.0], 1.0).to_vec());
    assert!(
        even.stretches(0, [64, 64])
            .iter()
            .all(|(_, s)| (s - 1.0).abs() < 1e-3)
    );
    // A picture twice as wide as high has narrow pixels one way.
    assert!(
        even.stretches(0, [128, 64])
            .iter()
            .all(|(_, s)| (s.log2().abs() - 0.5).abs() < 1e-3)
    );

    // One of two like squares has a quarter of the picture the other has.
    let mut faces = square([0, 1], 0.0, 1.0, [0.0, 0.0], 0.8).to_vec();
    faces.extend(square([2, 3], 2.0, 1.0, [0.8, 0.8], 0.2));
    let rows = Unwrap::new(faces).stretches(0, [64, 64]);
    let of = |n: usize| rows.iter().find(|r| r.0 == n).unwrap().1;
    assert!(of(0) < 1.0 && of(2) > 2.0, "{rows:?}");
    assert!((of(2) / of(0) - 4.0).abs() < 1e-2);

    let flat = face(
        0,
        [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        [[0.3; 2]; 3],
    );
    assert!(Unwrap::new(vec![flat]).stretches(0, [8, 8]).is_empty());
}

#[test]
fn a_face_with_no_sound_numbers_is_left_out() {
    let mut faces = square([0, 1], 0.0, 1.0, [0.0, 0.0], 1.0).to_vec();
    faces[0].uv[1][0] = f32::NAN;
    let u = Unwrap::new(faces);
    assert_eq!((u.faces().len(), u.at([0.1, 0.9], 0)), (1, Some(0)));
    assert_eq!(Unwrap::new(Vec::new()).pieces(), 0);
}

#[test]
fn the_squares_are_square_and_the_colours_say_which_way() {
    let c = checker(64, 32);
    let v = |x: usize, y: usize| c[(y * 64 + x) * 4];
    assert_eq!(c.len(), 64 * 32 * 4);
    assert!(v(0, 0) == v(1, 1) && v(0, 0) != v(2, 0) && v(0, 0) != v(0, 2) && v(2, 2) == v(0, 0));
    let [r, _, b] = stretch_colour(4.0);
    assert!(r > b);
    let [r, _, b] = stretch_colour(0.25);
    assert!(b > r);
    let [r, g, b] = stretch_colour(1.0);
    assert!(r == g && g == b);
    assert_eq!(stretch_colour(100.0), stretch_colour(4.0));
}

#[test]
fn a_press_at_one_place_goes_through_every_face_there() {
    let mut faces = square([0, 1], 0.0, 1.0, [0.0, 0.0], 1.0).to_vec();
    faces.extend(square([2, 3], -5.0, 1.0, [3.0, 0.0], 1.0));
    let u = Unwrap::new(faces);
    let next = |last| u.next_at([0.9, 0.1], 0, last);
    assert_eq!(
        [next(None), next(Some(0)), next(Some(2)), next(Some(1))],
        [Some(0), Some(2), Some(0), Some(0)]
    );
    assert_eq!(u.next_at([0.9, 0.1], 4, None), None);
    // The second lies three pictures along, and is drawn on the first.
    let on = u.on_picture(2).unwrap();
    assert!(
        on.iter().flatten().all(|v| (0.0..=1.0).contains(v)),
        "{on:?}"
    );
    assert_eq!(u.on_picture(9), None);
}

#[test]
fn the_line_on_the_model_goes_round_the_faces_and_not_through_them() {
    let u = Unwrap::new(square([0, 1], 0.0, 2.0, [0.0, 0.0], 1.0).to_vec());
    assert_eq!(u.on_model([0, 1]).len(), 4);
    assert_eq!(u.on_model([1]).len(), 3);
    assert!(!u.on_model([0, 1]).contains(&[[0.0; 3], [2.0, 2.0, 0.0]]));
    assert!(u.on_model([7]).is_empty());
    assert_eq!(
        in_pixels(&[[[0.5, 0.25], [1.0, 1.0]]], [64, 32]),
        [[[32.0, 8.0], [64.0, 32.0]]]
    );
}
