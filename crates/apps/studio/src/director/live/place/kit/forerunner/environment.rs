//! Ick brief bfe84520e83a (valley-landmarks, forerunner-architecture,
//! forerunner-terrain, articles only). The structure consumes a reserved
//! flight and lower door. Never move a tread to fit its silhouette.
use super::super::{Part, human, slab};
use super::{FLOOR, Kit, Layout, MASS, PANEL, SLOT, Section};
use crate::director::live::place::Environment;

mod architecture;
mod interior;

// The return stands less than one unit from the launch. Face the steep
// bank with a single battered wall, flared under the three slab bearings.
// The cap slopes into the slab underside. Its ends run into the sand
// more steeply than the fill, so the seaward end disappears below grade.
fn return_abutment(kit: &mut Kit, side: f32) {
    let mut wall = Section::default();
    super::blade(
        &mut wall,
        MASS,
        [-0.435, 0.05],
        [0.09, 0.],
        side,
        &[
            [34., -4.25],
            [76.5, -4.25],
            [76.5, -4.05],
            // Start the fall under the slab. At v=68 the inner edge
            // still bears on its underside and just clears the sand below.
            [67.8, -0.46],
            [46., -0.46],
            [34., -1.38],
        ],
    );
    for v in [48., 57., 66.] {
        super::blade(
            &mut wall,
            PANEL,
            [-0.58, 0.03],
            [0.07, 0.],
            side,
            &[
                [v - 0.95, -3.6],
                [v + 0.95, -3.6],
                [v + 0.6, -0.8],
                [v + 0.37, -0.49],
                [v - 0.37, -0.49],
                [v - 0.6, -0.8],
            ],
        );
    }
    wall.on_grade(kit, "return_abutment", [106., 0., 0.], [0., 0.8]);
}

impl Layout {
    pub(in super::super) fn station(&self, kit: &mut Kit, env: Environment) -> Result<(), String> {
        let s = self.side();
        let d = env.offset() as f32;
        let (turn, floor, rise) = pathfind::incursion::profile(env.offset()).unwrap();
        let x = turn + 54.;
        let shape = self.design.shape.ok_or("missing environment controls")?;
        let relief = f32::from(shape[4]) / 255.;
        let span = f32::from(shape[0]) / 255.;
        let at = |u, v| [u, s * v];
        let slope = |u, v, z, a, b, h, width| Part::Ramp {
            from: [u, s * v, z],
            to: [a, s * b, h],
            width,
        };
        let mut local = Kit {
            origin: [self.x, 0., floor],
            prefix: kit.prefix.clone(),
            items: vec![],
        };
        local.add(
            "walk",
            FLOOR,
            vec![
                slope(turn + 6., d, 0., x - 12., d, rise, 5.),
                slab(at(x, d), [24., 10.], rise, 0.42),
            ],
        )?;
        local.add(
            "stores_floor",
            FLOOR,
            vec![slab(at(x, d), [19., 11.], 0.03, 0.22)],
        )?;
        // Raked cheeks frame the lower door. The control and supply aisle
        // overlap in plan, with a clear opening across both levels.
        let mut shell = Section::default();
        // The east cheek sits beyond the reach of the lower pickup.
        let east = if env.is_coast() { 8. } else { 7. };
        for a in [x - 8., x + east] {
            for sign in [-1., 1.] {
                shell.cut(
                    MASS,
                    [a, a + 1.],
                    s * sign,
                    &[
                        [sign * d + 3.4, -0.75],
                        [sign * d + 5.0, -0.75],
                        [sign * d + 4.8, rise - 0.4],
                        [sign * d + 2.6, rise - 0.4],
                    ],
                );
            }
        }
        shell.cut(
            SLOT,
            [x - 12., x + 12.],
            s,
            &[
                [d - 5., rise - 0.4],
                [d - 5., rise - 0.6],
                [d - 3., rise - 1.],
                [d + 3., rise - 1.],
                [d + 5., rise - 0.6],
                [d + 5., rise - 0.4],
            ],
        );
        shell.place(&mut local, "bearing", [0.; 3], 0.);
        if !env.is_coast() {
            human::raised(&mut local, rise, |upper| {
                if env == Environment::Gorge {
                    human::radio_bench(upper, x - 1., s * (d + 0.25), s)
                } else {
                    human::radio_bench(upper, x - 4., s * d, s)
                }
            })?;
        }
        let landing = [x, s * d, rise];
        match env {
            Environment::Gorge => {
                let h = rise + 4. + 2. * relief;
                architecture::vault(&mut local, landing, h, span);
                interior::wall_complex(&mut local, landing, h, shape);
                // The stone lintels over the descending path have independent
                // ends so the sky reappears between them.
                for (i, u) in [12., 27.].into_iter().enumerate() {
                    let top = 14. + span * 4. - i as f32 * 3.;
                    let rock = "starter/covenant_rock";
                    let range = [s * u, s * (u + 9.)];
                    let range = [range[0].min(range[1]), range[0].max(range[1])];
                    local.longitudinal(
                        &format!("arch{i}"),
                        rock,
                        range,
                        &[
                            [77., top - 2.],
                            [85., top - 4.],
                            [98., top - 4.],
                            [98., top + 3.],
                            [77., top + 1.],
                        ],
                    );
                    local.longitudinal(
                        &format!("buttress{i}"),
                        rock,
                        range,
                        &[[93., -3.], [100., -3.], [98., top + 3.], [91., top - 1.]],
                    );
                }
                local.add(
                    "return",
                    FLOOR,
                    vec![
                        slab(at(160., 46.), [4., 4.], rise, 0.42),
                        slope(160., 44., rise, 160., 12., 4. - floor, 4.),
                    ],
                )?;
            }
            Environment::Island | Environment::Seafront => {
                architecture::relay(&mut local, landing, relief, span);
                interior::relic_temple(&mut local, landing, shape);
                local.add(
                    // Stand proud of the level sand bar so neither the pier
                    // nor the return plates share a draw plane with terrain.
                    "pier",
                    FLOOR,
                    vec![slab(at(122., 30.), [12., 36.], 0.03, 0.55)],
                )?;
                local.add(
                    "return",
                    FLOOR,
                    vec![
                        // The deck already reaches 61. Overlap at 56 puts
                        // the return face under the native landing cast.
                        slab(at(182., 64.5), [4., 7.], rise, 0.45),
                        slope(146., 66., 0., 180., 66., rise, 4.),
                        slab(at(126., 66.), [40., 4.], 0.03, 0.6),
                        slab(at(108., 57.), [4., 14.], 0.03, 0.6),
                        slab(at(111., 48.), [10., 4.], 0.03, 0.6),
                    ],
                )?;
                return_abutment(&mut local, s);
                for (i, a) in [110., 126., 142.].into_iter().enumerate() {
                    local.transverse(
                        &format!("pile{i}"),
                        MASS,
                        [a, a + 2.],
                        s,
                        &[[65., -10.], [67., -10.], [68., -0.55], [64., -0.55]],
                    );
                }
            }
            Environment::Ridge => {
                let mut crown = Section::default();
                // Separate buildings at opposite ends of the high walk.
                // The eastern wing turns down into the return tunnel.
                for (a, h) in [(93., 9. + 9. * relief), (141., 14. + 6. * span)] {
                    for side in [-1., 1.] {
                        let v = d * side;
                        crown.cut(
                            MASS,
                            [a, a + 6.],
                            s * side,
                            &[[v + 3., -4.], [v + 8., -4.], [v + 6., h], [v + 3., h - 2.]],
                        );
                    }
                    crown.bevel(
                        PANEL,
                        [a - 1., a + 7.],
                        s,
                        [d - 6., d + 6.],
                        [h - 3., h],
                        1.,
                    );
                }
                crown.place(&mut local, "summits", [0.; 3], 0.);
                local.add(
                    "return",
                    FLOOR,
                    vec![
                        slab(at(156., 59.), [4., 6.], rise, 0.42),
                        slope(156., 28., 0., 156., 56., rise, 4.),
                    ],
                )?;
                // Travel under the eastern shoulder and emerge below the
                // ridge. The western cave crosses the outbound dogleg.
                let mut basement = Section::default();
                basement.cut(
                    MASS,
                    [151., 162.],
                    s,
                    &[[25., 3.], [57., 9.2], [57., 12.], [25., 7.]],
                );
                for a in [151., 159.] {
                    basement.cut(
                        PANEL,
                        [a, a + 2.],
                        s,
                        &[[25., -3.], [57., -3.], [57., 10.], [25., 4.]],
                    );
                }
                basement.cut(
                    "starter/covenant_rock",
                    [87., 106.],
                    s,
                    &[[13., 5.], [21., 2.], [30., 2.], [30., 8.], [13., 10.]],
                );
                basement.cut(
                    "starter/covenant_rock",
                    [87., 106.],
                    s,
                    &[[25., -4.], [32., -4.], [30., 8.], [26., 6.]],
                );
                basement.place(&mut local, "undercroft", [0.; 3], 0.);
            }
        }
        kit.items.extend(local.items);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{BED, COAST_LAUNCH, Design, Kind, Side};
    use crate::director::site::Hull;

    #[test]
    fn mirrored_return_abutment_bears_the_outer_corner_and_buries_both_ends() {
        let contains = |h: &Hull, [x, y, z]: [f32; 3]| {
            h.planes
                .iter()
                .all(|&[a, b, c, d]| a * x + b * y + c * z <= d + 0.002)
        };
        for env in [Environment::Island, Environment::Seafront] {
            for side in [Side::North, Side::South] {
                let layout = Layout::destination(
                    2,
                    Design {
                        kind: Kind::Shore,
                        environment: Some(env),
                        side,
                        shape: Some([128; 8]),
                        ..Design::default()
                    },
                );
                let mut kit = Kit {
                    prefix: "coast".into(),
                    origin: [layout.x, 0., BED],
                    items: vec![],
                };
                layout.station(&mut kit, env).unwrap();
                let wall = &kit
                    .items
                    .iter()
                    .find(|i| i.id == "coast.return_abutment:0")
                    .unwrap()
                    .hulls;
                let slabs: Vec<_> = kit
                    .items
                    .iter()
                    .filter(|i| i.id.starts_with("coast.return:"))
                    .flat_map(|i| &i.hulls)
                    .collect();
                assert_eq!(wall.len(), 4);
                for hull in wall {
                    assert_eq!(hull.planes.len(), hull.faces.len());
                    for &p in hull.faces.iter().flat_map(|f| &f.ring) {
                        let [x, y, z] = p;
                        let u = x - layout.x;
                        let v = y * layout.side();
                        assert!(contains(hull, p));
                        assert!(u > COAST_LAUNCH[1] && z < BED - 0.4);
                        if !(46. ..=68.).contains(&v) || z < 0.5 {
                            assert!(z < layout.ground_height(u, y) - 0.1);
                        }
                    }
                }
                let y = layout.side() * 63.;
                assert!(layout.ground_height(105.6, y) < 3.);
                assert!(contains(&wall[0], [layout.x + 105.6, y, 3.]));
                // Include the two end corners, where an overhang would
                // be visible from either direction on the beach.
                for i in 0..=44 {
                    let y = layout.side() * (46. + 0.5 * i as f32);
                    let p = [layout.x + 106.02, y, BED - 0.54];
                    assert!(contains(&wall[0], p));
                    assert!(slabs.iter().any(|h| contains(h, p)));
                }
            }
        }
    }
}
