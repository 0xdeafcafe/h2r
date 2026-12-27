//! An invented square and an invented tube, laid out by how they are seen.

use super::*;
use crate::app::model_view::laid::Tile;
use crate::app::model_view::laid::tests::piece;

fn of(face: u32, whole: u32, at: [V; 3]) -> Of {
    Of { face, whole, at, looks: cross(less(at[1], at[0]), less(at[2], at[0])).map(|v| v * 0.5) }
}

fn long(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The sides of a tube along x, of `n` squares, open at both ends.
fn tube(n: u32) -> Vec<Of> {
    let at = |k: u32, x: f64| {
        let (s, c) = (f64::from(k) / f64::from(n) * TAU).sin_cos();
        [x, 2.0 * c + 5.0, 2.0 * s - 3.0]
    };
    let quad = |k: u32| {
        let [a, b, c, d] = [at(k, 0.0), at(k, 6.0), at(k + 1, 6.0), at(k + 1, 0.0)];
        [of(k * 2, k, [a, c, b]), of(k * 2 + 1, k, [a, d, c])]
    };
    (0..n).flat_map(quad).collect()
}

#[test]
fn from_ahead_it_is_as_it_is_seen() {
    // It looks at whom x points at: y goes to their right, z up.
    let at = [[0.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 3.0, 2.0]];
    let one = of(7, 0, at);
    let [(face, to)] = ahead(&[&one]).unwrap()[..] else { panic!("one face") };
    assert_eq!((face, to), (7, [[0.0, 0.0], [3.0, 0.0], [3.0, -2.0]]));
    let back = of(8, 1, [at[0], at[2], at[1]]);
    assert!(ahead(&[&one, &back]).is_none(), "one looks each way");
}

#[test]
fn a_tube_is_cut_open_once_and_not_pulled_out_of_shape() {
    let tube = tube(24);
    let up = axis(&tube);
    assert!((up[0].abs() - 1.0).abs() < 1e-6, "{up:?}");
    let flat = round(&tube);
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for ((face, to), f) in flat.iter().zip(&tube) {
        assert_eq!(*face, f.face);
        for k in 0..3 {
            let on = less(f.at[(k + 1) % 3], f.at[k]);
            let on = dot(on, on).sqrt();
            assert!((long(to[k], to[(k + 1) % 3]) / on - 1.0).abs() < 0.02, "side {k} of {face}");
            (lo, hi) = (lo.min(to[k][0]), hi.max(to[k][0]));
        }
    }
    assert!((hi - lo - 2.0 * TAU).abs() < 1e-6, "all the way round once: {}", hi - lo);
}

#[test]
fn what_looks_to_one_side_lies_together() {
    let tube = tube(8);
    let charts = sides(&tube);
    // Two of the eight, side by side, look to each of four sides.
    assert_eq!(charts.len(), 4);
    assert_eq!(charts.iter().map(Vec::len).sum::<usize>(), tube.len());
}

#[test]
fn it_lies_on_the_picture_as_sharp_as_the_rest() {
    let laid = Laid::new(&piece(), 0, Tile::default(), [64, 64]);
    for seen in [Seen::Ahead, Seen::Sides, Seen::Round] {
        let to = laid.projected(&[0, 1], seen, |_| 0).unwrap();
        assert_eq!(to.len(), 6, "{seen:?}");
        assert!(to.iter().flat_map(|c| c.2).all(|v| (0.0..=1.0).contains(&v)), "{seen:?}: {to:?}");
    }
    assert!(laid.projected(&[], Seen::Ahead, |_| 0).is_err());
}
