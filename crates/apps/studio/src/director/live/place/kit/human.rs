//! Human field works. The road faces the long side of the buildings. The
//! first lookout teaches the silhouette of the later control rooms.

use super::{BED, CONCRETE, DECK, Kind, Kit, Layout, Part, STEEL, TRIM, site, slab, wall};
use site::Side::{E, N, S, W};

mod fittings;
mod yard;

const PLATE: &str = "starter/human_floor";
const METAL: &str = "starter/human_metal";
const LAMP: &str = "starter/human_light";

fn opening(side: site::Side, offset: f32, width: f32, height: f32) -> site::Door {
    site::Door {
        side,
        offset,
        width,
        height: Some(height),
    }
}

// All elevations in the assembly are relative to its own floor. The
// original kit remains at road level, even if the site builder refuses.
fn raised(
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

// Two open end doors and a pair of firing windows. The standing route
// runs the full length of the room. The desk is against the rear wall.
fn watch_room(kit: &mut Kit, x: f32, y: f32, s: f32, kind: Option<Kind>) -> Result<(), String> {
    let front = if s > 0. { S } else { N };
    // Extend only the yard face to the lip of the deck. The rear stays
    // fixed and both end doors still line up with the centre of the ramp.
    let reach = if kind.is_some() { 6.8 } else { 3.5 };
    let depth = reach + 3.5;
    let shift = s * (reach - 3.5) * 0.5;
    let height = match kind {
        Some(Kind::Freight) => 3.4,
        Some(Kind::Landing) => 2.9,
        Some(Kind::Shore) | None => 2.4,
    };
    kit.add(
        "watch",
        STEEL,
        vec![Part::Room {
            at: [x, y - shift],
            size: [12., depth],
            height,
            wall: 0.36,
            yaw_deg: 0.,
            floor: false,
            roof: true,
            doors: vec![
                opening(W, shift / depth, 3.2, 1.9),
                opening(E, shift / depth, 3.2, 1.9),
                opening(front, -0.25, 3.8, 1.8),
                opening(front, 0.25, 3.8, 1.8),
            ],
        }],
    )?;
    // Keep a full 0.55 wu radius at the pilot's stop six units from
    // dispatch. The outer edge still sits below the compact yard ray.
    let face = y - s * (reach + 0.04);
    kit.add(
        "watch_sill",
        METAL,
        vec![
            slab([x - 3., face], [3.8, 0.5], 0.32, 0.32),
            slab([x + 3., face], [3.8, 0.5], 0.32, 0.32),
        ],
    )?;
    // The outer shutters hang lower than the inside lintel. Keep the
    // operator's headroom all the way to the sill.
    let roof = height + 1.32;
    fittings::cab(kit, x, y - shift, depth, s, roof)?;
    kit.add(
        "watch_light",
        LAMP,
        vec![slab([x - 4., y], [0.5, 1.15], height, 0.1)],
    )?;
    fittings::station(kit, x, y, s, height)?;
    if kind.is_some() {
        yard::signal(kit, y, s, roof)?;
    }
    // The centre aisle and both window recesses stay open.
    match kind {
        Some(Kind::Freight) => {
            // A stores counter returns along the left jamb. A high shelf
            // holds a second row of freight cases under the raised roof.
            kit.add(
                "dispatch",
                METAL,
                vec![
                    slab([x - 3., y + s * 2.4], [4.5, 1.2], 0.52, 0.52),
                    slab([x - 4.8, y + s * 1.4], [0.9, 0.8], 0.52, 0.52),
                    slab([x - 3., y + s * 2.7], [4.7, 1.1], 1.8, 0.14),
                    slab([x - 3.6, y + s * 2.7], [2.3, 0.85], 2.6, 0.8),
                ],
            )?;
        }
        Some(Kind::Shore) => {
            // A chart table between the windows splits the approach to
            // the water's edge while leaving a route around each end.
            kit.add(
                "chart",
                TRIM,
                vec![
                    slab([x, y - s * 3.2], [1.2, 2.1], 0.38, 0.38),
                    slab([x, y - s * 3.2], [1.9, 3.], 0.48, 0.1),
                ],
            )?;
            kit.add(
                "chart_lamp",
                LAMP,
                vec![slab([x, y - s * 3.2], [0.55, 1.15], height, 0.1)],
            )?;
        }
        Some(Kind::Landing) => {
            // Operations has two field desks looking out across the
            // strip and a service aisle between the windows and the desks.
            kit.add(
                "flight",
                PLATE,
                vec![
                    slab([x, y - s * 3.], [7.8, 1.35], 0.4, 0.4),
                    slab([x - 2., y - s * 3.], [2.6, 0.55], 0.91, 0.51),
                    slab([x + 2., y - s * 3.], [2.6, 0.55], 0.91, 0.51),
                ],
            )?;
        }
        None => {}
    }
    // Mount the aerial above the rear wall. Its crossbars make the
    // occupied building recognisable from the far side of the yard.
    kit.add(
        "radio",
        METAL,
        vec![
            slab([x + 4., y + s * 2.], [2.5, 2.], roof + 0.81, 0.81),
            wall([x + 4., y + s * 3.16], [x + 4., y + s * 3.46], 8.4, 0.28),
            slab([x + 4., y + s * 3.31], [3.4, 0.5], 6.15, 0.18),
            slab([x + 4., y + s * 3.31], [2.1, 0.5], 7.35, 0.18),
        ],
    )
}

impl Layout {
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
            watch_room(upper, 90., 34., 1., None)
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
                // Stop flush with the back of stores. The return flight
                // descends alongside this edge, open to the sky.
                slab([116., y - s * 0.5], [24., 13.], h, 0.6),
            ],
        )?;
        // A covered shortcut below the station. The wide door faces the
        // defenders' approach and the end doors exit under the balconies.
        let front = if s > 0. { S } else { N };
        kit.add(
            "stores",
            STEEL,
            vec![Part::Room {
                at: [116., y],
                size: [21., 12.],
                height: h - 0.6,
                wall: 0.65,
                yaw_deg: 0.,
                floor: false,
                roof: false,
                doors: vec![
                    opening(front, -0.22, 5.5, 2.35),
                    opening(front, 0.25, 3.2, 1.9),
                    opening(E, 0., 4., 2.2),
                    opening(W, -s * 0.34, 2.1, 1.9),
                    opening(if s > 0. { N } else { S }, -8.6 / 21., 2.2, 2.15),
                ],
            }],
        )?;
        kit.add(
            "stores_floor",
            PLATE,
            vec![
                slab([116., y], [20.5, 11.5], 0.03, 0.2),
                slab([116., y + s * 1.7], [3., 2.], 1.16, 1.13),
                slab([118.6, y + s * 2.], [1.9, 1.5], 0.67, 0.64),
            ],
        )?;
        kit.add(
            "stores_lamps",
            LAMP,
            vec![
                slab([111.4, y - 6.3 * s], [1.2, 0.65], h - 0.6, 0.13),
                slab([121.25, y - 6.3 * s], [0.95, 0.65], h - 0.6, 0.13),
                slab([117., y], [0.55, 1.35], h - 0.6, 0.14),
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
        // The station's window sills replace the rail across its frontage.
        rails.push(slab([114.75, y + s * 5.64], [21., 0.6], h + 0.46, 0.46));
        for x in [107.25, 124.75] {
            rails.push(slab([x, y - s * 6.63], [5.5, 0.6], h + 0.46, 0.46));
        }
        kit.add("rails", TRIM, rails)?;
        self.back_ramp(kit)?;
        // At the pier a lone high shelter leaves the inlet visible. The
        // hangar covers the lower run, giving pilots a clear view of the
        // pad at the top. The depot shelters alternate with open stretches.
        let first = kit.items.len();
        let mut ribs = Vec::new();
        let shelters: &[f32] = match self.design.kind {
            Kind::Freight => &[78., 95.],
            Kind::Shore => &[98.],
            Kind::Landing => &[73., 82.],
        };
        for &x in shelters {
            let roof = h * (x + 3.5 - 68.) / 36. + 2.7;
            for v in [y - 3.8, y + 3.8] {
                ribs.push(wall([x - 2., v], [x + 2., v], roof, 0.55));
            }
            fittings::awning(kit, [x, y, roof], [3.5, 4.3]);
        }
        kit.add("shelters", METAL, ribs)?;
        fittings::pack(kit, "shelters", first);
        raised(kit, h, |upper| {
            watch_room(upper, 116., y, s, Some(self.design.kind))
        })?;
        // Recessed bays give cover at the approach to the ramp, but
        // neither they nor the cargo islands enter the vehicle line.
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
        self.service_yard(kit)?;
        match self.design.kind {
            Kind::Freight => self.freight(kit),
            Kind::Shore => self.pier(kit),
            Kind::Landing => self.landing(kit),
        }
    }

    // A drive-through depot and bridge crane. The hoist hangs over the
    // unloading apron, outside the two through lanes.
    fn freight(&self, kit: &mut Kit) -> Result<(), String> {
        let s = self.side();
        let y = -s * (self.depth() - 5.);
        let face = if s > 0. { N } else { S };
        kit.add(
            "freight",
            STEEL,
            vec![Part::Room {
                at: [121., y],
                size: [31., 13.],
                height: 5.5,
                wall: 0.55,
                yaw_deg: 0.,
                floor: false,
                roof: true,
                doors: vec![
                    opening(W, 0., 6.5, 3.8),
                    opening(E, 0., 6.5, 3.8),
                    opening(face, -0.26, 7., 4.5),
                    opening(face, 0.26, 7., 4.5),
                ],
            }],
        )?;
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
        // Spliced haunches stiffen the long spans above both loading doors.
        // Set them back from the crane rails and keep the opening clear.
        let first = kit.items.len();
        fittings::awning(kit, [121., y, 5.6], [15.8, 6.15]);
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

    // A sheltered weighing booth at the dry end of the jetty. The roof
    // steps out beyond the rail and the radio rack sits above the booth.
    fn pier(&self, kit: &mut Kit) -> Result<(), String> {
        let s = self.side();
        let seaward = if s > 0. { S } else { N };
        let landward = if s > 0. { N } else { S };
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
        kit.add(
            "weigh",
            STEEL,
            vec![Part::Room {
                at: [122., -s * 23.],
                size: [9., 7.],
                height: 2.65,
                wall: 0.32,
                yaw_deg: 0.,
                floor: false,
                roof: true,
                doors: vec![
                    opening(landward, 0., 3., 2.15),
                    opening(seaward, 0., 3., 2.15),
                    opening(W, 0., 3., 1.45),
                    opening(E, 0., 3., 1.45),
                ],
            }],
        )?;
        let mut rails = vec![
            slab([122., -s * 23.], [11.4, 9.], 3.12, 0.37),
            slab([119., -s * 23.], [1.3, 3.], 0.5, 0.46),
            slab([124., -s * 23.], [2., 1.6], 4., 0.88),
        ];
        for x in [117.66, 126.34] {
            rails.push(slab([x, -s * 23.], [0.58, 3.], 0.52, 0.48));
        }
        for x in [116.45, 127.55] {
            for u in [32., 43.] {
                rails.push(slab([x, -s * u], [0.6, 7.], 0.55, 0.51));
            }
        }
        kit.add("bitts", TRIM, rails)?;
        kit.add(
            "dock_lamps",
            LAMP,
            vec![
                slab([122., -s * 19.], [1.15, 0.6], 2.75, 0.14),
                slab([122., -s * 27.], [1.15, 0.6], 2.75, 0.14),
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
        let face = if s > 0. { N } else { S };
        kit.add(
            "landing",
            CONCRETE,
            vec![
                slab([113., y], [28., 15.], 0.04, 0.46),
                slab([136., y], [13., 11.], 0.04, 0.38),
            ],
        )?;
        kit.add(
            "hangar",
            STEEL,
            vec![Part::Room {
                at: [136., y],
                size: [11., 10.],
                height: 3.8,
                wall: 0.45,
                yaw_deg: 0.,
                floor: false,
                roof: true,
                doors: vec![
                    opening(W, 0., 7.5, 3.15),
                    opening(face, -0.1, 4., 2.7),
                    opening(E, 0., 2.2, 1.7),
                ],
            }],
        )?;
        let first = kit.items.len();
        fittings::awning(kit, [136., y, 4.25], [6.25, 5.65]);
        kit.add(
            "service",
            METAL,
            vec![
                slab([136., y], [12.5, 11.3], 4.25, 0.35),
                slab([136., y - s * 3.4], [6.5, 1.8], 0.72, 0.68),
                slab([136., y - s * 3.4], [2.7, 1.5], 1.85, 1.13),
                slab([139., y + s * 3.35], [2., 2.], 1.14, 1.1),
            ],
        )?;
        fittings::pack(kit, "service", first);
        let mut posts = Vec::new();
        let mut lights = vec![
            slab([129.94, y], [0.55, 1.55], 3.9, 0.16),
            slab([136., y], [0.55, 1.35], 3.8, 0.12),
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
                                .all(|face| face.material.starts_with("starter/human_"))
                        );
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
                        for i in 0..=15 {
                            clear(111.4, y - s * (i as f32 * 0.5), BED + 1.);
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
