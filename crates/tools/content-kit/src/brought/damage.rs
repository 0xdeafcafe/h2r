use super::{Brought, Bsp, NAME_LEN, Shapes, numbered, shapes_with_hull, src};
use anyhow::{Result, ensure};

pub(super) struct Hits {
    pub name: String,
    pub parts: Vec<Vec<(usize, Bsp)>>,
}

/// Put alternate parts in the base render regions. Every variant also adds
/// one collision permutation per original part, even where it has no faces.
pub(super) fn merge(
    base: &mut Brought,
    shapes: &mut Shapes,
    variants: &[(String, Brought)],
) -> Result<Vec<Hits>> {
    let mut hits = Vec::new();
    for (name, variant) in variants {
        ensure!(
            variant.bones == base.bones,
            "{name}: the model does not use the same rig"
        );
        let mut variant = variant.clone();
        let paint: Vec<_> = variant
            .paints
            .iter()
            .map(|paint| {
                if let Some(i) = base.paints.iter().position(|p| p == paint) {
                    return i;
                }
                let mut paint = paint.clone();
                if base.paints.iter().any(|p| p.name == paint.name) {
                    let old = &paint.name;
                    paint.name = (2..)
                        .map(|n| numbered(old, n))
                        .find(|name| !base.paints.iter().any(|p| p.name == *name))
                        .expect("a paint number is free");
                }
                debug_assert!(paint.name.len() <= NAME_LEN);
                let i = base.paints.len();
                base.paints.push(paint);
                i
            })
            .collect();
        for face in variant.parts.iter_mut().flat_map(|part| &mut part.faces) {
            face.paint = *paint
                .get(face.paint)
                .ok_or_else(|| anyhow::anyhow!("{name}: a face names a missing material"))?;
        }
        variant.paints.clone_from(&base.paints);
        let mut alt = shapes_with_hull(&variant, &[])?;
        for region in &alt.render.regions {
            ensure!(
                shapes
                    .render
                    .regions
                    .iter()
                    .any(|base| base.name == region.name),
                "{name}: {} is not a part of the original model",
                region.name
            );
        }
        let offset = shapes.render.geometries.len() as i16;
        for region in &mut shapes.render.regions {
            let lods = alt
                .render
                .regions
                .iter()
                .find(|r| r.name == region.name)
                .map_or([-1; 5], |r| r.permutations[0].lods.map(|i| i + offset));
            region.permutations.push(src::Permutation {
                name: name.clone(),
                flags: 0,
                lods,
            });
        }
        shapes.render.geometries.append(&mut alt.render.geometries);
        shapes.extra.append(&mut alt.extra);
        shapes.render.shaders = alt.render.shaders;
        shapes
            .notes
            .extend(alt.notes.into_iter().map(|note| format!("{name}: {note}")));
        let parts = base
            .parts
            .iter()
            .map(|part| {
                variant
                    .parts
                    .iter()
                    .position(|alt| alt.name == part.name)
                    .map_or_else(Vec::new, |i| std::mem::take(&mut alt.shots[i]))
            })
            .collect();
        hits.push(Hits {
            name: name.clone(),
            parts,
        });
    }
    Ok(hits)
}
