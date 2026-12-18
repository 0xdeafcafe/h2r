//! Island approach. Studio briefs bfe84520e83a and 6bdfd9ea182e,
//! valley-landmarks and forerunner-terrain articles only.
use super::{SEA_LEVEL, ease, mix, value, window};

/// Two broken runs of shingle sweep out from each side of the reef.
/// Leave the dry centre for the existing tyres and lose the loose stone
/// before the wet sand meets the submerged crossing.
pub(super) fn sediment([x, y, z]: [f32; 3], cut: f32, sand: f32, gravel: f32) -> (f32, f32) {
    let height = z - SEA_LEVEL;
    let reach = window(y, -30., -28., -10., -7.5)
        * (1. - ease((x.abs() - 8.) / 4.))
        * ease((height + 0.055) / 0.18);
    let off = ease((x.abs() - 1.75) / 2.3);
    let wet = 1. - ease((height - 0.27) / 0.57);
    if reach == 0. || (off == 0. && wet == 0.) {
        return (sand, gravel);
    }

    // The west beds project farther uphill than those on the east.
    // Bend the two fans along the same wash as the finer deposits.
    let bend = value(801, [x / 4.1, y / 4.7, 2. * cut]);
    let along = y + 0.29 * x + 1.6 * bend;
    let grain = value(809, [x / 3.3, along / 1.65, 3. * cut]);
    let deposit = ease(0.45 + 0.57 * grain + 0.35 * bend);
    let run = (x + 0.4 * bend).abs();
    let fronts = if x < 0. {
        [-24.4, -15.8]
    } else {
        [-26.7, -19.8]
    };
    let [low, high] = fronts.map(|start| {
        let axis = start + 0.68 * (run - 3.) - 1.08 * bend;
        1. - ease((y - axis).abs() / 3.2)
    });
    let fan = low.max(high);
    let flank = reach * off * ease((run - 1.6) / 1.9);
    let shingle = flank * (0.12 + 0.78 * fan) * (0.76 + 0.24 * deposit);

    // Wind deposits dry sand between the fans. Only the finer wash
    // crosses the wheel line, where the sea erases both tracks.
    let tongue = flank
        * (1. - fan)
        * window(run, 3., 4., 5.75, 8.)
        * ease((height - 1.1) / 0.7)
        * ease(0.56 - 0.55 * grain);
    let sand = mix(sand, 0.89, 0.76 * tongue);
    let wash = reach * mix(0.16 * off, 0.42, wet) * deposit;
    let exposed = shingle.max(wash);
    let gravel = gravel.max(mix(-0.25, 0.25, ease(exposed / 0.43)));
    (sand * (1. - exposed), gravel)
}

#[cfg(test)]
mod tests {
    use super::super::super::{SAMPLES, cell_weights};
    use super::super::{ISLAND_U, ISLAND_V, SHOAL_Z, island};
    use super::*;

    #[test]
    fn island_shingle_fans_leave_the_dry_axle_and_seabed_alone() {
        let base = (0.97, -0.37);
        for cut in [0., 0.5, 1.] {
            let paint = |x, y, z| sediment([x, y, z], cut, base.0, base.1);
            for col in -24..=24 {
                let x = col as f32 * 0.5;
                assert_eq!(paint(x, -31.5, SHOAL_Z), base);
                assert_eq!(paint(x, -7.5, 2.5), base);
                if x.abs() <= 1.75 {
                    for row in -44..=-15 {
                        assert_eq!(paint(x, row as f32 * 0.5, 0.86), base);
                    }
                }
            }
        }
    }

    #[test]
    fn both_island_ramps_show_staggered_shingle_and_a_broken_wash() {
        for byte in [0, 64, 128, 192, 255] {
            let sample = |x, y| island([byte; 8], ISLAND_U + x, ISLAND_V + y);
            for side in [-1., 1.] {
                let stone = |x, y| {
                    let mut cell = [[0.; 5]; SAMPLES + 2];
                    cell[0] = sample(x, y);
                    cell[1] = sample(x + 0.5, y);
                    cell[SAMPLES] = sample(x, y + side * 0.5);
                    cell[SAMPLES + 1] = sample(x + 0.5, y + side * 0.5);
                    let [grass, rock, cliff, sand] = cell_weights(&cell, 0);
                    assert_eq!(cliff, 0);
                    assert_eq!(u16::from(grass) + u16::from(rock) + u16::from(sand), 255);
                    rock
                };
                let mut west = 0;
                let mut east = 0;
                for row in -44..=-30 {
                    let y = row as f32 * 0.5;
                    let (a, b) = (stone(-4., y), stone(4., y));
                    west = west.max(a.saturating_sub(b));
                    east = east.max(b.saturating_sub(a));
                }
                assert!(west > 65 && east > 65, "{byte}: {west}, {east}");
                let (mut low, mut high) = (255, 0);
                for row in -56..=-50 {
                    for col in -6..=6 {
                        let grain = stone(col as f32 * 0.5, row as f32 * 0.5);
                        low = low.min(grain);
                        high = high.max(grain);
                    }
                }
                assert!(high - low > 45 && high < 180, "{byte}: wash {low}..{high}");
            }
        }
    }
}
