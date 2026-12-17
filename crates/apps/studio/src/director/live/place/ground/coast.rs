//! Studio plan brief bfe84520e83a, valley-landmarks, forerunner-architecture
//! and forerunner-terrain (articles only). Positive v points out to sea.
//! Both temple sites have the same continuous mainland. The distant
//! island occupies a separate four-patch square on the same height datum.
use super::{BED, ease, mix, window};
use crate::director::live::place::Environment;
use agent_proto::hot::{COAST_BOUNDS, ISLAND_HALF, ISLAND_U, ISLAND_V, SEA_LEVEL, SHOAL_Z};
use forge_shapes::noise::{fbm, value};

/// The beach tiles have no built floors. Keep all other material channels
/// consistent with their neighbours. Both sand masks end before the road.
pub(super) fn sand_tile(u: f32, v: f32) -> bool {
    let [west, _, east, _] = COAST_BOUNDS;
    v >= 32. && u >= west && u <= east
}

pub(super) fn surface(
    _kind: Environment,
    shape: [u8; 8],
    [u, v]: [f32; 2],
    [stone, crag, peak]: [f32; 3],
    original: [f32; 5],
) -> [f32; 5] {
    let [west, near, east, far] = COAST_BOUNDS;
    if v <= 3. || u <= west || u >= east {
        return original;
    }

    // Leave the fork, kiosk and fortress doors on their existing grade.
    // The full outer edge between 64 and 192 meets the ocean bed exactly.
    let apron = 15. * (1. - ease((u - 68.) / 14.)) + 15. * ease((u - 158.) / 16.);
    let reach = window(u, west, 64., 192., east) * ease((v - 3. - apron) / 5.);
    if reach == 0. {
        return original;
    }
    let relief = f32::from(shape[4]) / 255.;
    let cut = f32::from(shape[5]) / 255.;
    let lane = window(u, 79., 88., 105., 112.);
    let fracture = (stone * 4. + peak * 2. + crag * 3.).clamp(-5., 5.);
    // The mooring, lower aisle and temple share one continuous shelf.
    // Along the launch lane the same grade runs under all four wheels.
    let shelf = window(u, 105., 112., 192., 208.);
    let toe = mix(near + 5. + fracture, 64. + 0.45 * fracture, shelf);
    let toe = mix(toe, near, lane);
    // Two shallow arcs run out beyond the low points of the strand.
    // Let their ends vary with the cut, keeping the launch grade fixed.
    let bight = window(u, 107., 120. + 6. * cut, 131., 156.);
    let point_bar = window(u, 53., 66., 72. + 5. * cut, 88.);
    let shore = 5.
        + 8. * bight
        + 6. * point_bar
        + 3.5 * ((u - 119.) * 0.099 + 4. * cut).sin()
        + 0.55 * fracture;
    let bottom = far - (1. - lane) * shore.clamp(1., 16.);
    // Keep a gentle grade down to the wet sand instead of flattening
    // the whole launch lane just below the waterline.
    let t = ((v - toe) / (bottom - toe)).clamp(0., 1.);
    let tide = mix(ease(t), t, 0.6 * lane);
    let mut z = mix(BED, SHOAL_Z, tide);

    // An angled sandstone point flanks the long approach on the west.
    // Opposite it a lower spur shelters the temple from the exit bend.
    let point = window(
        u + 0.24 * (v - 46.) + fracture,
        41.,
        53.,
        65. + 5. * cut,
        87.,
    );
    let point = point * window(v, 21., 38., 52. + 9. * cut, 90.) * (1. - lane);
    let ridge = window(u, 192., 201., 209., 216.) * window(v + fracture, 25., 42., 56., 85.);
    z += point * (9. + 15. * relief + 3. * peak) + ridge * (6. + 8. * cut + 2. * stone);
    let rock = point.max(ridge);
    let cache = window(u, 131., 135., 146., 151.) * window(v, 12., 16., 22., 25.);
    let sand = ease((v - 37. + 0.5 * fracture) / 13.)
        * (1. - ease((z - SEA_LEVEL - 1.65 + 0.16 * fracture) / 2.35))
        * (1. - rock);
    let gravel = -0.32 + 0.18 * stone + 0.07 * peak + 0.18 * lane;
    let target = [z, cache.max(sand), rock, gravel.max(rock - 0.25), 1. - rock];
    std::array::from_fn(|i| mix(original[i], target[i], reach))
}

/// A shallow, straight landfall leads to a grass saddle. The broken crown
/// rises behind its west shoulder, leaving a lower return on the east.
pub(super) fn island(shape: [u8; 8], u: f32, v: f32) -> [f32; 5] {
    let x = u - ISLAND_U;
    let y = v - ISLAND_V;
    let h = ISLAND_HALF;
    let cut = f32::from(shape[5]) / 255.;
    let relief = f32::from(shape[4]) / 255.;
    let stone = fbm(379, [x / 13., y / 12., cut], 3);
    let crag = value(81, [x / 8., y / 9., relief]);
    let bend = (3.4 * stone + 1.9 * crag).clamp(-4., 4.);
    let drive = 1. - ease((x.abs() - 6.) / 10.);
    let strand = window(x, -h, -19. + 0.5 * bend, 19. + 0.5 * bend, h)
        * window(y, -h, -8. + (1. - drive) * bend * 0.4, 17. + bend, h);
    let axis = x + 0.38 * (y - 11.) + bend;
    let crown = window(axis, -29., -19., -12. + 4. * cut, 1.) * window(y, 3., 11., 16., 29.);
    let face = window(axis, -24., -16., -9., 0.) * window(y, 7., 9.5, 14., 18.);
    let hill = window(x, -5., 7., 10. + 6. * cut, 29.) * window(y, 3., 16., 19., 30.);
    let spur = window(x, 15., 21., 24., 31.) * window(y + bend, -19., -8., -3., 8.);
    let relief_z = crown * (9. + 8. * relief + 2. * crag)
        + face * 4.
        + hill * (4. + 2.5 * cut + stone)
        + spur * (3. + relief);
    let z = mix(SHOAL_Z, 2.5 + relief_z, strand);
    let rock = face.max(crown * 0.70).max(spur * 0.48);
    let sand = 1. - ease((z - SEA_LEVEL - 1.15 + 0.09 * bend) / 1.05);
    let gravel = -0.37 + 0.18 * crag + 0.12 * stone;
    [z, sand, rock, gravel.max(rock - 0.25), 0.65 * (1. - rock)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Approach, Design, Exit, Kind, Layout, Scale, Side};
    use agent_proto::hot::BEACH_SAND;

    fn sites(kind: Environment) -> impl Iterator<Item = Layout> {
        [
            (
                1,
                Side::North,
                Exit::Tunnel,
                Scale::Compact,
                Approach::Split,
                0,
            ),
            (
                2,
                Side::South,
                Exit::Pass,
                Scale::Wide,
                Approach::Switchback,
                255,
            ),
            (
                4,
                Side::South,
                Exit::Tunnel,
                Scale::Wide,
                Approach::Split,
                128,
            ),
        ]
        .into_iter()
        .map(move |(index, side, exit, scale, approach, byte)| {
            Layout::destination(
                index,
                Design {
                    kind: Kind::Shore,
                    environment: Some(kind),
                    side,
                    exit,
                    scale,
                    approach,
                    shape: Some([byte; 8]),
                    ..Design::default()
                },
            )
        })
    }

    fn half_steps(a: f32, b: f32) -> impl Iterator<Item = f32> {
        ((2. * a) as i32..=(2. * b) as i32).map(|i| i as f32 * 0.5)
    }

    #[test]
    fn both_mainland_beaches_open_at_the_shoal_and_keep_the_temple_dry() {
        let [west, near, east, far] = COAST_BOUNDS;
        for kind in [Environment::Island, Environment::Seafront] {
            for site in sites(kind) {
                let z = |u, v| site.ground_height(u, site.side() * v);
                for u in half_steps(west, east) {
                    assert!(z(u, near) > SEA_LEVEL, "{kind:?} wet edge {u},{near}");
                    if (64. ..=192.).contains(&u) {
                        assert_eq!(z(u, far), SHOAL_Z, "{kind:?} open edge {u},{far}");
                    } else {
                        assert!(z(u, far) >= SHOAL_Z);
                    }
                }
                for v in half_steps(near, far) {
                    for u in [west, east] {
                        assert!(z(u, v) > SEA_LEVEL, "{kind:?} wet edge {u},{v}");
                    }
                }
                // Reach the outer edge across a broad, gently graded lane.
                for u in half_steps(88., 105.) {
                    let mut last = BED;
                    for v in half_steps(0., far) {
                        let h = z(u, v);
                        assert!((h - last).abs() <= 0.055, "steep beach at {u},{v}");
                        assert!((h - z(96., v)).abs() < 0.001, "cross slope at {u},{v}");
                        last = h;
                    }
                    assert!(z(u, far - 3.) < SEA_LEVEL);
                }
                for u in half_steps(112., 192.) {
                    for v in [14., 18., 24., 29., 30., 31., 38., 48., 56., 61.] {
                        assert!(z(u, v) > SEA_LEVEL, "channel at {u},{v}");
                    }
                }
                for v in half_steps(0., 48.) {
                    assert_eq!(z(122., v), BED, "pier grade at {v}");
                }
                let waterline = |u| {
                    half_steps(near, far)
                        .find(|&v| z(u, v) <= SEA_LEVEL)
                        .unwrap()
                };
                let line: Vec<_> = half_steps(88., 192.).map(waterline).collect();
                let low = line.iter().copied().fold(f32::INFINITY, f32::min);
                let high = line.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                assert!(high - low >= 5., "straight shoreline {low}..{high}");
            }
        }
    }

    #[test]
    fn the_four_remote_tiles_share_the_shoal_and_keep_their_landing_clear() {
        for site in sites(Environment::Island).take(2) {
            let patches = site.ground().unwrap();
            assert_eq!(patches.len(), 52);
            let mut corners = std::collections::BTreeMap::new();
            for p in &patches {
                let [cx, cy] = p.at;
                if (-3..3).contains(&cy) {
                    if (cx * 32) as f32 == site.x + 96. {
                        let row = if site.side() > 0. { 2 } else { -3 };
                        if cy == row {
                            assert_eq!(p.materials[3], BEACH_SAND);
                            let r = if site.side() > 0. { 63 } else { 0 };
                            assert_eq!(p.weights[(r * 64 + 1) * 4 + 3], 255);
                        }
                        if cy == 0 {
                            assert_eq!(p.materials[3], "starter/forerunner_floor");
                        }
                    }
                    continue;
                }
                assert_eq!(p.materials[3], BEACH_SAND);
                for j in 0..=64 {
                    for i in 0..=64 {
                        let x = cx * 64 + i as i32 - (site.x * 2.) as i32;
                        let y = (cy * 64 + j as i32) * site.side() as i32;
                        let z = p.z(i, j);
                        if let Some(other) = corners.insert((x, y), z) {
                            assert_eq!(z, other, "remote seam at {x},{y}");
                        }
                        if (x as f32 * 0.5 - ISLAND_U).abs() == ISLAND_HALF
                            || (y as f32 * 0.5 - ISLAND_V).abs() == ISLAND_HALF
                        {
                            assert_eq!(z, SHOAL_Z, "remote perimeter at {x},{y}");
                        }
                    }
                }
            }
            assert_eq!(corners.len(), 129 * 129);
            let centre_v = ISLAND_V as i32;
            let height = |u: i32, v: i32| corners[&(2 * u, 2 * v)];
            for u in 122..=134 {
                let mut last = SHOAL_Z;
                for v in (2 * (centre_v - ISLAND_HALF as i32))..=(2 * (centre_v + 2)) {
                    let h = corners[&(2 * u, v)];
                    assert!(
                        (last..=last + 0.085).contains(&h),
                        "landing at {u},{}",
                        v as f32 / 2.
                    );
                    assert_eq!(h, corners[&(256, v)]);
                    last = h;
                }
                assert_eq!(last, 2.5);
            }
            for centre in [116, 140] {
                for u in centre - 2..=centre + 2 {
                    for v in centre_v - 6..=centre_v - 2 {
                        assert_eq!(height(u, v), 2.5, "prop footing {u},{v}");
                    }
                }
            }
            assert!(height(112, centre_v + 13) > height(142, centre_v + 13) + 2.);
            assert!(height(142, centre_v + 13) > 3.5);
        }
        let mainland = sites(Environment::Seafront).next().unwrap();
        assert_eq!(mainland.ground().unwrap().len(), 48);
    }
}
