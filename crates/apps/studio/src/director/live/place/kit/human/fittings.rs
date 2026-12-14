//! Group the visible and solid parts of each fitting by location. A desk or
//! loading island occupies one or two game instances.

use super::{
    BLUE, CONCRETE, Kind, Kit, Layout, METAL, PLATE, Part, STEEL, TRIM, WHITE, site, slab, wall,
};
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
    Ok(())
}

pub(super) fn station(kit: &mut Kit, x: f32, y: f32, s: f32, height: f32) -> Result<(), String> {
    // The narrow central gap between the screens lines up with the desk
    // support and the overhead fluorescent. A contrasting kick plate and
    // two exposed equipment feet break up the silhouette at eye height.
    let u = x + 1.;
    let at = |dx: f32, v: f32| [u + dx, y + s * v];
    let mut housings = Vec::new();
    let mut lamps = vec![slab(at(0., 2.33), [2.8, 0.56], 1.67, 0.11)];
    let mut displays = Vec::new();
    let mut brackets = Vec::new();
    for side in [-1., 1.] {
        housings.push(slab(at(side * 1.13, 2.46), [0.61, 1.08], 0.36, 0.36));
        housings.push(slab(at(side * 0.69, 2.78), [1.32, 0.57], 1.19, 0.73));
        displays.push(slab(at(side * 0.69, 2.68), [1.1, 0.55], 1.11, 0.53));
        brackets.push(slab(at(side * 0.69, 1.96), [0.94, 0.61], 0.52, 0.06));
        displays.push(slab(at(side * 0.69, 1.96), [0.76, 0.5], 0.54, 0.06));
        brackets.push(wall(
            at(side * 1.55, 2.08),
            at(side * 1.55, 3.14),
            1.7,
            0.18,
        ));
    }
    // One bank of left-aligned readouts and one centred stepped
    // silhouette. Recess the backs of the bars into the blue screens.
    for (i, length) in [0.56, 0.78, 0.94].into_iter().enumerate() {
        let offset = 0.12 * i as f32;
        lamps.push(slab(
            at(-1.16 + length * 0.5, 2.63),
            [length, 0.5],
            0.74 + offset,
            0.055,
        ));
        lamps.push(slab(at(0.69, 2.63), [length, 0.5], 0.98 - offset, 0.075));
    }
    assembly(
        kit,
        "console",
        [
            (STEEL, housings),
            (BLUE, displays),
            (WHITE, lamps),
            (PLATE, brackets),
            (CONCRETE, vec![slab(at(0., 2.37), [3.4, 1.46], 0.46, 0.1)]),
            (
                METAL,
                vec![
                    slab(at(0., 2.65), [3.3, 1.04], 1.81, 0.14),
                    slab(at(0., 2.96), [0.7, 0.5], 0.36, 0.36),
                    slab(at(0., 2.86), [3.3, 0.6], 1.49, 0.19),
                ],
            ),
        ],
    )?;
    // A vented service rack returns from the right of the desk, on
    // the same wall as the radio antenna outside the station.
    let mut vents = Vec::new();
    for h in [0.45, 0.71, 0.97, 1.23] {
        vents.push(slab(at(3., 1.94), [1.48, 0.52], h, 0.14));
    }
    assembly(
        kit,
        "rack",
        [
            (STEEL, vec![slab(at(3., 2.52), [1.86, 1.23], 1.84, 1.84)]),
            (METAL, vents),
            (BLUE, vec![slab(at(3., 2.08), [1.48, 0.56], 1.72, 0.32)]),
            (WHITE, vec![slab(at(2.82, 2.), [0.84, 0.52], 1.61, 0.09)]),
        ],
    )?;

    // Deeper collar, recessed door lights and projecting canopy. The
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
        [(METAL, jaws), (CONCRETE, feet), (WHITE, markers)],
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
                    WHITE,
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
        let mut lights = Vec::new();
        for u in [87.5, 98.5] {
            for edge in [-2.65, 2.65] {
                let q = y + edge;
                posts.push(wall([u - 0.39, q], [u + 0.39, q], 4.85, 0.7));
                footings.push(slab([u, q], [1.36, 1.27], 0.71, 0.83));
            }
            posts.push(slab([u, y], [1.1, 7.8], 5.27, 0.42));
            lights.push(slab([u, y], [0.65, 3.85], 4.85, 0.15));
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
                (WHITE, lights),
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
        let mut lamps = Vec::new();
        for s in [-1., 1.] {
            let y = 7.7 * s;
            feet.push(slab([140., y], [6.6, 2.9], 0.6, 0.94));
            feet.push(slab([140., y], [4.2, 2.4], 1.21, 0.61));
            towers.push(wall([139., y], [141., y], 7.2, 1.3));
            towers.push(slab([140., y], [3.3, 2.], 7.7, 0.5));
            towers.push(slab([140., y - s * 0.72], [2.77, 2.12], 6.6, 0.75));
            lamps.push(slab([139.1, y], [0.5, 1.05], 4.45, 1.45));
            lamps.push(slab([140., y - s * 1.34], [2.4, 0.65], 5.85, 0.16));
        }
        if self.design.kind != Kind::Shore {
            towers.push(slab([140., 0.], [2.2, 17.], 8.2, 0.5));
            lamps.push(slab([140., 0.], [0.6, 6.], 7.7, 0.14));
        }
        assembly(
            kit,
            "departure",
            [(CONCRETE, feet), (TRIM, towers), (WHITE, lamps)],
        )
    }
}
