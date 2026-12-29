//! Halo 3's water where somebody chose it: a level's own water in Halo 3's
//! style, rectangles and sheets, out of the map's `water` items
//! (docs/engine/native-render/water.md, "Waves as simulation state").
//!
//! `level_water::surfaces::apply_from` lays them, as it does for the picture,
//! so the waves, the shore they die at and the volumes are the drawn water's.
//! The picture starts from the renderer's world. Here the level's file is read
//! for the two things laying needs: the level's own water, and its ground.

use level_packs::texture_pack::Pack as Textures;
use level_packs::water_authored::{Doc, PLAIN};
use level_packs::water_pack::{Look, MAPS, MapRef, Options, Pack, Surface, Vertex, param};
use level_water::shore::Ground;
use level_water::{Pictures, surfaces};
use scenario_core::geometry::{LitWorld, RawFiles, WorldPart};
use scenario_core::water::LevelWater;

use super::{Files, Playing};

/// The water of a BSP with the map's items laid in it.
pub(super) struct Laid {
    pub pack: Pack,
    pub textures: Textures,
    /// How many of the pack's surfaces and underwater settings, from the
    /// first, are the import's.
    pub own: usize,
    pub settings: usize,
}

/// `doc` laid in the BSP of `playing`, over its `imported` pack where it has
/// one. `None` where it has none and nobody chose Halo 3's water for it.
/// `level` is what the BSP draws ([`read`]), asked for when there is something
/// to lay.
pub(super) fn lay(
    doc: &Doc,
    playing: Playing<'_>,
    imported: Option<(Pack, Textures)>,
    level: impl FnOnce() -> Option<(LitWorld, LevelWater)>,
) -> Option<Laid> {
    let is_import = imported.is_some();
    let doc = chosen(doc, playing.checksum, is_import);
    let nothing = doc == Doc::default();
    if nothing && !is_import {
        return None;
    }
    let (mut pack, mut textures) = imported.unwrap_or_else(|| {
        let structure_checksum = playing.checksum;
        (Pack { structure_checksum, ..Pack::default() }, Textures { structure_checksum, textures: Vec::new() })
    });
    let (own, settings) = (pack.surfaces.len(), pack.underwater.len());
    if nothing {
        return Some(Laid { pack, textures, own, settings });
    }
    let level = level();
    if level.is_none() {
        logging::warn!(target: "level_water", "{} BSP {}: this part of the level was not read from its file, so nothing floats in the level's own water and waves do not calm at the shores", playing.map, playing.bsp);
    }
    let ground = level.as_ref().map(|(world, _)| ground_of(world));
    if !is_import && let Some((world, water)) = &level {
        own_water(&mut pack, world, water);
    }
    let (done, _, extra) = surfaces::apply_from(&mut pack, &doc, &|| flat(PLAIN), ground.as_ref(), &mut Pictures::waves());
    for why in &done.skipped {
        logging::warn!(target: "level_water", "the water of {}: {why}", playing.map);
    }
    textures.textures.extend(extra);
    Some(Laid { pack, textures, own, settings })
}

/// What of `doc` is Halo 3's water in the BSP whose checksum is `checksum`.
fn chosen(doc: &Doc, checksum: u32, is_import: bool) -> Doc {
    let mut doc = surfaces::waves_of(doc);
    let here = format!("bsp:{checksum:08x}:");
    doc.styles.retain(|id, _| id.starts_with(&here) || id.starts_with("placed:"));
    // One with no style wears a look of the level's own, which is Halo 3's on
    // an imported level alone.
    let styled = |id: &str| doc.styles.contains_key(&format!("placed:{id}"));
    if !is_import {
        doc.surfaces.retain(|s| styled(&s.id));
    }
    if doc.styles.is_empty() && doc.surfaces.is_empty() && doc.sheets.is_empty() {
        return Doc::default();
    }
    doc
}

/// What the BSP of `playing` draws, and its own water, from the level's files.
pub(super) fn read<R: std::io::Read + std::io::Seek>((mut map, files): Files<R>, playing: Playing<'_>) -> Option<(LitWorld, LevelWater)> {
    match scenario_core::water::read_bsp(&mut map, &mut RawFiles::new(files), playing.checksum) {
        Ok(found) => found,
        Err(why) => {
            logging::warn!(target: "level_water", "{} BSP {}: {why}", playing.map, playing.bsp);
            None
        }
    }
}

/// The faces water lies on: all the level draws that is not seen through.
fn ground_of(world: &LitWorld) -> Ground {
    let mut ground = Ground::default();
    for part in world.parts.iter().filter(|part| !part.transparent) {
        for t in &part.tris {
            let [Some(a), Some(b), Some(c)] = t.map(|i| part.positions.get(i as usize).copied()) else { continue };
            let up = t.map(|i| part.normals.get(i as usize).copied().unwrap_or_default());
            ground.face([a, b, c], std::array::from_fn(|k| up[0][k] + up[1][k] + up[2][k]));
        }
    }
    ground
}

/// Puts the level's own water in `pack`, numbered as the map's items name it.
fn own_water(pack: &mut Pack, world: &LitWorld, water: &LevelWater) {
    for body in &water.bodies {
        let look = pack.looks.iter().position(|look| look.name == body.look).unwrap_or_else(|| {
            pack.looks.push(flat(&body.look));
            pack.looks.len() - 1
        });
        let (Some(part), Ok(look)) = (world.parts.get(body.part), u16::try_from(look)) else { continue };
        pack.surfaces.push(surface(part, look));
    }
}

fn surface(part: &WorldPart, look: u16) -> Surface {
    let vertices = part.positions.iter().enumerate().map(|(i, &position)| Vertex {
        position,
        uv: part.uvs.get(i).copied().unwrap_or_default(),
        normal: part.normals.get(i).copied().unwrap_or([0.0, 0.0, 1.0]),
        ..Vertex::default()
    });
    Surface { look, page: -1, cluster: 0, vertices: vertices.collect(), triangles: part.tris.clone() }
}

/// A look by its name alone: water nothing floats in needs no more of one.
fn flat(name: &str) -> Look {
    Look { name: name.to_owned(), options: Options::default(), params: [0.0; param::COUNT], maps: [MapRef::default(); MAPS] }
}

#[cfg(test)]
mod tests;
