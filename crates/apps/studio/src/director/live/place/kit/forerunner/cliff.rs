//! Build out from the cut in the cliff. The angled feet stand just
//! outside the galleries. Above them the skyline tells the driver which
//! yard lies ahead, even when the two approaches are reversed.

use super::{Kind, Kit, Layout, MASS, PANEL, SLOT, Section};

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
            // Two battered cheeks share a buried bed. The joint widens
            // uphill where the inside cheek has broken away.
            let mut foot = Section::default();
            foot.cut(
                SLOT,
                [-14.5, -7.],
                s,
                &[
                    [15.2, -4.],
                    [31., -4.],
                    [31., 7.],
                    [25., 17.4],
                    [15.2, 17.4],
                ],
            );
            let rise = if station { 15.8 } else { 10.4 };
            foot.cut(
                MASS,
                [-18., -14.],
                s,
                &[[15.2, -4.], [21., -4.], [18.4, rise], [15.2, rise - 1.85]],
            );
            foot.cut(
                PANEL,
                [-17.2, -14.],
                s,
                &[[22., -4.], [31., -4.], [31., 7.], [25., 17.4], [21.2, 15.2]],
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
            MASS,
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
        // The socket lies behind both broken faces. Leave rock visible
        // through the upper opening all the way down to the sill.
        let sill = (h - 24.).max(21.);
        self.cut(
            SLOT,
            [-1.25, 3.5],
            s,
            &[[18., 12.], [25., 12.], [25., sill], [18., sill]],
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
                super::super::assert_inert(kit.items.iter().flat_map(|i| &i.hulls));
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
                    // Across the leaning foot at chest height above the
                    // bank, both raised cheeks must stand proud of the bed.
                    let in_foot = |offset: f32, depth: f32| {
                        let x = layout.x + 192. + depth + 5. / 3_f32.sqrt();
                        let y = s * offset;
                        kit.items.iter().flat_map(|i| &i.hulls).any(|h| {
                            h.planes
                                .iter()
                                .all(|&[a, b, c, d]| a * x + b * y + c * (BED + 5.) <= d)
                        })
                    };
                    assert!(in_foot(17., -16.));
                    assert!(!in_foot(20.8, -16.));
                    assert!(in_foot(20.8, -14.25));
                    assert!(in_foot(24., -16.));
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
