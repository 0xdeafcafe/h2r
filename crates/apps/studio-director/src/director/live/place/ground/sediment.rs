//! Gravel and sand at the river's edge. Studio material brief 6bdfd9ea182e,
//! terrain guidance. Use the existing sand layer only beyond the road.
use super::{SAMPLES, cell_weights, ease, value, window};

pub(super) fn tile([u, v]: [f32; 2]) -> bool {
    (64. ..192.).contains(&u) && (32. ..96.).contains(&v)
}

/// The road's fourth layer is free on these tiles. Use local depth and
/// bank slope to keep gravel below the surface and stone on steep cuts.
/// Work at the cell centre to avoid shifting the bar on the opposite bank.
pub(super) fn paint(values: &[[f32; 5]], k: usize, u: f32, v: f32) -> [u8; 4] {
    let base = cell_weights(values, k);
    let reach = window(u, 70., 79., 163., 172.) * window(v, 52., 55.5, 73., 76.);
    if reach == 0. {
        return base;
    }
    let [a, b, c, d] = [k, k + 1, k + SAMPLES, k + SAMPLES + 1].map(|i| values[i][0]);
    let above = (a + b + c + d) * 0.25 + 5.5;
    let rise = (b - a + d - c).hypot(c - a + d - b);
    let eddy = value(241, [u * 0.18, v * 0.48, 0.3]);
    let grain = value(119, [u * 0.69, v + 0.11 * u, 1.7]);
    let width = 0.68 + 0.27 * eddy + 0.12 * grain;
    let band = window(above, -1.42, -0.16, 0.08, width + 0.52);
    let sand = reach
        * band
        * (0.65 + 0.16 * grain + 0.12 * eddy)
        * (1. - 0.8 * ease((rise - 0.42) / 1.12));
    let wet = reach * (1. - ease((above - width) / 0.65));
    if wet == 0. {
        return base;
    }
    // Set aside the seam of sand first. Gravel takes over from grass
    // under water and the steepest parts retain their cliff material.
    let sand = (255. * sand).round() as u8;
    let left = 255 - sand;
    let scale = f32::from(left) / 255.;
    let cliff = (scale * f32::from(base[2])).round() as u8;
    let grass = ((scale * f32::from(base[0]) * (1. - wet)).round() as u8).min(left - cliff);
    [grass, left - cliff - grass, cliff, sand]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Design, Environment, Kind, Layout, Side};
    use agent_proto::hot::BEACH_SAND;

    #[test]
    fn both_riverbanks_expose_sand_between_the_gravel_and_the_grass() {
        for side in [Side::North, Side::South] {
            let layout = Layout::destination(
                2,
                Design {
                    environment: Some(Environment::Gorge),
                    kind: Kind::Freight,
                    side,
                    shape: Some([128; 8]),
                    ..Design::default()
                },
            );
            let mut shallow = 0;
            let mut deep = 0;
            for patch in layout.ground().unwrap() {
                let [x, y] = patch.at.map(|c| (c * 32) as f32);
                if !tile([x + 16. - layout.x, layout.side() * (y + 16.)]) {
                    assert_ne!(patch.materials[3], BEACH_SAND);
                    continue;
                }
                assert_eq!(patch.materials[3], BEACH_SAND);
                for (i, weights) in patch.weights.chunks_exact(4).enumerate() {
                    assert_eq!(weights.iter().copied().map(u16::from).sum::<u16>(), 255);
                    let (c, r) = (i % 64, i / 64);
                    let v = layout.side() * (y + r as f32 * 0.5 + 0.25);
                    if !(52. ..76.).contains(&v) {
                        assert_eq!(weights[3], 0);
                    }
                    let z = (patch.z(c, r)
                        + patch.z(c + 1, r)
                        + patch.z(c, r + 1)
                        + patch.z(c + 1, r + 1))
                        * 0.25;
                    if (-5.65..-5.45).contains(&z) && weights[3] > 45 {
                        shallow += 1;
                    }
                    if z < -7. {
                        deep += 1;
                        assert_eq!(weights[3], 0);
                    }
                }
            }
            assert!(shallow > 60 && deep > 140, "shallow {shallow}, deep {deep}");
        }
    }
}
