//! Build out from the cut in the cliff. The angled feet stand just
//! outside the galleries. Above them the skyline tells the driver which
//! yard lies ahead, even when the two approaches are reversed.

use super::{EDGE, Kind, Kit, LIGHT, Layout, MASS, PANEL, SLOT, Section};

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
                    [45.5, -8.],
                    [45.5, 9.44],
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
                    Kind::Landing => face.wing(s, station),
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
            foot.batter();
            face.0.extend(foot.0);
            let name = if s < 0. { "cliff.south" } else { "cliff.north" };
            face.place(kit, name, [u, 0., 0.], 0.);
        }
    }
}

impl Section {
    // Each side of the notch is two stones. They overlap at the waist
    // but stop short of the centre, even at the back of the cliff face.
    fn fins(&mut self, s: f32, h: f32) {
        self.cut(
            MASS,
            [-9., 4.5],
            s,
            &[
                [11., 13.6],
                [15., 6.68],
                [20., 6.68],
                [20., h - 25.],
                [15.5, h - 17.2],
                [11., h - 17.2],
            ],
        );
        self.cut(
            PANEL,
            [-8.1, 5.],
            s,
            &[
                [10.9, h - 19.5],
                [14.2, h - 19.5],
                [20.6, h - 8.4],
                [20.6, h - 4.96],
                [12., h],
                [10.9, h - 1.91],
            ],
        );
        self.cut(
            PANEL,
            [-7.5, 6.],
            s,
            &[
                [23., 7.],
                [35., 7.],
                [35., h - 16.35],
                [28., h - 16.35],
                [23., h - 25.],
            ],
        );
        self.cut(
            EDGE,
            [-6., 5.5],
            s,
            &[
                [27.45, h - 18.8],
                [33., h - 18.8],
                [29., h - 11.88],
                [24., h - 9.],
                [24., h - 12.83],
            ],
        );
        // A low, deep socket joins the feet. A single remnant of the
        // cold seam survives on its lip, far below the broken summit.
        let sill = (h - 24.).max(21.);
        self.cut(
            SLOT,
            [-4., 3.5],
            s,
            &[[18., 12.], [25., 12.], [25., sill], [18., sill]],
        );
        self.cut(
            LIGHT,
            [-4.2, -3.9],
            s,
            &[
                [20.3, sill - 0.65],
                [22.7, sill - 0.65],
                [22.7, sill - 0.35],
                [20.3, sill - 0.35],
            ],
        );
    }

    // The landing strip carries the same incision sideways. Both
    // stones grow from the same root. Only the upper one reaches the rim.
    fn wing(&mut self, s: f32, intact: bool) {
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
            &[[16., 18.], [45., 34.74], [45., 38.], [42., 38.], [16., 23.]],
        );
        let end = if intact { 42. } else { 32. };
        self.cut(
            SLOT,
            [-5., 5.],
            s,
            &[
                [16., 10.],
                [end, 10. + (end - 16.) * 0.577],
                [end, 15. + (end - 16.) * 0.577],
                [16., 15.],
            ],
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
                    assert_eq!(solid(s * 43., 35.), kind == Kind::Landing);
                    if kind == Kind::Landing {
                        assert!(solid(s * 31., 22.));
                        assert!(!solid(s * 31., 25.));
                        assert!(solid(s * 31., 28.));
                    }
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
                        assert!(solid(s * 21.5, h - 26.));
                        assert!(!solid(s * 21.5, h - 14.));
                        assert!(!solid(s * 21.5, h - 6.));
                    }
                }
            }
        }
    }
}
