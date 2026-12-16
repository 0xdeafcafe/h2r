//! The render census's BSP half (docs/engine/native-render/world/render-census.md,
//! `h2 render-census`): `load_ready`'s device-free steps run over one BSP of
//! a map file, and every part the native world or the fog layer would leave
//! to the guest comes back with the reason, the shader and the owner.
//!
//! The steps are `load_ready`'s own, the same functions in the same order
//! (`load::load_world`, `Layer3Materials::group`, `material_programs`,
//! `native_fog_glue::load`); only the device-owned ones (the upload, the
//! sun and relight bakes) are not run. The palettes a stage binds at run
//! time are not known offline: every stage gets the same 256-entry stand-in,
//! so a palettized bitmap decodes here and is listed apart (`palettized`).

use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek};

use super::*;

/// One part the native stage leaves to the guest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartRefusal {
    /// `"bsp-opaque"` (layer 3) or `"bsp-fog"` (layer 16).
    pub class: &'static str,
    pub reason: String,
    /// The part's shader tag.
    pub shader: Option<TagId>,
    /// `"cluster"` or `"instance"`.
    pub owner: &'static str,
}

/// What one BSP's census found.
#[derive(Debug, Default)]
pub struct BspCensus {
    /// Parts drawn natively with their layer-3 program.
    pub native_parts: usize,
    /// Every part of the BSP.
    pub parts: usize,
    pub refused: Vec<PartRefusal>,
    /// Sections that did not decode.
    pub failed_sections: u32,
    /// Native materials that sample a palettized stage bitmap.
    pub palettized: usize,
}

fn owner_name(o: Owner) -> &'static str {
    match o {
        Owner::Cluster(_) => "cluster",
        Owner::Instance(_) => "instance",
    }
}

/// The census of BSP `index` of the opened map.
pub fn bsp<R: Read + Seek>(
    map: &mut Map<R>,
    mut files: assets::ResourceFiles,
    index: usize,
) -> Result<BspCensus, String> {
    let name = map.header().name.clone();
    let bsps = load::scenario_bsps(map).map_err(|e| e.to_string())?;
    let (bsp_tag, bsp_address) = {
        let &(id, _) = bsps.get(index).ok_or("no such BSP")?;
        (id, map.tag(id).ok().and_then(|t| t.location).map_or(0, |l| l.address))
    };
    let key = BspKey {
        map: name,
        bsp: bsp_address,
        index: index as u16,
        generation: native_map_work::generation(),
        bsp_generation: native_map_work::bsp_generation(),
        swap: native_map_work::bsp_swap(),
    };
    let mut raw = Raw(files);
    let LoadedWorld {
        mut world,
        per_vertex_placements,
        shaders,
        lightmap_bitmap,
        lightmap_error,
        palettes: lightmap_palettes,
        failed_sections,
        ..
    } = load::load_world(map, &mut raw, index, None).map_err(|e| e.to_string())?;
    files = raw.0;

    let mut lightmaps = HashMap::new();
    let mut rejected_pages = HashMap::new();
    let page_keys = world.lightmap_keys();
    if !page_keys.is_empty() {
        let bitmap = lightmap_bitmap
            .ok_or_else(|| "the BSP has no matching lightmap bitmap".to_owned())
            .and_then(|id| {
                let tag = tags::DecodedTag::read(map, id)
                    .map_err(|e| format!("the BSP lightmap bitmap does not read ({e})"))?;
                match tag.data {
                    tags::TagData::Bitmap(bitmap) => Ok(bitmap),
                    _ => Err("the BSP lightmap tag is not a bitmap".into()),
                }
            });
        for page_key in page_keys {
            let page = bitmap.as_ref().map_err(Clone::clone).and_then(|b| {
                let image = b.images.get(usize::from(page_key.page)).ok_or("no such lightmap bitmap page")?;
                let palette = native_render::load::page_palette(&lightmap_palettes, page_key)?;
                decode_lightmap(image, palette, &mut files, true)
            });
            match page {
                Ok(page) => {
                    lightmaps.insert(page_key, page);
                }
                Err(why) => {
                    rejected_pages.insert(page_key, why);
                }
            }
        }
    }
    let page_ready = |key| {
        if lightmaps.contains_key(&key) {
            Ok(())
        } else {
            let why = rejected_pages.get(&key).map_or("page unavailable", String::as_str);
            Err(format!("a part's lightmap page does not decode ({why})"))
        }
    };
    let stand_in: Vec<u32> = (0..256u32).map(|i| 0xff00_0000 | (i * 0x0001_0101)).collect();
    let mut decoder = StageDecoder::new([Some(stand_in.clone()), Some(stand_in.clone()), Some(stand_in.clone()), Some(stand_in)]);
    let mut layered_images = LayeredImages::new();
    let stage_world = World {
        light_parts: world.light_parts.clone(),
        draws: world.draws.clone(),
        batches: world.batches.clone(),
        transparents: world.transparents.clone(),
        placements: world.placements.clone(),
        ..Default::default()
    };
    let layer3 = Layer3Materials::group(&mut world, &shaders, lightmap_bitmap.is_some(), &per_vertex_placements);
    let out = match lightmap_error {
        Some(reason) => Programs {
            refused: BTreeMap::from([(format!("lightmap group does not decode ({reason})"), world.materials())]),
            ..Default::default()
        },
        None => material_programs(map, &mut files, &layer3, &world, &page_ready, &mut decoder,
            &mut layered_images, &key, None, false),
    };
    let Programs { absent_opaque, parts: prepared, programs, images, refused, rigid_refused, palettized, .. } = out;
    let mut stage_images = images;

    let mut found = BspCensus { failed_sections, palettized: palettized.len(), ..Default::default() };
    let reason_of = |d: &native_render::world::WorldDraw| -> String {
        let (m, owner) = (d.material, d.owner);
        if let Some((why, _)) = refused.iter().find(|(_, ms)| ms.contains(&m)) {
            return why.clone();
        }
        if matches!(owner, Owner::Instance(_))
            && let Some((why, _)) = rigid_refused.iter().find(|(_, ms)| ms.contains(&m))
        {
            return format!("instance: {why}");
        }
        // The program compiled and this part does not fit it: the part's own
        // reason, with the section's inputs (`d.inputs`) and the program's.
        let Some(p) = programs.get(&m) else {
            return "part inputs not supplied by the vertex stream (program::part_fit)".to_owned();
        };
        let inputs = match owner {
            Owner::Cluster(_) => p.inputs,
            Owner::Instance(_) => p.rigid.as_ref().map_or(p.inputs, |r| r.inputs),
        };
        match program::part_fit(d, inputs, p, &page_ready) {
            Err(why) => format!("{why} (program::part_fit; section {:#x}, program {inputs:#x})", d.inputs),
            Ok(()) => "part inputs not supplied by the vertex stream (program::part_fit)".to_owned(),
        }
    };
    for d in &world.draws {
        found.parts += 1;
        if prepared.contains(&(d.owner, d.part)) {
            found.native_parts += 1;
        } else if !absent_opaque.contains(&d.material) {
            found.refused.push(PartRefusal {
                class: "bsp-opaque",
                reason: reason_of(d),
                shader: layer3.shaders.get(usize::from(d.material)).copied(),
                owner: owner_name(d.owner),
            });
        }
    }

    // The fog layer, over the draws as they were before the layer-3 filter.
    let fog = crate::native_fog_glue::load(map, &mut files, &shaders, &stage_world, &lightmaps, &mut stage_images, &mut decoder);
    let drawn: HashSet<(Owner, u32)> = fog.parts.iter().map(|(k, _)| *k).collect();
    for d in &stage_world.draws {
        if drawn.contains(&(d.owner, d.part)) {
            continue;
        }
        let why = fog
            .refused
            .iter()
            .find(|(_, ms)| ms.contains(&d.material))
            .map(|(why, _)| why.clone())
            .or_else(|| {
                matches!(d.owner, Owner::Instance(_))
                    .then(|| fog.rigid_refused.iter().find(|(_, ms)| ms.contains(&d.material)).map(|(why, _)| why.clone()))
                    .flatten()
            });
        // A material with no layer-16 pass, or a program that compiled and
        // whose part does not fit, is not a refusal by name: only the named
        // ones are listed.
        if let Some(reason) = why {
            found.refused.push(PartRefusal {
                class: "bsp-fog",
                reason,
                shader: shaders.get(usize::from(d.material)).copied(),
                owner: owner_name(d.owner),
            });
        }
    }
    let _ = bsp_tag;
    Ok(found)
}

/// The number of BSPs of the opened map.
pub fn bsp_count<R: Read + Seek>(map: &mut Map<R>) -> usize {
    load::scenario_bsps(map).map_or(0, |b| b.len())
}

#[cfg(test)]
mod tests;
