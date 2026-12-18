//! Ick plan brief 80e7eae959ca, valley-landmarks, forerunner-terrain
//! and forerunner-buried-works (articles only). A section is local to the
//! landing in plan and the lower floor in height. The centre of each
//! aisle belongs to the packed native flight. The side walks are for
//! players and are verified against the final solids in place/check.
use super::architecture::{LIGHT, TRIM, temple};
use super::{Kit, MASS, PANEL, SLOT, Section};

fn draw(byte: u8) -> f32 {
    f32::from(byte) / 255.
}

/// A prism rib hung 0.4 under a soffit at `z`, across `v`: one bay of a
/// coffered ceiling.
fn coffer(section: &mut Section, s: f32, u: f32, [v0, v1]: [f32; 2], z: f32) {
    let ring = [[u - 0.2, v0, z + 0.02], [u + 0.2, v0, z + 0.02], [u + 0.08, v0, z - 0.4], [u - 0.08, v0, z - 0.4]];
    super::sweep(section, SLOT, s, &ring, [0., v1 - v0, 0.]);
}

/// The valley wall wraps the road side of the control gallery. Fire
/// through the gaps between its raked teeth or go behind the two screens
/// to flank the line of defenders. The opposite wall opens over the water.
pub(super) fn wall_complex(kit: &mut Kit, [x, y, top]: [f32; 3], vault: f32, shape: [u8; 8]) {
    let s = y.signum();
    let mut gallery = Section::default();
    let slit = 1.4 + draw(shape[2]) * 2.;
    // Last bay ends before the separate return flight turns onto the road.
    for range in [[-12., -8.], [-8. + slit, 1.], [1. + slit, 8.]] {
        gallery.cut(
            MASS,
            range,
            s,
            &[
                [-5.8, top - 0.4],
                [-4.35, top - 0.4],
                [-4.05, vault + 0.3],
                [-5.2, vault + 2.],
                [-6.4, vault + 2.],
            ],
        );
    }
    for a in [-8., 1.] {
        gallery.bevel(
            PANEL,
            [a, a + slit],
            s,
            [-5., -4.25],
            [top - 0.15, top + 0.85],
            0.16,
        );
    }
    // The bench faces the through aisle. Its hood and the water-side
    // guard wall leave a long view under the projecting vault.
    gallery.bevel(
        MASS,
        [-10., 5.],
        s,
        [4.1, 5.],
        [top - 0.2, top + 0.88],
        0.19,
    );
    gallery.cut(
        SLOT,
        [-2.4, 2.4],
        s,
        &[
            [1.8, top + 2.55],
            [4.65, top + 2.55],
            [4.65, top + 3.35],
            [2.4, top + 3.1],
        ],
    );
    for a in [-2.4, 2.] {
        gallery.bevel(PANEL, [a, a + 0.4], s, [3.6, 4.65], [top, top + 2.68], 0.14);
    }
    // One light in the underside of the console hood. Keep both flanks
    // dark so the powered bay can be identified from either approach.
    gallery.bevel(
        LIGHT,
        [-1.6, 1.6],
        s,
        [2.4, 2.62],
        [top + 2.48, top + 2.57],
        0.03,
    );
    // The operator's bay is visible from the ramp as a pair of flared
    // brackets framing the field radio. Keep the deck below the cut open.
    for range in [[-2.52, -2.13], [2.13, 2.52]] {
        gallery.cut(
            TRIM,
            range,
            s,
            &[
                [3.44, top],
                [3.93, top],
                [3.93, top + 3.19],
                [2.17, top + 3.04],
                [2.17, top + 2.61],
            ],
        );
    }
    gallery.bevel(
        TRIM,
        [-2.5, 2.5],
        s,
        [1.73, 2.16],
        [top + 2.57, top + 2.87],
        0.12,
    );
    // Vary the length of the blind side, leaving a gap between screens.
    gallery.bevel(
        PANEL,
        [-7.8, -4.4 + draw(shape[3])],
        s,
        [-1.95, -1.05],
        [top, top + 2.25],
        0.4,
    );
    gallery.bevel(SLOT, [1.7, 4.], s, [-1.95, -1.05], [top, top + 1.1], 0.24);
    gallery.place(kit, "wall_gallery", [x, y, 0.], 0.);
    // Coffer the vault's flat soffit (`architecture::vault`, at `vault`)
    // with prism ribs on both spans, clear of the open cut over the
    // controls, so the gallery reads as a ribbed hall lit from that cut.
    let slot = 1.25 + 0.85 * draw(shape[0]);
    let mut ribs = Section::default();
    for u in [-9.6, -7.2, -4.8, slot + 1.6, slot + 4.] {
        if u < -slot - 0.4 || u > slot + 0.4 && u < 8. {
            coffer(&mut ribs, s, u, [-4.3, 4.4], vault);
        }
    }
    ribs.place(kit, "wall_coffers", [x, y, 0.], 0.);

    // Low service room beneath the gallery. The road opening forks
    // around a partition. Leave the packed basement sightline free.
    let mut room = Section::default();
    for range in [[-9.5, -1.55], [1.55, 9.5]] {
        room.bevel(MASS, range, s, [-5.15, -4.55], [-0.45, top - 0.3], 0.2);
    }
    super::architecture::river_window(&mut room, s, top);
    room.bevel(
        MASS,
        [-9.5, -8.6],
        s,
        [-4.55, 4.85],
        [-0.45, top - 0.4],
        0.3,
    );
    room.bevel(PANEL, [-2.9, -1.6], s, [-2.2, -1.1], [0., top - 0.95], 0.26);
    // The lower aisle turns diagonally toward the pickup at the centre.
    // End the divider on the west side of that turn.
    room.bevel(SLOT, [-2.9, 0.2], s, [1.45, 2.05], [0., 1.14], 0.18);
    // Short, cantilevered service eyebrow. The low road-side walk
    // passes below it before turning into the lower entrance.
    room.cut(
        PANEL,
        [-2.3, 2.3],
        s,
        &[
            [-6.25, 2.57],
            [-5.03, 2.28],
            [-4.6, 2.28],
            [-4.6, 3.15],
            [-6.25, 3.15],
        ],
    );
    room.bevel(TRIM, [-2.42, 2.42], s, [-6.44, -6.11], [2.59, 2.98], 0.11);
    room.bevel(LIGHT, [-0.95, 0.95], s, [-6.49, -6.35], [2.68, 2.8], 0.04);
    room.place(kit, "wall_service", [x, y, 0.], 0.);
}

/// The returning bridge passes through a roof slot between two spans.
/// Downstairs the player can use either side of the divided porch to
/// reach the recessed relic, with a second route around the inner wall.
pub(super) fn relic_temple(kit: &mut Kit, [x, y, top]: [f32; 3], shape: [u8; 8]) {
    let s = y.signum();
    let mut nave = Section::default();
    let eaves = top + 4.4 + 1.6 * draw(shape[7]);
    let gap = 1.3 + 0.65 * draw(shape[5]);
    for range in [[-5., 2. - gap], [2. + gap, 10.]] {
        nave.cut(
            MASS,
            range,
            s,
            &[
                [-5.4, eaves],
                [4.35, eaves],
                [5.65, eaves + 1.25],
                [5.65, eaves + 2.],
                [-5.4, eaves + 2.],
            ],
        );
        for edge in [-1., 1.] {
            nave.bevel(
                PANEL,
                range,
                s * edge,
                [4.25, 4.95],
                [top - 0.12, top + 1.],
                0.22,
            );
        }
    }
    for a in [-3.6, 4.3, 9.] {
        for edge in [-1., 1.] {
            nave.cut(
                PANEL,
                [a, a + 0.85],
                s * edge,
                &[
                    [4.1, top],
                    [5., top],
                    [5., eaves + 0.8],
                    [3.9, eaves + 0.12],
                ],
            );
        }
    }
    nave.bevel(MASS, [-0.7, 5.4], s, [-2.05, -1.15], [top, top + 2.5], 0.5);
    nave.bevel(SLOT, [7.6, 9.2], s, [-3.95, -1.25], [top, top + 1.25], 0.35);
    // Fold the view at the rear into a tall open frame. The suspended
    // pointer is deliberately above the through sightline. The matching
    // inset at the side of the nave faces the turn onto the return bridge.
    for edge in [-s, s] {
        nave.cut(
            PANEL,
            [9.44, 10.77],
            edge,
            &[
                [2.35, top],
                [4.67, top],
                [4.67, eaves + 1.1],
                [1.23, eaves + 1.1],
                [1.23, top + 2.62],
            ],
        );
        nave.cut(
            TRIM,
            [9.15, 9.56],
            edge,
            &[
                [2.54, top + 0.12],
                [3.24, top + 0.12],
                [1.9, eaves + 0.74],
                [1.34, eaves + 0.74],
            ],
        );
    }
    // Clip the tip so the upright sweep has a horizontal lower bound.
    // At tall eaves the two sloping planes alone extend into the aisle
    // when expanded by a walker's radius.
    nave.cut(
        SLOT,
        [8.52, 10.58],
        s,
        &[
            [-1.35, eaves + 0.35],
            [-0.12, top + 2.88],
            [0.12, top + 2.88],
            [1.35, eaves + 0.35],
        ],
    );
    nave.cut(
        LIGHT,
        [8.44, 8.64],
        s,
        &[
            [-0.19, top + 3.85],
            [0., top + 3.33],
            [0.19, top + 3.85],
            [0., top + 4.15],
        ],
    );
    nave.cut(
        PANEL,
        [-3.4, -0.78],
        s,
        &[
            [2.1, top],
            [3.7, top],
            [3.7, top + 1.65],
            [2.7, top + 1.65],
            [2.1, top + 0.85],
        ],
    );
    nave.cut(
        TRIM,
        [-3.57, -0.64],
        s,
        &[
            [2.01, top + 0.82],
            [2.17, top + 0.8],
            [2.86, top + 1.68],
            [2.6, top + 1.68],
        ],
    );
    // A slim broken cornice follows both pieces of the roof. Never span
    // the return turn with a solid or a strip of false light.
    for range in [[-5., 2. - gap], [2. + gap, 10.]] {
        for edge in [-s, s] {
            nave.cut(
                TRIM,
                range,
                edge,
                &[
                    [3.17, eaves - 0.4],
                    [4.38, eaves - 0.4],
                    [5.06, eaves + 0.27],
                    [2.7, eaves + 0.27],
                ],
            );
        }
    }
    temple::lantern(&mut nave, s, top, eaves, gap);
    nave.place(kit, "temple_nave", [x, y, 0.], 0.);
    // Coffer both roof spans with prism ribs, never over the roof slot
    // or the suspended pointer, and frame the nave's west mouth as a
    // portal: a trim lintel under the roof and trim jambs against both
    // parapets. Light still comes only through the slot.
    let mut ribs = Section::default();
    for u in [-3.9, -1.5, 6.3] {
        if u + 0.2 < 2. - gap - 0.3 || u - 0.2 > 2. + gap + 0.3 {
            coffer(&mut ribs, s, u, [-3.8, 3.8], eaves);
        }
    }
    ribs.bevel(TRIM, [-5.1, -4.75], s, [-4.25, 4.25], [eaves - 0.42, eaves + 0.02], 0.12);
    for edge in [-s, s] {
        ribs.cut(TRIM, [-5.1, -4.8], edge, &[[4.0, top], [4.25, top], [4.25, eaves - 0.4], [4.0, eaves - 0.4]]);
    }
    ribs.place(kit, "temple_coffers", [x, y, 0.], 0.);

    let mut crypt = Section::default();
    for range in [[-9.5, -3.55], [-1.85, -1.1], [1.1, 9.5]] {
        crypt.bevel(MASS, range, s, [-5.35, -4.45], [-0.5, top - 0.38], 0.38);
    }
    crypt.bevel(
        PANEL,
        [-3.55, 1.1],
        s,
        [-5.45, -4.25],
        [3.25, top - 0.38],
        0.48,
    );
    temple::reliquary(&mut crypt, s, top);
    crypt.bevel(PANEL, [8.9, 9.5], s, [-4.45, 5.35], [-0.5, top - 0.38], 0.3);
    // The diagonal from the packed lower aisle to the relic passes
    // beside this cheek. The back walk approaches on its opposite side.
    crypt.bevel(
        PANEL,
        [-0.8, 1.45],
        s,
        [1.85, 2.45],
        [0., 4.2 + draw(shape[3])],
        0.32,
    );
    // Both openings share a tilted canopy and shadow band. The central
    // door has a narrow metal lip on the outer edge.
    crypt.cut(
        PANEL,
        [-4.2, 1.84],
        s,
        &[
            [-6.83, 3.74],
            [-5.18, 3.19],
            [-4.76, 3.19],
            [-4.76, 5.4],
            [-6.83, 4.22],
        ],
    );
    crypt.bevel(TRIM, [-4.32, 1.96], s, [-6.98, -6.68], [3.78, 4.16], 0.12);
    crypt.bevel(SLOT, [-0.8, 0.8], s, [-7.04, -6.86], [3.84, 3.98], 0.05);
    for range in [[-4.34, -3.6], [1.18, 1.92], [7.36, 8.1]] {
        crypt.cut(
            PANEL,
            range,
            s,
            &[
                [-6.38, -0.5],
                [-5.04, -0.5],
                [-5.04, top - 0.32],
                [-5.8, top - 0.32],
            ],
        );
    }
    crypt.place(kit, "temple_crypt", [x, y, 0.], 0.);
}
