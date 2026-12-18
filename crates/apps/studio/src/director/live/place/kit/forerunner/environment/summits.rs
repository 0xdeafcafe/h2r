//! Ridge walk. Briefs bfe84520e83a / 6bdfd9ea182e, article guidance only.
use super::super::blade;
use super::architecture::{LIGHT, TRIM};
use super::{Kit, PANEL, SLOT, Section};

pub(super) fn gates(kit: &mut Kit, s: f32, d: f32, rise: f32, relief: f32, span: f32) {
    let mut crown = Section::default();
    for (a, h, deck) in [(93., 9. + 9. * relief, 0.), (141., 14. + 6. * span, rise)] {
        for hand in [-1., 1.] {
            let v = d * hand;
            let side = s * hand;
            // The outer foot reaches v=70 on the falling edge of the
            // ravine. Bury both skins below its lowest grade there.
            blade(
                &mut crown,
                SLOT,
                [a + 0.45, a + 5.9],
                [0.12, -0.035],
                side,
                &[
                    [v + 3.35, -7.],
                    [v + 6.9, -7.],
                    [v + 5.45, h - 1.],
                    [v + 3.35, h - 1.],
                ],
            );
            // A splayed rib runs up past the roof, leaving the dark
            // bearing exposed to the side approach out of the cave.
            blade(
                &mut crown,
                TRIM,
                [a - 0.95, a + 3.],
                [0.186, 0.10],
                side,
                &[
                    [v + 4.55, -7.],
                    [v + 8., -7.],
                    [v + 8., 1.4],
                    [v + 6.85, h - 1.6],
                    [v + 5.13, h + 1.15],
                    [v + 4.55, h + 1.15],
                ],
            );
            // Follow the leading face of the bearing. Only the small
            // inset looking back along the walk emits light.
            blade(
                &mut crown,
                SLOT,
                [a + 0.32, a + 0.59],
                [0.12; 2],
                side,
                &[
                    [v + 3.62, deck + 0.54],
                    [v + 3.91, deck + 0.78],
                    [v + 3.91, deck + 3.45],
                    [v + 3.62, deck + 3.21],
                ],
            );
            crown.0.last_mut().unwrap().faces[0].material = LIGHT.into();
        }
        // Keep the original soffit height across the full path. The
        // return under the east deck passes just beyond the rear face.
        crown.cut(
            SLOT,
            [a + 0.65, a + 5.6],
            s,
            &[
                [d - 4.8, h - 3.],
                [d + 4.8, h - 3.],
                [d + 5.5, h - 1.4],
                [d - 5.5, h - 1.4],
            ],
        );
        crown.bevel(
            PANEL,
            [a - 0.1, a + 6.3],
            s,
            [d - 5.1, d + 5.1],
            [h - 1.9, h],
            1.25,
        );
    }
    crown.place(kit, "summits", [0.; 3], 0.);
}

#[test]
fn mirrored_ridge_gates_bury_their_feet_and_light_both_approaches() {
    use crate::director::live::place::{
        Approach, Design, Environment, Exit, Kind, Layout, Scale, Side,
    };
    use pathfind::incursion::{EYE_HEIGHT, blocks_walk, intersects};

    for side in [Side::South, Side::North] {
        for shape in [[0; 8], [255; 8], [198, 134, 44, 231, 161, 72, 30, 116]] {
            let layout = Layout::destination(
                1,
                Design {
                    approach: Approach::Switchback,
                    environment: Some(Environment::Ridge),
                    exit: Exit::Pass,
                    kind: Kind::Landing,
                    scale: Scale::Wide,
                    side,
                    shape: Some(shape),
                    ..Default::default()
                },
            );
            // Includes convexity and the native walk and stores routes.
            let place = layout.solve().unwrap();
            let mut gates = place
                .instances
                .iter()
                .filter(|i| i.id.contains(".summits:"));
            let hulls = &gates.next().unwrap().hulls;
            assert!(gates.next().is_none());
            assert_eq!(hulls.len(), 16);
            let s = layout.side();
            let mut feet = 0;
            for h in hulls {
                for &[x, y, z] in h.faces[..2].iter().flat_map(|f| &f.ring) {
                    if z < 6. {
                        assert!(z < layout.ground_height(x - layout.x, y) - 0.3);
                        feet += 1;
                    }
                }
            }
            assert_eq!(feet, 32);
            for (a, deck, eye) in [(93., 6., 6.), (141., 11., 6. + 5. * 30. / 36.)] {
                let x = layout.x + a;
                let from = [x - 11., s * 62., eye + EYE_HEIGHT];
                for hand in [-1., 1.] {
                    let y = s * (62. + hand * 2.45);
                    assert!(hulls.iter().all(|h| !blocks_walk(
                        &h.planes,
                        [x - 1., y, deck],
                        [x + 7., y, deck]
                    )));
                    // Stop just inside the light, ahead of the bearing.
                    let lens = [
                        x + 0.37 + 0.12 * (deck + 2. - 6.),
                        s * (62. + hand * 3.76),
                        deck + 2.,
                    ];
                    let mut hits = place
                        .instances
                        .iter()
                        .flat_map(|i| &i.hulls)
                        .filter(|h| intersects(&h.planes, from, lens, 0., 0., 0.));
                    assert_eq!(hits.next().unwrap().faces[0].material, LIGHT);
                    assert!(hits.next().is_none(), "{from:?} -> {lens:?}");
                }
            }
        }
    }
}
