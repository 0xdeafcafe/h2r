//! Western island bluff. Studio briefs bfe84520e83a and 6bdfd9ea182e,
//! valley-landmarks and forerunner-terrain (articles only).
use super::{ease, fbm, window};

/// Return height offset and the fraction of the cliff weathered into
/// loose stone. The gully follows the slant of the high ridge. Its
/// broad lip runs farther downhill than the shorter spur opposite it.
pub(super) fn weather(x: f32, y: f32, cut: f32, relief: f32) -> (f32, f32) {
    let bluff = window(x, -21., -17.5, -11., -7.) * window(y, 0.5, 2.75, 6.25, 8.5);
    if bluff == 0. {
        return (0., 0.);
    }
    // Keep the last boulder's footing at (-10,6) on the original rib.
    let strength = bluff * ease((x + 10.).hypot(y - 6.) / 1.4);
    let joint = fbm(953, [(x + 0.26 * y) / 2.2, y / 3.4, cut], 2);
    let across = x + 14. + 0.42 * (y - 4.) + 0.6 * joint;
    let cleft = 1. - ease(across.abs() / 1.55);
    let lip = window(across, -5., -3.2, -2.1, -0.3);
    let spur = window(across, 0.4, 1.65, 2.3, 4.) * ease((y - 2.) / 2.);
    let offset =
        strength * (0.8 + 0.35 * relief) * (lip + 0.71 * spur - 0.93 * cleft + 0.27 * joint);
    // The cleft exposes the darker ground rock. Leave the warm cliff
    // layer on the projecting lips so the change follows the relief.
    (offset, strength * 0.75 * cleft)
}

#[cfg(test)]
mod tests {
    use super::super::{ISLAND_U, ISLAND_V, island};
    use super::*;

    #[test]
    fn the_landing_view_has_a_stone_channel_between_two_warm_lips() {
        use super::super::super::{SAMPLES, cell_weights};

        // The middle design in the low approach survey. Sample the
        // half-unit lattice in world row order on each bank.
        let sample = |x, y| island([128; 8], ISLAND_U + x, ISLAND_V + y);
        let channel = sample(-14., 4.);
        for x in [-16., -12.5] {
            assert!(sample(x, 4.)[0] > channel[0] + 0.15);
        }
        for side in [-1., 1.] {
            let mut cell = [[0.; 5]; SAMPLES + 2];
            cell[0] = channel;
            cell[1] = sample(-13.5, 4.);
            cell[SAMPLES] = sample(-14., 4. + side * 0.5);
            cell[SAMPLES + 1] = sample(-13.5, 4. + side * 0.5);
            let [_, stone, cliff, sand] = cell_weights(&cell, 0);
            assert!(stone > 85 && cliff < 170 && sand == 0);
        }
    }

    #[test]
    fn the_western_cleft_follows_the_bluff_and_keeps_the_reef_seated() {
        for cut in [0., 0.5, 1.] {
            for relief in [0., 0.5, 1.] {
                let at = |x, y| weather(x, y, cut, relief);
                for y in [3., 4., 5., 6.] {
                    let line = -14. - 0.42 * (y - 4.);
                    let (lip, exposed) = at(line - 2.6, y);
                    let (low, loose) = at(line, y);
                    assert!(lip > 0.35 && low < -0.2 && lip - low > 0.9);
                    assert!(exposed == 0. && loose > 0.48);
                }
                for (x, y) in [
                    (-17., 13. + 2. * cut),
                    (-20., 9.),
                    (-13., 9.),
                    (-10., 6.),
                    (-21., 3.),
                    (-19., -3.),
                    (-12., -4.),
                ] {
                    assert_eq!(at(x, y), (0., 0.));
                }
                for row in -64..=64 {
                    let v = row as f32 * 0.5;
                    for x in [-7., -5., 0., 4.25] {
                        assert_eq!(at(x, v), (0., 0.));
                    }
                }
            }
        }
    }
}
