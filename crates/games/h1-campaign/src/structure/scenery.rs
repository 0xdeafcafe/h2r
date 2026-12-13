//! Permanent scenery stays a scenario object for rendering and AI obstacle
//! discs. Its contact geometry is a collision-only structure instance, so
//! repeated objects share one BSP without using terrain surface indices.

use std::collections::HashMap;
use std::ops::Range;

use h1_convert::instances::{Definition, Instances, Placement};
use h1_convert::scenery_collision::Pose;
use h1_map::{H1Map, TagId, TagRef};
use h1_objects::h1::{Collision, Object};
use tags::bytes::{f32_at, i16_at};
use tags::collision::Bsp;

use crate::scenario::{h1, h1_block};
use crate::{Result, invalid};

// A named target can be deleted or moved even when present at start.
// +4 also contains the placement conditions. +6 is the desired permutation.
// A requested non-default permutation needs its own placement policy.
fn permanent_placement(row: &[u8], bounds: [f32; 6]) -> Option<Pose> {
    if i16_at(row, 2) != -1 || i16_at(row, 4) != 0 || i16_at(row, 6) != 0 {
        return None;
    }
    let position = std::array::from_fn(|i| f32_at(row, 8 + 4 * i));
    if !crate::scenario::contains_placement(bounds, position) {
        return None;
    }
    let rotation = std::array::from_fn(|i| f32_at(row, 0x14 + 4 * i));
    Some(Pose::placement(position, rotation))
}

fn permanent_geometry(c: &Collision) -> bool {
    c.body_vitality == 0.0
        && c.shield_vitality == 0.0
        && c.regions.iter().all(|r| {
            r.destroyed_effect.is_none()
                && !r
                    .permutations
                    .iter()
                    .any(|p| p.trim_start().starts_with('~'))
        })
        && !c
            .nodes
            .iter()
            .flat_map(|n| &n.bsps)
            .flat_map(|b| &b.surfaces)
            .any(|s| s.flags & 8 != 0)
}

struct Shape {
    variant: Option<String>,
    definitions: Range<usize>,
}

fn shapes(
    h1: &H1Map,
    id: TagId,
    globals: &[String],
    palette: &mut Vec<(Option<String>, u16)>,
    definitions: &mut Vec<Definition<Bsp>>,
) -> Result<Vec<Shape>> {
    let tag = h1.tag(id)?;
    let named =
        |e: h1_objects::Error| h1_convert::Error::no_rebuild(&h1.header().name, &tag.name, e);
    let obj = Object::read(h1, h1.tag_data(tag)?).map_err(named)?;
    let Some(c) = obj.collision else {
        return Ok(Vec::new());
    };
    if obj.animation.is_some() || obj.physics.is_some() {
        return Ok(Vec::new());
    }
    let collision = Collision::read(h1, h1.tag(c)?).map_err(named)?;
    if !permanent_geometry(&collision) {
        return Ok(Vec::new());
    }
    let mut choices = match (obj.model, collision.regions.as_slice()) {
        (Some(m), [region]) if region.permutations.len() > 1 => {
            let model = h1_assets::models::h1::Model::read(h1, h1.tag(m)?.data_address)?;
            h1_objects::coll::scenery_variants(&model.regions, &region.permutations)
        }
        _ => Vec::new(),
    };
    let varied = !choices.is_empty();
    if !varied {
        choices.push(0);
    }
    let mut shapes = Vec::new();
    for choice in choices {
        let start = definitions.len();
        for bsp in h1_objects::coll::object_permutation(h1, &obj, globals, &collision, choice)
            .map_err(named)?
        {
            if !bsp.surfaces.is_empty() {
                definitions.push(definition(bsp, palette)?);
            }
        }
        if definitions.len() > start {
            shapes.push(Shape {
                variant: varied.then(|| h1_objects::coll::scenery_variant_name(choice)),
                definitions: start..definitions.len(),
            });
        }
    }
    Ok(shapes)
}

fn definition(
    mut collision: Bsp,
    palette: &mut Vec<(Option<String>, u16)>,
) -> Result<Definition<Bsp>> {
    for surface in &mut collision.surfaces {
        let material = (None, surface.material);
        let index = palette
            .iter()
            .position(|row| *row == material)
            .unwrap_or_else(|| {
                palette.push(material);
                palette.len() - 1
            });
        surface.material =
            u16::try_from(index).map_err(|_| invalid("scenery collision material overflow"))?;
    }
    let (centre, half) = h1_convert::bsp_physics::bsp_box(&collision);
    let radius = half.iter().map(|x| x * x).sum::<f32>().sqrt();
    Ok(Definition {
        checksum: 0,
        centre,
        radius,
        collision,
    })
}

fn placement(index: i16, centre: [f32; 3], radius: f32, pose: Pose) -> Placement {
    // Pose acts on column vectors. The instance stores its three local axes.
    Placement {
        definition: index,
        basis: std::array::from_fn(|axis| std::array::from_fn(|i| pose.r[i][axis])),
        position: pose.t,
        scale: 1.,
        sphere: (pose.point(centre).map(|x| x as f32), radius),
        collidable: true,
    }
}

pub(super) fn instances(
    h1: &H1Map,
    bounds: [f32; 6],
    globals: &[String],
    palette: &mut Vec<(Option<String>, u16)>,
) -> Result<(Instances<Bsp>, HashMap<usize, String>)> {
    let source = h1_block(h1, h1::SCENERY_PALETTE)?;
    let mut by_tag = HashMap::<TagId, Vec<Shape>>::new();
    let mut variants = HashMap::new();
    let mut seen = HashMap::new();
    let mut out = Instances {
        definitions: Vec::new(),
        placements: Vec::new(),
    };
    for (i, row) in h1_block(h1, h1::SCENERY)?.into_iter().enumerate() {
        let Some(pose) = permanent_placement(row, bounds) else {
            continue;
        };
        let Some(entry) = h1_convert::placements::placement_entry(
            &h1.header().name,
            "scenery",
            i,
            i16_at(row, 0),
            &source,
        )?
        else {
            continue;
        };
        let id = TagRef::read(entry, 0)
            .ok_or_else(|| invalid("scenery palette reference"))?
            .id;
        if id.is_none() {
            continue;
        }
        let choices = match by_tag.entry(id) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(shapes(h1, id, globals, palette, &mut out.definitions)?)
            }
        };
        if choices.is_empty() {
            continue;
        }
        // The source row remains stable across BSP changes and sandbox mixes.
        // Coincident placements also need the same shape and one contact set.
        let next = i % choices.len();
        let (choice, duplicate) = match seen.entry((id, &row[8..0x20])) {
            std::collections::hash_map::Entry::Occupied(e) => (*e.get(), true),
            std::collections::hash_map::Entry::Vacant(e) => (*e.insert(next), false),
        };
        let shape = &choices[choice];
        if let Some(name) = &shape.variant {
            variants.insert(i, name.clone());
        }
        if duplicate {
            continue;
        }
        for index in shape.definitions.clone() {
            let def = &out.definitions[index];
            let index = i16::try_from(index).map_err(|_| invalid("scenery definition overflow"))?;
            out.placements
                .push(placement(index, def.centre, def.radius, pose));
        }
    }
    Ok((out, variants))
}

pub(super) fn clusters(
    placements: &[Placement],
    bounds: impl Iterator<Item = [f32; 6]>,
) -> Result<Vec<Vec<u16>>> {
    bounds
        .map(|b| {
            placements
                .iter()
                .enumerate()
                .filter_map(|(i, p)| {
                    let (c, r) = p.sphere;
                    (0..3)
                        .all(|a| c[a] + r >= b[2 * a] && c[a] - r <= b[2 * a + 1])
                        .then(|| u16::try_from(i).map_err(|_| invalid("scenery instance overflow")))
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_conditional_scripted_and_outside_rows_do_not_leave_contacts() {
        let bounds = [0., 2., -1., 1., -1., 1.];
        let mut row = [0; h1::SCENERY.1];
        row[2..4].copy_from_slice(&(-1_i16).to_le_bytes());
        assert!(permanent_placement(&row, bounds).is_some());
        for (at, word) in [(2, 0_i16), (4, 1), (4, 4), (6, 1)] {
            let mut conditional = row;
            conditional[at..at + 2].copy_from_slice(&word.to_le_bytes());
            assert!(permanent_placement(&conditional, bounds).is_none());
        }
        row[8..12].copy_from_slice(&3_f32.to_le_bytes());
        assert!(permanent_placement(&row, bounds).is_none());
    }

    #[test]
    fn a_damageable_object_or_a_switchable_region_is_never_terrain() {
        let mut c = Collision {
            body_vitality: 0.,
            shield_vitality: 0.,
            references: vec![],
            materials: vec![],
            material_types: vec![],
            modifiers: 0,
            spheres: vec![],
            nodes: vec![],
            regions: vec![h1_objects::h1::CollRegion {
                name: "body".into(),
                destroyed_effect: None,
                permutations: vec!["base".into()],
            }],
        };
        assert!(permanent_geometry(&c));
        c.body_vitality = 10.;
        assert!(!permanent_geometry(&c));
        c.body_vitality = 0.;
        c.regions[0].permutations.push("~off".into());
        assert!(!permanent_geometry(&c));
        c.regions[0].permutations.pop();
        c.regions[0].destroyed_effect = Some(TagId(1));
        assert!(!permanent_geometry(&c));
    }

    #[test]
    fn tilted_scenery_uses_the_live_object_axes_and_crosses_cluster_edges() {
        // Three nonzero angles distinguish rotation order and transposition.
        let pose = Pose::placement([0.; 3], [-2.3715696, 0.60550916, 0.51613194]);
        let p = placement(0, [0., 0., 1.], 0.2, pose);
        let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-5);
        assert!(near(p.basis[0], [-0.5902619, -0.4038093, -0.6989485]));
        assert!(near(p.basis[2], [-0.5691808, -0.405778, 0.7151066]));
        assert!(near(p.point([0., 0., 1.]), p.sphere.0));
        let bounds = [
            [-1., -0.5, -1., 1., 0., 1.],
            [-0.5, 0., -1., 1., 0., 1.],
            [0., 1., -1., 1., 0., 1.],
        ];
        assert_eq!(
            clusters(&[p], bounds.into_iter()).unwrap(),
            [vec![0], vec![0], vec![]]
        );
    }
}
