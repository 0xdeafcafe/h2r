//! Group the visible and solid parts of each fitting by location. A desk or
//! loading island occupies one or two game instances.

use super::{
    CANVAS, CONCRETE, Kind, Kit, Layout, MESH, METAL, PLATE, Part, STEEL, TRIM, site, slab, wall,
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

// A strip between two points in section. Cloth, cord and spar have real
// undersides, including the open weave. Do not fill the space below a fly.
fn strip(kit: &mut Kit, mat: &str, y: f32, depth: f32, [a, b]: [[f32; 2]; 2], thick: f32) {
    kit.longitudinal(
        "strip",
        mat,
        [y - depth / 2., y + depth / 2.],
        &[a, b, [b[0], b[1] + thick], [a[0], a[1] + thick]],
    );
}

pub(super) fn pole(kit: &mut Kit, mat: &str, x: f32, y: f32, width: f32, top: f32) {
    strip(
        kit,
        mat,
        y,
        width,
        [[x - width / 2., 0.], [x + width / 2., 0.]],
        top,
    );
}

// The two halves pull against a ridge rope. A seam part way down each
// fall hangs below the straight chord. The valance follows the same cut.
pub(super) fn fly(
    kit: &mut Kit,
    y: f32,
    depth: f32,
    [left, peak, right]: [[f32; 2]; 3],
    front: f32,
) {
    for [a, b] in [[left, peak], [peak, right]] {
        let seam = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5 - 0.18];
        for pair in [[a, seam], [seam, b]] {
            strip(kit, CANVAS, y, depth, pair, 0.055);
            if front != 0. {
                strip(
                    kit,
                    CANVAS,
                    y - front * (depth * 0.5 - 0.08),
                    0.065,
                    pair.map(|[x, z]| [x, z - 0.31]),
                    0.32,
                );
            }
        }
    }
}

// Staked rest stops across the approach. Put the pins on the ground
// outside the existing ramp instead of carrying the ramp up to the fly.
pub(super) fn shelter(kit: &mut Kit, x: f32, y: f32, eave: f32) {
    fly(
        kit,
        y,
        8.35,
        [
            [x - 3.5, eave],
            [x - 0.55, eave + 1.12],
            [x + 3.5, eave + 0.38],
        ],
        0.,
    );
    for v in [y - 3.75, y + 3.75] {
        pole(kit, METAL, x - 3.4, v, 0.12, eave + 0.06);
        pole(kit, METAL, x + 3.4, v, 0.12, eave + 0.43);
        pole(kit, STEEL, x - 0.55, v, 0.16, eave + 1.19);
    }
}

// A separate low net shades the outside unpacking bench. Its high edge
// ties into the dry tent, the low corners go to two short deck poles.
fn shade(kit: &mut Kit, x: f32, y: f32, s: f32, east: bool) {
    let dir = if east { 1. } else { -1. };
    let near = x + dir * 6.55;
    let far = x + dir * 10.;
    let mid = y + s * 1.35;
    for v in [mid - 3.15, mid + 3.15] {
        pole(kit, METAL, far, v, 0.105, 1.98);
        pole(kit, METAL, near, v, 0.105, 2.34);
    }
    let low = [far, 1.94];
    let belly = [near + dir * 1.95, 2.01];
    for pair in [[[near, 2.29], belly], [belly, low]] {
        strip(kit, MESH, mid, 6.65, pair, 0.035);
    }
}

pub(super) const RELAY: f32 = 3.76;

pub(super) fn tent(kit: &mut Kit, x: f32, y: f32, s: f32, kind: Option<Kind>) {
    let first = kit.items.len();
    let reach = if kind.is_some() { 6.8 } else { 3.5 };
    let front = y - s * reach;
    let rear = y + s * 3.5;
    // A long dry loading side, a windward skirt at the inlet, or an
    // eastern rigging bench beside the flight line.
    let (peak, height, left, right) = match kind {
        Some(Kind::Freight) => (-2.35, 3.54, 2.54, 2.03),
        Some(Kind::Shore) => (1.7, 3.12, 2.42, 1.94),
        Some(Kind::Landing) | None => (0.65, 3.36, 1.98, 2.56),
    };
    fly(
        kit,
        (front + rear) * 0.5,
        reach + 4.8,
        [[x - 6.55, left], [x + peak, height], [x + 6.55, right]],
        s,
    );
    strip(
        kit,
        METAL,
        (front + rear) * 0.5,
        reach + 4.98,
        [
            [x + peak - 0.065, height - 0.095],
            [x + peak + 0.065, height - 0.095],
        ],
        0.12,
    );
    // Keep the rear open for loading. Tie off on the walk either side
    // of the aisle, well before the blind turn onto the return flight.
    for (dx, z) in [(-6., left), (6., right)] {
        let u = x + dx;
        let peg = x + dx * if kind.is_some() { 1.55 } else { 1.44 };
        pole(kit, METAL, u, front, 0.13, z + 0.18);
        for v in [rear, y - s * 2.35] {
            pole(kit, METAL, u, v, 0.12, z + 0.15);
            pole(kit, STEEL, peg, v, 0.15, 0.28);
            strip(kit, TRIM, v, 0.04, [[peg, 0.14], [u, z + 0.03]], 0.05);
        }
        // Rolled-back flaps leave a full-height passage on both ends.
        strip(
            kit,
            CANVAS,
            y - s * (reach + 1.6) * 0.5,
            reach - 1.6,
            [[u - 0.041, 0.], [u + 0.041, 0.]],
            z + 0.07,
        );
        // Haul the observation flaps back to the poles. Leave more
        // cloth down on the inlet side to shield the chart crew.
        let inward = -dx.signum();
        let drop = if kind == Some(Kind::Shore) && dx > 0. {
            1.45
        } else {
            0.54
        };
        kit.longitudinal(
            "flap",
            CANVAS,
            [front - 0.04, front + 0.04],
            &[
                [u, 0.28],
                [u + inward * drop, 0.28],
                [u + inward * (drop + 1.15), z],
                [u, z + 0.08],
            ],
        );
    }
    // The ridge pole at the back stands beside the radio bench. A low
    // windscreen clips between the front posts below both sightlines.
    pole(kit, METAL, x + peak, rear, 0.14, height);
    let eave = if peak < 0. { right } else { left };
    let centre = height - (height - eave + 0.36) * peak.abs() / (6.55 + peak.abs());
    pole(kit, STEEL, x, front, 0.15, centre + 0.025);
    strip(
        kit,
        METAL,
        front,
        0.105,
        [[x - 6., 0.265], [x + 6., 0.265]],
        0.055,
    );
    for dx in [-3., 3.] {
        strip(
            kit,
            CANVAS,
            front,
            0.095,
            [[x + dx - 2.95, 0.], [x + dx + 2.95, 0.]],
            0.29,
        );
    }
    if let Some(k) = kind {
        shade(kit, x, y, s, k == Kind::Landing);
        // The relay bears on its own trestles through the fly. No load
        // rests on cloth. Keep the legs outside both paths to the sills.
        for v in [y - s * 1.53, y - s * 4.68] {
            for dx in [-5.4, 5.4] {
                pole(kit, METAL, x + dx, v, 0.16, 3.62);
            }
            strip(
                kit,
                STEEL,
                v,
                0.24,
                [[x - 5.62, RELAY - 0.18], [x + 5.62, RELAY - 0.18]],
                0.18,
            );
        }
    }
    pack(kit, "watch_frame", first);
}

// The heavy footings stay behind. Pin the steel staging to them and
// hang the dry stores between two bents, open to the rear stair.
pub(super) fn trestles(kit: &mut Kit, y: f32, s: f32, h: f32) -> Result<(), String> {
    let first = kit.items.len();
    let mut pads = vec![];
    for (v, posts) in [
        (-5.3, &[105.25, 116., 127.35][..]),
        (2.42, &[105.25, 116., 127.35][..]),
        (6.48, &[109.96, 122.04][..]),
    ] {
        let q = y - s * v;
        for &u in posts {
            pads.push(slab([u, q], [0.92, 0.92], 0.33, 0.51));
            pole(kit, METAL, u, q, 0.25, h - 0.23);
        }
        let a = posts[0];
        let b = posts[posts.len() - 1];
        strip(
            kit,
            STEEL,
            q,
            0.32,
            [[a - 0.4, h - 0.5], [b + 0.4, h - 0.5]],
            0.28,
        );
        for (u, dx) in [(a, 1.86), (b, -1.86)] {
            strip(kit, TRIM, q, 0.22, [[u, 1.87], [u + dx, h - 0.54]], 0.19);
        }
    }
    kit.add("pads", CONCRETE, pads)?;
    // A short slit in a hanging sheet, with its bottom corners tied
    // back. The adjoining loading bay takes the full height of the deck.
    let v = y - s * 4.;
    for cut in [
        &[
            [109.86, 0.03],
            [110.32, 0.03],
            [110.55, 1.95],
            [110.55, 3.28],
            [109.86, 3.28],
        ][..],
        &[
            [112.25, 1.95],
            [112.48, 0.03],
            [116., 0.03],
            [116., 3.28],
            [112.25, 3.28],
        ][..],
    ] {
        kit.longitudinal("flap", CANVAS, [v - 0.04, v + 0.04], cut);
    }
    strip(
        kit,
        CANVAS,
        v,
        0.12,
        [[110.55, 1.95], [112.25, 1.95]],
        h - 2.17,
    );
    strip(kit, METAL, v, 0.18, [[110.41, 1.91], [112.39, 1.91]], 0.11);
    for (a, b) in [(104.18, 109.52), (122.48, 127.51)] {
        let v = y - s * 2.91;
        for u in [a, (a + b) * 0.5, b] {
            strip(kit, TRIM, v, 0.063, [[u - 0.032, h], [u + 0.032, h]], 0.45);
        }
        strip(kit, METAL, v, 0.065, [[a, h + 0.43], [b, h + 0.43]], 0.055);
    }
    pack(kit, "staging", first);
    Ok(())
}

// The radio set and its open transit case sit at the back of the tent.
// Leave the front of the bench free for the operator and the through aisle.
pub(super) fn station(kit: &mut Kit, x: f32, y: f32, s: f32) -> Result<(), String> {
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
