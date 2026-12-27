use super::{checked, hills, level, middle};
use crate::stamp::turned;
use crate::{Area, Brush, Error, Ground, Level, Mirror, Op, Stamp, Stroke, Symmetry};

/// The samples within `n` samples of a sample, as offsets from it.
fn disc(n: i64) -> impl Iterator<Item = [i64; 2]> {
    (-n..=n).flat_map(move |y| (-n..=n).map(move |x| [x, y])).filter(move |[x, y]| x * x + y * y <= n * n)
}

/// The height `[x, y]` samples from sample `(c, r)`.
fn off(g: &Ground, [c, r]: [usize; 2], [x, y]: [i64; 2]) -> i32 {
    g.height((c as i64 + x) as usize, (r as i64 + y) as usize)
}

/// The world place of a sample.
fn spot(g: &Ground, [c, r]: [usize; 2]) -> [f32; 2] {
    g.place(c, r).map(|v| v as f32)
}

fn stamp(g: &Ground, from: [usize; 2], to: [usize; 2], radius: f32) -> Stamp {
    let mut s = Stamp::new(Area::Circle { at: spot(g, from), radius }, spot(g, to), 0.0);
    s.level = Level::Same;
    s
}

#[test]
fn a_copy_is_the_ground_it_came_from() {
    let mut g = hills(3);
    let before = g.clone();
    // Near enough to land partly on what is being copied.
    let (from, to) = ([80, 90], [90, 97]);
    let change = checked(&mut g, &Op::Stamp(stamp(&before, from, to, 8.0)));
    for d in disc(16) {
        assert_eq!(off(&g, to, d), off(&before, from, d), "{d:?}");
    }
    for d in [[17, 0], [0, -17], [12, 12]] {
        assert_eq!(off(&g, to, d), off(&before, to, d), "outside is as it was");
    }
    assert!(change.work.visited < 5_000, "{:?}", change.work);
}

#[test]
fn a_copy_turns_and_grows() {
    let before = hills(3);
    let (from, to) = ([60, 60], [120, 110]);
    let mut turn = stamp(&before, from, to, 8.0);
    turn.turn = 90.0;
    let mut g = before.clone();
    checked(&mut g, &Op::Stamp(turn));
    for [x, y] in disc(16) {
        // A quarter turn takes east to north.
        assert_eq!(off(&g, to, [-y, x]), off(&before, from, [x, y]));
    }
    let mut grow = stamp(&before, from, to, 8.0);
    grow.scale = 2.0;
    grow.level = Level::Follow;
    let mut g = before.clone();
    checked(&mut g, &Op::Stamp(grow));
    let (own, landing) = (off(&before, from, [0, 0]), off(&before, to, [0, 0]));
    for [x, y] in disc(15) {
        assert_eq!(off(&g, to, [2 * x, 2 * y]), landing + 2 * (off(&before, from, [x, y]) - own));
    }
}

#[test]
fn a_copy_is_turned_over_and_then_round() {
    let before = hills(3);
    let (from, to) = ([60, 60], [120, 110]);
    for (turn, lands) in [(0.0, (|[x, y]| [-x, y]) as fn([i64; 2]) -> [i64; 2]), (90.0, |[x, y]| [-y, -x])] {
        let mut g = before.clone();
        checked(&mut g, &Op::Stamp(Stamp { turn, flip: true, ..stamp(&before, from, to, 8.0) }));
        for at in disc(16) {
            assert_eq!(off(&g, to, lands(at)), off(&before, from, at), "{at:?} turned {turn}");
        }
    }
}

#[test]
fn a_copys_soft_edge_eases_into_the_ground() {
    let mut g = level(3);
    let mut table = Stroke::new(Brush::Raise { by: 5.0 }, vec![[24.0, 24.0]], 10.0);
    table.soft = 0.0;
    checked(&mut g, &Op::Stroke(table));
    let mut s = Stamp::new(Area::Circle { at: [24.0, 24.0], radius: 8.0 }, [64.0, 64.0], 4.0);
    s.level = Level::Same;
    checked(&mut g, &Op::Stamp(s));
    assert_eq!((g.z(128, 128), g.z(128 + 8, 128)), (5.0, 5.0));
    assert_eq!(g.z(128 + 12, 128), 2.5, "half way through the soft edge");
    assert_eq!(g.z(128 + 16, 128), 0.0);
}

#[test]
fn a_copy_takes_its_holes_and_an_outline_its_shape() {
    let mut g = level(3);
    checked(&mut g, &Op::Stroke(Stroke::new(Brush::Hole { fill: false }, vec![[24.0, 24.0]], 2.0)));
    let points = vec![[18.0, 18.0], [30.0, 18.0], [30.0, 30.0], [18.0, 30.0]];
    checked(&mut g, &Op::Stamp(Stamp::new(Area::Outline { points }, [70.0, 60.0], 0.0)));
    for (c, r) in [(44, 44), (47, 48), (51, 51), (50, 44), (40, 40)] {
        assert_eq!(g.hole(c + 92, r + 72), g.hole(c, r), "({c}, {r})");
    }
    assert!(g.hole(140, 120));
}

#[test]
fn a_copy_that_cannot_be_made_is_refused() {
    let mut g = level(2);
    let circle = |at| Area::Circle { at, radius: 8.0 };
    for s in [
        Stamp::new(circle([4.0, 32.0]), [32.0, 32.0], 0.0),
        Stamp::new(circle([32.0, 32.0]), [70.0, 32.0], 0.0),
        Stamp::new(Area::All, [32.0, 32.0], 0.0),
        Stamp { scale: 0.0, ..Stamp::new(circle([32.0, 32.0]), [20.0, 32.0], 0.0) },
    ] {
        assert!(matches!(g.apply(&Op::Stamp(s.clone())), Err(Error::Bad { .. })), "{s:?}");
    }
}

/// Hills with a hole in the west, and the line up the middle that keeps the
/// west.
fn half_made() -> (Ground, [[f32; 2]; 2]) {
    let mut g = hills(3);
    let [x, y] = middle(&g);
    checked(&mut g, &Op::Stroke(Stroke::new(Brush::Hole { fill: false }, vec![[x - 20.0, y + 7.0]], 3.0)));
    (g, [[x, y - 48.0], [x, y + 48.0]])
}

#[test]
fn a_mirrored_map_is_the_same_both_sides_to_the_bit() {
    for seam in [0.0, 8.0] {
        let (mut g, line) = half_made();
        let before = g.clone();
        checked(&mut g, &Op::Mirror(Mirror { line, symmetry: Symmetry::Mirror, seam }));
        let last = g.columns() - 1;
        for r in 0..g.rows() {
            for c in 0..=last {
                assert_eq!(g.height(c, r), g.height(last - c, r), "({c}, {r}) with seam {seam}");
                if c < last && r + 1 < g.rows() {
                    assert_eq!(g.hole(c, r), g.hole(last - 1 - c, r));
                }
                // West of the band, the kept half has not moved.
                if c as f32 * 0.5 <= 48.0 - seam / 2.0 {
                    assert_eq!(g.height(c, r), before.height(c, r), "({c}, {r}) with seam {seam}");
                }
            }
        }
        assert!(g.hole(56, 110) && g.hole(last - 1 - 56, 110));
    }
}

#[test]
fn a_map_turned_half_round_matches_and_its_seam_is_gone() {
    let step = |seam: f32| {
        let (mut g, line) = half_made();
        checked(&mut g, &Op::Mirror(Mirror { line, symmetry: Symmetry::HalfTurn, seam }));
        let (right, top) = (g.columns() - 1, g.rows() - 1);
        for r in 0..=top {
            for c in 0..=right {
                assert_eq!(g.height(c, r), g.height(right - c, top - r), "({c}, {r}) with seam {seam}");
            }
        }
        // The worst step across the line.
        (0..=top).map(|r| (g.height(96, r) - g.height(97, r)).abs()).max().expect("rows")
    };
    let (cut, blended) = (step(0.0), step(16.0));
    assert!(blended * 2 < cut, "{blended} blended, {cut} cut");
}

#[test]
fn a_slanting_line_mirrors_too() {
    let mut g = hills(2);
    let [x, y] = middle(&g);
    let line = [[x - 32.0, y - 32.0], [x + 32.0, y + 32.0]];
    checked(&mut g, &Op::Mirror(Mirror { line, symmetry: Symmetry::Mirror, seam: 4.0 }));
    for r in 0..g.rows() {
        for c in 0..g.columns() {
            assert!((g.height(c, r) - g.height(r, c)).abs() <= 1, "({c}, {r})");
        }
    }
}

#[test]
fn turning_is_exact_at_quarters_and_true_between() {
    assert_eq!([0.0, 90.0, 180.0, 270.0, 360.0].map(turned), [(1.0, 0.0), (-0.0, 1.0), (-1.0, -0.0), (0.0, -1.0), (1.0, 0.0)]);
    for k in -80..=80 {
        let degrees = f64::from(k) * 9.7;
        let (cos, sin) = turned(degrees);
        let (sin1, cos1) = degrees.to_radians().sin_cos();
        assert!((cos - cos1).abs() < 1e-12 && (sin - sin1).abs() < 1e-12, "{degrees}");
    }
}
