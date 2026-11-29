//! A straight line: counts, positions and every spacing option.

mod common;

use common::{assert_near, assert_unit_frame};
use path_array::{PathError, PathRecipe, PieceSpec, Spacing, MAX_PLACEMENTS};

fn line(length: f64) -> PathRecipe {
    PathRecipe::polyline(&[[0.0, 0.0, 0.0], [length, 0.0, 0.0]], false)
}

fn xs(r: &PathRecipe) -> Vec<f64> {
    r.place()
        .unwrap()
        .placements
        .iter()
        .map(|p| p.position[0])
        .collect()
}

fn assert_xs(got: &[f64], want: &[f64]) {
    assert_eq!(got.len(), want.len(), "{got:?} against {want:?}");
    for (g, w) in got.iter().zip(want) {
        assert!((g - w).abs() < 1e-6, "{got:?} against {want:?}");
    }
}

#[test]
fn length_and_even_pacing() {
    let r = line(10.0);
    let curve = r.curve().unwrap();
    assert!((curve.length() - 10.0).abs() < 1e-9);
    // Thirds handles pace the segment evenly: distance equals x.
    for s in [0.0, 1.0, 2.5, 7.25, 10.0] {
        assert_near(curve.frame_at(s).position, [s, 0.0, 0.0], 1e-6);
    }
}

#[test]
fn unit_pieces_fill_the_line() {
    let r = line(10.0);
    let layout = r.place().unwrap();
    assert_eq!(layout.placements.len(), 10);
    assert!((layout.length - 10.0).abs() < 1e-9);
    for (i, p) in layout.placements.iter().enumerate() {
        assert_near(p.position, [i as f64 + 0.5, 0.0, 0.0], 1e-6);
        assert_near(p.forward, [1.0, 0.0, 0.0], 1e-9);
        assert_near(p.up, [0.0, 0.0, 1.0], 1e-9);
        assert_unit_frame(p.forward, p.up);
        assert_eq!(p.piece, 0);
        assert_eq!(p.stretch, 1.0);
        assert_eq!(p.scale, 1.0);
        assert!((p.distance - (i as f64 + 0.5)).abs() < 1e-6);
    }
}

#[test]
fn an_open_path_places_only_whole_pieces() {
    let mut r = line(10.5);
    r.pieces = vec![PieceSpec { length: 1.0 }];
    assert_eq!(r.place().unwrap().placements.len(), 10);
    r.pieces = vec![PieceSpec { length: 11.0 }];
    assert!(r.place().unwrap().placements.is_empty());
}

#[test]
fn fixed_gap() {
    let mut r = line(10.0);
    r.spacing = Spacing::Gap { gap: 1.0 };
    assert_xs(&xs(&r), &[0.5, 2.5, 4.5, 6.5, 8.5]);
    r.spacing = Spacing::Gap { gap: -0.5 };
    // Step 0.5: starts 0, 0.5 ... 9.0, the last piece ends on 10.
    assert_eq!(r.place().unwrap().placements.len(), 19);
}

#[test]
fn exact_count_solves_the_gap() {
    let mut r = line(10.0);
    r.spacing = Spacing::Count { count: 4 };
    assert_xs(&xs(&r), &[0.5, 3.5, 6.5, 9.5]);
    r.spacing = Spacing::Count { count: 1 };
    assert_xs(&xs(&r), &[5.0]);
    r.spacing = Spacing::Count { count: 0 };
    assert!(xs(&r).is_empty());
    // More pieces than fit overlap evenly; the first and last still touch
    // the ends.
    r.spacing = Spacing::Count { count: 12 };
    let got = xs(&r);
    assert_eq!(got.len(), 12);
    assert!((got[0] - 0.5).abs() < 1e-6 && (got[11] - 9.5).abs() < 1e-6);
}

#[test]
fn start_and_end_offsets() {
    let mut r = line(10.0);
    r.start_offset = 2.0;
    r.end_offset = 1.0;
    assert_xs(&xs(&r), &[2.5, 3.5, 4.5, 5.5, 6.5, 7.5, 8.5]);
    r.spacing = Spacing::Count { count: 3 };
    assert_xs(&xs(&r), &[2.5, 5.5, 8.5]);
    // Offsets that leave nothing place nothing.
    r.start_offset = 9.5;
    assert!(xs(&r).is_empty());
}

#[test]
fn alternating_pieces() {
    let mut r = line(10.0);
    r.pieces = vec![PieceSpec { length: 1.0 }, PieceSpec { length: 2.0 }];
    let layout = r.place().unwrap();
    let pieces: Vec<usize> = layout.placements.iter().map(|p| p.piece).collect();
    assert_eq!(pieces, [0, 1, 0, 1, 0, 1, 0]);
    assert_xs(&xs(&r), &[0.5, 2.0, 3.5, 5.0, 6.5, 8.0, 9.5]);
}

#[test]
fn scale_to_fit_stretches_by_at_most_five_percent() {
    let mut r = line(10.2);
    r.scale_to_fit = true;
    let layout = r.place().unwrap();
    assert_eq!(layout.placements.len(), 10);
    let k = 10.2 / 10.0;
    for (i, p) in layout.placements.iter().enumerate() {
        assert!((p.stretch - k).abs() < 1e-9);
        assert!((p.position[0] - (i as f64 + 0.5) * k).abs() < 1e-6);
    }
    // The last piece ends on the end of the path.
    let last = layout.placements.last().unwrap();
    assert!((last.position[0] + last.stretch * 0.5 - 10.2).abs() < 1e-6);

    // 6% over is more than the limit: left alone.
    let mut r = line(10.6);
    r.scale_to_fit = true;
    let layout = r.place().unwrap();
    assert!(layout.placements.iter().all(|p| p.stretch == 1.0));

    // Off by default.
    let layout = line(10.2).place().unwrap();
    assert!(layout.placements.iter().all(|p| p.stretch == 1.0));
}

#[test]
fn offset_is_in_the_piece_frame() {
    let mut r = line(4.0);
    // right, up, forward
    r.offset = [0.0, 2.0, 0.25];
    let p = &r.place().unwrap().placements[0];
    assert_near(p.position, [0.75, 0.0, 2.0], 1e-6);
    // Right of +x with Z up is -y.
    r.offset = [1.0, 0.0, 0.0];
    let p = &r.place().unwrap().placements[0];
    assert_near(p.position, [0.5, -1.0, 0.0], 1e-6);
    assert_near(p.right(), [0.0, -1.0, 0.0], 1e-9);
}

#[test]
fn a_straight_vertical_path_still_has_a_frame() {
    let r = PathRecipe::polyline(&[[0.0, 0.0, 0.0], [0.0, 0.0, 5.0]], false);
    for p in &r.place().unwrap().placements {
        assert_near(p.forward, [0.0, 0.0, 1.0], 1e-9);
        assert_unit_frame(p.forward, p.up);
    }
    let mut r = r;
    r.align = path_array::Align::Upright;
    for p in &r.place().unwrap().placements {
        assert_unit_frame(p.forward, p.up);
    }
}

#[test]
fn refusals_are_named() {
    let mut r = line(10.0);
    r.pieces.clear();
    assert_eq!(r.place().unwrap_err(), PathError::NoPieces);

    let mut r = line(10.0);
    r.pieces = vec![PieceSpec { length: 0.0 }];
    assert!(matches!(
        r.place(),
        Err(PathError::BadPieceLength { index: 0, .. })
    ));

    let mut r = line(10.0);
    r.spacing = Spacing::Gap { gap: -1.0 };
    assert!(matches!(r.place(), Err(PathError::BadSpacing { .. })));

    let mut r = line(10.0);
    r.start_offset = -1.0;
    assert_eq!(r.place().unwrap_err(), PathError::BadOffset);

    let mut r = PathRecipe::default();
    assert_eq!(r.place().unwrap_err(), PathError::TooFewPoints { have: 0 });
    r.points = PathRecipe::polyline(&[[1.0; 3], [1.0; 3]], false).points;
    assert_eq!(r.place().unwrap_err(), PathError::ZeroLength);

    let mut r = line(10.0);
    r.points[1].position[0] = f64::NAN;
    assert_eq!(r.place().unwrap_err(), PathError::NonFinite);

    let mut r = line(1.0e6);
    r.pieces = vec![PieceSpec { length: 1.0 }];
    assert_eq!(
        r.place().unwrap_err(),
        PathError::TooMany {
            limit: MAX_PLACEMENTS
        }
    );
    r.spacing = Spacing::Count { count: u32::MAX };
    assert_eq!(
        r.place().unwrap_err(),
        PathError::TooMany {
            limit: MAX_PLACEMENTS
        }
    );
}
