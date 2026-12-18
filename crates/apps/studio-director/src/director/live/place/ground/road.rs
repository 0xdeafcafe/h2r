//! Studio material brief a748ab99176c, Delta Halo and Forerunner materials
//! (articles only). Expose stone on the cut, keep dirt in the tracks and
//! carry the same matte floor through each shelter in either direction.
use super::{BED, ease, mix, window};
use crate::director::live::place::Environment;

pub(super) fn bank(
    kind: Environment,
    shape: [u8; 8],
    [u, v]: [f32; 2],
    centre: f32,
    [stone, crag, grit]: [f32; 3],
    mut surface: [f32; 5],
) -> [f32; 5] {
    let reach = window(u, 96., 107., 164., 176.);
    if reach == 0. || v > 0. {
        return surface;
    }
    let offset = -v - centre;
    let distance = offset.abs();

    // Keep the side facing the station open from the whole curve. Only
    // cut into the outer bank beyond the drive and both shoulders. The
    // beach uses its existing shingle and waterline instead of a rock cut.
    if !kind.is_coast() {
        let relief = f32::from(shape[4]) / 255.;
        let fault = offset + 1.6 * stone + 2. * crag;
        // The arrival strip is eight units off the axis, with a one-unit
        // standing radius. Noise can vary the cut beyond that footprint.
        let face = reach * ease((offset - 9.) / 3.) * window(fault, 9., 13., 15., 22.);
        let shelf = BED + 3.5 + 5. * relief + 1.5 * stone + crag;
        surface[0] = mix(surface[0], surface[0].max(shelf), face);
        surface[2] = surface[2].max(face);
        surface[3] = surface[3].max(face - 0.3);
    }

    // A wide paved apron looks like a straight road where the drive has
    // moved away from it. Let grass return between the wheel marks and
    // the footpath, except at the three transverse loading points.
    let junction = match kind {
        Environment::Gorge => window(u, 123., 126., 130., 133.),
        Environment::Island | Environment::Seafront => window(u, 117., 120., 124., 127.),
        Environment::Ridge => window(u, 107., 110., 114., 117.),
    };
    let lane = reach * (1. - ease((distance - 4.5) / 2.));
    let rut = 1. - ease(((distance - 1.25).abs() - 0.45) / 0.65);
    let shoulder = ease((distance - 2.) / 2.);
    let earth = -0.07 + 0.5 * rut - 0.4 * shoulder + 0.14 * stone + 0.04 * grit;
    surface[1] = mix(surface[1], junction, lane);
    surface[3] = mix(surface[3], earth, lane);
    surface
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Design, Kind, Layout, Side};

    #[test]
    fn a_noisy_cut_preserves_the_full_arrival_strip() {
        for kind in [Environment::Gorge, Environment::Ridge] {
            for u in [96., 100., 104., 108., 112., 116., 120.] {
                for v in [-7., -8., -9.] {
                    let surface = bank(kind, [255; 8], [u, v], 0., [1.; 3], [BED, 0., 0., 0., 0.]);
                    assert_eq!(surface[0], BED);
                }
            }
        }
    }

    #[test]
    fn curved_banks_keep_the_tracks_level_and_the_junctions_on_axis() {
        for (env, kind, start) in [
            (Environment::Gorge, Kind::Freight, 104),
            (Environment::Island, Kind::Shore, 124),
            (Environment::Seafront, Kind::Shore, 124),
            (Environment::Ridge, Kind::Landing, 112),
        ] {
            for (side, byte) in [(Side::North, 0), (Side::South, 255)] {
                let site = Layout::destination(
                    1,
                    Design {
                        environment: Some(env),
                        kind,
                        side,
                        shape: Some([byte; 8]),
                        ..Default::default()
                    },
                );
                let mut span = 0f32;
                for step in (start * 2)..=352 {
                    let u = step as f32 * 0.5;
                    let y = site.line(u, false)[1];
                    span = span.max(-site.side() * y);
                    for wheel in [-1.25, 0., 1.25] {
                        assert!((site.ground_height(u, y + wheel) - BED).abs() < 0.001);
                    }
                }
                assert!(span > 4.9);
                assert_eq!(site.line(start as f32, false)[1], 0.);
                assert_eq!(site.line(176., false)[1], 0.);
            }
        }
    }

    #[test]
    fn two_worn_tracks_and_a_grassy_median_replace_the_straight_apron() {
        let sample = |d: f32| {
            bank(
                Environment::Gorge,
                [128; 8],
                [140., -9. - d],
                9.,
                [0.; 3],
                [BED, 1., 0., 1., 1.],
            )
        };
        assert!(sample(0.)[3] < 0.);
        for d in [-1.25, 1.25] {
            let [z, paving, _, gravel, _] = sample(d);
            assert_eq!((z, paving), (BED, 0.));
            assert!(gravel > 0.25);
        }
    }
}
