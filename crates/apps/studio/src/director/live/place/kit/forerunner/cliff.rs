//! Build out from the cut in the cliff. The angled feet stand just
//! outside the galleries. Above them the skyline tells the driver which
//! yard lies ahead, even when the two approaches are reversed.

use super::{EDGE, INSET, Kind, Kit, Layout, MASS, PANEL, SLOT, Section};

const CHANNEL: &str = "starter/covenant_panel";

impl Layout {
    pub(super) fn cliff(&self, kit: &mut Kit, u: f32) {
        for s in [-1., 1.] {
            let station = s == self.side();
            let mut face = Section::default();
            // This backing course runs well into the stone. Its inboard
            // edge seats on the tall back wall of the gallery.
            face.cut(
                MASS,
                [-5.5, 7.],
                s,
                &[
                    [14., -8.],
                    [48., -8.],
                    [48., 8.],
                    [27., 20.12],
                    [18., 20.12],
                    [14., 13.2],
                ],
            );
            // Keep the canyon low. The first full-height cleft should
            // only appear on emerging into a destination.
            if self.index != 0 {
                match self.design.kind {
                    Kind::Freight => face.fins(s, if station { 50. } else { 41. }),
                    Kind::Shore if station => face.fins(s, 55.),
                    Kind::Shore => {}
                    Kind::Landing => face.wing(s),
                }
            }
            // One uninterrupted inclined plane from the gallery footing
            // to the shoulder. The recess echoes the cut at the launch.
            let mut foot = Section::default();
            foot.cut(
                PANEL,
                [-18., -7.],
                s,
                &[
                    [15.2, -4.],
                    [31., -4.],
                    [31., 7.],
                    [25., 17.4],
                    [15.2, 17.4],
                ],
            );
            foot.cut(
                SLOT,
                [-18.5, -17.9],
                s,
                &[[17., 1.], [23., 4.46], [23., 16.], [17., 16.]],
            );
            foot.cut(
                INSET,
                [-18.65, -18.4],
                s,
                &[[18., 3.], [19., 3.58], [19., 15.], [18., 15.]],
            );
            foot.batter();
            face.0.extend(foot.0);
            let name = if s < 0. { "cliff.south" } else { "cliff.north" };
            face.place(kit, name, [u, 0., 0.], 0.);
        }
    }
}

impl Section {
    // Stagger the two leaves in depth and stop the dark spine well
    // below the tips. The sky shows through the top of the incision.
    fn fins(&mut self, s: f32, h: f32) {
        self.cut(
            PANEL,
            [-9., 4.5],
            s,
            &[
                [11., 13.6],
                [15., 6.68],
                [20., 6.68],
                [20., h - 4.62],
                [12., h],
                [11., h - 1.73],
            ],
        );
        self.cut(
            MASS,
            [-7.5, 6.],
            s,
            &[
                [23., 7.],
                [35., 7.],
                [35., h - 21.],
                [28., h - 8.88],
                [23., h - 6.],
            ],
        );
        self.cut(
            SLOT,
            [-6.5, 3.5],
            s,
            &[[19.5, 10.], [24., 10.], [24., h - 9.6], [19.5, h - 7.]],
        );
        self.cut(
            CHANNEL,
            [-6.9, -6.4],
            s,
            &[
                [20.15, 12.],
                [22.85, 12.],
                [22.85, h - 10.],
                [20.15, h - 8.44],
            ],
        );
        self.cut(
            INSET,
            [-7.1, -6.8],
            s,
            &[[20.9, 13.], [22.1, 13.], [22.1, h - 11.], [20.9, h - 10.31]],
        );
        // Broad field with a single raised arris on the road side.
        self.cut(
            EDGE,
            [-9.7, -8.8],
            s,
            &[[12., 16.], [17.5, 12.82], [17.5, h - 13.], [12., h - 9.82]],
        );
    }

    // The strip has a low forked skyline. Two outward-swept beams run
    // above the bedrock, with open air under the tips and over the road.
    fn wing(&mut self, s: f32) {
        self.cut(
            PANEL,
            [-8.5, 4.],
            s,
            &[[11., 12.], [18., 7.96], [18., 25.], [11., 20.96]],
        );
        self.cut(
            MASS,
            [-7., 3.],
            s,
            &[[16., 13.], [51., 33.2], [51., 38.], [42., 38.], [16., 23.]],
        );
        self.cut(
            SLOT,
            [-7.6, -6.9],
            s,
            &[
                [19., 17.],
                [49., 34.32],
                [49., 36.5],
                [45., 36.5],
                [19., 21.49],
            ],
        );
        self.cut(
            INSET,
            [-7.8, -7.5],
            s,
            &[[20., 18.6], [47., 34.19], [47., 35.], [20., 19.41]],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{BED, Design, Side};

    #[test]
    fn skyline_identifies_the_destination_from_either_approach() {
        for side in [Side::North, Side::South] {
            for kind in [Kind::Freight, Kind::Shore, Kind::Landing] {
                let layout = Layout::destination(
                    3,
                    Design {
                        kind,
                        side,
                        ..Default::default()
                    },
                );
                let mut kit = Kit {
                    prefix: "test".into(),
                    origin: [layout.x, 0., BED],
                    items: vec![],
                };
                layout.cliff(&mut kit, 192.);
                assert_eq!(kit.items.len(), 2);
                assert!(kit.items.iter().all(|item| item.hulls.len() <= 10));
                // From the yard, project along the road through the full
                // depth of the monument. Every profile is extruded in x.
                let solid = |v: f32, height: f32| {
                    let y = layout.side() * v;
                    kit.items.iter().flat_map(|item| &item.hulls).any(|h| {
                        h.planes
                            .iter()
                            .all(|&[a, b, c, d]| a != 0. || b * y + c * (BED + height) <= d)
                    })
                };
                for s in [-1., 1.] {
                    assert!(!solid(s * 10., 1.6));
                    assert!(solid(s * 16., 7.));
                    assert_eq!(solid(s * 43., 33.), kind == Kind::Landing);
                    let split = kind == Kind::Freight || (kind == Kind::Shore && s > 0.);
                    assert_eq!(solid(s * 15., 37.), split);
                    if split {
                        let h = if kind == Kind::Shore {
                            55.
                        } else if s > 0. {
                            50.
                        } else {
                            41.
                        };
                        assert!(solid(s * 21.5, h - 14.));
                        assert!(!solid(s * 21.5, h - 6.));
                    }
                }
            }
        }
    }
}
