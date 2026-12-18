//! A single pass across the approach. Survey the same pitched curve we
//! actually fly. The aircraft never follows a moving player into cover.
use super::{MARGIN, Point, Route};

const SHOULDER: f32 = 6.;

// Pull out gradually over the target. At either end of the run the
// gradient approaches 0.8, leaving room for a climb over the next ridge.
fn rise(run: f32) -> f32 {
    0.8 * (run.hypot(16.) - 16.)
}

pub(super) fn clearance(y: f32, pad: f32, near: f32, far: f32, top: f32) -> f32 {
    // At the closest point of this expanded obstacle the curve is lowest.
    let run = ((near - y).max(y - far) - pad).max(0.);
    top + pad - rise(run)
}

pub(super) fn bottom(high: f32, floor: f32, pad: f32, run: f32) -> f32 {
    // Intersection with the upper shoulder can only lower the plane
    // above high - SHOULDER. Keep that entire band above the survey.
    // The shorter leg must still reach level flight at the map edge.
    let low = floor.max(high + SHOULDER - rise(run));
    if pad <= MARGIN - SHOULDER && high - low >= SHOULDER {
        low
    } else {
        high
    }
}

pub(super) fn pose(route: Route, mut at: Point, dir: i8) -> (Point, Point) {
    let high = route.start[2];
    let low = route.hover[2];
    let sign = f32::from(dir);
    if low >= high {
        return (at, [0., sign, 0.]);
    }
    let dy = at[1] - route.hover[1];
    let z = low + rise(dy);
    let mut slope = 0.8 * dy / dy.hypot(16.);
    at[2] = if z <= high - SHOULDER {
        z
    } else {
        // Quadratic shoulder joins the climb and the level outer leg
        // with a continuous tangent. Use its derivative for the nose.
        let t = ((high + SHOULDER - z) / (2. * SHOULDER)).max(0.);
        slope *= t;
        high - SHOULDER * t * t
    };
    let forward = sign / slope.hypot(1.);
    (at, [0., forward, slope * forward])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approach_dips_below_remote_ridges_and_clears_the_whole_padded_strip() {
        for dir in [-1, 1] {
            for y in [-56_f32, 38., 56.] {
                let obstacles = [(-108., -98., 60.), (18., 24., 14.), (78., 86., 29.)];
                let high = 72.;
                let pad = 3.5;
                let floor = obstacles.iter().fold(16_f32, |low, &(a, b, top)| {
                    low.max(clearance(y, pad, a, b, top))
                });
                let low = bottom(high, floor, pad, 172. - y.abs());
                assert!(low < high - 24.);
                let [start, end] = super::super::route(617., dir, high - MARGIN).unwrap();
                let route = Route {
                    start,
                    hover: [617., y, low],
                    end,
                };
                assert_eq!(pose(route, start, dir), (start, [0., f32::from(dir), 0.]));
                assert_eq!(pose(route, end, dir), (end, [0., f32::from(dir), 0.]));
                let mut last_pitch = 0.;
                for i in -688..=688 {
                    let v = i as f32 * 0.25;
                    let (at, nose) = pose(route, [617., v, high], dir);
                    assert!((nose[1].hypot(nose[2]) - 1.).abs() < 0.0001);
                    assert!((nose[2] - last_pitch).abs() < 0.025);
                    last_pitch = nose[2];
                    if v == y {
                        assert_eq!(at[2], low);
                        assert_eq!(nose[2], 0.);
                    }
                    for (a, b, top) in obstacles {
                        if v >= a - pad && v <= b + pad {
                            assert!(at[2] >= top + pad - 0.001);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn short_legs_tall_roofs_and_oversize_bounds_keep_a_level_crossing() {
        assert_eq!(bottom(72., 16., 3., 12.), 72.);
        assert_eq!(bottom(72., 68., 3., 160.), 72.);
        assert_eq!(bottom(72., 16., 8., 160.), 72.);
    }
}
