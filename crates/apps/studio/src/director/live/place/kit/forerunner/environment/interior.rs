//! Ick plan brief 80e7eae959ca, valley-landmarks, forerunner-terrain
//! and forerunner-buried-works (articles only). A section is local to the
//! landing in plan and the lower floor in height. The centre of each
//! aisle belongs to the packed native flight. The side walks are for
//! players and are verified against the final solids in place/check.
use super::{Kit, MASS, PANEL, SLOT, Section};

const LIGHT: &str = "starter/forerunner_light";

fn draw(byte: u8) -> f32 {
    f32::from(byte) / 255.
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
    gallery.bevel(LIGHT, [-1.6, 1.6], s, [2.4, 2.62], [top + 2.48, top + 2.57], 0.03);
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

    // Low service room beneath the gallery. The road opening forks
    // around a partition. Leave the packed basement sightline free.
    let mut room = Section::default();
    for range in [[-9.5, -1.55], [1.55, 9.5]] {
        room.bevel(MASS, range, s, [-5.15, -4.55], [-0.45, top - 0.3], 0.2);
    }
    room.bevel(PANEL, [-9.5, 9.5], s, [4.85, 5.5], [-0.45, top - 0.3], 0.25);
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
    nave.place(kit, "temple_nave", [x, y, 0.], 0.);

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
    crypt.bevel(MASS, [-9.5, 9.5], s, [5.35, 5.95], [-0.55, top - 0.38], 0.3);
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
    // Paired cut stone uprights around a dormant metal recess. The
    // physical pickup stands on the verified floor, never on a prop.
    for a in [3.35, 7.85] {
        crypt.bevel(MASS, [a, a + 0.65], s, [4.2, 5.4], [0., top - 0.42], 0.48);
    }
    crypt.cut(
        SLOT,
        [4., 7.85],
        s,
        &[[5.05, 0.32], [5.35, 0.32], [5.35, 4.8], [5.05, 4.1]],
    );
    crypt.bevel(PANEL, [3.35, 8.5], s, [3.8, 5.35], [4.15, 5.15], 0.45);
    // The light follows the recess, well above the pickup and walk checks.
    crypt.bevel(LIGHT, [4.45, 7.4], s, [4.12, 4.38], [4.06, 4.17], 0.04);
    crypt.place(kit, "temple_crypt", [x, y, 0.], 0.);
}
