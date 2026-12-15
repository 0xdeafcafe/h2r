//! Group the visible and solid parts of each fitting by location. A desk or
//! loading island occupies one or two game instances.

use super::{CONCRETE, Kind, Kit, Layout, METAL, PLATE, Part, STEEL, TRIM, site, slab, wall};
use crate::director::live::place::Approach;

pub(super) fn assembly<const N: usize>(
    kit: &mut Kit,
    name: &str,
    groups: [(&str, Vec<Part>); N],
) -> Result<(), String> {
    let first = kit.items.len();
    for (material, parts) in groups {
        kit.add(name, material, parts)?;
    }
    pack(kit, name, first);
    Ok(())
}

pub(super) fn pack(kit: &mut Kit, name: &str, first: usize) {
    let mut parts = kit
        .items
        .drain(first..)
        .flat_map(|i| i.hulls)
        .collect::<Vec<_>>()
        .into_iter();
    while parts.len() != 0 {
        kit.items.push(site::Instance {
            id: format!("{}.{name}:{}", kit.prefix, kit.items.len() - first),
            hulls: parts.by_ref().take(site::MAX_HULLS).collect(),
        });
    }
}

// A pitched sheet with two raised hoops. Keep the edges of the hoops
// proud of the eaves as well as the roof. Pack with the supporting frame.
pub(super) fn awning(kit: &mut Kit, [x, y, roof]: [f32; 3], [width, depth]: [f32; 2]) {
    for (offset, half, rise, mat) in [
        (0., depth, 0., STEEL),
        (0.95 - depth, 0.22, 0.16, TRIM),
        (depth - 0.95, 0.22, 0.16, TRIM),
    ] {
        let eave = width + rise * 0.5;
        let ridge = width - 2.05;
        kit.longitudinal(
            "awning",
            mat,
            [y + offset - half, y + offset + half],
            &[
                [x - eave, roof + rise],
                [x + eave, roof + rise],
                [x + eave, roof + 0.27 + rise],
                [x + ridge, roof + 1.43 + rise],
                [x - ridge, roof + 1.43 + rise],
                [x - eave, roof + 0.27 + rise],
            ],
        );
    }
}

// Folded roof over the command trailer. The yard side carries two
// independently hung shutters and a bolted repair over the centre post.
pub(super) fn cab(
    kit: &mut Kit,
    x: f32,
    y: f32,
    depth: f32,
    s: f32,
    roof: f32,
) -> Result<(), String> {
    let first = kit.items.len();
    let front = y - s * depth * 0.5;
    let span = |v: f32, half: f32| {
        let centre = front - s * v;
        [centre - half, centre + half]
    };
    kit.longitudinal(
        "shell",
        STEEL,
        span(0.33 - depth * 0.5, depth * 0.5 + 0.94),
        &[
            [x - 6.95, roof - 1.22],
            [x + 6.95, roof - 1.22],
            [x + 6.95, roof - 0.8],
            [x + 5.55, roof],
            [x - 5.55, roof],
            [x - 6.95, roof - 0.8],
        ],
    );
    for (dx, lip, drop) in [(-3., 1.37, 1.12), (3., 1.01, 1.26)] {
        let u = x + dx;
        kit.longitudinal(
            "shutter",
            TRIM,
            span(lip * 0.5 - 0.04, lip * 0.5),
            &[
                [u - 2.37, drop + 0.35],
                [u - 1.89, drop],
                [u + 1.89, drop],
                [u + 2.37, drop + 0.35],
                [u + 2.37, 2.26],
                [u - 2.37, 2.26],
            ],
        );
        kit.add(
            "hinge",
            METAL,
            vec![slab([u, front - s * (lip - 0.22)], [3.7, 0.64], 2.13, 0.27)],
        )?;
    }
    // Clip one corner of the patch. The four hex heads project from
    // the plate, with their backs buried just inside its face.
    kit.longitudinal(
        "patch",
        TRIM,
        span(0.18, 0.23),
        &[
            [x - 0.74, 0.25],
            [x + 0.75, 0.25],
            [x + 0.75, 1.94],
            [x + 0.32, 2.42],
            [x - 0.74, 2.42],
        ],
    );
    for u in [x - 0.48, x + 0.48] {
        for z in [0.55, 1.81] {
            kit.longitudinal(
                "bolt",
                METAL,
                span(0.46, 0.09),
                &[
                    [u - 0.14, z],
                    [u - 0.07, z - 0.12],
                    [u + 0.07, z - 0.12],
                    [u + 0.14, z],
                    [u + 0.07, z + 0.12],
                    [u - 0.07, z + 0.12],
                ],
            );
        }
    }
    pack(kit, "watch_frame", first);
    Ok(())
}

// The radio set and its open transit case sit against the back wall.
// Leave the front of the bench free for the operator and the through aisle.
pub(super) fn station(kit: &mut Kit, x: f32, y: f32, s: f32, height: f32) -> Result<(), String> {
    let at = |dx: f32, v: f32| [x + 1. + dx, y + s * v];
    let mut hardware = vec![
        slab(at(0., 2.37), [3.4, 1.46], 0.46, 0.1),
        slab(at(-0.56, 2.37), [1.47, 0.66], 1.12, 0.51),
        slab(at(1.05, 2.46), [0.83, 1.1], 0.86, 0.12),
    ];
    for dx in [-1.23, 1.23] {
        hardware.push(slab(at(dx, 2.4), [0.5, 1.23], 0.36, 0.36));
    }
    // A pair of chunky switch guards on the recessed face, with a folded
    // lid and two different sized cases in place of luminous displays.
    assembly(
        kit,
        "console",
        [
            (
                STEEL,
                vec![
                    slab(at(-0.56, 2.55), [1.85, 1.13], 1.28, 0.82),
                    slab(at(1.05, 2.44), [0.98, 1.21], 0.8, 0.34),
                    slab(at(1.05, 2.95), [1., 0.52], 1.49, 0.63),
                ],
            ),
            (METAL, hardware),
            (
                TRIM,
                vec![
                    slab(at(-0.56, 2.45), [1.98, 1.33], 1.39, 0.11),
                    slab(at(-1., 2.14), [0.51, 0.5], 0.95, 0.21),
                    slab(at(-0.15, 2.14), [0.51, 0.5], 0.95, 0.21),
                ],
            ),
        ],
    )?;
    // A strapped accumulator with projecting cooling fins.
    let mut vents = Vec::new();
    for h in [0.52, 0.81, 1.1] {
        vents.push(slab(at(3., 1.94), [1.48, 0.52], h, 0.14));
    }
    assembly(
        kit,
        "rack",
        [
            (STEEL, vec![slab(at(3., 2.52), [1.86, 1.23], 1.63, 1.63)]),
            (METAL, vents),
            (TRIM, vec![slab(at(3., 2.52), [2.01, 1.4], 1.8, 0.17)]),
        ],
    )?;

    // Reinforced jambs with replaceable steel wear plates. The
    // outer cheeks stop well short of the sightlines through the windows.
    let mut jaws = Vec::new();
    let mut feet = Vec::new();
    let mut markers = Vec::new();
    for side in [-1., 1.] {
        let v = y + side * 1.97;
        jaws.push(wall([x - 6.83, v], [x - 5.98, v], 2.26, 0.62));
        feet.push(slab([x - 6.53, v], [1.13, 0.86], 0.48, 0.5));
        markers.push(slab([x - 6.64, v], [0.57, 0.51], 1.72, 0.64));
    }
    let crown = height.min(2.44);
    jaws.push(slab([x - 6.52, y], [1.44, 5.16], crown, crown - 2.26));
    markers.push(slab([x - 6.55, y], [0.62, 2.52], 2.26, 0.13));
    assembly(
        kit,
        "bulkhead",
        [(STEEL, jaws), (TRIM, feet), (METAL, markers)],
    )
}

impl Layout {
    pub(super) fn service_yard(&self, kit: &mut Kit) -> Result<(), String> {
        let s = self.side();
        // The return road swings towards the ramp on the switchback.
        // Set the kiosk beyond that shoulder, before the service walk.
        let v = if self.design.approach == Approach::Switchback {
            15.
        } else {
            9.
        };
        let y = s * v;
        assembly(
            kit,
            "checkin",
            [
                (
                    CONCRETE,
                    vec![
                        slab([63., y], [8., 3.8], 0.22, 0.55),
                        slab([63., y], [6.8, 3.], 0.53, 0.31),
                    ],
                ),
                (
                    STEEL,
                    vec![
                        wall([60.55, y], [61.3, y], 3.55, 1.45),
                        wall([64.7, y], [65.45, y], 3.55, 1.45),
                        slab([63., y], [7., 3.7], 3.95, 0.4),
                    ],
                ),
                (
                    TRIM,
                    vec![
                        slab([63., y], [7.6, 4.2], 4.14, 0.19),
                        slab([63., y], [2.5, 1.55], 1.18, 0.65),
                        slab([63., y + s * 0.46], [2.5, 0.56], 2.01, 0.83),
                    ],
                ),
                (
                    METAL,
                    vec![
                        slab([65.4, y], [0.5, 1.12], 2.69, 0.67),
                        slab([63., y - s * 1.41], [4.8, 0.6], 3.55, 0.14),
                    ],
                ),
            ],
        )?;
        self.loading_bay(kit)?;
        self.exit_frame(kit)?;
        self.marshalling(kit, y)
    }

    fn loading_bay(&self, kit: &mut Kit) -> Result<(), String> {
        let s = self.side();
        let v = if self.design.kind == Kind::Shore {
            11.4
        } else {
            12.3
        };
        let y = v * s;
        // The posts land beside the patrol line. At Warthog height the
        // gap above the pallets frames the station beyond the canopy.
        let mut posts = Vec::new();
        let mut footings = Vec::new();
        let mut braces = Vec::new();
        for u in [87.5, 98.5] {
            for edge in [-2.65, 2.65] {
                let q = y + edge;
                posts.push(wall([u - 0.39, q], [u + 0.39, q], 4.85, 0.7));
                footings.push(slab([u, q], [1.36, 1.27], 0.71, 0.83));
            }
            posts.push(slab([u, y], [1.1, 7.8], 5.27, 0.42));
            braces.push(slab([u, y], [0.65, 5.85], 4.85, 0.29));
        }
        let mut roof = vec![
            slab([93., y + 2.65], [13., 0.75], 5.78, 0.51),
            slab([93., y - 2.65], [13., 0.75], 5.78, 0.51),
        ];
        match self.design.kind {
            Kind::Freight => roof.push(slab([93., y], [14.2, 8.1], 6.1, 0.32)),
            Kind::Shore => roof.push(slab([89.6, y], [6.9, 7.8], 6.1, 0.32)),
            Kind::Landing => {
                for x in [89., 93., 97.] {
                    roof.push(slab([x, y], [1.5, 7.4], 6.1, 0.32));
                }
            }
        }
        assembly(
            kit,
            "transfer",
            [
                (CONCRETE, footings),
                (METAL, posts),
                (STEEL, roof),
                (TRIM, braces),
            ],
        )?;
        assembly(
            kit,
            "pallets",
            [
                (
                    TRIM,
                    vec![
                        slab([91., y], [4.6, 3.3], 0.21, 0.38),
                        slab([95.45, y], [2.8, 2.4], 0.18, 0.36),
                        slab([91., y], [4.3, 2.9], 1.45, 0.15),
                    ],
                ),
                (
                    STEEL,
                    vec![
                        slab([91., y], [4.1, 2.7], 1.3, 1.09),
                        slab([95.45, y], [2.4, 2.1], 0.74, 0.56),
                        slab([90., y], [1.75, 2.4], 2.46, 1.01),
                    ],
                ),
                (
                    PLATE,
                    vec![
                        slab([90., y], [1.48, 2.82], 1.12, 0.7),
                        slab([92., y], [1.48, 2.82], 1.12, 0.7),
                    ],
                ),
            ],
        )
    }

    // A traffic frame marks the departure side of the yard. Its open
    // centre retains a 12 wu vehicle lane and frames the next gate.
    fn exit_frame(&self, kit: &mut Kit) -> Result<(), String> {
        let mut towers = Vec::new();
        let mut feet = Vec::new();
        let mut collars = Vec::new();
        for s in [-1., 1.] {
            let y = 7.7 * s;
            feet.push(slab([140., y], [6.6, 2.9], 0.6, 0.94));
            feet.push(slab([140., y], [4.2, 2.4], 1.21, 0.61));
            towers.push(wall([139., y], [141., y], 7.2, 1.3));
            towers.push(slab([140., y], [3.3, 2.], 7.7, 0.5));
            towers.push(slab([140., y - s * 0.72], [2.77, 2.12], 6.6, 0.75));
            collars.push(slab([140., y], [2.35, 1.55], 3.15, 0.47));
            collars.push(slab([140., y - s * 1.34], [2.4, 0.65], 5.85, 0.29));
        }
        // Leave the road open to the sky. The far post carries the same
        // working equipment as the receiving end of the yard.
        self.field_rig(kit, "departure_rig", [140., -self.side() * 7.7, 7.7]);
        assembly(
            kit,
            "departure",
            [(CONCRETE, feet), (STEEL, towers), (METAL, collars)],
        )
    }
}
