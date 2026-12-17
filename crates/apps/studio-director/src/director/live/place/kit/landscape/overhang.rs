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
