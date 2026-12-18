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
    // The last high tide drops a broken line of shingle along the berm.
    // Below it each ebb leaves a darker band of wet sand, with clean sand
    // between them. Bend both with the wash so they follow the beach.
    let swash = height + 0.05 * bend + 0.03 * grain;
    let berm = window(swash, 0.58, 0.66, 0.72, 0.82) * ease(0.35 + 0.8 * grain);
    let shingle = flank * (0.12 + 0.78 * fan.max(0.7 * berm)) * (0.76 + 0.24 * deposit);
    let lines = [0.1, 0.3, 0.5].map(|h| 1. - ease((swash - h).abs() / 0.07));
    let banding = mix(0.5, 1.45, lines.into_iter().fold(0., f32::max));

    // Wind deposits dry sand between the fans. Only the finer wash
    // crosses the wheel line, where the sea erases both tracks.
    let tongue = flank
        * (1. - fan)
        * window(run, 3., 4., 5.75, 8.)
        * ease((height - 1.1) / 0.7)
        * ease(0.56 - 0.55 * grain);
    let sand = mix(sand, 0.89, 0.76 * tongue);
    let wash = reach * mix(0.16 * off, 0.42 * banding, wet) * deposit;
    let exposed = shingle.max(wash);
    let gravel = gravel.max(mix(-0.25, 0.25, ease(exposed / 0.43)));
    (sand * (1. - exposed), gravel)
}

/// The share of sand to warm with the sandstone layer on the dry crest
/// of the landing, where the waves never reach. Warm sandstone over the
/// grey wet stone below (forerunner-terrain Look). Drifts break it up,
/// the wheel lane keeps its own sand and it is gone before the grass.
pub(super) fn dry_crest([x, y, z]: [f32; 3], cut: f32) -> f32 {
    let drift = value(811, [x / 5.2, y / 3.4, 4. * cut]);
    let dry = ease((z - SEA_LEVEL - 2. - 0.2 * drift.max(0.)) / 0.45);
    let across = ease((x.abs() - 1.5) / 2.5) * (1. - ease((x.abs() - 10.) / 4.));
    0.5 * dry * across * window(y, -17., -13., -9., -6.) * ease(0.5 + 0.7 * drift)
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

    fn weights(byte: u8, x: f32, y: f32) -> [u8; 4] {
        let sample = |x, y| island([byte; 8], ISLAND_U + x, ISLAND_V + y);
        let mut cell = [[0.; 5]; SAMPLES + 2];
        cell[0] = sample(x, y);
        cell[1] = sample(x + 0.5, y);
        cell[SAMPLES] = sample(x, y + 0.5);
        cell[SAMPLES + 1] = sample(x + 0.5, y + 0.5);
        cell_weights(&cell, 0)
    }

    // Turns of at least `step` in a walk up the beach, ignoring smaller jitter.
    fn swings(seq: impl Iterator<Item = u8>, step: i32) -> usize {
        let (mut turns, mut rising, mut pivot) = (0, None, None::<i32>);
        for v in seq.map(i32::from) {
            let Some(p) = pivot else {
                pivot = Some(v);
                continue;
            };
            let up = v > p;
            if (v - p).abs() >= step && rising != Some(up) {
                turns += usize::from(rising.is_some());
                rising = Some(up);
                pivot = Some(v);
            } else if rising == Some(up) {
                pivot = Some(v);
            }
        }
        turns
    }

    #[test]
    fn island_crest_warms_and_the_wash_bands_below_the_berm() {
        // Wet bands: the sand weight rises and falls up the swash zone.
        // Without the ebb lines these columns turn about 23 times.
        let mut bands = 0;
        for byte in [0, 64, 128, 192, 255] {
            let mut turns = 0;
            for x in [-7., -5., 5., 7.] {
                let rows = (-60..=-45).map(|row| weights(byte, x, row as f32 * 0.5)[3]);
                turns += swings(rows, 12);
            }
            assert!(turns >= 2, "{byte}: {turns} bands");
            bands += turns;
            let mut warm = [0; 2];
            for col in -24..=24 {
                let x = col as f32 * 0.5;
                for row in -88..=-4 {
                    let y = row as f32 * 0.5;
                    let cliff = weights(byte, x, y)[2];
                    if x.abs() <= 1.5 || y <= -15. {
                        assert_eq!(cliff, 0, "{byte} at {x},{y}");
                    } else if (-13. ..=-9.).contains(&y) {
                        let side = &mut warm[usize::from(x > 0.)];
                        *side = (*side).max(cliff);
                    }
                }
            }
            assert!(warm.iter().all(|c| *c >= 14), "{byte}: crest {warm:?}");
        }
        assert!(bands >= 32, "{bands} bands");
    }
}
