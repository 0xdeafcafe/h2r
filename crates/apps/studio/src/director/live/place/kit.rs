//! The same reviewed site parts supply the visible surfaces and collision.
//! Keep all authored coordinates local to the slot. The deck always has a
//! continuous ramp, whatever the landmark and side the Director chooses.

use super::{BED, DECK, Exit, Instance, Kind, Layout, MAX_INDEX, Patch};
use crate::director::{
    expedition::crossing::place_on_chord,
    site::{self, Part},
    templates,
    terrain::Ground,
};

const CONCRETE: &str = "starter/human_concrete";
const STEEL: &str = "starter/human_wall";
const TRIM: &str = "starter/human_trim";

fn wall(from: [f32; 2], to: [f32; 2], height: f32, thick: f32) -> Part {
    Part::Wall {
        from,
        to,
        height,
        thick,
    }
}
fn slab(at: [f32; 2], size: [f32; 2], z: f32, thick: f32) -> Part {
    Part::Slab { at, size, z, thick }
}

struct Kit {
    prefix: String,
    origin: [f32; 3],
    items: Vec<Instance>,
}

impl Kit {
    fn add(&mut self, name: &str, material: &str, parts: Vec<Part>) -> Result<(), String> {
        self.panel(name, material, parts, [0., 0.], 0.)
    }

    fn panel(
        &mut self,
        name: &str,
        material: &str,
        parts: Vec<Part>,
        offset: [f32; 2],
        slope: f32,
    ) -> Result<(), String> {
        let spec = site::Spec {
            parts,
            materials: site::Materials {
                wall: material.into(),
                floor: material.into(),
                ..Default::default()
            },
            sink: 0.5,
            ..Default::default()
        };
        let id = format!("{}.{name}", self.prefix);
        let mut batch = site::build(&spec, &id, None)
            .map_err(|e| format!("{id}: {e}"))?
            .instances;
        let [x, y, z] = self.origin;
        place_on_chord(&mut batch, [x + offset[0], y + offset[1], z], [slope, 0.]);
        self.items.extend(batch);
        Ok(())
    }
}

impl Layout {
    pub(super) fn structures(
        &self,
        patches: &[Patch],
    ) -> Result<(Vec<Instance>, Vec<String>), String> {
        let mut kit = Kit {
            prefix: format!("live.{}", self.index),
            origin: [self.x, 0., BED],
            items: Vec::new(),
        };
        self.rocks(&mut kit, patches)?;
        if self.index != 0 {
            self.facility(&mut kit)?;
        }
        let gate = if self.index == MAX_INDEX {
            // The open court turns back into the yard. Two paired pylons
            // identify extraction and leave the centre of the pad clear.
            kit.add(
                "terminal",
                STEEL,
                vec![
                    wall([206., -12.], [209., -12.], 7., 1.5),
                    wall([206., 12.], [209., 12.], 7., 1.5),
                    slab([207.5, 0.], [3., 26.], 8., 1.),
                ],
            )?;
            Vec::new()
        } else {
            self.portal(&mut kit)?
        };
        Ok((kit.items, gate))
    }

    fn rocks(&self, kit: &mut Kit, patches: &[Patch]) -> Result<(), String> {
        let left = if self.index == 0 { -32. } else { self.x };
        let w = (self.x + self.len - left) as usize + 1;
        let mut g = Ground {
            at: [left, -96.],
            size: [w, 193],
            step: 1.,
            z: vec![None; w * 193],
        };
        for p in patches {
            let x = (p.at[0] * 32 - left as i32) as usize;
            let y = (p.at[1] * 32 + 96) as usize;
            for j in 0..=32 {
                for i in 0..=32 {
                    g.z[(y + j) * w + x + i] = Some(p.z(2 * i, 2 * j));
                }
            }
        }
        let mut parts = Vec::new();
        for dir in [-1., 1.] {
            for (x, y) in [(32., 54.), (88., 59.), (141., 54.), (self.len - 48., 35.)] {
                parts.push(Part::Rocks {
                    at: [x, y * dir],
                    radius: 7.,
                    count: 5,
                    size: [2., 5.8],
                });
            }
        }
        if self.index == 0 {
            for x in [71., 91., 113.] {
                parts.push(Part::Rocks {
                    at: [x, 0.],
                    radius: 5.,
                    count: 4,
                    size: [3., 6.],
                });
            }
        }
        let spec = site::Spec {
            seed: 2103 + u64::from(self.index),
            at: [self.x, 0.],
            parts,
            materials: site::Materials {
                rock: templates::roles_for("incursion").resolve("role:cliff.rock")?,
                ..Default::default()
            },
            ..Default::default()
        };
        kit.items
            .extend(site::build(&spec, &format!("{}.stone", kit.prefix), Some(&g))?.instances);
        Ok(())
    }

    fn facility(&self, kit: &mut Kit) -> Result<(), String> {
        let s = self.side();
        let y = s * self.depth();
        let h = DECK - BED;
        // The service walk starts beside the parking apron. A physical
        // landing meets its high edge flush for all six units of width.
        kit.add(
            "walk",
            CONCRETE,
            vec![
                Part::Ramp {
                    from: [68., y, 0.],
                    to: [104., y, h],
                    width: 6.,
                },
                slab([116., y], [24., 14.], h, 0.6),
                wall([105., y - s * 6.], [127., y - s * 6.], h - 0.6, 1.),
                wall([105., y + s * 6.], [127., y + s * 6.], h - 0.6, 1.),
            ],
        )?;
        // Recess the controls behind a low sill at the far end of the walk.
        kit.add(
            "station",
            TRIM,
            vec![
                slab([123., y], [1., 6.], h + 1., 1.),
                slab([116., y + s * 6.5], [23., 0.75], h + 0.6, 0.6),
                slab([116., y - s * 6.5], [23., 0.75], h + 0.6, 0.6),
            ],
        )?;
        match self.design.kind {
            Kind::Freight => {
                // The cliff-side gallery bridges the ramp and deck. Its
                // transverse loading bays are open to both the yard and sky.
                let mut bays = vec![wall([72., y + s * 8.], [136., y + s * 8.], 10., 1.8)];
                for x in [74., 94., 114., 134.] {
                    bays.push(wall([x, y - s * 9.], [x + 2., y - s * 9.], 10., 1.5));
                    bays.push(slab([x + 1., y], [2., 20.], 10., 1.));
                }
                for x in [85., 105., 125.] {
                    bays.push(slab([x, y], [20., 20.], 10.7, 0.7));
                }
                kit.add("freight", STEEL, bays)?;
                kit.add(
                    "gantry",
                    TRIM,
                    (0..3)
                        .map(|i| slab([85. + i as f32 * 20., y - s * 9.5], [16., 1.], 10.8, 1.3))
                        .collect(),
                )?;
            }
            Kind::Shore => {
                // An open pier opposite the high walk, with a lookout at its
                // end. The rock beach falls away under the pier.
                let near = -s * 12.;
                let far = -s * 48.;
                kit.add(
                    "pier",
                    CONCRETE,
                    vec![
                        slab([122., (near + far) * 0.5], [12., 36.], 0.03, 0.9),
                        wall([116., far], [128., far], 1.2, 0.7),
                    ],
                )?;
                kit.origin[2] -= 8.;
                let mut piles = Vec::new();
                for v in [21., 33., 45.] {
                    for x in [117., 127.] {
                        piles.push(wall([x, -s * v], [x + 1., -s * v], 7.2, 1.));
                    }
                }
                kit.add("piles", STEEL, piles)?;
                kit.origin[2] += 8.;
            }
            Kind::Landing => {
                // The landing circle sits across the vehicle line. The
                // corner towers keep its middle and both aprons clear.
                let mut court = Vec::new();
                for x in [93., 137.] {
                    for v in [14., self.depth()] {
                        court.push(Part::Tower {
                            at: [x, -s * v],
                            size: [4., 4.],
                            height: 7.,
                            legs: true,
                        });
                    }
                }
                kit.add("beacons", STEEL, court)?;
                kit.add(
                    "landing",
                    CONCRETE,
                    vec![slab([115., -s * 18.], [34., 14.], 0.04, 0.4)],
                )?;
            }
        }
        Ok(())
    }

    fn portal(&self, kit: &mut Kit) -> Result<Vec<String>, String> {
        for i in 0..8 {
            let u = self.len - 64. + 8. * i as f32;
            let y = self.bend(u);
            let slope = (self.bend(u + 8.) - y) / 8.;
            let mut lining = vec![
                wall([0., -8.5], [8., -8.5], 9., 1.5),
                wall([0., 8.5], [8., 8.5], 9., 1.5),
            ];
            if self.design.exit == Exit::Tunnel || i == 6 {
                lining.push(slab([4., 0.], [8., 19.], 10., 1.));
            }
            kit.panel(&format!("cut.{i}"), CONCRETE, lining, [u, y], slope)?;
            if i % 2 == 0 {
                kit.panel(
                    &format!("frame.{i}"),
                    STEEL,
                    vec![
                        wall([0., -7.5], [1.5, -7.5], 9., 1.),
                        wall([0., 7.5], [1.5, 7.5], 9., 1.),
                        slab([0.75, 0.], [1.5, 16.], 9., 1.),
                    ],
                    [u, y],
                    slope,
                )?;
            }
        }
        // Twin recessed leaves, each with its own raised face and sill.
        // Remove all three layers in the transaction that opens the way.
        let before = kit.items.len();
        let u = self.len - 12.;
        let y = (self.bend(u - 4.) + self.bend(u + 4.)) * 0.5;
        for (name, dir) in [("left", -1.), ("right", 1.)] {
            kit.panel(
                name,
                STEEL,
                vec![wall([0., 0.], [0., dir * 8.6], 9., 1.)],
                [u, y],
                0.,
            )?;
            let mut plates = Vec::new();
            for z in [2., 4., 6., 8.] {
                plates.push(slab([-0.6, dir * 4.], [0.5, 7.], z, 1.65));
            }
            kit.panel(&format!("{name}.panels"), CONCRETE, plates, [u, y], 0.)?;
            kit.panel(
                &format!("{name}.lock"),
                TRIM,
                vec![
                    slab([-0.9, dir * 0.8], [0.5, 0.8], 4.8, 1.6),
                    slab([-0.9, dir * 4.], [0.5, 7.], 1.3, 0.5),
                ],
                [u, y],
                0.,
            )?;
        }
        Ok(kit.items[before..].iter().map(|i| i.id.clone()).collect())
    }
}
