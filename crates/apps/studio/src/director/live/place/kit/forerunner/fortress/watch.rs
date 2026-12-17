//! Studio model brief 7046b6de02e5 and material brief f71a6b8f5188.
//! Forerunner architecture, lighting, materials and glyphs (articles only).
//! The guard watches the road across the bend and the far post watches
//! the crossing along it. Each pane closes a real hole in the masonry.
use super::{LIGHT, MASS, PANEL, SLOT, Section, TRIM, blade};

pub(super) const GLASS: &str = "starter/forerunner_glass";

/// Recess the observation glass into the guardroom bulkhead. Leave a
/// standing view between the two low ledges, including at the short eye
/// height used for the native sightline checks.
pub(super) fn drive_window(wall: &mut Section, s: f32, h: f32) {
    for x in [[0., 1.03], [5.66, 8.]] {
        wall.bevel(PANEL, x, s, [7., 8.35], [-0.5, h], 0.64);
    }
    wall.cut(
        MASS,
        [1.03, 5.66],
        s,
        &[
            [7., -0.5],
            [8.35, -0.5],
            [8.35, 0.24],
            [8.04, 0.38],
            [7.28, 0.38],
            [7., 0.24],
        ],
    );
    wall.cut(
        PANEL,
        [1.03, 5.66],
        s,
        &[
            [7., 3.52],
            [7.31, 3.07],
            [8.04, 3.07],
            [8.35, 3.52],
            [8.35, h],
            [7., h],
        ],
    );
    wall.cut(
        GLASS,
        [0.99, 5.7],
        s,
        &[[7.56, 0.33], [7.64, 0.33], [7.64, 3.13], [7.56, 3.13]],
    );
    // Double returns taper towards the glass, then flare at boot height
    // into the cover either side of the centre sightline.
    for (jamb, bench) in [([0.87, 1.27], [0.72, 1.98]), ([5.42, 5.82], [4.67, 5.95])] {
        wall.cut(
            TRIM,
            jamb,
            s,
            &[
                [6.82, 0.1],
                [8.72, 0.1],
                [8.72, 0.92],
                [8.39, 3.61],
                [6.98, 3.61],
                [6.82, 2.46],
            ],
        );
        wall.cut(
            PANEL,
            bench,
            s,
            &[
                [8.22, -0.24],
                [9.78, -0.24],
                [9.78, 0.41],
                [9.42, 0.82],
                [8.22, 0.82],
            ],
        );
    }
    wall.bevel(SLOT, [1.18, 5.5], s, [7.36, 7.89], [0.3, 0.43], 0.05);
    wall.bevel(SLOT, [1.18, 5.5], s, [7.36, 7.89], [2.99, 3.19], 0.08);
    wall.cut(
        TRIM,
        [1.24, 5.46],
        s,
        &[
            [7.79, 0.26],
            [8.69, 0.26],
            [8.69, 0.35],
            [8.04, 0.43],
            [7.79, 0.43],
        ],
    );
}

/// The returning driver sees this window under a deep hood on the flank
/// of the arch. The observer sees the seal and the open bridge through
/// it. Keep the sill below the eye and the raised ribs against the jambs.
pub(super) fn crossing_window(wall: &mut Section, s: f32, h: f32) {
    let end = [6.8, 8.];
    for jamb in [[7., 8.68], [13.62, 15.2]] {
        wall.bevel(MASS, end, s, jamb, [-0.5, h], 0.6);
    }
    wall.bevel(MASS, end, s, [8.6, 13.7], [-0.5, 0.38], 0.12);
    wall.bevel(MASS, end, s, [8.6, 13.7], [3.68, h], 0.6);
    wall.cut(
        GLASS,
        [7.34, 7.42],
        s,
        &[[8.62, 0.31], [13.68, 0.31], [13.68, 3.75], [8.62, 3.75]],
    );
    for (jamb, strip) in [
        ([8.22, 8.91], [8.69, 8.93]),
        ([13.39, 14.08], [13.37, 13.61]),
    ] {
        blade(
            wall,
            PANEL,
            [6.21, 8.47],
            [0.14, -0.08],
            s,
            &[
                [jamb[0], -0.29],
                [jamb[1], -0.29],
                [jamb[1], 4.65],
                [jamb[0], 4.65],
            ],
        );
        wall.bevel(SLOT, [7.06, 7.72], s, strip, [0.25, 3.93], 0.08);
    }
    for cheek in [
        [[8.74, 2.42], [9.66, 3.47], [9.66, 3.97], [8.74, 3.97]],
        [[12.64, 3.47], [13.56, 2.42], [13.56, 3.97], [12.64, 3.97]],
    ] {
        wall.cut(TRIM, [6.56, 8.24], s, &cheek);
    }
    wall.bevel(TRIM, [6.56, 8.24], s, [9.66, 12.64], [3.47, 3.97], 0.08);
    wall.bevel(TRIM, [6.23, 8.06], s, [8.74, 13.56], [0.28, 0.46], 0.09);
    wall.cut(
        PANEL,
        [7.84, 9.16],
        s,
        &[
            [8.21, 4.81],
            [9.62, 4.1],
            [12.68, 4.1],
            [14.09, 4.81],
            [14.09, 5.13],
            [8.21, 5.13],
        ],
    );
}

/// The guard desk carries the bridge status instrument. Two clamps
/// support a recessed, faceted dial above the sloped lip. The single
/// small indicator sits in the dial, leaving the bezel and joints dark.
pub(super) fn instrument(desk: &mut Section, s: f32) {
    desk.cut(
        SLOT,
        [2.04, 4.48],
        s,
        &[
            [13.77, 1.33],
            [14.43, 1.33],
            [14.43, 2.98],
            [14.05, 2.98],
            [13.77, 1.88],
        ],
    );
    for (x, rake) in [([1.66, 2.28], [0.13, 0.09]), ([4.24, 4.86], [-0.09, -0.13])] {
        blade(
            desk,
            TRIM,
            x,
            rake,
            s,
            &[
                [13.29, 1.07],
                [14.36, 1.07],
                [14.36, 3.06],
                [13.9, 3.06],
                [13.29, 1.58],
            ],
        );
    }
    desk.cut(
        PANEL,
        [2.51, 4.01],
        s,
        &[
            [13.58, 1.42],
            [14.08, 1.42],
            [14.08, 2.76],
            [13.79, 2.76],
            [13.58, 1.83],
        ],
    );
    desk.bevel(SLOT, [2.64, 3.88], s, [13.51, 13.83], [1.63, 2.49], 0.17);
    desk.bevel(TRIM, [3.02, 3.5], s, [13.42, 13.56], [1.7, 2.35], 0.11);
    // Studio brief 9348a871adef, holograms (article only). The emitting
    // face belongs to the lens. The light above it has no collision.
    desk.bevel(SLOT, [3.08, 3.44], s, [13.02, 13.78], [1.06, 1.34], 0.08);
    desk.cut(
        LIGHT,
        [3.17, 3.35],
        s,
        &[[13.06, 1.33], [13.24, 1.33], [13.24, 1.38], [13.06, 1.38]],
    );
    let lens = desk
        .0
        .last_mut()
        .unwrap()
        .faces
        .iter_mut()
        .find(|f| f.ring.iter().all(|p| p[2] == 1.38))
        .unwrap();
    lens.material = "incursion/bridge_projection".into();
}

#[test]
fn only_the_lens_faces_up_into_the_bridge_projection() {
    for s in [-1., 1.] {
        let mut desk = Section::default();
        instrument(&mut desk, s);
        let mut lenses = desk
            .0
            .iter()
            .flat_map(|h| &h.faces)
            .filter(|f| f.material == "incursion/bridge_projection");
        let lens = lenses.next().unwrap();
        assert_eq!(lens.ring.len(), 4);
        assert!(lens.ring.iter().all(|p| p[2] == 1.38 && s * p[1] < 13.42));
        assert!(lenses.next().is_none());
    }
}
