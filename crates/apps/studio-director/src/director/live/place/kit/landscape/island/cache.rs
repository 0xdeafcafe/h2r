//! Studio article briefs bfe84520e83a and 6bdfd9ea182e, Forerunner
//! architecture. Return the sloping cheeks of the rear parapet onto
//! the deck around the rifle. Keep the centre on the original floor.

use super::{CORE, EDGE, LIGHT, SHELL, cut, loft, site};

pub(super) fn fittings(at: [f32; 3], side: f32) -> Vec<site::Hull> {
    // The light sits back between two lips. Even the upper lip stays
    // below the existing parapet, with a clear view over the opening.
    let mut parts = vec![
        cut(
            at,
            side,
            CORE,
            [11.22, 11.46],
            [[5.12, 11.36], [7.77, 11.36], [7.54, 11.79], [5.35, 11.79]],
        ),
        cut(
            at,
            side,
            EDGE,
            [11.12, 11.29],
            [[5.54, 11.37], [7.46, 11.37], [7.31, 11.53], [5.69, 11.53]],
        ),
        cut(
            at,
            side,
            EDGE,
            [11.1, 11.31],
            [[5.87, 11.66], [7.13, 11.66], [7.29, 11.78], [5.71, 11.78]],
        ),
        cut(
            at,
            side,
            LIGHT,
            [11.18, 11.26],
            [[6.05, 11.56], [6.95, 11.56], [6.88, 11.62], [6.12, 11.62]],
        ),
    ];
    for hand in [-1., 1.] {
        let u = |offset| 6.5 + hand * offset;
        let mut cheek = [
            [u(0.69), 11.36],
            [u(1.48), 11.36],
            [u(1.17), 11.83],
            [u(0.97), 11.83],
        ];
        if hand < 0. {
            cheek.reverse();
        }
        parts.push(cut(at, side, SHELL, [11.04, 11.43], cheek));

        // Sink the returns into the deck. Their narrow ends point into
        // the pickup space, with a short light let into each shoulder.
        let strip = |outline: [[f32; 2]; 4], top, material| {
            let rings = [11.33, top].map(|z| {
                let mut ring = outline.map(|[d, v]| [u(d), side * (v + 0.19 * u(d)), z]);
                if hand * side < 0. {
                    ring.reverse();
                }
                ring
            });
            loft(at, rings, material)
        };
        parts.push(strip(
            [[0.77, 9.27], [1.13, 9.58], [1.48, 11.18], [0.97, 11.18]],
            11.414,
            CORE,
        ));
        parts.push(strip(
            [[0.87, 9.62], [0.98, 9.72], [1.08, 10.22], [0.95, 10.22]],
            11.423,
            LIGHT,
        ));
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_proto::hot::{ISLAND_U, ISLAND_V, lookout_path};
    use pathfind::incursion::{blocks_walk, intersects};

    #[test]
    fn cache_surround_keeps_the_rifle_on_the_original_deck() {
        for side in [-1., 1.] {
            let at = [480. + ISLAND_U, side * ISLAND_V, 0.];
            let parts = fittings(at, side);
            assert!(parts.len() <= site::MAX_HULLS);
            let aisle = lookout_path(480., side);
            let cache = aisle[12];
            // Replay the diagonal walk from the gallery entrance and
            // the low sightline to the settled weapon on both banks.
            let entrance = [617.75, side * 393.6, 11.4];
            let eye = [616.8, side * 393.5, 12.4];
            let rifle = [614.46, side * 395.28, 11.428];
            for h in &parts {
                assert!(h.faces.len() <= 64);
                assert!(!blocks_walk(&h.planes, entrance, cache));
                assert!(!blocks_walk(&h.planes, cache, entrance));
                assert!(!intersects(&h.planes, eye, rifle, 0., 0., 0.));
                // Reserve the entire centre, including the floor under
                // the pickup and the space it drops through on spawn.
                assert!(!intersects(&h.planes, cache, cache, -0.02, 0.2, 0.6));
                for p in h.faces.iter().flat_map(|f| &f.ring) {
                    assert!(p[2] <= 11.86);
                }
            }
        }
    }
}
