//! A disc level as the building tool is handed it
//! (`building_kit::Structure`, docs/tools/building-kit/building-pieces.md): the
//! structure BSPs' own triangles with their materials and rooms, each
//! instanced object where it first stands, and the doorways between rooms.
//! [`Placements::Every`] keeps each object everywhere it stands instead.
use std::collections::BTreeMap;
use std::io::{Read, Seek};

use anyhow::{Context, Result};
use building_kit::{Corner, Face, Material, Opening, Part, Structure};
use editor_core::MapSource;
use level_geo::store::StructureSections;
use map::{Map, Tag, TagId};
use pathfind::interior::{self, Portal};
use scenario_core::geometry::{Lit, WorldPart, bsp_shaders, scenario_bsp_lightmaps, section_parts};
use structure_pack::Light;
use tags::geometry::{RawSource, TagView};
use tags::structure::{InstancedGeometryDefinition, InstancedGeometryInstance, StructureRender};

/// `sbsp +0x5c`: portals, `0x24` bytes: back and front cluster (`i16`) at
/// `+0` and `+2`, the polygon at `+0x1c` (12 bytes a corner).
const PORTALS: usize = 0x5c;
const PORTAL_SIZE: usize = 0x24;
const PORTAL_VERTICES: usize = 0x1c;
const NO_SHADER: &str = "(no shader)";

/// Which placements of an instanced object are read.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Placements {
    /// Where it first stands: the same object placed twice is one piece.
    /// `Part::Object` is the object's number, and `Structure::times` says
    /// how often it stands.
    First,
    /// Everywhere it stands. `Part::Object` is the placement's number.
    Every,
}

/// A level's structures, and how many of their sections did not decode.
pub struct Level {
    pub structures: Vec<Structure>,
    /// One for each of `structures`.
    pub rooms: Vec<Rooms>,
    /// For each of `structures`, what stands in it by instanced object.
    pub objects: Vec<Vec<Object>>,
    /// For each of `structures`, the shader of each of its materials.
    pub shaders: Vec<Vec<map::TagId>>,
    /// For each of `structures`, how each of its faces is lit. Empty unless
    /// [`lit`] read it.
    pub lightmaps: Vec<Vec<Option<Light>>>,
    /// For each of `structures`, the number the files beside its level know it
    /// by.
    pub checksums: Vec<u32>,
    pub failed: usize,
}

/// What a structure says of one of its instanced objects.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Object {
    /// How many times it stands there, a placement with no size left out.
    pub times: u32,
    /// The number of the first placement of those.
    pub first: Option<u32>,
    /// Whether it has a collision BSP.
    pub collision: bool,
}

/// A structure's rooms and what lies between them.
pub struct Rooms {
    pub clusters: Vec<Cluster>,
    /// Every portal, a door's size or not.
    pub portals: Vec<Portal>,
}

pub struct Cluster {
    /// `[x0, x1, y0, y1, z0, z1]`.
    pub bounds: [f32; 6],
    /// Whether a sky is seen from it.
    pub sky: bool,
}

/// A level's structures, without how they are lit.
pub fn level(source: &MapSource, name: &str, placements: Placements) -> Result<Level> {
    read(source, name, placements, false)
}

/// A level's structures with every placement, and how the level's own
/// lightmaps light each face.
pub fn lit(source: &MapSource, name: &str) -> Result<Level> {
    read(source, name, Placements::Every, true)
}

fn read(source: &MapSource, name: &str, placements: Placements, light: bool) -> Result<Level> {
    let mut map = source.open_map(name)?;
    let mut raw = source.resources(name)?;
    read_open(&mut map, &mut raw, name, placements, light)
}

/// The same of a level that is open already, wherever it is from.
pub(crate) fn read_open<R: Read + Seek>(
    map: &mut Map<R>,
    raw: &mut dyn RawSource,
    name: &str,
    placements: Placements,
    light: bool,
) -> Result<Level> {
    let bsps = scenario_bsp_lightmaps(map)?;
    let (mut structures, mut rooms, mut objects, mut drawn_with, mut failed) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), 0);
    let (mut lightmaps, mut checksums) = (Vec::new(), Vec::new());
    for (bsp, &(id, lightmap)) in bsps.iter().enumerate() {
        let what = || format!("{name}, structure {bsp}");
        let render = StructureRender::read(map, id).with_context(what)?;
        let shaders = bsp_shaders(map, id).with_context(what)?;
        let same = drawn_alike(map, &shaders);
        let sections = StructureSections::read(map, raw, id)
            .map_err(|e| anyhow::anyhow!("{}: {e}", what()))?;
        let lightmap = lightmap.filter(|_| light);
        let (lit, _) = Lit::read(map, raw, lightmap, render.checksum, 0);
        let mut builder = Builder::new(name, bsp as u32);
        let mut name_of = |shader: map::TagId| {
            (shader != map::TagId::NULL)
                .then(|| map.tag(shader).ok().and_then(plain_name))
                .flatten()
                .unwrap_or_else(|| NO_SHADER.to_string())
        };

        let materials = Some(render.material_count as usize);
        for (i, c) in render.clusters.iter().enumerate() {
            match sections.wide_cluster(i, &c.geometry, raw, materials) {
                Ok(None) => {}
                Ok(Some(s)) => {
                    match section_parts(&s, &shaders, lit.cluster(i), None, &|p| p, &|n| n) {
                        Some(mut parts) => {
                            as_one(&mut parts, &same);
                            builder.add(Part::Room(i as u32), &parts, &mut name_of);
                        }
                        None => failed += 1,
                    }
                }
                Err(_) => failed += 1,
            }
        }
        for (i, d) in render.instance_definitions.iter().enumerate() {
            let stands = stands(&render.instances, i, placements);
            if stands.is_empty() {
                continue;
            }
            if placements == Placements::First {
                let times = placed(&render.instances, i).count() as u32;
                builder.structure.times.insert(i as u32, times);
            }
            match sections.wide_definition(i, &d.geometry, raw, materials) {
                Ok(None) => {}
                Ok(Some(s)) => {
                    for (number, at) in stands {
                        let place = |p| at.transform(p);
                        let turn = |n| at.rotate(n);
                        // The first placement's number is the object's own.
                        let (page, own) = match placements {
                            Placements::First => (None, None),
                            Placements::Every => (
                                lit.instance(number as usize),
                                lit.instance_uvs(number as usize, s.vertex_count as usize),
                            ),
                        };
                        match section_parts(&s, &shaders, page, own, &place, &turn) {
                            Some(mut parts) => {
                                as_one(&mut parts, &same);
                                builder.add(Part::Object(number), &parts, &mut name_of);
                            }
                            None => {
                                failed += 1;
                                break;
                            }
                        }
                    }
                }
                Err(_) => failed += 1,
            }
        }

        let address = map.tag(id)?.location.as_ref().map(|l| l.address);
        let bytes = map.read_tag_bytes(id)?;
        let view = TagView::new(&bytes, address.context("structure without a payload")?);
        let portals = portals(&view).with_context(what)?;
        builder.structure.openings = openings(&portals);
        drawn_with.push(builder.shaders());
        structures.push(builder.structure);
        checksums.push(render.checksum);
        lightmaps.push(if light { builder.light } else { Vec::new() });
        let cluster = |c: &tags::structure::Cluster| Cluster {
            bounds: c.bounds,
            sky: c.sky_index >= 0,
        };
        let object = |(i, d): (usize, &InstancedGeometryDefinition)| {
            let stands = stands(&render.instances, i, Placements::Every);
            Object {
                times: stands.len() as u32,
                first: stands.first().map(|(number, _)| *number),
                collision: has_collision(&d.raw),
            }
        };
        objects.push(
            render
                .instance_definitions
                .iter()
                .enumerate()
                .map(object)
                .collect(),
        );
        rooms.push(Rooms {
            clusters: render.clusters.iter().map(cluster).collect(),
            portals,
        });
    }
    Ok(Level {
        structures,
        rooms,
        objects,
        shaders: drawn_with,
        lightmaps,
        checksums,
        failed,
    })
}

/// Whether a shader is one of the game's own. Another game's stays as it was in
/// a level that was brought over.
fn is_own(tag: &Tag) -> bool {
    tag.group.0 == *b"shad"
}

/// A shader's name. One of another game's has the page of the lightmap it was
/// lit by behind an `@`, which is no part of what it looks like.
fn plain_name(tag: &Tag) -> Option<String> {
    let name = tag.name.as_deref()?;
    if is_own(tag) {
        return Some(name.to_owned());
    }
    Some(name.split_once('@').map_or(name, |(name, _)| name).to_owned())
}

/// The shaders that look like one before them, and which that is.
fn drawn_alike<R: Read + Seek>(map: &Map<R>, shaders: &[TagId]) -> BTreeMap<u32, TagId> {
    alike(shaders.iter().filter_map(|id| map.tag(*id).ok()))
}

fn alike<'a>(shaders: impl Iterator<Item = &'a Tag>) -> BTreeMap<u32, TagId> {
    let mut first: BTreeMap<String, TagId> = BTreeMap::new();
    let mut out = BTreeMap::new();
    for tag in shaders.filter(|t| !is_own(t)) {
        let Some(name) = plain_name(tag) else {
            continue;
        };
        let one = *first.entry(name).or_insert(tag.id);
        if one != tag.id {
            out.insert(tag.id.0, one);
        }
    }
    out
}

fn as_one(parts: &mut [WorldPart], same: &BTreeMap<u32, TagId>) {
    for part in parts {
        if let Some(one) = same.get(&part.shader.0) {
            part.shader = *one;
        }
    }
}

/// The placements of the object `definition`, each with its number. One
/// that is not rigid is left out.
fn placed(
    instances: &[InstancedGeometryInstance],
    definition: usize,
) -> impl Iterator<Item = (u32, &InstancedGeometryInstance)> {
    instances
        .iter()
        .enumerate()
        .filter(move |(_, p)| p.definition as usize == definition && p.is_rigid() && p.scale > 0.0)
        .map(|(number, p)| (number as u32, p))
}

/// Where the object `definition` stands, each with the number its faces
/// carry.
fn stands(
    instances: &[InstancedGeometryInstance],
    definition: usize,
    placements: Placements,
) -> Vec<(u32, &InstancedGeometryInstance)> {
    let mut all = placed(instances, definition);
    match placements {
        Placements::First => all
            .next()
            .map(|(_, p)| (definition as u32, p))
            .into_iter()
            .collect(),
        Placements::Every => all.collect(),
    }
}

/// Whether an instanced object's collision BSP, in its own bytes, has
/// anything in it: the first of its blocks counts the BSP's nodes.
fn has_collision(definition: &[u8]) -> bool {
    let at = InstancedGeometryDefinition::COLLISION;
    definition
        .get(at..at + 4)
        .is_some_and(|b| b.iter().any(|b| *b != 0))
}

/// Every portal of the structure.
fn portals(view: &TagView<'_>) -> Result<Vec<Portal>> {
    let i16_at = |b: &[u8], o: usize| i16::from_le_bytes([b[o], b[o + 1]]);
    let f32_at = |b: &[u8], o: usize| f32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    let mut out = Vec::new();
    for e in view.block(view.bytes(), PORTALS, PORTAL_SIZE)? {
        let points: Vec<[f32; 3]> = view
            .block(e, PORTAL_VERTICES, 12)?
            .iter()
            .map(|p| [f32_at(p, 0), f32_at(p, 4), f32_at(p, 8)])
            .collect();
        let clusters = [i16_at(e, 0), i16_at(e, 2)];
        out.push(Portal { clusters, points });
    }
    Ok(out)
}

/// The portals that are upright and of a door's size.
fn openings(portals: &[Portal]) -> Vec<Opening> {
    let door =
        |(i, p): &(usize, &Portal)| interior::socket(*i, p, p.clusters[1], [0.0; 3]).is_some();
    portals
        .iter()
        .enumerate()
        .filter(door)
        .map(|(_, p)| Opening {
            points: p.points.clone(),
        })
        .collect()
}

/// A structure being filled.
struct Builder {
    structure: Structure,
    /// By shader and whether it is drawn transparent.
    materials: BTreeMap<(u32, bool), u16>,
    /// How each face is lit.
    light: Vec<Option<Light>>,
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
            light: Vec::new(),
        }
    }

    /// The shader of each material, in their order.
    fn shaders(&self) -> Vec<map::TagId> {
        let mut out = vec![map::TagId::NULL; self.structure.materials.len()];
        for ((shader, _), material) in &self.materials {
            out[usize::from(*material)] = map::TagId(*shader);
        }
        out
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
            // A piece keeps the page and palette of a level off the disc. A
            // colour page has no palette, so what it lights is lit anew.
            let light = |t: &[u32; 3]| {
                let by = d.lightmap?;
                Some(Light {
                    page: by.page,
                    palette: by.palette?,
                    at: t.map(|i| d.lightmap_uvs[i as usize]),
                })
            };
            self.light.extend(d.tris.iter().map(light));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_object_is_read_once_unless_every_placement_is_asked_for() {
        let at = |definition: i16, x: f32, scale: f32| InstancedGeometryInstance {
            scale,
            basis: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            position: [x, 0.0, 0.0],
            definition,
            raw: Vec::new(),
        };
        // Object 1 stands three times, once with no size.
        let placed = [
            at(0, 1.0, 1.0),
            at(1, 2.0, 0.0),
            at(1, 3.0, 1.0),
            at(1, 4.0, 1.0),
        ];
        let read = |definition, placements| -> Vec<(u32, f32)> {
            stands(&placed, definition, placements)
                .into_iter()
                .map(|(number, p)| (number, p.position[0]))
                .collect()
        };
        assert_eq!(read(1, Placements::First), [(1, 3.0)]);
        assert_eq!(read(1, Placements::Every), [(2, 3.0), (3, 4.0)]);
        assert_eq!(read(0, Placements::Every), [(0, 1.0)]);
        assert!(read(2, Placements::First).is_empty());
        assert_eq!(
            [0, 1, 2].map(|d| super::placed(&placed, d).count()),
            [1, 2, 0]
        );
    }

    #[test]
    fn an_object_with_no_collision_nodes_stops_nothing() {
        let mut bytes = vec![0; InstancedGeometryDefinition::SIZE];
        assert!(!has_collision(&bytes));
        bytes[InstancedGeometryDefinition::COLLISION] = 2;
        assert!(has_collision(&bytes));
        assert!(!has_collision(&[]));
    }

    #[test]
    fn only_a_doorway_is_an_opening() {
        let portal = |width: f32| Portal {
            clusters: [0, 1],
            points: vec![
                [0.0, 0.0, 0.0],
                [width, 0.0, 0.0],
                [width, 0.0, 1.2],
                [0.0, 0.0, 1.2],
            ],
        };
        let found = openings(&[portal(30.0), portal(1.5)]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].points[1], [1.5, 0.0, 0.0]);
    }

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
        assert_eq!(b.shaders(), [map::TagId(7); 2]);
        assert_eq!(s.faces[2].corners[1].position, [1.0, 0.0, 0.0]);
        assert_eq!(s.faces[0].part, Part::Room(4));
    }

    #[test]
    fn one_shader_of_another_game_is_one_material_whatever_page_lit_it() {
        let tag = |id: u32, group: &[u8; 4], name: &str| Tag {
            id: TagId(id),
            group: map::FourCC(*group),
            name: Some(name.into()),
            index_address: 0,
            index_size: 0,
            location: None,
        };
        let tags = [
            tag(1, b"shad", r"shaders\wall@2"),
            tag(2, b"rmsh", r"levels\wall@0"),
            tag(3, b"rmsh", r"levels\wall@vertex"),
            tag(4, b"rmsh", r"levels\floor"),
        ];
        let names: Vec<String> = tags.iter().filter_map(plain_name).collect();
        // A name of the game's own is left as it is.
        let want = [r"shaders\wall@2", r"levels\wall", r"levels\wall", r"levels\floor"];
        assert_eq!(names, want);
        let same = alike(tags.iter());
        assert_eq!(same, BTreeMap::from([(3, TagId(2))]));
        let mut parts = [2, 3, 4].map(|id| WorldPart {
            shader: TagId(id),
            ..WorldPart::default()
        });
        as_one(&mut parts, &same);
        assert_eq!(parts.map(|p| p.shader.0), [2, 2, 4]);
    }

    #[test]
    fn a_face_keeps_the_page_and_place_that_light_it() {
        let drawn = |lightmap| WorldPart {
            positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            uvs: vec![[0.0; 2]; 3],
            tris: vec![[2, 0, 1]],
            lightmap,
            lightmap_uvs: vec![[0.1, 0.2], [0.3, 0.4], [0.5, 0.6]],
            ..WorldPart::default()
        };
        let by = scenario_core::geometry::LightmapRef {
            pages: 0,
            page: 7,
            palette: Some(2),
        };
        let mut b = Builder::new("invented", 0);
        b.add(Part::Room(0), &[drawn(None), drawn(Some(by))], &mut |_| {
            "stone_wall".into()
        });
        assert_eq!(b.light.len(), b.structure.faces.len());
        let light = Light {
            page: 7,
            palette: 2,
            at: [[0.5, 0.6], [0.1, 0.2], [0.3, 0.4]],
        };
        assert_eq!(b.light, [None, Some(light)]);
    }
}
