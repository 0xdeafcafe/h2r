//! Transfer yard. The blue edge of the pedestrian crossing forks off
//! the vehicle lane and continues up the ramp into the control room.

use super::{
    BED, BLUE, CONCRETE, DECK, Kind, Kit, Layout, METAL, PLATE, Part, STEEL, TRIM, WHITE,
    fittings::assembly, raised, slab, wall,
};

pub(super) fn signal(kit: &mut Kit, y: f32, s: f32, roof: f32) -> Result<(), String> {
    let mut jambs = vec![slab([121.53, y], [0.9, 4.78], 2.32, 0.4)];
    let mut markers = vec![slab([121.26, y], [0.54, 3.54], 2.25, 0.25)];
    let mut lamps = vec![slab([121.18, y], [0.53, 2.1], 2.16, 0.08)];
    for edge in [-1., 1.] {
        let v = y + edge * 1.96;
        jambs.push(wall([121.13, v], [121.73, v], 1.92, 0.67));
        markers.push(slab([121.3, v], [0.54, 0.56], 1.87, 1.54));
        lamps.push(slab([121.22, v], [0.5, 0.5], 1.76, 0.92));
        markers.push(slab([115.75, y + edge * 1.22], [23.3, 0.51], 0.024, 0.08));
        for x in [106.5, 109.35, 121., 123.25] {
            lamps.push(slab([x, y + edge * 1.22], [0.61, 0.51], 0.04, 0.06));
        }
    }
    // A rectangular footplate connects the two lines to the console.
    jambs.push(slab([117., y], [3.8, 1.88], 0.018, 0.08));
    lamps.push(slab([117., y + s * 1.22], [2.6, 0.51], 0.04, 0.06));
    assembly(
        kit,
        "control_port",
        [(METAL, jambs), (BLUE, markers), (WHITE, lamps)],
    )?;

    // A paired antenna truss, standing above the canopies even when
    // approached across the wide loading court.
    raised(kit, roof + 0.34, |top| {
        let v = y - s * 3.1;
        let mut steel = vec![
            slab([112., v], [4.4, 3.8], 0.78, 0.78),
            slab([112., v], [4.1, 2.55], 7.95, 0.5),
            slab([112., v], [3.64, 1.94], 10.25, 0.38),
            wall([110.84, v], [111.13, v], 11.98, 0.28),
        ];
        let mut lights = vec![
            slab([110.98, v], [0.54, 0.54], 12.28, 0.3),
            slab([112., v], [3.25, 1.64], 9.43, 0.34),
            slab([112., v], [3.25, 1.64], 8.69, 0.34),
        ];
        for side in [-1., 1.] {
            steel.push(wall(
                [111.67 + 1.24 * side, v],
                [112.33 + 1.24 * side, v],
                9.87,
                1.35,
            ));
            for z in [4.5, 5.18, 5.86] {
                lights.push(slab([112. + 1.24 * side, v], [0.82, 1.55], z, 0.31));
            }
        }
        for h in [2., 3.45, 6.5] {
            steel.push(slab([112., v], [2.1, 0.77], h, 0.26));
        }
        assembly(
            top,
            "signal_truss",
            [
                (METAL, steel),
                (BLUE, vec![slab([112., v], [3.11, 1.47], 9.87, 1.92)]),
                (WHITE, lights),
            ],
        )
    })
}

impl Layout {
    // Turn behind dispatch, then follow the concrete back wall down to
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
                    BLUE,
                    vec![
                        slab([127.9, v(0.)], [0.58, 3.4], h + 1.76, 1.28),
                        wall([105.85, v(6.)], [105.85, v(6.95)], 2.18, 0.6),
                    ],
                ),
                (
                    WHITE,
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
            // A wide inset, then broken white strips along the outside
            // edge. The centre of the through lane stays on terrain.
            for x in [86., 122.] {
                shoulders.push(slab([x, q], [35.94, 1.42], 0.018, 0.1));
            }
            for i in 0..8 {
                lane_lines.push(slab([72. + 9. * i as f32, q], [5., 0.54], 0.034, 0.08));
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
                (BLUE, edges),
                (WHITE, lane_lines),
                (WHITE, ticks),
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
            ("handoff", 103., 6.6, 1),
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
        let mut lights = Vec::new();
        // Set the east post back from the compact switchback's diagonal.
        for (x, v) in [(57.6, 4.5), (64.25, 3.15)] {
            fascia.push(wall(at(x - 0.3, v), at(x + 0.3, v), 4.14, 0.65));
            bases.push(slab(at(x, v), [1.18, 1.13], 0.85, 1.1));
            lights.push(slab(at(x, v), [0.66, 0.73], 3.81, 1.15));
        }
        // The striped end of the canopy is the first thing seen when
        // looking back from the road towards the foot crossing.
        for h in [4.59, 5.04] {
            lights.push(slab(at(67.22, 1.6), [0.76, 5.25], h, 0.15));
        }
        assembly(
            kit,
            "scale",
            [
                (METAL, fascia),
                (CONCRETE, bases),
                (
                    BLUE,
                    vec![
                        slab(at(66.93, 1.6), [0.94, 7.9], 5.26, 0.86),
                        slab(at(63., 1.6), [0.8, 1.5], 6.6, 1.34),
                    ],
                ),
                (WHITE, lights),
                (
                    TRIM,
                    vec![
                        wall(at(62.86, 1.6), at(63.14, 1.6), 8.6, 0.4),
                        slab(at(61., 3.72), [4.6, 2.39], 0.51, 0.18),
                        slab(at(60., 3.72), [1.8, 1.95], 1.73, 1.22),
                        slab(at(62., 3.72), [1.72, 1.66], 1.28, 0.77),
                    ],
                ),
            ],
        )?;
        cargo(kit, "checkin_cases", 70.3, s * 8., 2)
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
        assembly(
            kit,
            "lift",
            [
                (CONCRETE, plinths),
                (TRIM, columns),
                (BLUE, plates),
                (WHITE, signals),
            ],
        )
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
            (BLUE, straps),
            (WHITE, labels),
        ],
    )
}
