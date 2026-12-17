//! Studio plan bfe84520e83a and material 6bdfd9ea182e, articles only.
//! Valley landmarks, Forerunner terrain and architecture. Let the shelf
//! fragment down to wet stone, with open sand between the two headlands.
use super::{Ground, Kit, Layout, Stream, ledge, shore_bed, site, templates};
use agent_proto::hot::{COAST_BOUNDS, SEA_LEVEL};

pub(super) fn dress(layout: &Layout, kit: &mut Kit, ground: &Ground) -> Result<(), String> {
    let shape = layout
        .design
        .shape
        .ok_or("seafront needs a terrain shape")?;
    let relief = f32::from(shape[4]) / 255.;
    let cut = f32::from(shape[5]) / 255.;
    let mut rng = Stream::new(u32::from_le_bytes([shape[0], shape[2], shape[4], shape[5]]));
    let roles = templates::roles_for("incursion");
    let grey = roles.resolve("starter/covenant_rock")?;
    let warm = roles.resolve("role:cliff.rock")?;
    let wet = roles.resolve("role:ground.rock")?;
    let anchor = |u: f32, v: f32| {
        let x = layout.x + u;
        let y = layout.side() * v;
        ground
            .sample(x, y)
            .map(|z| [x, y, z])
            .ok_or_else(|| format!("missing seafront below {x},{y}"))
    };

    // The high west shoulder breaks across the prevailing joint. Opposite
    // it a low stair of sandstone leads the eye back towards the temple.
    let mut hulls = vec![
        ledge(
            &mut rng,
            ground,
            anchor(67., 63.)?,
            11.,
            6. + 4. * relief,
            &grey,
        )?,
        ledge(
            &mut rng,
            ground,
            anchor(196., 74.)?,
            9.,
            4. + 3. * cut,
            &grey,
        )?,
    ];
    for (u, v, span, rise, mat) in [
        (72., 67., 9., 3.8 + cut, &warm),
        (77., 71. + cut, 6.6, 1.65, &warm),
        (81., 69., 2.4, 0.72, &wet),
        (188., 77., 10., 2.9 + relief, &warm),
        (182., 79., 6.8, 1.4, &warm),
        (178., 79. + 2. * cut, 3.7, 0.67, &wet),
    ] {
        hulls.push(shore_bed(&mut rng, ground, anchor(u, v)?, span, rise, mat)?);
    }

    // Follow the measured waterline as it shifts between seeds. Keep
    // each toe on the mainland raster, clear of the launch and shoal.
    let far = COAST_BOUNDS[3];
    for (u, offset, span, rise, mat) in [
        (76., -1.6, 4.4, 1.48, &warm),
        (79.5, 0.4, 2.3, 0.68, &wet),
        (82.5, 1., 1.1, 0.39, &wet),
        (114. + 4. * cut, -1.4, 3.5, 1.1, &warm),
        (116. + 4. * cut, 0.5, 2.1, 0.54, &wet),
        (111. + 4. * cut, -1., 1., 0.29, &wet),
        (168. - 6. * relief, -1., 4.5, 1.4, &grey),
        (165. - 6. * relief, 0.3, 2.4, 0.55, &wet),
    ] {
        let mut v = 72.;
        while v < far && anchor(u, v)?[2] > SEA_LEVEL {
            v += 0.5;
        }
        // shore_bed uses at most .44 depth and .19 strike per span.
        let at = anchor(u, (v + offset).min(far - 0.64 * span))?;
        hulls.push(shore_bed(&mut rng, ground, at, span, rise, mat)?);
    }
    kit.items.push(site::Instance {
        id: format!("{}.shorefront:0", kit.prefix),
        hulls,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Design, Environment, Kind, Side};

    #[test]
    fn both_strands_bury_their_rocks_and_leave_the_full_launch_open() {
        for (env, side, byte) in [
            (Environment::Island, Side::North, 0),
            (Environment::Seafront, Side::South, 255),
        ] {
            let layout = Layout::destination(
                4,
                Design {
                    kind: Kind::Shore,
                    environment: Some(env),
                    side,
                    shape: Some([byte; 8]),
                    ..Design::default()
                },
            );
            let mut kit = Kit {
                prefix: "terrain".into(),
                origin: [layout.x, 0., 4.],
                items: Vec::new(),
            };
            layout.rocks(&mut kit, &layout.ground().unwrap()).unwrap();
            let batch = kit
                .items
                .iter()
                .find(|i| i.id == "terrain.shorefront:0")
                .unwrap();
            assert_eq!(batch.hulls.len(), 16);
            let mut tidal = 0;
            for h in &batch.hulls {
                let west = h.faces[0].ring[0][0] < layout.x + 88.;
                for &[x, y, z] in &h.faces[0].ring {
                    assert!(z < layout.ground_height(x - layout.x, y));
                }
                if h.faces[0].ring.iter().all(|p| p[2] < SEA_LEVEL)
                    && h.faces[1].ring.iter().any(|p| p[2] > SEA_LEVEL)
                {
                    tidal += 1;
                }
                for &[x, y, z] in h.faces.iter().flat_map(|f| &f.ring) {
                    let u = x - layout.x;
                    let v = y * layout.side();
                    assert!(if west { u < 88. } else { u > 105. && v > 66. });
                    assert!(v < COAST_BOUNDS[3]);
                    assert!(
                        h.planes
                            .iter()
                            .all(|&[a, b, c, d]| a * x + b * y + c * z <= d + 0.002)
                    );
                }
            }
            assert!(tidal >= 4);
        }
    }
}
