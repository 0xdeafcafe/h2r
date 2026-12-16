//! A portable radio marks the expedition on the lookout and dispatch decks.
//! The unshaped reference sites also carry the complete field camp.

use super::{BED, CONCRETE, DECK, Kind, Kit, Layout, Part, STEEL, TRIM, site, slab, wall};

mod fittings;
mod yard;

const PLATE: &str = "starter/human_floor";
const METAL: &str = "starter/human_metal";
const CANVAS: &str = "incursion/canvas";
const MESH: &str = "incursion/mesh";
const LAMP: &str = "starter/human_light";

// All elevations in the assembly are relative to its own floor. The
// original kit remains at road level, even if the site builder refuses.
pub(super) fn raised(
    kit: &mut Kit,
    rise: f32,
    f: impl FnOnce(&mut Kit) -> Result<(), String>,
) -> Result<(), String> {
    let mut upper = Kit {
        prefix: kit.prefix.clone(),
        origin: [kit.origin[0], kit.origin[1], kit.origin[2] + rise],
        items: Vec::new(),
    };
    f(&mut upper)?;
    kit.items.extend(upper.items);
    Ok(())
}

pub(super) fn radio_bench(kit: &mut Kit, x: f32, y: f32, s: f32) -> Result<(), String> {
    fittings::station(kit, x, y, s)?;
    // A small task lamp fixed to the open radio case.
    kit.add(
        "watch_light",
        LAMP,
        vec![slab([x + 2.05, y + s * 2.83], [0.61, 0.5], 1.54, 0.06)],
    )
}

// Both ends of the dry tent open onto the marked aisle. Offload through
// the open back, leaving the two yard sightlines free across the front.
fn watch_room(kit: &mut Kit, x: f32, y: f32, s: f32, kind: Option<Kind>) -> Result<(), String> {
    fittings::tent(kit, x, y, s, kind);
    radio_bench(kit, x, y, s)?;
    let Some(kind) = kind else {
        return kit.add(
            "radio",
            METAL,
            vec![
                slab([x + 7.4, y + s * 1.65], [1.84, 1.52], 0.81, 0.81),
                wall(
                    [x + 7.25, y + s * 1.65],
                    [x + 7.55, y + s * 1.65],
                    8.4,
                    0.18,
                ),
                slab([x + 7.4, y + s * 1.65], [3.4, 0.5], 6.15, 0.12),
                slab([x + 7.4, y + s * 1.65], [2.1, 0.5], 7.35, 0.12),
            ],
        );
    };
    yard::signal(kit, y, s, fittings::RELAY)?;
    // Unpack on the receiving side at freight and the pier. The strip
    // crew work at the other end, beside the return to ground.
    let u = x + if kind == Kind::Landing { 8.35 } else { -8.35 };
    let bench = y + s * 2.24;
    let mut cases = vec![slab([u, bench], [2.8, 1.12], 0.44, 0.44)];
    match kind {
        Kind::Freight => {
            cases.push(slab([u - 0.55, bench], [1.38, 1.], 1.11, 0.67));
            cases.push(slab([u - 0.55, bench], [1.42, 1.04], 1.22, 0.11));
        }
        Kind::Shore => {
            cases.push(slab([u, bench], [3., 1.43], 0.52, 0.08));
            kit.add(
                "chart_lamp",
                LAMP,
                vec![slab([u - 1., bench + 0.4 * s], [0.5, 0.5], 0.61, 0.09)],
            )?;
        }
        Kind::Landing => {
            for dx in [-0.71, 0.71] {
                cases.push(slab([u + dx, bench + 0.23 * s], [1.12, 0.59], 0.87, 0.43));
            }
        }
    }
    fittings::assembly(
        kit,
        "dispatch",
        [
            (STEEL, cases),
            (
                METAL,
                vec![
                    slab([u - 1., bench], [0.5, 1.17], 0.46, 0.45),
                    slab([u + 1., bench], [0.5, 1.17], 0.46, 0.45),
                ],
            ),
        ],
    )
}

impl Layout {
    // Keep the shutter separate. Its removal must leave every load-bearing
    // surface, including the floor underneath the reward, in the same set.
    pub(super) fn side_room(&self, kit: &mut Kit) -> Result<(), String> {
        let s = self.side();
        let room = Part::Room {
            at: [140., s * 20.],
            yaw_deg: 0.,
            size: [8., 8.],
            height: 3.,
            wall: 0.4,
            doors: vec![site::Door {
                side: if s > 0. { site::Side::S } else { site::Side::N },
                offset: 0.,
                width: 3.,
                height: Some(2.4),
            }],
            floor: true,
            roof: true,
        };
        fittings::assembly(
            kit,
            "cache",
            [
                (STEEL, vec![room]),
                (LAMP, vec![slab([140., s * 21.], [2., 0.6], 3., 0.12)]),
                (
                    METAL,
                    vec![
                        slab([137.2, s * 21.], [1.4, 4.], 0.9, 0.9),
                        slab([142.8, s * 22.], [1.4, 2.], 1.3, 1.3),
                    ],
                ),
            ],
        )?;
        kit.add(
            "shutter",
            TRIM,
            vec![wall([138.5, s * 16.2], [141.5, s * 16.2], 2.4, 0.32)],
        )
    }

    pub(super) fn lookout(&self, kit: &mut Kit) -> Result<(), String> {
        raised(kit, 9. - BED, |upper| {
            upper.add(
                "lookout",
                PLATE,
                vec![
                    slab([90., 34.], [19., 9.6], 0.03, 0.42),
                    slab([82., 36.], [2.5, 1.6], 0.79, 0.76),
                    slab([98., 31.], [2.5, 1.6], 0.79, 0.76),
                ],
            )?;
            if self.design.shape.is_some() {
                radio_bench(upper, 90., 34., 1.)
            } else {
                watch_room(upper, 90., 34., 1., None)
            }
        })
    }

    pub(super) fn facility(&self, kit: &mut Kit) -> Result<(), String> {
        let s = self.side();
        let y = s * self.depth();
        let h = DECK - BED;
        kit.add(
            "walk",
            PLATE,
            vec![
                Part::Ramp {
                    from: [68., y, 0.],
                    to: [104., y, h],
                    width: 6.,
                },
                // One continuous strip backs the native walk and the turn.
                // The observation balcony projects out above the stores.
                slab([116., y + s * 1.5], [24., 9.], h, 0.22),
                slab([116., y - s * 5.], [13., 4.], h, 0.22),
            ],
        )?;
        let shortcut = self.design.scale == super::super::Scale::Compact;
        let camp = self.design.shape.is_none();
        fittings::trestles(kit, y, s, h, shortcut, camp)?;
        self.stores(kit, y, s, h - 0.22)?;
        kit.add(
            "stores_floor",
            PLATE,
            vec![
                slab([116., y], [20.5, 11.5], 0.03, 0.2),
                slab([110.3, y + s * 3.8], [2., 1.6], 1.16, 1.13),
                slab([123.8, y + s * 4.82], [1.9, 0.8], 0.67, 0.64),
            ],
        )?;
        kit.add(
            "stores_lamps",
            LAMP,
            vec![
                slab([111.4, y - 6.3 * s], [1.2, 0.65], h - 0.22, 0.13),
                slab([121.25, y - 6.3 * s], [0.95, 0.65], h - 0.22, 0.13),
                slab([121.6, y + s * 3.5], [0.55, 1.35], h - 0.22, 0.14),
            ],
        )?;
        let mut rails = Vec::new();
        for side in [-1., 1.] {
            let edge = y + side * 3.24;
            rails.push(Part::Ramp {
                from: [68., edge, 0.4],
                to: [104., edge, h + 0.4],
                width: 0.6,
            });
        }
        // Leave the rear landing beside the return flight accessible.
        rails.push(slab([114.75, y + s * 5.64], [21., 0.6], h + 0.46, 0.46));
        let first = kit.items.len();
        kit.add("rails", TRIM, rails)?;
        if shortcut {
            // Ick 84e4e5573090, UNSC architecture. The dispatch stair
            // meets the west end of the deck, outside the AI strip.
            // Keep the landing and incline in one solid so a capsule
            // straddling the crest cannot catch a vertical lip.
            kit.transverse(
                "access",
                PLATE,
                [104.22, 106.08],
                s,
                &[[3., -0.5], [20., -0.5], [20., h], [19.35, h], [3., 0.]],
            );
            // Leave the toe clear for the diagonal turn from the yard.
            let toe = h / (19.35 - 3.);
            for x in [104.22, 105.94] {
                kit.transverse(
                    "edge",
                    TRIM,
                    [x, x + 0.14],
                    s,
                    &[[4., toe], [19.35, h], [19.35, h + 0.32], [4., toe + 0.32]],
                );
            }
            fittings::pack(kit, "rails", first);
        }
        self.back_ramp(kit)?;
        if camp {
            self.shelters(kit, y, s, h)?;
        } else {
            raised(kit, h, |upper| {
                radio_bench(upper, 116., y, s)?;
                yard::control_port(upper, y, s)
            })?;
        }
        // Low cover along the approach stays clear of the vehicle lane.
        kit.add(
            "apron",
            STEEL,
            vec![
                wall([73., y + s * 5.], [79., y + s * 5.], 1.1, 1.4),
                wall([92., y - s * 6.], [96., y - s * 7.], 0.56, 1.2),
                wall([130., y - s * 5.], [133., y - s * 3.], 0.77, 1.5),
                wall([113., -s * 7.], [118., -s * 7.], 0.52, 1.3),
            ],
        )?;
        if camp {
            self.service_yard(kit)?;
        }
        match self.design.kind {
            Kind::Freight if camp => self.freight(kit),
            Kind::Shore => self.pier(kit, camp),
            Kind::Landing if camp => self.landing(kit),
            _ => Ok(()),
        }
    }

    fn shelters(&self, kit: &mut Kit, y: f32, s: f32, h: f32) -> Result<(), String> {
        // Stagger the short, dry stops to leave the last approach to
        // the strip open and the pier's long view over the inlet clear.
        let first = kit.items.len();
        let shelters: &[f32] = match self.design.kind {
            Kind::Freight => &[78., 95.],
            Kind::Shore => &[98.],
            Kind::Landing => &[73., 82.],
        };
        for &x in shelters {
            fittings::shelter(kit, x, y, h * (x + 3.5 - 68.) / 36. + 1.97);
        }
        fittings::pack(kit, "shelters", first);
        raised(kit, h, |upper| {
            watch_room(upper, 116., y, s, Some(self.design.kind))
        })
    }

    // The front aisle runs between the stair and the loading doors. Slip
    // through the west hatch to bypass it, then rejoin by the east door.
    fn stores(&self, kit: &mut Kit, y: f32, s: f32, ceiling: f32) -> Result<(), String> {
        use crate::director::live::place::Scale;

        let at = |u, v| [u, y + s * v];
        let panel = |a, b| wall(a, b, ceiling, 0.28);
        let mut partitions = vec![
            panel(at(105., -1.35), at(110.3, -1.35)),
            panel(at(112.5, -1.35), at(119.8, -1.35)),
            panel(at(122., -1.35), at(127., -1.35)),
            panel(at(108.8, 1.35), at(112., 1.35)),
            panel(at(114., 1.35), at(124., 1.35)),
            panel(at(126., 1.35), at(127., 1.35)),
        ];
        // Stagger the bulkheads to break sight across the back rooms.
        // Leave the return stair's foot at x=107.4 open to the aisle.
        for (u, rear_passage) in self.design.kind.bulkheads() {
            let (start, end) = if rear_passage {
                (1.35, 3.23)
            } else {
                (3.32, 5.4)
            };
            partitions.push(panel(at(u, start), at(u, end)));
        }
        let shell = vec![
            panel(at(108.8, 1.35), at(108.8, 5.4)),
            panel(at(108.8, 5.4), at(127., 5.4)),
            panel(at(127., 5.4), at(127., 1.35)),
        ];
        // Ick brief 84e4e5573090, unsc-architecture and unsc-lighting.
        // Keep the full 2.42 wu between the aisle walls for the packed
        // walk. Lower a short stretch between the two loading bays, leaving
        // the rest open to the deck. The timing output moves this
        // stretch along the aisle. The vault output controls its height.
        let [_, _, timing, _, _, _, _, vault] = self.design.shape.unwrap_or([128; 8]);
        let compact = self.design.scale == Scale::Compact;
        let run = if compact { 8. } else { 5. };
        let centre = 111.4 + 9.5 * f32::from(timing) / 255.;
        let underside = 1.92 + 0.18 * f32::from(vault) / 255.;
        let aisle = slab(at(centre, 0.), [run, 2.42], ceiling, ceiling - underside);

        // Put the low turn on the other branch away from the low aisle.
        // Fit between bulkheads, clear of the lamp and cache at the east
        // end. The hatch lintels finish flush with the aisle and extend
        // only into the rear passage.
        let [(a, _), (b, _)] = self.design.kind.bulkheads();
        let (west, east) = if timing < 128 {
            (a + 0.14, b - 0.14)
        } else {
            (108.94, a - 0.14)
        };
        let bypass = slab(
            at((west + east) * 0.5, (1.71 + 5.26) * 0.5),
            [east - west, 5.26 - 1.71],
            ceiling,
            ceiling - underside,
        );
        let lintels = [113., 125.].map(|u| slab(at(u, 1.46), [2., 0.5], ceiling, ceiling - 2.05));
        fittings::assembly(
            kit,
            "stores",
            [
                (CONCRETE, shell),
                (STEEL, partitions),
                (TRIM, lintels.into()),
                (METAL, vec![aisle, bypass]),
            ],
        )
    }

    // A drive-through depot and bridge crane. The hoist hangs over the
    // unloading apron, outside the two through lanes.
    fn freight(&self, kit: &mut Kit) -> Result<(), String> {
        let s = self.side();
        let y = -s * (self.depth() - 5.);
        kit.add(
            "dock",
            CONCRETE,
            vec![
                slab([121., y], [33., 15.], 0.04, 0.35),
                slab([121., y + 6.75 * s], [6., 0.65], 1.46, 1.42),
                slab([121., y - 4.65 * s], [6., 2.2], 1.37, 1.33),
            ],
        )?;
        let mut frame = vec![
            slab([121., y + s * 7.], [34., 1.25], 8.7, 1.),
            slab([121., y - s * 6.75], [34., 1.25], 8.7, 1.),
        ];
        for x in [105., 121., 137.] {
            for side in [7., -6.75] {
                frame.push(wall(
                    [x - 0.55, y + s * side],
                    [x + 0.55, y + s * side],
                    7.7,
                    0.86,
                ));
            }
        }
        let first = kit.items.len();
        // Tension two independent rain sheets between the crane legs.
        // Leave the short break at the centre for the upright and drain.
        for u in [113., 129.] {
            fittings::fly(
                kit,
                y,
                14.4,
                [[u - 7.94, 5.25], [u, 6.93], [u + 7.94, 5.56]],
                0.,
            );
            // Suspend the ridge from both rails above the working lane.
            for edge in [7., -6.75] {
                frame.push(slab([u, y + s * edge], [0.5, 0.5], 7.73, 0.86));
            }
            frame.push(slab([u, y + s * 6.86], [16., 0.55], 5.24, 0.22));
        }
        fittings::pack(kit, "freight", first);
        let first = kit.items.len();
        frame.push(slab([121., y], [0.54, 14.15], 5.55, 0.22));
        for post in [105., 121., 137.] {
            for dx in [-4.6, 4.6] {
                if !(105.0..137.0).contains(&(post + dx)) {
                    continue;
                }
                let v = y + s * 7.;
                kit.longitudinal(
                    "haunch",
                    STEEL,
                    [v - 0.38, v + 0.38],
                    &[[post, 5.73], [post + dx, 7.72], [post, 7.72]],
                );
            }
        }
        kit.add("gantry", METAL, frame)?;
        fittings::pack(kit, "gantry", first);
        kit.add(
            "hoist",
            TRIM,
            vec![
                slab([129., y + 3. * s], [2.1, 23.], 9.6, 0.9),
                slab([129., y + 11. * s], [2.8, 3.], 8.7, 1.3),
                slab([129., y + 11. * s], [0.75, 0.75], 7.4, 1.9),
                slab([129., y + 11. * s], [0.55, 0.55], 5.5, 1.9),
                slab([129., y + 11. * s], [2.6, 0.86], 3.6, 0.4),
            ],
        )?;
        kit.add(
            "loads",
            PLATE,
            vec![
                slab([129., y + 11. * s], [5.4, 2.4], 1.5, 1.65),
                slab([111., y - 4.5 * s], [3.6, 2.7], 1.4, 1.36),
                slab([111., y - 4.5 * s], [3.4, 2.5], 2.75, 1.35),
                slab([114.5, y - 4.5 * s], [2.7, 2.2], 1.1, 1.06),
            ],
        )?;
        kit.add(
            "bay_lights",
            LAMP,
            vec![
                slab([113., y + 6.83 * s], [1.35, 0.7], 5.1, 0.24),
                slab([129., y + 6.83 * s], [1.35, 0.7], 5.1, 0.24),
                slab([121., y], [1.65, 0.7], 5.5, 0.15),
            ],
        )
    }

    fn pier(&self, kit: &mut Kit, camp: bool) -> Result<(), String> {
        let s = self.side();
        kit.add(
            "pier",
            CONCRETE,
            vec![
                slab([122., -s * 30.], [12., 36.], 0.04, 0.9),
                wall([116., -s * 47.5], [128., -s * 47.5], 0.53, 0.6),
            ],
        )?;
        raised(kit, -8., |lower| {
            let mut piles = Vec::new();
            for v in [21., 33., 45.] {
                for x in [117., 126.] {
                    piles.push(wall([x, -s * v], [x + 1., -s * v], 7.14, 1.));
                }
            }
            lower.add("piles", METAL, piles)
        })?;
        if camp {
            self.weighing_tent(kit, s)?;
        }
        let mut rails = Vec::new();
        if camp {
            rails.push(slab([119., -s * 23.], [1.3, 3.], 0.5, 0.46));
            rails.push(slab([124.5, -s * 23.], [2., 1.6], 0.92, 0.88));
        }
        for x in [117.66, 126.34] {
            rails.push(slab([x, -s * 23.], [0.58, 3.], 0.52, 0.48));
        }
        for x in [116.45, 127.55] {
            for u in [32., 43.] {
                rails.push(slab([x, -s * u], [0.6, 7.], 0.55, 0.51));
            }
        }
        kit.add("bitts", TRIM, rails)?;
        if !camp {
            return Ok(());
        }
        self.moorings(kit, s)
    }

    fn weighing_tent(&self, kit: &mut Kit, s: f32) -> Result<(), String> {
        let first = kit.items.len();
        let q = -s * 23.;
        fittings::fly(
            kit,
            q,
            8.35,
            [[116.8, 2.52], [123.35, 3.54], [127.2, 2.73]],
            s,
        );
        // Two short windbreaks leave a straight carry from the boat.
        for v in [q - 3.68, q + 3.68] {
            for (u, z) in [(116.96, 2.59), (123.35, 3.62), (127.04, 2.81)] {
                fittings::pole(kit, METAL, u, v, 0.13, z);
            }
            kit.add(
                "screen",
                CANVAS,
                vec![wall([117., v], [120., v], 1.66, 0.11)],
            )?;
        }
        fittings::pack(kit, "weigh", first);
        Ok(())
    }

    fn moorings(&self, kit: &mut Kit, s: f32) -> Result<(), String> {
        kit.add(
            "dock_lamps",
            LAMP,
            vec![
                slab([123.35, -s * 19.25], [0.65, 0.5], 2.25, 0.14),
                slab([123.35, -s * 26.75], [0.65, 0.5], 2.25, 0.14),
            ],
        )?;
        kit.add(
            "moorings",
            PLATE,
            vec![
                slab([119., -s * 31.], [3., 4.], 1.25, 1.21),
                slab([124., -s * 41.], [3., 2.5], 0.74, 0.7),
                wall([117., -s * 46.], [117.45, -s * 46.], 6.5, 0.4),
                slab([118.1, -s * 46.], [2.7, 0.6], 6.7, 0.2),
            ],
        )
    }

    // A cleared landing rectangle, inset alignment bars, two beacons and
    // an open maintenance shelter. Keep the centre free of knee-high cover.
    fn landing(&self, kit: &mut Kit) -> Result<(), String> {
        let s = self.side();
        let y = -s * (self.depth() - 6.);
        kit.add(
            "landing",
            CONCRETE,
            vec![
                slab([113., y], [28., 15.], 0.04, 0.46),
                slab([136., y], [13., 11.], 0.04, 0.38),
            ],
        )?;
        let first = kit.items.len();
        fittings::fly(
            kit,
            y,
            11.3,
            [[129.75, 3.04], [134.3, 4.52], [142.25, 2.53]],
            s,
        );
        for v in [y - 5.22, y + 5.22] {
            for (u, z) in [(130., 3.16), (134.3, 4.56), (142., 2.62)] {
                fittings::pole(kit, METAL, u, v, 0.14, z);
            }
        }
        // Windward sheet protects cases. Both ends are open for servicing.
        kit.add(
            "screen",
            CANVAS,
            vec![wall([130., y - s * 5.22], [142., y - s * 5.22], 2.42, 0.12)],
        )?;
        kit.add(
            "service",
            METAL,
            vec![
                slab([136., y - s * 3.4], [6.5, 1.8], 0.72, 0.68),
                slab([136., y - s * 3.4], [2.7, 1.5], 1.85, 1.13),
                slab([139., y + s * 3.35], [2., 2.], 1.14, 1.1),
            ],
        )?;
        fittings::pack(kit, "service", first);
        let mut posts = Vec::new();
        let mut lights = vec![
            slab([130., y + s * 5.18], [0.55, 0.55], 2.26, 0.16),
            slab([134.3, y - s * 5.18], [0.55, 0.55], 2.26, 0.12),
        ];
        let mut bars = Vec::new();
        for side in [-1., 1.] {
            let v = y + side * 6.8;
            posts.push(wall([96., v], [97., v], 6.4, 0.85));
            posts.push(slab([96.5, v], [1.8, 1.8], 6.9, 0.5));
            lights.push(slab([96.5, v], [0.77, 0.77], 7.25, 0.35));
            for x in [103., 123.] {
                bars.push(slab([x, v], [6., 0.65], 0.058, 0.12));
                bars.push(slab([x, v], [1., 0.72], 0.075, 0.1));
            }
            bars.push(slab([113. + side * 3., y], [0.8, 7.], 0.058, 0.12));
        }
        bars.push(slab([113., y], [5.2, 0.85], 0.058, 0.12));
        kit.add("beacons", TRIM, posts)?;
        fittings::assembly(kit, "alignment", [(PLATE, bars)])?;
        kit.add("beacon_lights", LAMP, lights)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Approach, Design, Scale, Side};

    fn check_fabric(hulls: &[&site::Hull]) {
        assert!(
            hulls
                .iter()
                .any(|h| h.faces.iter().all(|f| f.material == CANVAS))
        );
        let mut panels = 0;
        for h in hulls
            .iter()
            .filter(|h| h.faces.iter().any(|f| f.material == MESH))
        {
            panels += 1;
            // Each pitched panel has two broad skins. A solid backing
            // under the net would fill in the weave from the bench.
            for up in [-1., 1.] {
                let (face, _) = h
                    .faces
                    .iter()
                    .zip(&h.planes)
                    .find(|(_, p)| p[2] * up > 0.95)
                    .expect("missing shade skin");
                assert_eq!(face.material, MESH);
                let centre = |axis: usize| {
                    face.ring.iter().map(|p| p[axis]).sum::<f32>() / face.ring.len() as f32
                };
                let (x, y) = (centre(0), centre(1));
                for other in hulls.iter().filter(|o| o.faces[0].material != MESH) {
                    assert!(
                        !other.planes.iter().all(|&[a, b, c, d]| {
                            a * x + b * y + c * (DECK + 1.6) + c.min(0.) * 16. <= d
                        }),
                        "opaque backing at {x},{y}"
                    );
                }
            }
        }
        assert_eq!(panels, 2);
    }

    #[test]
    fn stores_change_headroom_without_losing_the_walk_or_the_cache_bay() {
        use pathfind::incursion::{blocks_walk, obscures_posts};

        for side in [Side::North, Side::South] {
            for scale in [Scale::Compact, Scale::Wide] {
                for kind in [Kind::Freight, Kind::Landing, Kind::Shore] {
                    for timing in [0, 127, 128, 255] {
                        let mut shape = [128; 8];
                        shape[2] = timing;
                        shape[7] = 255 - timing;
                        let layout = Layout::destination(
                            1,
                            Design {
                                kind,
                                side,
                                scale,
                                shape: Some(shape),
                                ..Default::default()
                            },
                        );
                        let mut kit = Kit {
                            prefix: "test".into(),
                            origin: [0., 0., BED],
                            items: vec![],
                        };
                        let s = layout.side();
                        let y = s * layout.depth();
                        layout.stores(&mut kit, y, s, DECK - BED - 0.22).unwrap();
                        assert_eq!(kit.items.len(), 1);
                        let hulls = &kit.items[0].hulls;
                        let low = |u: f32, v: f32| {
                            hulls.iter().any(|h| {
                                h.planes.iter().all(|&[a, b, c, d]| {
                                    a * u + b * (y + s * v) + c * (BED + 2.2) <= d
                                })
                            })
                        };
                        let [(a, _), (b, _)] = kind.bulkheads();
                        assert_eq!(low(113., 2.4), timing >= 128);
                        assert_eq!(low((a + b) * 0.5, 4.2), timing < 128);
                        assert!(!low(122., 3.5));
                        if timing == 0 || timing == 255 {
                            let u = if timing == 0 { 111.4 } else { 120.9 };
                            assert!(low(u, 0.));
                            assert_eq!(low(u + 3., 0.), scale == Scale::Compact);
                            assert!(!low(u + 4.5, 0.));
                        }
                        let west = [107.4, y, BED + 0.03];
                        let east = [128., y, BED + 0.03];
                        for h in hulls {
                            assert!(!blocks_walk(&h.planes, west, east));
                            assert!(!obscures_posts(&h.planes, [west, east]));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn shaped_sites_keep_the_walk_and_portable_radio_without_the_field_camp() {
        let empty = || Kit {
            prefix: "pilot".into(),
            origin: [0., 0., BED],
            items: vec![],
        };
        let check = |kit: &Kit| {
            assert!(kit.items.iter().any(|i| i.id == "pilot.console:0"));
            for item in &kit.items {
                for face in item.hulls.iter().flat_map(|h| &h.faces) {
                    assert!(!matches!(face.material.as_str(), CANVAS | MESH));
                }
            }
        };
        let shape = Some([128; 8]);
        let mut ledge = empty();
        Layout::start(Design {
            shape,
            exit: super::super::Exit::Tunnel,
            ..Default::default()
        })
        .lookout(&mut ledge)
        .unwrap();
        check(&ledge);
        assert!(ledge.items.iter().any(|i| i.id == "pilot.lookout:0"));
        assert!(ledge.items.iter().all(|i| {
            i.id.starts_with("pilot.lookout:")
                || matches!(i.id.as_str(), "pilot.console:0" | "pilot.watch_light:0")
        }));

        for kind in [Kind::Freight, Kind::Landing, Kind::Shore] {
            for side in [Side::North, Side::South] {
                for scale in [Scale::Compact, Scale::Wide] {
                    let design = Design {
                        kind,
                        side,
                        scale,
                        ..Default::default()
                    };
                    let mut reference = empty();
                    Layout::destination(1, design)
                        .facility(&mut reference)
                        .unwrap();
                    let mut kit = empty();
                    Layout::destination(1, Design { shape, ..design })
                        .facility(&mut kit)
                        .unwrap();
                    check(&kit);
                    // Same neutral timing and vault. Every surviving solid
                    // must still stand in its original position.
                    let mut names = vec![
                        "walk",
                        "staging",
                        "stores",
                        "stores_floor",
                        "stores_lamps",
                        "rails",
                        "return",
                        "return_rails",
                        "console",
                        "watch_light",
                        "control_port",
                        "apron",
                    ];
                    if kind == Kind::Shore {
                        names.extend(["pier", "piles", "bitts"]);
                    }
                    for item in &kit.items {
                        let (name, _) = item.id["pilot.".len()..].split_once(':').unwrap();
                        assert!(names.contains(&name), "unexpected camp fixture {}", item.id);
                    }
                    for name in names {
                        let prefix = format!("pilot.{name}:");
                        let hulls = |k: &Kit| {
                            k.items
                                .iter()
                                .filter(|i| i.id.starts_with(&prefix))
                                .flat_map(|i| i.hulls.iter().cloned())
                                .collect::<Vec<_>>()
                        };
                        let actual = hulls(&kit);
                        let original = hulls(&reference);
                        assert!(!actual.is_empty(), "missing {name}");
                        if matches!(name, "staging" | "bitts") {
                            assert!(actual.iter().all(|h| original.contains(h)));
                        } else {
                            assert_eq!(actual, original, "{name}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn outposts_fit_both_shelves_and_leave_both_storeys_open() {
        for kind in [Kind::Freight, Kind::Landing, Kind::Shore] {
            for side in [Side::North, Side::South] {
                for scale in [Scale::Compact, Scale::Wide] {
                    for approach in [Approach::Split, Approach::Switchback] {
                        let design = Design {
                            kind,
                            side,
                            scale,
                            approach,
                            ..Default::default()
                        };
                        let layout = Layout {
                            index: 1,
                            x: 0.,
                            len: 256.,
                            design,
                        };
                        let mut kit = Kit {
                            prefix: "pilot".into(),
                            origin: [0., 0., BED],
                            items: vec![],
                        };
                        layout.facility(&mut kit).unwrap();
                        assert!(kit.items.len() <= 108);
                        let hulls = kit.items.iter().flat_map(|i| &i.hulls).collect::<Vec<_>>();
                        assert!(hulls.len() <= 416);
                        assert!(kit.items.iter().all(|i| i.hulls.len() <= site::MAX_HULLS));
                        let s = layout.side();
                        let y = s * layout.depth();
                        assert!(
                            hulls
                                .iter()
                                .flat_map(|h| &h.faces)
                                .all(|face| face.material.starts_with("starter/human_")
                                    || matches!(face.material.as_str(), CANVAS | MESH))
                        );
                        check_fabric(&hulls);
                        for fixture in [
                            ".shelters:",
                            ".console:",
                            ".watch_frame:",
                            ".control_port:",
                            ".signal_truss:",
                        ] {
                            let materials = kit
                                .items
                                .iter()
                                .filter(|i| i.id.contains(fixture))
                                .flat_map(|i| &i.hulls)
                                .flat_map(|h| &h.faces)
                                .map(|f| f.material.as_str())
                                .collect::<Vec<_>>();
                            assert!(
                                materials.contains(&STEEL) && materials.contains(&METAL),
                                "{fixture}"
                            );
                            assert!(!materials.contains(&LAMP), "{fixture}");
                        }
                        // The deck, yard and cargo use painted markings.
                        // Only the small practical fixtures have lamp faces.
                        assert!(hulls.iter().filter(|h| h.faces[0].material == LAMP).count() <= 8);
                        let clear = |x, y, z| {
                            assert!(
                                !hulls.iter().any(|h| h
                                    .planes
                                    .iter()
                                    .all(|&[a, b, c, d]| a * x + b * y + c * z <= d)),
                                "{design:?} blocks {x},{y},{z}"
                            );
                        };
                        // Stores continues straight through the east door.
                        // Upstairs, turn before the guard and follow the
                        // landing around to the crest of the back ramp.
                        for dz in [0.17, 0.9, 1.6] {
                            for i in 0..=42 {
                                let x = 107. + i as f32 * 0.5;
                                clear(x, y, BED + dz);
                                if x < 126.75 {
                                    clear(x, y, DECK + dz);
                                }
                            }
                            for i in 0..=15 {
                                clear(126.75, y + s * (i as f32 * 0.5), DECK + dz);
                            }
                            for i in 1..=5 {
                                clear(126.75 - i as f32 * 0.25, y + s * 7.5, DECK + dz);
                            }
                        }
                        // A standing player can walk through the tied-back
                        // stores flap and from dispatch to either opening.
                        for i in 0..=30 {
                            let t = i as f32 / 30.;
                            for (x, v, floor) in [
                                (111.4, 7.5 * t, BED),
                                (116. - 3. * t, 6. * t, DECK),
                                (116. + 3. * t, 6. * t, DECK),
                            ] {
                                let q = y - s * v;
                                assert!(
                                    !hulls.iter().any(|h| h.planes.iter().all(|&[a, b, c, d]| {
                                        a * x + b * q + c * (floor + 0.12) + c.min(0.) * 1.6
                                            <= d + 0.55 * a.hypot(b)
                                    })),
                                    "{design:?} blocks passage at {x},{q}"
                                );
                            }
                        }
                        for x in [88., 92., 100., 104.] {
                            for dx in [-1., 0., 1.] {
                                for dy in [-1., 0., 1.] {
                                    clear(x + dx, -8. * s + dy, BED + 0.4);
                                }
                            }
                            // Patrols head directly to the dismount from
                            // opposite sides of the low cargo divider.
                            for step in 0..=32 {
                                let t = step as f32 / 32.;
                                for dx in [-0.6, 0.6] {
                                    for dy in [-0.6, 0.6] {
                                        clear(
                                            96. + (x - 96.) * t + dx,
                                            -8. * s * t + dy,
                                            BED + 0.4,
                                        );
                                    }
                                }
                            }
                        }
                        // Both wheel tracks and the verge between the
                        // loaded pallets and the exit frame stay clear.
                        for x in 96..136 {
                            for v in [-3., 0., 3.] {
                                clear(x as f32, v, BED + 0.15);
                                clear(x as f32, v, BED + 2.6);
                            }
                        }
                        // Dismount and cut back from the apron to the service
                        // ramp. Check both edges of the path around the kiosk.
                        for i in 0..=60 {
                            let t = i as f32 / 60.;
                            for edge in [-0.6, 0.6] {
                                clear(76. - 14. * t, y * (0.4 + 0.6 * t) + edge, BED + 0.45);
                                clear(96. - 20. * t, y * 0.4 * t + edge, BED + 0.45);
                            }
                        }
                        // The arrival portal leaves six units on either side.
                        for x in 136..=144 {
                            for v in -6..=6 {
                                for h in [0.15, 1.5, 3.] {
                                    clear(x as f32, v as f32, BED + h);
                                }
                            }
                        }
                        // Sight from a standing observer at either sill to a
                        // player in the yard. A rail in front of the window
                        // or too much balcony can hide the target entirely.
                        for x in [113., 119.] {
                            let stop = y - s * 6.;
                            for h in &hulls {
                                assert!(
                                    !h.planes.iter().all(|&[a, b, c, d]| {
                                        a * x + b * stop + c * (DECK + 0.12) + c.min(0.) * 1.6
                                            <= d + 0.55 * a.hypot(b)
                                    }),
                                    "{design:?} blocks the window at {x},{stop}"
                                );
                            }
                            for i in 0..=512 {
                                let t = i as f32 / 512.;
                                clear(
                                    x + (96. - x) * t,
                                    (y - s * 5.86) * (1. - t),
                                    DECK + 0.6 + (BED - DECK) * t,
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}
