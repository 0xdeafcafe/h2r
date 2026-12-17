//! Studio briefs bfe84520e83a (plan), 6bdfd9ea182e (materials), articles
//! valley-landmarks, forerunner-architecture and forerunner-terrain only.
//! The eastern cantilever points back over the sheltered landing. The
//! natural headland opposite it stays taller, with sky between the two.

use super::{Ground, Kit, Layout, Patch, Stream, ledge, loft, shore_bed, site, templates};
use agent_proto::hot::{ISLAND_HALF, ISLAND_U, ISLAND_V};

// Extrude a counterclockwise elevation across the slope. The small skew
// opens the mouth towards the beach and shows the soffit on the return.
fn lookout(at: [f32; 3], side: f32, reach: f32) -> Vec<site::Hull> {
    fn cut<const N: usize>(
        at: [f32; 3],
        side: f32,
        material: &str,
        ends: [f32; 2],
        profile: [[f32; 2]; N],
    ) -> site::Hull {
        let mut rings = ends.map(|v| profile.map(|[u, z]| [u, side * (v + 0.19 * u), z]));
        if side > 0. {
            rings.reverse();
        }
        loft(at, rings, material)
    }

    const SHELL: &str = "starter/forerunner_wall";
    const CORE: &str = "starter/forerunner_metal";
    const EDGE: &str = "starter/forerunner_panel";
    let tip = 3. - reach;
    let mut parts = vec![
        // A battered root and sloping knee carry the overhanging gallery.
        cut(
            at,
            side,
            SHELL,
            [5., 11.],
            [[12., -1.], [18., -1.], [16., 9.], [13., 11.], [9., 9.]],
        ),
        cut(
            at,
            side,
            CORE,
            [5.4, 10.6],
            [[5., 9.5], [12., 5.], [15., 9.5], [14., 11.5], [5., 11.5]],
        ),
        // Carry the floor out over the saddle. The glass sits back from
        // the bevel so the sky shows through between the angled piers.
        cut(
            at,
            side,
            SHELL,
            [4.1, 11.9],
            [
                [tip, 11.],
                [tip + 2., 9.5],
                [16., 9.5],
                [18., 11.],
                [18., 11.4],
                [tip, 11.4],
            ],
        ),
        cut(
            at,
            side,
            CORE,
            [4.45, 11.55],
            [[12., 11.3], [17.6, 11.3], [16., 14.1], [10., 14.1]],
        ),
        cut(
            at,
            side,
            "starter/forerunner_glass",
            [4.62, 4.7],
            [[tip + 1., 11.4], [12., 11.4], [10., 14.], [tip + 2., 14.]],
        ),
        cut(
            at,
            side,
            "starter/forerunner_glass",
            [4.7, 11.5],
            [
                [tip + 1., 11.4],
                [tip + 1.1, 11.4],
                [tip + 2.1, 14.],
                [tip + 2., 14.],
            ],
        ),
        cut(
            at,
            side,
            EDGE,
            [4.1, 11.9],
            [
                [tip + 0.4, 14.],
                [17., 14.],
                [15.5, 15.3],
                [tip + 3., 15.3],
                [tip + 0.4, 14.4],
            ],
        ),
    ];
    for ends in [[4.25, 4.94], [11., 11.75]] {
        parts.push(cut(
            at,
            side,
            SHELL,
            ends,
            [
                [tip + 0.6, 11.4],
                [tip + 1.6, 11.4],
                [tip + 2.6, 14.],
                [tip + 1.6, 14.],
            ],
        ));
        parts.push(cut(
            at,
            side,
            EDGE,
            ends,
            [[7.6, 11.4], [8.6, 11.4], [7.2, 14.], [6.3, 14.]],
        ));
    }
    // Recessed guide lights on the landing side, split at the knee.
    for [left, right] in [[tip + 1., 6.9], [9., 15.6]] {
        parts.push(cut(
            at,
            side,
            "starter/forerunner_light",
            [4.04, 4.14],
            [
                [left, 11.03],
                [right, 11.03],
                [right - 0.18, 11.24],
                [left + 0.18, 11.24],
            ],
        ));
    }
    parts
}

pub(super) fn dress(layout: &Layout, kit: &mut Kit, patches: &[Patch]) -> Result<(), String> {
    let side = layout.side();
    let centre = [layout.x + ISLAND_U, side * ISLAND_V, 0.];
    // Read the quantized island patches alone. The empty sea between here
    // and the mainland needs neither a raster nor extrapolated heights.
    let n = (4. * ISLAND_HALF) as usize + 1;
    let mut ground = Ground {
        at: [centre[0] - ISLAND_HALF, centre[1] - ISLAND_HALF],
        size: [n, n],
        step: 0.5,
        z: vec![None; n * n],
    };
    for p in patches {
        let [x, y] = std::array::from_fn(|i| (p.at[i] * 32 - ground.at[i] as i32) * 2);
        if x < 0 || y < 0 || x + 64 >= n as i32 || y + 64 >= n as i32 {
            continue;
        }
        for j in 0..=64 {
            for i in 0..=64 {
                ground.z[(y as usize + j) * n + x as usize + i] = Some(p.z(i, j));
            }
        }
    }
    let shape = layout.design.shape.ok_or("island needs a terrain shape")?;
    let relief = f32::from(shape[4]) / 255.;
    let cut = f32::from(shape[5]) / 255.;
    let mut rng = Stream::new(u32::from_le_bytes([shape[4], shape[5], shape[6], shape[7]]));
    let roles = templates::roles_for("incursion");
    let grey = roles.resolve("starter/covenant_rock")?;
    let warm = roles.resolve("role:cliff.rock")?;
    let wet = roles.resolve("role:ground.rock")?;
    // The highest stone stands behind the western tooth. Split beds walk
    // down its near face to a broken reef. A separate low run curls round
    // the eastern sand hook, leaving both flat equipment sites untouched.
    let mut hulls = Vec::new();
    for (u, v, span, rise, mat) in [
        (-17., 13. + 2. * cut, 6., 6. + 2. * relief, &grey),
        (-20., 9., 6.7, 5., &grey),
        (-13., 9., 5., 3.6, &warm),
        (-10., 6., 3.2, 3. + cut, &grey),
        (-21., 3., 5., 2.8, &warm),
        (-25., -1., 4.5, 2.1, &warm),
        (-22., -3., 3.4, 1.1, &wet),
        (-19., -8., 2.5, 1.2, &warm),
        (-17., -9., 1.6, 0.6, &wet),
        (18., 11., 5.4, 3.3, &grey),
        (21., 8., 4., 1.6, &warm),
        (20., -8. - 4. * cut, 4.1, 2.7, &warm),
        (18., -12. - 4. * cut, 3., 1.7, &warm),
        (17., -14. - 4. * cut, 2.5, 0.8, &wet),
        (14., -19. - 4. * cut, 2., 0.9, &wet),
    ] {
        let x = centre[0] + u;
        let y = centre[1] + side * v;
        let z = ground
            .sample(x, y)
            .ok_or("missing island outcrop footing")?;
        let bed = if rise >= 3. { ledge } else { shore_bed };
        hulls.push(bed(&mut rng, &ground, [x, y, z], span, rise, mat)?);
    }
    kit.items.push(site::Instance {
        id: format!("{}.island_reef:0", kit.prefix),
        hulls,
    });
    kit.items.push(site::Instance {
        id: format!("{}.island_lookout:0", kit.prefix),
        hulls: lookout(centre, side, 4. * cut),
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Design, Environment, Kind, Side};

    #[test]
    fn both_island_landings_clear_the_reef_and_lookout() {
        for (side, byte) in [(Side::North, 255), (Side::South, 0)] {
            let layout = Layout::destination(
                4,
                Design {
                    kind: Kind::Shore,
                    environment: Some(Environment::Island),
                    side,
                    shape: Some([byte; 8]),
                    ..Design::default()
                },
            );
            let mut kit = Kit {
                prefix: "terrain".into(),
                origin: [layout.x, 0., 4.],
                items: Vec::new(),
            };
            dress(&layout, &mut kit, &layout.ground().unwrap()).unwrap();
            assert_eq!(kit.items.len(), 2);
            let cx = layout.x + ISLAND_U;
            let point = |u: f32, v: f32| [cx + u, layout.side() * (ISLAND_V + v), 2.5];
            for h in kit.items.iter().flat_map(|i| &i.hulls) {
                for &[x, y, z] in h.faces.iter().flat_map(|f| &f.ring) {
                    assert!(
                        h.planes
                            .iter()
                            .all(|&[a, b, c, d]| a * x + b * y + c * z <= d + 0.002)
                    );
                }
                // Sweep the saddle under the lookout and the turning area
                // between the two equipment pads at Warthog clearance.
                for (from, to, radius) in [
                    (point(0., -8.), point(0., 11.), 1.5),
                    (point(0., -4.), point(0., -4.), 5.),
                ] {
                    assert!(!pathfind::incursion::intersects(
                        &h.planes, from, to, 0., 2.5, radius
                    ));
                }
            }
        }
    }
}
