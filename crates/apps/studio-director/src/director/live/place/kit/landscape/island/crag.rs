//! The paired beds above the western gully. Studio briefs bfe84520e83a
//! and 6bdfd9ea182e, valley-landmarks and forerunner-terrain articles.
use super::super::{Ground, Stream, TAU, bury_toe, loft, site};

/// A broad weathered brow turns into a short, slanted cap. The beds
/// tilt away from each other across the joint. Spend eleven draws per
/// bed like the adjoining ledges to preserve the reef and beach cover.
pub(super) fn bed(
    rng: &mut Stream,
    ground: &Ground,
    at: [f32; 3],
    span: f32,
    rise: f32,
    dip: f32,
    mat: &str,
) -> Result<site::Hull, String> {
    let side = at[1].signum();
    let strike = rng.range(-0.15, 0.13);
    let slope = dip + rng.range(-0.05, 0.05);
    let pivot = rng.range(0.13, 0.31) * dip.signum();
    let points: [_; 6] =
        std::array::from_fn(|i| ((i as f32 + 0.13 + rng.signed() * 0.17) * (TAU / 6.)).sin_cos());
    let shoulder = rng.range(0.16, 0.27);
    let cap = rng.range(0.28, 0.39);
    let ring = |scale: f32, height: f32| {
        let mut ring = points.map(|(v, u)| {
            let x = u * scale + (1. - scale) * pivot;
            let y = v * scale + (1. - scale) * 0.28;
            [
                span * x,
                side * span * (0.53 * y + strike * x - 0.09),
                rise * height + span.min(rise) * (slope * x + 0.17 * y),
            ]
        });
        if side < 0. {
            ring.reverse();
        }
        ring
    };
    // Contract faster between each successive pair of rings to keep
    // the collision planes convex even when the toe drops into a hollow.
    let mut toe = ring(1., -0.5);
    bury_toe(ground, at, &mut toe)?;
    Ok(loft(
        at,
        [toe, ring(0.83, shoulder), ring(0.57, 0.72), ring(cap, 0.98)],
        mat,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_crowns_recede_in_stages_without_moving_the_reef() {
        for side in [-1., 1.] {
            let ground = Ground {
                at: [976., side * 398. - 16.],
                size: [65, 65],
                step: 0.5,
                z: vec![Some(3.); 65 * 65],
            };
            for byte in [0, 64, 128, 192, 255] {
                let mut rng = Stream::new(u32::from_le_bytes([byte; 4]));
                let mut original = rng.clone();
                for (span, rise, dip) in [(6., 8., 0.21), (6.7, 5., -0.13)] {
                    let at = [992., side * 398., 14.];
                    let hull = bed(&mut rng, &ground, at, span, rise, dip, "rock").unwrap();
                    super::super::ledge(&mut original, &ground, at, span, rise, "rock").unwrap();
                    assert_eq!(hull.faces.len(), 20);
                    assert_eq!(hull.planes.len(), hull.faces.len());
                    assert!(hull.faces[0].ring.iter().all(|p| p[2] <= 2.501));
                    let width = |band: usize| {
                        let xs = || hull.faces[band..band + 6].iter().map(|f| f.ring[2][0]);
                        xs().fold(f32::NEG_INFINITY, f32::max) - xs().fold(f32::INFINITY, f32::min)
                    };
                    let [shoulder, brow, top] = [2, 8, 14].map(width);
                    assert!(shoulder > brow + 2. && brow > top + 1.5 && top > 2.5);
                    for &[x, y, z] in hull.faces.iter().flat_map(|f| &f.ring) {
                        assert!(
                            hull.planes
                                .iter()
                                .all(|&[a, b, c, d]| { a * x + b * y + c * z <= d + 0.002 })
                        );
                    }
                }
                assert_eq!(rng.next_u32(), original.next_u32());
            }
        }
    }
}
