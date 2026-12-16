//! Transfer yard. The inset steel strip of the pedestrian crossing forks off
//! the vehicle lane and continues up the ramp into the control room.

use super::{
    BED, CONCRETE, DECK, Kind, Kit, Layout, METAL, PLATE, Part, STEEL, TRIM,
    fittings::{assembly, pack},
    raised, slab, wall,
};

pub(super) fn control_port(kit: &mut Kit, y: f32, s: f32) -> Result<(), String> {
    let mut jambs = vec![slab([121.53, y], [0.9, 4.78], 2.32, 0.4)];
    let mut markers = vec![slab([121.26, y], [0.54, 3.54], 2.25, 0.25)];
    for edge in [-1., 1.] {
        let v = y + edge * 1.96;
        jambs.push(wall([121.13, v], [121.73, v], 1.92, 0.67));
        markers.push(slab([121.3, v], [0.54, 0.56], 1.87, 1.54));
        markers.push(slab([115.75, y + edge * 1.22], [23.3, 0.51], 0.024, 0.08));
    }
    jambs.push(slab([117., y], [3.8, 1.88], 0.018, 0.08));
    assembly(
        kit,
        "control_port",
        [
            (STEEL, jambs),
            (METAL, markers),
            (
                CONCRETE,
                vec![slab([117., y + s * 1.22], [2.6, 0.51], 0.04, 0.06)],
            ),
        ],
    )
}

pub(super) fn signal(kit: &mut Kit, y: f32, s: f32, roof: f32) -> Result<(), String> {
    control_port(kit, y, s)?;
    // A field relay on a low, strapped skid. The two steel stays rise
    // from opposite ends to the same collar on the telescoping mast.
    raised(kit, roof, |top| {
        let v = y - s * 3.1;
        let first = top.items.len();
        top.add(
            "signal_truss",
            STEEL,
            vec![
                slab([114., v], [6.8, 3.6], 0.46, 0.46),
                slab([115.7, v], [3., 2.98], 1.94, 1.48),
                wall([112.65, v], [113.55, v], 6.7, 0.88),
                slab([113.1, v], [1.32, 1.39], 5.85, 0.82),
            ],
        )?;
        top.add(
            "signal_truss",
            METAL,
            vec![
                wall([112.9, v], [113.3, v], 10.6, 0.38),
                wall([116.45, v], [116.68, v], 5.21, 0.24),
                slab([113.1, v], [4.85, 0.54], 8.44, 0.21),
                slab([113.1, v], [2.7, 0.56], 9.76, 0.18),
            ],
        )?;
        for (x, dx) in [(110.98, 0.51), (117., -0.51)] {
            // Stay in front of the equipment case, anchored into the skid.
            let line = v - s * 1.61;
            top.longitudinal(
                "stay",
                TRIM,
                [line - 0.16, line + 0.16],
                &[[x, 0.37], [x + dx, 0.37], [113.1, 5.56], [113.1 - dx, 5.56]],
            );
        }
        top.add(
            "signal_truss",
            TRIM,
            vec![
                slab([113.1, v - s * 0.87], [1.23, 2.04], 5.68, 0.37),
                slab([115., v], [0.52, 3.2], 2.07, 1.61),
                slab([116.8, v], [0.52, 3.2], 2.07, 1.61),
            ],
        )?;
        pack(top, "signal_truss", first);
        Ok(())
    })
}

impl Layout {
    // Turn behind dispatch, then follow the rear wall down to
    // the new stores door. Keep the exposed landing over the east door
    // clear below. The swept foot of the player reaches 0.55 wu uphill,
    // so the rise over that distance must stay below 0.12 wu.
    pub(super) fn back_ramp(&self, kit: &mut Kit) -> Result<(), String> {
        let s = self.side();
        let v = |offset| s * (self.depth() + offset);
        let h = DECK - BED;
        // The landing caps the flight in the same convex hull. A separate
        // wedge would extend its uphill plane into the turn by the sweep
        // radius, catching a player already on the flat.
        kit.longitudinal(
            "return",
            PLATE,
            [v(7.5) - 1.5, v(7.5) + 1.5],
            &[
                [108.5, -0.5],
                [128., -0.5],
                [128., h],
                [125.5, h],
                [108.5, 0.],
            ],
        );
        assembly(
            kit,
            "return_rails",
            [
                (
                    TRIM,
                    vec![
                        Part::Ramp {
                            from: [108.5, v(9.3), 0.48],
                            to: [125.5, v(9.3), h + 0.48],
                            width: 0.6,
                        },
                        wall([125.5, v(9.3)], [128.2, v(9.3)], h + 0.48, 0.6),
                        slab([127.9, v(1.2)], [0.54, 15.4], h + 0.48, 0.48),
                    ],
                ),
                // Twin bars at the blind turn and again at the bottom.
                // Set the bands into the jamb, clear of the walking line.
                (
                    STEEL,
                    vec![
                        slab([127.9, v(0.)], [0.58, 3.4], h + 1.76, 1.28),
                        wall([105.85, v(6.)], [105.85, v(6.95)], 2.18, 0.6),
                    ],
                ),
                (
                    CONCRETE,
                    vec![
                        slab([127.81, v(0.)], [0.6, 2.6], h + 1.06, 0.16),
                        slab([127.81, v(0.)], [0.6, 2.6], h + 1.44, 0.16),
                        slab([105.88, v(6.6)], [0.64, 0.55], 1.06, 0.16),
                        slab([105.88, v(6.6)], [0.64, 0.55], 1.44, 0.16),
                    ],
                ),
            ],
        )
    }

    fn crossing(&self, kit: &mut Kit) -> Result<(), String> {
        let s = self.side();
        let y = s * self.depth();
        let h = DECK - BED;
        let mut edges = Vec::new();
        let mut lane_lines = Vec::new();
        let mut ticks = Vec::new();
        let mut shoulders = Vec::new();
        for edge in [-1., 1.] {
            let q = edge * 3.8;
            // A wide inset, then worn paint dashes along the outside
            // edge. The centre of the through lane stays on terrain.
            for x in [86., 122.] {
                shoulders.push(slab([x, q], [35.94, 1.42], 0.018, 0.1));
            }
            for i in 0..6 {
                lane_lines.push(slab([73. + 12. * i as f32, q], [3.2, 0.54], 0.034, 0.08));
            }
            let v = y + 1.22 * edge;
            edges.push(Part::Ramp {
                from: [68.06, v, 0.036],
                to: [103.94, v, h + 0.024],
                width: 0.6,
            });
        }
        let mark = |a: [f32; 2], b: [f32; 2], z: f32, width: f32| Part::Ramp {
            from: [a[0], a[1], z],
            to: [b[0], b[1], z],
            width,
        };
        let bend = [76., y * 0.4];
        let turn = [62., y];
        edges.extend([
            mark([96., 0.], bend, 0.047, 1.25),
            mark(bend, turn, 0.049, 1.25),
            mark(turn, [68., y], 0.051, 1.25),
        ]);
        for [a, b] in [[[96., 0.], bend], [bend, turn]] {
            let dx = b[0] - a[0];
            let dy = b[1] - a[1];
            let len = dx.hypot(dy);
            for t in [0.18, 0.35, 0.52, 0.69, 0.86] {
                let p = |n: f32| [a[0] + dx * t - dy * n / len, a[1] + dy * t + dx * n / len];
                ticks.push(mark(p(-1.24), p(1.24), 0.062, 0.61));
            }
        }
        // Both groups stay below the route verifier's 0.12 wu allowance.
        assembly(
            kit,
            "crossing",
            [
                (PLATE, shoulders),
                (METAL, edges),
                (CONCRETE, lane_lines),
                (CONCRETE, ticks),
            ],
        )
    }

    pub(super) fn marshalling(&self, kit: &mut Kit, checkin_y: f32) -> Result<(), String> {
        self.crossing(kit)?;
        let s = self.side();
        self.baggage(kit, checkin_y)?;
        // The divider stands between the two patrol pairs. Keep all four
        // direct approaches to the dismount open on either side of it.
        for (label, x, v, levels) in [
            ("divider", 96., -7.45, 1),
            ("east_load", 106., -5.65, 1),
            ("west_load", 91.5, 6.9, 1),
            (
                "handoff",
                if self.design.scale == super::super::super::Scale::Compact {
                    102.
                } else {
                    103.
                },
                6.6,
                1,
            ),
            ("inbound", 110.55, -6.75, 3),
            ("outbound", 128., 7.2, 2),
        ] {
            cargo(kit, label, x, s * v, levels)?;
        }
        self.crane(kit)
    }

    // The back of the check-in booth faces the dismount. Carry the
    // awning out over a baggage scale and frame the turn to the ramp.
    fn baggage(&self, kit: &mut Kit, y: f32) -> Result<(), String> {
        let s = self.side();
        let at = |x, offset| [x, y + s * offset];
        let mut fascia = vec![slab(at(62., 1.6), [10.6, 7.7], 4.4, 0.26)];
        let mut bases = vec![slab(at(61., 3.72), [5., 2.8], 0.33, 0.45)];
        let mut bands = Vec::new();
        // Set the east post back from the compact switchback's diagonal.
        for (x, v) in [(57.6, 4.5), (64.25, 3.15)] {
            fascia.push(wall(at(x - 0.3, v), at(x + 0.3, v), 4.14, 0.65));
            bases.push(slab(at(x, v), [1.18, 1.13], 0.85, 1.1));
            bands.push(slab(at(x, v), [0.86, 0.93], 3.81, 1.15));
        }
        // The striped end of the canopy is the first thing seen when
        // looking back from the road towards the foot crossing.
        for h in [4.59, 5.04] {
            bands.push(slab(at(67.22, 1.6), [0.76, 5.25], h, 0.15));
        }
        assembly(
            kit,
            "scale",
            [
                (STEEL, fascia),
                (CONCRETE, bases),
                (METAL, vec![slab(at(66.93, 1.6), [0.94, 7.9], 5.26, 0.86)]),
                (TRIM, bands),
                (
                    TRIM,
                    vec![
                        slab(at(61., 3.72), [4.6, 2.39], 0.51, 0.18),
                        slab(at(60., 3.72), [1.8, 1.95], 1.73, 1.22),
                        slab(at(62., 3.72), [1.72, 1.66], 1.28, 0.77),
                    ],
                ),
            ],
        )?;
        // A bare U-shaped grab handle, inset at both ends into the
        // road-facing side of the scale case. Leave air behind the grip.
        let first = kit.items.len();
        let face = y + s * (3.72 - 1.95 * 0.5);
        for (u, v, half, depth, h) in [
            (60., 0.14, 0.21, 0.022, 0.025),
            (59.82, 0.055, 0.024, 0.085, 0.036),
            (60.18, 0.055, 0.024, 0.085, 0.036),
        ] {
            let at = face - s * v;
            kit.longitudinal(
                "grip",
                METAL,
                [at - depth, at + depth],
                &[
                    [u - half, 0.935 - h],
                    [u + half, 0.935 - h],
                    [u + half, 0.935 + h],
                    [u - half, 0.935 + h],
                ],
            );
        }
        pack(kit, "scale_grip", first);
        self.field_rig(kit, "receiving_rig", [60.9, y, 4.4]);
        cargo(kit, "checkin_cases", 70.3, s * 8., 2)
    }

    // The equipment faces the approaching driver. Build its section
    // outwards from the mounting shoe towards the road, then turn the
    // entire assembly a quarter turn, including its collision planes.
    pub(super) fn field_rig(&self, kit: &mut Kit, name: &str, [x, y, base]: [f32; 3]) {
        let s = -y.signum();
        let mut rig = Kit {
            prefix: kit.prefix.clone(),
            origin: [
                s * (kit.origin[1] + y),
                -s * (kit.origin[0] + x),
                kit.origin[2] + base,
            ],
            items: vec![],
        };
        let mut cut = |mat, half: f32, points: &[[f32; 2]]| {
            rig.longitudinal(name, mat, [-half, half], points);
        };
        let rect = |a, b, low, high| [[a, low], [b, low], [b, high], [a, high]];
        cut(METAL, 0.87, &rect(-0.88, 0.88, -0.08, 0.29));
        match self.design.kind {
            Kind::Freight => {
                // A travelling block, two falls and a strapped load.
                cut(STEEL, 0.58, &rect(-0.52, 0.52, 0.26, 4.57));
                cut(
                    TRIM,
                    0.31,
                    &[[0.4, 1.84], [2.83, 4.51], [2.19, 4.51], [0.4, 2.58]],
                );
                cut(STEEL, 0.71, &rect(-1.41, 7.4, 4.48, 5.18));
                cut(METAL, 0.83, &rect(4.21, 5.96, 4.06, 4.87));
                cut(
                    STEEL,
                    0.92,
                    &[
                        [3.26, 0.83],
                        [6.91, 0.83],
                        [6.91, 2.11],
                        [6.58, 2.48],
                        [3.59, 2.48],
                        [3.26, 2.11],
                    ],
                );
                for u in [4.51, 5.66] {
                    cut(METAL, 0.064, &rect(u - 0.065, u + 0.065, 2.46, 4.11));
                    cut(TRIM, 0.99, &rect(u - 0.15, u + 0.15, 0.75, 2.55));
                }
            }
            Kind::Shore => {
                // A lifting davit with a skiff in slings. The open well
                // between the transom and the kicked-up bow reads in profile.
                cut(
                    STEEL,
                    0.46,
                    &[[-0.39, 0.24], [0.31, 0.24], [1.71, 5.08], [1., 5.08]],
                );
                cut(METAL, 0.34, &rect(0.94, 5.33, 4.71, 5.22));
                cut(
                    TRIM,
                    0.94,
                    &[
                        [1.62, 1.86],
                        [2.08, 0.88],
                        [6.08, 0.88],
                        [7.05, 1.41],
                        [7.43, 1.86],
                    ],
                );
                cut(
                    STEEL,
                    1.02,
                    &[[1.52, 1.73], [5.42, 1.73], [4.99, 2.02], [1.52, 2.02]],
                );
                cut(
                    STEEL,
                    1.,
                    &[[5.1, 1.74], [7.38, 1.81], [8.14, 2.74], [6.46, 2.45]],
                );
                cut(METAL, 0.21, &rect(1.81, 2.15, 1.97, 2.78));
                for (u, hook) in [(2.68, 4.38), (6.18, 4.71)] {
                    cut(
                        METAL,
                        0.085,
                        &[
                            [u, 1.68],
                            [u + 0.14, 1.68],
                            [hook + 0.14, 4.79],
                            [hook, 4.79],
                        ],
                    );
                }
            }
            Kind::Landing => {
                // A fabric windsock on a swivel. The tapered end droops
                // below the mouth. The pale bands are unlit cloth.
                cut(METAL, 0.16, &rect(-0.15, 0.15, 0.21, 3.32));
                cut(TRIM, 0.26, &rect(-0.37, 0.82, 2.98, 3.27));
                cut(STEEL, 0.78, &rect(0.72, 1.04, 2.34, 3.95));
                let hem = |u: f32| [u, 2.42 - 0.13 * u];
                let ridge = |u: f32| [u, 4.19 - 0.32 * u];
                for (i, [a, b]) in [
                    [0.98, 2.22],
                    [2.22, 3.34],
                    [3.34, 4.65],
                    [4.65, 5.61],
                    [5.61, 7.11],
                ]
                .into_iter()
                .enumerate()
                {
                    let mat = if i % 2 == 0 { STEEL } else { CONCRETE };
                    cut(
                        mat,
                        0.69 - 0.11 * i as f32,
                        &[hem(a), hem(b), ridge(b), ridge(a)],
                    );
                }
            }
        }
        pack(&mut rig, name, 0);
        for hull in rig.items.iter_mut().flat_map(|i| &mut i.hulls) {
            for [u, v, _] in hull.faces.iter_mut().flat_map(|f| &mut f.ring) {
                (*u, *v) = (-s * *v, s * *u);
            }
            for [a, b, _, _] in &mut hull.planes {
                (*a, *b) = (-s * *b, s * *a);
            }
        }
        kit.items.extend(rig.items);
    }

    // Dockside gantry on the control-room side. The two high supports
    // stay beyond the sill-to-yard rays, leaving a walk under the boom.
    fn crane(&self, kit: &mut Kit) -> Result<(), String> {
        let s = self.side();
        let at = |x, v| [x, s * v];
        let mut columns = Vec::new();
        let mut plinths = Vec::new();
        let mut signals = Vec::new();
        let mut plates = Vec::new();
        let top = match self.design.kind {
            Kind::Freight => 8.,
            Kind::Shore => 5.,
            Kind::Landing => 6.5,
        };
        for x in [115.8, 132.6] {
            plinths.push(slab(at(x, 7.25), [2.84, 3.91], 0.67, 0.85));
            columns.push(wall(at(x, 6.18), at(x, 8.32), top, 1.02));
            plates.push(slab(at(x, 7.25), [1.57, 2.8], 1.77, 1.1));
            plates.push(slab(at(x, 7.25), [1.32, 2.45], top - 0.8, 1.8));
            for z in [top - 2.16, top - 1.72] {
                signals.push(slab(at(x, 7.25), [1.46, 2.58], z, 0.22));
            }
            columns.push(slab(at(x, 6.95), [2.2, 7.8], top + 0.48, 0.48));
        }
        for v in [4., 9.6] {
            columns.push(slab(at(124.2, v), [20.8, 0.86], top + 1.16, 0.68));
        }
        // Each terminal has a distinct profile from the driver's seat.
        match self.design.kind {
            Kind::Freight => {
                plates.push(slab(at(128., 6.8), [3.7, 8.3], top + 2., 0.84));
                columns.push(slab(at(128., 6.8), [1.8, 2.33], top + 1.16, 1.9));
                columns.push(slab(at(128., 6.8), [0.55, 0.8], top - 0.74, 1.95));
                signals.push(slab(at(128., 6.8), [3., 1.5], top - 2.69, 0.33));
            }
            Kind::Shore => {
                plates.push(slab(at(115.8, 6.8), [4.6, 7.65], top + 1.57, 0.41));
                columns.push(wall(at(115.8, 8.7), at(115.8, 9.1), top + 5., 0.45));
                signals.push(slab(at(115.8, 8.9), [0.67, 0.74], top + 5.56, 0.56));
            }
            Kind::Landing => {
                for x in [117., 121.8, 126.6, 131.4] {
                    plates.push(slab(at(x, 6.8), [3.9, 8.3], top + 1.53, 0.37));
                    signals.push(slab(at(x, 3.78), [3.5, 0.81], top + 0.97, 0.25));
                }
            }
        }
        // A pair of heavy knee braces carries the centre beam. They hang
        // inside the span, with clear air underneath for the service walk.
        let first = kit.items.len();
        columns.push(slab(at(124.2, 6.95), [16.8, 1.04], top + 0.68, 0.68));
        for (x, dx) in [(115.8, 4.65), (132.6, -3.4)] {
            let v = s * 6.95;
            kit.longitudinal(
                "knee",
                STEEL,
                [v - 0.46, v + 0.46],
                &[
                    [x, top - 2.85],
                    [x + dx, top + 0.04],
                    [x + dx * 0.64, top + 0.04],
                    [x, top - 1.62],
                ],
            );
        }
        kit.add("lift", CONCRETE, plinths)?;
        kit.add("lift", TRIM, columns)?;
        kit.add("lift", STEEL, plates)?;
        kit.add("lift", METAL, signals)?;
        pack(kit, "lift", first);
        Ok(())
    }
}

// One low shipping pallet or a stack up to shoulder height on a vehicle.
// The top and bottom collars project beyond the case walls. The two
// binding bands wrap across the lid, visible from the upper floor.
fn cargo(kit: &mut Kit, name: &str, x: f32, y: f32, levels: usize) -> Result<(), String> {
    let mut frame = vec![slab([x, y], [3.72, 2.04], 0.13, 0.3)];
    let mut shells = Vec::new();
    let mut straps = Vec::new();
    let mut labels = Vec::new();
    for i in 0..levels {
        let z = 0.13 + i as f32 * 0.95;
        shells.push(slab([x, y], [3.44, 1.8], z + 0.83, 0.83));
        frame.push(slab([x, y], [3.61, 1.95], z + 0.95, 0.12));
        labels.push(slab([x, y], [3.53, 0.72], z + 0.61, 0.29));
    }
    for dx in [-1.08, 1.08] {
        // Bind the whole stack in one pass, including the lid.
        straps.push(wall(
            [x + dx, y - 1.],
            [x + dx, y + 1.],
            0.16 + levels as f32 * 0.95,
            0.5,
        ));
    }
    assembly(
        kit,
        name,
        [
            (PLATE, frame),
            (STEEL, shells),
            (TRIM, straps),
            (CONCRETE, labels),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Design, Side};

    #[test]
    fn approach_profiles_differ_even_after_mirroring() {
        // Each point is solid in just one profile, in the lower corner
        // of the load, the raised bow or the body of the windsock.
        let probes = [
            (Kind::Freight, 6.6, 1.),
            (Kind::Shore, 7.5, 2.4),
            (Kind::Landing, 3., 2.67),
        ];
        for (kind, _, _) in probes {
            for side in [Side::North, Side::South] {
                let layout = Layout::destination(
                    1,
                    Design {
                        kind,
                        side,
                        ..Design::default()
                    },
                );
                let mut kit = Kit {
                    prefix: "pilot".into(),
                    origin: [layout.x, 0., BED],
                    items: vec![],
                };
                layout.baggage(&mut kit, layout.side() * 9.).unwrap();
                let inside = |x, y, z| {
                    kit.items.iter().flat_map(|i| &i.hulls).any(|h| {
                        h.planes
                            .iter()
                            .all(|&[a, b, c, d]| a * x + b * y + c * z <= d)
                    })
                };
                for (expected, offset, rise) in probes {
                    let y = layout.side() * (9. - offset);
                    let z = BED + 4.4 + rise;
                    assert_eq!(inside(layout.x + 60.9, y, z), kind == expected);
                    if kind == expected {
                        // Driver's view on the straight branch up to the
                        // front of the equipment. Only check this assembly.
                        for i in 0..=150 {
                            let t = i as f32 / 160.;
                            assert!(!inside(
                                layout.x + 44. + t * 16.9,
                                y * t,
                                BED + 0.64 + t * (z - BED - 0.64)
                            ));
                        }
                    }
                }
            }
        }
    }
}
