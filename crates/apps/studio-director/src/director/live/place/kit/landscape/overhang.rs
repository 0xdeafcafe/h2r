//! Ick plan brief 9cb601589447, forerunner-terrain, valley-landmarks,
//! forerunner-architecture. Articles only. Keep the sky over the wash
//! when the opposite drive already runs inside the deep gallery.

use super::{loft, site};

// The outer wash outcrop sits twelve units beyond the road at station 47.
// The wash reaches its widest offset by station 40 and never exceeds it.
// Shear each bed along a different fault, keeping its end faces planar.
pub(super) fn wash(
    [x, y, ground]: [f32; 3],
    shape: [u8; 8],
    warm: &str,
    pale: &str,
) -> Vec<site::Hull> {
    let side = y.signum();
    let at = [x - 47., y - 12. * side, 0.];
    let bed = |ends: [f32; 2], rake: f32, profile: [[f32; 2]; 6], mat: &str| {
        let rings = ends.map(|u| {
            let mut ring =
                profile.map(|[v, z]| [u + rake * (v - 6.) + 0.1 * (z - 10.), side * v, z]);
            if side < 0. {
                ring.reverse();
            }
            ring
        });
        loft(at, rings, mat)
    };
    let foot = (ground - 2.).min(0.);
    let crown = 19. + 6. * f32::from(shape[4]) / 255.;
    let split = 37. + 3. * f32::from(shape[5]) / 255.;
    let lip = -2.7 - 1.4 * f32::from(shape[2]) / 255.;
    vec![
        // The root stays at least five units outside the wheel line.
        // Both projecting beds penetrate this mass at v=9, z=12.
        bed(
            [29., 48.],
            0.08,
            [
                [5., foot],
                [17., foot],
                [19., 13.],
                [13., crown],
                [8., 17.],
                [5.4, 10.],
            ],
            warm,
        ),
        bed(
            [29., split + 0.6],
            -0.22,
            [
                [lip, 10.],
                [5., 8.3],
                [14., 9.],
                [16., 16.],
                [7., 18.],
                [lip + 1., 12.],
            ],
            pale,
        ),
        bed(
            [split - 0.6, 46.],
            -0.08,
            [
                [-3., 9.],
                [3., 8.1],
                [12., 9.4],
                [14., 15.],
                [6., 16.],
                [-1., 13.],
            ],
            warm,
        ),
    ]
}

#[test]
fn both_beds_bear_on_the_wall_and_cover_the_clear_wash() {
    for side in [-1., 1.] {
        for timing in [0, 255] {
            for relief in [0, 255] {
                for cut in [0, 255] {
                    let shape = [128, 128, timing, 128, relief, cut, 128, 0];
                    let road = 10. * side;
                    let hulls = wash([1047., road + 12. * side, 4.], shape, "warm", "pale");
                    let inside = |h: &site::Hull, u: f32, v: f32, z: f32| {
                        h.planes.iter().all(|&[a, b, c, d]| {
                            a * (1000. + u) + b * (road + side * v) + c * z <= d + 0.002
                        })
                    };
                    assert!(inside(&hulls[0], 47., 12., 3.));
                    for (i, u) in [(1, 34.), (2, 43.)] {
                        assert!(inside(&hulls[0], u, 9., 12.));
                        assert!(inside(&hulls[i], u, 9., 12.));
                    }
                    for u in 32..=46 {
                        assert!(hulls.iter().any(|h| inside(h, u as f32, 0., 11.)));
                    }
                    // A convex hull wholly beyond one boundary clears
                    // the entire drive and walk, including between knots.
                    for (i, hull) in hulls.iter().enumerate() {
                        for &[x, y, z] in hull.faces.iter().flat_map(|f| &f.ring) {
                            assert!((1024.0..1051.0).contains(&x));
                            assert!(if i == 0 {
                                side * (y - road) >= 5.
                            } else {
                                z >= 8.
                            });
                            assert!(inside(hull, x - 1000., side * (y - road), z));
                        }
                    }
                }
            }
        }
    }
}

// Studio briefs bfe84520e83a and 6bdfd9ea182e, article guidance only.
// The hill path runs along v=22 at z=-2 relative to the upper ground,
// then turns inland at u=82. Split the roof along the joints of the
// spur and let the forward ribs reach the ground on the road side.
pub(in super::super) fn ridge_cave(side: f32, shape: [u8; 8]) -> Result<Vec<site::Hull>, String> {
    let roles = super::templates::roles_for("incursion");
    let mat = roles.resolve("role:ground.rock")?;
    let relief = f32::from(shape[4]) / 255.;
    let cut = f32::from(shape[5]) / 255.;
    let mut rng = super::Stream::new(u32::from_le_bytes([shape[0], shape[2], shape[3], shape[6]]));
    // Each waist follows a different joint. Scale one ring about an
    // eccentric centre for the toe and cap so the faces stay planar.
    let mut bed = |[u, v]: [f32; 2], [a, b]: [f32; 2], [base, waist, top]: [f32; 3], tilt: f32| {
        let phase = rng.range(-0.4, 0.4);
        let rim: [_; 8] = std::array::from_fn(|i| {
            (phase + (i as f32 + rng.signed() * 0.13) * (super::TAU / 8.)).sin_cos()
        });
        let (lean, back) = (rng.range(-0.47, 0.47), rng.range(-0.2, 0.45));
        let ring = |r: f32, h: f32| {
            let mut section = rim.map(|(y, x)| {
                let x = x * r + lean * (1. - r);
                let y = y * r + back * (1. - r);
                [
                    u + a * x,
                    side * (v + b * y),
                    h + tilt * (0.62 * x + 0.38 * y),
                ]
            });
            if side < 0. {
                section.reverse();
            }
            section
        };
        loft(
            [0.; 3],
            [ring(0.73, base), ring(1., waist), ring(0.45, top)],
            &mat,
        )
    };
    Ok(vec![
        // Rear roots penetrate the hillside on either side of the fault.
        bed([92., 30.], [7.5, 5.4], [-6., 3., 15. + 4. * relief], 3.),
        bed([102., 30.], [6.4, 5.25], [-6., 4., 11. + 2. * cut], -2.),
        // Overlapping shelves share the roof and run out at different heights.
        bed([92., 22.], [7.8, 11.8], [2.5, 5.3, 11. + 2. * relief], -1.3),
        bed([102., 22.], [7.2, 10.6], [2.4, 4.6, 8. + cut], 1.2),
        bed([91., 14.], [5.3, 4.], [-5., 2.8, 9.], 1.8),
        bed([103., 15.], [4.4, 3.8], [-5., 3.2, 7.], -1.2),
        // Fallen rock breaks up the two feet while the window stays open.
        bed([88., 12.], [3.3, 3.], [-4., -0.8, 2.2], 1.2),
        bed([105., 12.], [3.6, 3.], [-4., -0.9, 1.], -0.9),
        bed([93., 11.], [2.8, 1.9], [-4., -0.5, 3.3], 1.3),
        bed([100.5, 13.], [2.1, 2.8], [-4., -1., 1.5], -0.6),
        bed([95., 10.4], [1.5, 1.2], [-3.4, -1.7, -0.5], -0.35),
        bed([97., 29.], [4., 4.], [-4., 1.5, 8.], 1.8),
    ])
}

#[test]
fn ridge_roof_bears_on_both_banks_of_the_walk() {
    for side in [-1., 1.] {
        for relief in [0, 255] {
            for cut in [0, 255] {
                let rock = ridge_cave(side, [128, 128, 128, 128, relief, cut, 0, 0]).unwrap();
                let inside = |i: usize, u: f32, v: f32, z: f32| {
                    rock[i]
                        .planes
                        .iter()
                        .all(|&[a, b, c, d]| a * u + b * side * v + c * z <= d + 0.002)
                };
                for (i, u) in [(0, 91.), (1, 103.)] {
                    assert!(inside(i, u, 27., -2.));
                    assert!(inside(i, u, 27., 4.) && inside(i + 2, u, 27., 4.));
                    assert!(inside(i + 4, u, 16., 4.) && inside(i + 2, u, 16., 4.));
                    assert!(inside(i + 4, u, 16., -2.));
                }
                for u in 88..=105 {
                    assert!((2..4).any(|i| inside(i, u as f32, 22., 4.)));
                }
                for (i, hull) in rock.iter().enumerate() {
                    for &[u, y, z] in hull.faces.iter().flat_map(|f| &f.ring) {
                        let v = y * side;
                        assert!(inside(i, u, v, z));
                        assert!((84. ..110.).contains(&u) && v >= 9.);
                        assert!(match i {
                            0 | 1 | 11 => v >= 24.5,
                            2 | 3 => z >= 1.4,
                            _ => v <= 19.,
                        });
                    }
                }
            }
        }
    }
}
