//! Ick plan brief 80e7eae959ca, valley-landmarks and forerunner-terrain
//! (articles only). Carry the valley around the last bend, then settle
//! onto the common sill without needing the next proposal.

use super::{BED, ease, mix, window};
use crate::director::live::place::Environment;

// d is signed distance from the road towards the station side. Leave the
// inside of the turn high to screen the unfinished end of the next slot.
pub(super) fn surface(
    kind: Environment,
    shape: [u8; 8],
    [u, d]: [f32; 2],
    [stone, crag, grit]: [f32; 3],
    mut bed: [f32; 5],
) -> [f32; 5] {
    if !(176. ..252.).contains(&u) {
        return bed;
    }
    // Let stone take over from grass before the shared threshold. The
    // broken edges of the tracks are colour only, even beneath the tyres.
    let distance = d.abs();
    let lane = window(u, 176., 188., 237., 252.) * (1. - ease((distance - 7.) / 6.));
    let track = 1. - ease(((distance - 1.25).abs() - 0.4) / 0.7);
    let wash = ease((u + 2. * stone - 229.) / 14.);
    let earth = -0.14 + 0.49 * track + 0.15 * stone + 0.05 * grit + 0.42 * wash;
    bed[1] *= 1. - lane;
    bed[3] = mix(bed[3], earth, lane);

    // A lower strand at the island, a flood bench above the gorge or a
    // raised shoulder on the ridge. Keep both the last flight and the
    // sealed end intact. The broad middle can take a clump of native trees.
    let relief = f32::from(shape[4]) / 255.;
    let (rise, width, grain) = match kind {
        Environment::Island | Environment::Seafront => (-1.2, 33., -0.14),
        Environment::Gorge => (0.6 + relief, 28., -0.37),
        Environment::Ridge => (2.6 + 2. * relief, 25., -0.25),
    };
    let rim = width + 3. * crag + 1.5 * stone;
    let shelf = window(u, 196., 212., 230., 242.) * window(d, 6., 8., rim, rim + 15.);
    let level = BED + ease((d - 6.) / 7.) * (rise + 0.32 * stone + 0.28 * crag);
    let target = [level, 0., 0., grain + 0.21 * stone + 0.1 * crag, 1.];
    std::array::from_fn(|i| mix(bed[i], target[i], shelf))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Design, Exit, Layout, Side};

    #[test]
    fn open_bends_keep_wheel_heights_and_the_complete_next_port() {
        for kind in [Environment::Island, Environment::Seafront, Environment::Gorge, Environment::Ridge] {
            for (side, byte) in [(Side::North, 0), (Side::South, 255)] {
                let design = Design {
                    environment: Some(kind),
                    shape: Some([byte; 8]),
                    exit: Exit::Pass,
                    side,
                    ..Default::default()
                };
                let site = Layout::destination(1, design);
                let next = Layout::destination(2, Design::default());
                for j in -192..=192 {
                    let y = j as f32 * 0.5;
                    assert_eq!(site.ground_height(256., y), next.ground_height(0., y));
                }
                for i in 392..=504 {
                    let u = i as f32 * 0.5;
                    let centre = site.line(u, false)[1];
                    for wheel in [-1.25, 0., 1.25] {
                        assert_eq!(site.ground_height(u, centre + wheel), BED);
                    }
                }
                let centre = site.line(224., false)[1];
                let [_, paving, _, median, _] = site.sample(224., centre);
                assert_eq!(paving, 0.);
                assert!(site.sample(224., centre + 1.25)[3] > median + 0.25);
                let shelf = site.ground_height(224., centre + site.side() * 17.);
                assert!(match kind {
                    Environment::Island | Environment::Seafront => shelf < BED,
                    Environment::Gorge => (BED..BED + 2.5).contains(&shelf),
                    Environment::Ridge => shelf > BED + 1.9,
                });
            }
        }
    }
}
