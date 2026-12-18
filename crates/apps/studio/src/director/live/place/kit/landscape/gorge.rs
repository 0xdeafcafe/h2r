//! Studio briefs bfe84520e83a and 6bdfd9ea182e, article guidance only.
//! Three exposed joints on the far wall break into smaller, water-worn
//! pieces. Leave the ford and the view through the river gallery open.

use super::shorefront::fragment;
use super::{Ground, Kit, Layout, Stream, ledge, shore_bed, site, templates};

const RIVER: f32 = -5.5;

pub(super) fn dress(layout: &Layout, kit: &mut Kit, ground: &Ground) -> Result<(), String> {
    let shape = layout.design.shape.ok_or("gorge needs a terrain shape")?;
    let relief = f32::from(shape[4]) / 255.;
    let cut = f32::from(shape[5]) / 255.;
    let mut rng = Stream::new(u32::from_le_bytes([shape[4], shape[5], shape[6], shape[7]]));
    let roles = templates::roles_for("incursion");
    let joint = roles.resolve("role:cliff.rock")?;
    let wet = roles.resolve("role:ground.rock")?;
    let side = layout.side();
    let point = |u: f32, v: f32| {
        let x = layout.x + u;
        let y = side * v;
        ground
            .sample(x, y)
            .map(|z| [x, y, z])
            .ok_or("missing river bank")
    };

    // Measure the last wet row on the published grid across each entire
    // footprint. A shallow toe can lap the final half-cell of water.
    let mut hulls = Vec::new();
    let mut place = |u: f32, span: f32, rise: f32| -> Result<(), String> {
        // Bound the offset of each buried ring in the two horizontal
        // axes, including the lean of the tall ledges.
        let make = if rise >= 3. {
            ledge
        } else if span > 2. {
            shore_bed
        } else {
            fragment
        };
        let (reach, inset) = if rise >= 3. {
            (1.14, 0.67 * span)
        } else if span > 2. {
            (1., 0.49 * span)
        } else {
            (1., span - 0.5)
        };
        let start = (2. * (u - span * reach)).floor() as i32;
        let end = (2. * (u + span * reach)).ceil() as i32;
        let mut edge = 53.;
        for i in start..=end {
            let mut v = 75.;
            while v > edge && point(i as f32 * 0.5, v)?[2] > RIVER {
                v -= 0.5;
            }
            edge = v;
        }
        if edge == 53. {
            return Ok(());
        }
        let mut v = edge + inset;
        // The tall backing bed meets the cliff even on a broad, flat
        // terrace. The smaller fragments follow the edge of the pool.
        let floor = if rise >= 3. { RIVER + 1.8 } else { RIVER };
        while v < 76. && point(u, v)?[2] < floor {
            v += 0.25;
        }
        let rock = if rise < 1. { &wet } else { &joint };
        hulls.push(make(&mut rng, ground, point(u, v)?, span, rise, rock)?);
        Ok(())
    };

    // Short, broken upstream lip. Its eastern tip ends before u=85.
    place(78.5 + cut, 3.7, 3.3 + relief)?;
    place(81.5, 2.6, 1.46)?;
    place(82.65, 1.16, 0.76)?;
    place(84., 0.62, 0.38)?;
    // A taller rib separates the two pools. Scatter down its left face
    // and let a smaller shelf trail off downstream towards the gallery.
    let rib = 116. + 2.5 * cut;
    place(rib, 5.2, 4.2 + 2.2 * relief)?;
    place(rib - 3.5, 3.65, 2.1)?;
    place(rib - 5.8, 1.78, 1.04)?;
    place(rib - 7., 0.91, 0.58)?;
    place(rib + 3.8, 4.1, 1.87)?;
    place(rib + 6.7, 1.94, 0.92)?;
    place(rib + 8.6, 0.88, 0.52)?;
    place(rib + 10., 0.52, 0.29)?;
    // A low ledge turns back into the cliff beyond the window.
    place(162. - cut, 3.8, 2.3 + 0.55 * relief)?;
    place(159.5, 1.75, 1.14)?;
    place(157.6, 1.05, 0.63)?;
    place(164.6, 0.86, 0.55)?;
    if !hulls.is_empty() {
        kit.items.push(site::Instance {
            id: format!("{}.river_rock:0", kit.prefix),
            hulls,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Design, Environment, Kind, Side};

    #[test]
    fn gorge_outcrops_bury_their_toes_and_leave_the_channel_and_ford_open() {
        for side in [Side::North, Side::South] {
            for byte in [0, 255] {
                let layout = Layout::destination(
                    4,
                    Design {
                        kind: Kind::Freight,
                        environment: Some(Environment::Gorge),
                        shape: Some([byte; 8]),
                        side,
                        ..Design::default()
                    },
                );
                let place = layout.solve().unwrap();
                let batch = place
                    .instances
                    .iter()
                    .find(|i| i.id.ends_with(".river_rock:0"))
                    .unwrap();
                assert_eq!(batch.hulls.len(), site::MAX_HULLS);
                let height = |x: i32, y: i32| {
                    let at = [x.div_euclid(64), y.div_euclid(64)];
                    let patch = place.patches.iter().find(|p| p.at == at).unwrap();
                    patch.z(x.rem_euclid(64) as usize, y.rem_euclid(64) as usize)
                };
                let wall = place
                    .instances
                    .iter()
                    .find(|i| i.id.ends_with(".wall:1"))
                    .unwrap();
                let roles = templates::roles_for("incursion");
                let beds = [
                    roles.resolve("role:cliff.rock").unwrap(),
                    roles.resolve("role:ground.rock").unwrap(),
                ];
                assert_eq!(wall.hulls.len(), 3);
                for bed in &wall.hulls {
                    for face in &bed.faces {
                        assert!(beds.contains(&face.material));
                        for &[x, y, _] in &face.ring {
                            assert!(x - layout.x < 77. && y * layout.side() > 48.);
                        }
                    }
                }
                // A broad crown must reach out over the exposed floor.
                // A single buried point at the toe is not enough.
                let ledge = &wall.hulls[2].faces[1].ring;
                let visible = ledge
                    .iter()
                    .filter(|&&[x, y, z]| {
                        x > layout.x + 68.
                            && z > height((x * 2.).round() as i32, (y * 2.).round() as i32) + 1.
                    })
                    .count();
                assert!(visible >= 2, "upstream ledge too narrow on {side:?} {byte}");
                let mut wet = 0;
                for rock in &batch.hulls {
                    let toe = &rock.faces[0].ring;
                    for &[x, y, z] in toe {
                        let col = (2. * x).floor() as i32;
                        let row = (2. * y).floor() as i32;
                        for i in col..=col + 1 {
                            for j in row..=row + 1 {
                                assert!(z < height(i, j));
                            }
                        }
                    }
                    if toe.iter().all(|p| p[2] < RIVER)
                        && rock.faces[1].ring.iter().any(|p| p[2] > RIVER)
                    {
                        wet += 1;
                    }
                    for &[x, y, _] in rock.faces.iter().flat_map(|f| &f.ring) {
                        let u = x - layout.x;
                        assert!(!(85. ..=107.).contains(&u) && !(134. ..=156.).contains(&u));
                        let col = (2. * x).round() as i32;
                        let last = (106..=150)
                            .rev()
                            .find(|&j| height(col, j * layout.side() as i32) <= RIVER);
                        if let Some(row) = last {
                            assert!(layout.side() * y >= row as f32 * 0.5 - 0.501);
                        }
                    }
                }
                assert!(wet >= 3, "missing waterline stones: {side:?} {byte}");
            }
        }
    }
}
