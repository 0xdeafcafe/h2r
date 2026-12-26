//! A disc level as the building tool is handed it
//! (`building_kit::Structure`, docs/apps/studio/building-tool.md): the
//! structure BSPs' own triangles with their materials and rooms, each
//! instanced object where it first stands, and the doorways between rooms.
use std::collections::BTreeMap;

use anyhow::{Context, Result};
use building_kit::{Corner, Face, Material, Opening, Part, Structure};
use editor_core::MapSource;
use level_geo::store::StructureSections;
use pathfind::interior::{self, Portal};
use scenario_edit::geometry::{WorldPart, bsp_shaders, scenario_bsps, section_parts};
use tags::geometry::TagView;
use tags::structure::StructureRender;

/// `sbsp +0x5c`: portals, `0x24` bytes: back and front cluster (`i16`) at
/// `+0` and `+2`, the polygon at `+0x1c` (12 bytes a corner).
const PORTALS: usize = 0x5c;
const PORTAL_SIZE: usize = 0x24;
const PORTAL_VERTICES: usize = 0x1c;
const NO_SHADER: &str = "(no shader)";

/// A level's structures, and how many of their sections did not decode.
pub(super) struct Level {
    pub structures: Vec<Structure>,
    pub failed: usize,
}

pub(super) fn level(source: &MapSource, name: &str) -> Result<Level> {
    let mut map = source.open_map(name)?;
    let mut raw = source.resources(name)?;
    let ids = scenario_bsps(&mut map)?;
    let (mut structures, mut failed) = (Vec::new(), 0);
    for (bsp, &id) in ids.iter().enumerate() {
        let what = || format!("{name}, structure {bsp}");
        let render = StructureRender::read(&mut map, id).with_context(what)?;
        let shaders = bsp_shaders(&mut map, id).with_context(what)?;
        let sections = StructureSections::read(&mut map, &mut raw, id)
            .map_err(|e| anyhow::anyhow!("{}: {e}", what()))?;
        let mut builder = Builder::new(name, bsp as u32);
        let mut name_of = |shader: map::TagId| {
            (shader != map::TagId::NULL)
                .then(|| map.tag(shader).ok().and_then(|t| t.name.clone()))
                .flatten()
                .unwrap_or_else(|| NO_SHADER.to_string())
        };

        let materials = Some(render.material_count as usize);
        for (i, c) in render.clusters.iter().enumerate() {
            match sections.cluster(i, &c.geometry, &mut raw, materials) {
                Ok(None) => {}
                Ok(Some(s)) => match section_parts(&s, &shaders, None, None, &|p| p, &|n| n) {
                    Some(parts) => builder.add(Part::Room(i as u32), &parts, &mut name_of),
                    None => failed += 1,
                },
                Err(_) => failed += 1,
            }
        }
        for (i, d) in render.instance_definitions.iter().enumerate() {
            // The same object placed twice is one piece.
            let stands = render
                .instances
                .iter()
                .find(|p| p.definition as usize == i && p.is_rigid() && p.scale > 0.0);
            let Some(at) = stands else { continue };
            match sections.definition(i, &d.geometry, &mut raw, materials) {
                Ok(None) => {}
                Ok(Some(s)) => {
                    let place = |p| at.transform(p);
                    let turn = |n| at.rotate(n);
                    match section_parts(&s, &shaders, None, None, &place, &turn) {
                        Some(parts) => builder.add(Part::Object(i as u32), &parts, &mut name_of),
                        None => failed += 1,
                    }
                }
                Err(_) => failed += 1,
            }
        }

        let address = map.tag(id)?.location.as_ref().map(|l| l.address);
        let bytes = map.read_tag_bytes(id)?;
        let view = TagView::new(&bytes, address.context("structure without a payload")?);
        builder.structure.openings = openings(&view).with_context(what)?;
        structures.push(builder.structure);
    }
    Ok(Level { structures, failed })
}

/// The portals that are upright and of a door's size.
fn openings(view: &TagView<'_>) -> Result<Vec<Opening>> {
    let i16_at = |b: &[u8], o: usize| i16::from_le_bytes([b[o], b[o + 1]]);
    let f32_at = |b: &[u8], o: usize| f32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    let mut out = Vec::new();
    for (i, e) in view
        .block(view.bytes(), PORTALS, PORTAL_SIZE)?
        .iter()
        .enumerate()
    {
        let points: Vec<[f32; 3]> = view
            .block(e, PORTAL_VERTICES, 12)?
            .iter()
            .map(|p| [f32_at(p, 0), f32_at(p, 4), f32_at(p, 8)])
            .collect();
        let clusters = [i16_at(e, 0), i16_at(e, 2)];
        let portal = Portal { clusters, points };
        if interior::socket(i, &portal, clusters[1], [0.0; 3]).is_some() {
            out.push(Opening {
                points: portal.points,
            });
        }
    }
    Ok(out)
}

/// A structure being filled.
struct Builder {
    structure: Structure,
    /// By shader and whether it is drawn transparent.
    materials: BTreeMap<(u32, bool), u16>,
}

impl Builder {
    fn new(level: &str, bsp: u32) -> Builder {
        Builder {
            structure: Structure {
                level: level.to_string(),
                bsp,
                ..Structure::default()
            },
            materials: BTreeMap::new(),
        }
    }

    fn add(
        &mut self,
        part: Part,
        drawn: &[WorldPart],
        name_of: &mut dyn FnMut(map::TagId) -> String,
    ) {
        for d in drawn {
            let materials = &mut self.structure.materials;
            let material = *self
                .materials
                .entry((d.shader.0, d.transparent))
                .or_insert_with(|| {
                    materials.push(Material::new(&name_of(d.shader), d.transparent));
                    (materials.len() - 1) as u16
                });
            let corner = |i: u32| Corner {
                position: d.positions[i as usize],
                normal: d.normals[i as usize],
                uv: d.uvs[i as usize],
            };
            let faces = d.tris.iter().map(|t| Face {
                corners: t.map(corner),
                material,
                part,
            });
            self.structure.faces.extend(faces);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shader_drawn_two_ways_is_two_materials() {
        let drawn = |shader: u32, transparent: bool| WorldPart {
            shader: map::TagId(shader),
            transparent,
            positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            uvs: vec![[0.0; 2]; 3],
            tris: vec![[0, 1, 2]],
            ..WorldPart::default()
        };
        let mut b = Builder::new("invented", 2);
        let parts = [drawn(7, false), drawn(7, true), drawn(7, false)];
        b.add(Part::Room(4), &parts, &mut |id| {
            format!("stone_wall_{}", id.0)
        });
        let s = &b.structure;
        assert_eq!((s.bsp, s.materials.len()), (2, 2));
        let used: Vec<u16> = s.faces.iter().map(|f| f.material).collect();
        assert_eq!(used, [0, 1, 0]);
        assert_eq!(s.faces[2].corners[1].position, [1.0, 0.0, 0.0]);
        assert_eq!(s.faces[0].part, Part::Room(4));
    }
}
