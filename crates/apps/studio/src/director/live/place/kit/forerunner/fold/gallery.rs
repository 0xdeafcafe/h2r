//! Two leaves of a buried vault. The ribs turn down into the road cut,
//! leaving the dark bed visible between them and through the roof break.
//! Studio article briefs (no approved cards)
//! 8f2a8ae236371ffe1c9bc280d1da3cfc0672576fb9d47dbc472bab55350c4a08
//! ae2a51dd8260f6805038f78dd6314fe6c84d65f9cc5ef7ee206b099da6cd6df5
//! 723de5383bf16760cbc73f9bbee1a3da9fddffa8fc14a8e5fc9a11973fe9df8f

use super::super::{BED, EDGE, Kit, LIGHT, Layout, MASS, PANEL, SLOT, Section, TECH};

impl Layout {
    pub(super) fn fork_gallery(&self, kit: &mut Kit, shape: [u8; 8]) {
        let [_, _, timing, _, relief, cut, _, vault] = shape.map(|n| f32::from(n) / 255.);
        let s = self.side();
        let runs = match shape[7] {
            0..=84 => return,
            85..=169 => {
                let t = (shape[7] - 85) as f32 / 84.;
                [
                    [27. - 2.5 * t, 29. + 2. * cut],
                    [39. - 2.5 * t, 45. + 2. * t],
                ]
            }
            _ => [[20., 32.5 + timing], [35.5 - cut, 48.]],
        };
        let deep = shape[7] >= 170;
        let h = 8.6 - 2.5 * vault + 0.8 * relief;
        let stone = format!("{}.stone:", kit.prefix);

        for start in (20..48).step_by(4) {
            let u = start as f32;
            let [a, wash] = self.fork_roads(u);
            let [b, next_wash] = self.fork_roads(u + 4.);
            let slope = [(b[1] - a[1]) / 4., (b[2] - a[2]) / 4.];
            // A three-unit vehicle sweep can see the adjacent chords.
            // Widen only the side they turn into. Leave room for the
            // curve between knots and the overhang of the inclined knee.
            let before = (a[1] - self.fork_roads(u - 4.)[0][1]) / 4.;
            let after = (self.fork_roads(u + 8.)[0][1] - b[1]) / 4.;
            let clearance = |dir: f32| {
                let turn = (dir * (slope[0] - before)).max(dir * (after - slope[0]));
                3. * (slope[0].hypot(1.) + turn.max(0.)) + 0.85
            };
            let outer = clearance(-s);
            let inner = clearance(s);
            let span = ((wash[1] - a[1]) * s).min((next_wash[1] - b[1]) * s);
            // The sweep at the start of the bend can reach back into
            // the wash even when the two roads are far apart at its end.
            let enclosed = deep && start >= 32 && span > inner + 10.;
            let lip = if deep { inner + 2.4 } else { 1.8 + 2.5 * cut };
            let root = |offset: f32| {
                let y = (a[1] + b[1]) * 0.5 + s * offset;
                (self.ground_height(u + 2., y) - (a[2] + b[2]) * 0.5).min(0.) - 3.
            };
            let mut section = Section::default();
            let base = root(-outer - 2.);
            let wall = outer + 1.6;
            let back = wall + 8. + 9. * relief;
            // The landscape precedes the cut. Excavate loose fragments
            // that would break through the lining, leaving the bedrock
            // and stones beyond the wall or on the wash side intact.
            kit.items.retain_mut(|item| {
                if !item.id.starts_with(&stone) {
                    return true;
                }
                item.hulls.retain(|hull| {
                    !hull.faces.iter().flat_map(|f| &f.ring).any(|&[x, y, _]| {
                        let dx = x - a[0];
                        let offset = s * (a[1] + dx * slope[0] - y);
                        (0.0..=4.0).contains(&dx) && (0.0..=wall).contains(&offset)
                    })
                });
                !item.hulls.is_empty()
            });
            let end = matches!(start, 20 | 44);
            section.cut(
                SLOT,
                match start {
                    20 => [0.18, 4.],
                    44 => [0., 3.82],
                    _ => [0., 4.],
                },
                -s,
                &[
                    [wall, base],
                    [back, base],
                    [back, h + 5.],
                    [wall + 3., h + 5.],
                    [wall, h + 1.],
                ],
            );
            if end {
                portal(&mut section, -s, start == 20, wall, h, base);
            }
            plinth(&mut section, -s, outer, base);
            if enclosed {
                // Hold the bank behind a continuous battered foot. The
                // daylight cut passes between the stands, above the toe.
                let sill = root(inner + 1.);
                section.cut(
                    TECH,
                    [
                        if start == 32 { 0.1 } else { 0. },
                        if start == 44 { 3.9 } else { 4. },
                    ],
                    s,
                    &[
                        [inner + 1.6, sill],
                        [inner + 3.4, sill],
                        [inner + 3.4, h + 1.2],
                        [inner + 1.6, h - 1.9],
                    ],
                );
                plinth(&mut section, s, inner, sill);
            }

            // Even the open intervals between cantilevers have their
            // own standing teeth. Keep the two short skylight returns
            // clear of cross ribs. Both spring from the same backing.
            let mut stand = [1.32, 2.68];
            for [from, to] in runs {
                if to <= u || from >= u + 4. {
                    continue;
                }
                let inset = |d: f32| [(from + d - u).max(0.), (to - d - u).min(4.)];
                let [lo, hi] = inset(0.12);
                // Separate the upper plates even on the straight. The
                // dark core continues through the trench between them.
                let [l, r] = inset(0.2);
                let skin = [l.max(0.14), r.min(3.86)];
                shell(&mut section, s, inset(0.06), skin, wall, lip, h);
                if start == 32 || hi - lo < 0.9 {
                    continue;
                }
                // Broad locks at the mouths, narrower ones on the climb.
                let gauge: f32 = if matches!(start, 20 | 28 | 36 | 44) {
                    1.6
                } else {
                    1.
                };
                let width = gauge.min(hi - lo - 0.08);
                let x = if start < 32 {
                    lo + 0.04
                } else {
                    hi - width - 0.04
                };
                stand = [x, x + width];
                // The crosspiece drops below both longitudinal folds.
                // Its ends bite into the diagonal haunches of the stands.
                section.cut(
                    PANEL,
                    [x + 0.09, x + width - 0.09],
                    s,
                    &[
                        [-outer - 0.5, h - 0.12],
                        [-outer + 0.8, h - 0.88],
                        [lip - 1.65, h - 0.88],
                        [lip - 0.35, h - 0.12],
                        [lip - 0.35, h + 0.3],
                        [-outer - 0.5, h + 0.3],
                    ],
                );
            }
            buttress(&mut section, -s, stand, outer, h);
            if enclosed {
                buttress(&mut section, s, stand, inner, h);
            }
            // One narrow seam returns along the back of the first deep
            // recess beyond the sky shaft, behind the overhanging knee.
            if start == 36 {
                section.cut(
                    LIGHT,
                    [0.34, stand[0] - 0.16],
                    -s,
                    &[
                        [wall - 0.09, 2.45],
                        [wall + 0.08, 2.45],
                        [wall + 0.08, 2.61],
                        [wall - 0.09, 2.61],
                    ],
                );
            }
            section.on_grade(kit, &format!("fold.{start}"), [u, a[1], a[2] - BED], slope);
        }
    }
}

// Two fins rise past the buried bed at the cut ends. Their feet spread
// apart, exposing the recessed dark wedge from either direction of travel.
fn portal(section: &mut Section, side: f32, entry: bool, wall: f32, h: f32, base: f32) {
    let depth = |a, b| if entry { [a, b] } else { [4. - b, 4. - a] };
    section.cut(
        PANEL,
        depth(0.04, 1.72),
        side,
        &[
            [wall - 0.42, base],
            [wall + 1.6, base],
            [wall + 4.12, h + 5.94],
            [wall + 3.48, h + 7.05],
            [wall + 2.45, h + 6.46],
            [wall - 0.42, 2.6],
        ],
    );
    section.cut(
        MASS,
        depth(0.08, 2.82),
        side,
        &[
            [wall + 3.72, 0.2],
            [wall + 7.2, base],
            [wall + 7.2, h + 1.28],
            [wall + 5.24, h + 4.67],
            [wall + 4.6, h + 4.67],
        ],
    );
}

fn plinth(section: &mut Section, side: f32, foot: f32, base: f32) {
    section.cut(
        MASS,
        [0., 4.],
        side,
        &[
            [foot, base],
            [foot + 2.1, base],
            [foot + 2.1, 2.12],
            [foot + 0.8, 2.12],
            [foot, 0.74],
        ],
    );
}

fn buttress(section: &mut Section, side: f32, [a, b]: [f32; 2], foot: f32, h: f32) {
    // Pinch the shaft above the foot, then rake the head back over the
    // road. Stagger the end faces to expose a shadow step at the elbow.
    section.cut(
        PANEL,
        [a, b],
        side,
        &[
            [foot + 0.12, 0.64],
            [foot + 2.2, 0.64],
            [foot + 2.2, h + 0.44],
            [foot + 0.88, h - 1.85],
            [foot + 0.12, 1.96],
        ],
    );
    section.cut(
        MASS,
        [a - 0.035, b + 0.035],
        side,
        &[
            [foot - 1.95, h - 0.48],
            [foot + 0.95, h - 2.16],
            [foot + 1.86, h - 2.16],
            [foot + 1.86, h + 0.62],
            [foot - 1.42, h + 0.62],
            [foot - 1.95, h + 0.31],
        ],
    );
}

fn shell(
    section: &mut Section,
    s: f32,
    core: [f32; 2],
    skin: [f32; 2],
    wall: f32,
    lip: f32,
    h: f32,
) {
    // The soffit is the back of an actual hollow coffer. Two longitudinal
    // folds and the transverse locks project below it on all four sides.
    section.cut(
        SLOT,
        core,
        s,
        &[
            [-wall - 2., h],
            [lip - 0.85, h],
            [lip, h + 1.46],
            [-wall - 2., h + 2.52],
        ],
    );
    section.cut(
        PANEL,
        skin,
        s,
        &[
            [-wall - 2.8, h + 1.62],
            [lip - 0.7, h + 1.18],
            [lip + 0.54, h + 1.9],
            [lip + 0.54, h + 2.54],
            [-wall + 1., h + 5.25],
            [-wall - 2.8, h + 5.25],
        ],
    );
    for (side, edge) in [(-s, wall), (s, lip)] {
        section.cut(
            EDGE,
            skin,
            side,
            &[
                [edge - 3.32, h - 0.24],
                [edge - 2.7, h - 0.6],
                [edge - 1.2, h - 0.6],
                [edge - 0.6, h + 0.44],
                [edge - 3.32, h + 0.44],
            ],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Design, MAX_INDEX, Side};

    #[test]
    fn coffer_opens_between_cross_ribs_and_the_cut_removes_only_intruding_stone() {
        for side in [Side::North, Side::South] {
            let shape = [255, 0, 255, 255, 0, 255, 128, 255];
            let layout = Layout::destination(
                MAX_INDEX,
                Design {
                    side,
                    shape: Some(shape),
                    ..Design::default()
                },
            );
            let mut kit = Kit {
                prefix: "test".into(),
                origin: [layout.x, 0., BED],
                items: vec![],
            };
            let [_, y, z] = layout.fork_roads(40.)[0];
            let mut stone = Section::default();
            for offset in [4.5, 9.] {
                stone.bevel(
                    MASS,
                    [0.2, 0.8],
                    -layout.side(),
                    [offset, offset + 1.],
                    [-1., 2.],
                    0.3,
                );
            }
            stone.place(&mut kit, "stone", [40., y, z - BED], 0.);
            layout.fork_gallery(&mut kit, shape);
            assert_eq!(kit.items[0].id, "test.stone:0");
            assert_eq!(kit.items[0].hulls.len(), 1);
            let pieces = &kit.items[1..];
            assert_eq!(pieces.len(), 7);
            let solid = |u: f32, offset: f32, rise: f32| {
                let x = layout.x + u;
                let v = y - layout.side() * offset;
                pieces.iter().flat_map(|i| &i.hulls).any(|h| {
                    h.planes
                        .iter()
                        .all(|&[a, b, c, d]| a * x + b * v + c * (z + rise) <= d)
                })
            };
            // Just below the dark soffit, with a longitudinal fold
            // beside the opening and a transverse rib beyond it.
            assert!(!solid(41., 0., 5.7));
            assert!(solid(41., 0., 6.3));
            assert!(solid(41., 3.45, 5.7));
            assert!(solid(43.5, 0., 5.7));
        }
    }
}
