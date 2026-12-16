//! Parser-independent scenario geometry input for Campaign Evolved.
//!
//! This is plain source data, not a loaded `sbsp` or a `wgeo` tag. The
//! stand-in exists to develop the conversion route before tag decoding.

pub mod source;
pub mod player;
pub mod weapon;
pub mod texture;
pub mod animation;
pub mod visual;
pub mod rig;
pub mod rig_compact;
pub mod rig_attachment;
pub mod markers;
pub mod hud;

/// One scenario, with a named structure for each source BSP.
#[derive(Clone, Debug, PartialEq)]
pub struct Scenario {
    pub bsps: Vec<Bsp>,
    /// A player starting position in source world coordinates.
    pub player_start: [f32; 3],
}

/// Geometry belonging to one structure BSP.
#[derive(Clone, Debug, PartialEq)]
pub struct Bsp {
    pub name: String,
    pub materials: Vec<MaterialSoup>,
    /// Source collision faces, when decoded; none selects invented render collision.
    pub collision: Option<Vec<CollisionFace>>,
    /// Source instanced-geometry placements; mesh and definition are source indices.
    pub instances: Vec<Instance>,
    /// Definition-local collision, indexed by placement definition.
    pub instance_definitions: Vec<Vec<CollisionFace>>,
    /// Directly converted source collision trees, in definition order.
    pub instance_trees: Vec<tags::collision::Bsp>,
    /// Named source collision features not represented by the writer.
    pub losses: Vec<String>,
}

/// A source placement's uniform scale, basis, translation and references.
#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    pub scale: f32,
    pub basis: [[f32; 3]; 3],
    pub position: [f32; 3],
    pub definition: i64,
    pub mesh: i64,
    pub compression: i64,
    pub collidable: bool,
}

/// A collision polygon in source units, wound toward empty space.
#[derive(Clone, Debug, PartialEq)]
pub struct CollisionFace {
    pub points: Vec<[f32; 3]>,
    pub material_index: u16,
    pub two_sided: bool,
    pub source_flags: u16,
    /// Face has negligible area and cannot be emitted as triangles.
    pub degenerate: bool,
}

/// Independent triangles sharing a material. Winding faces empty space.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialSoup {
    pub material: String,
    /// Index in the source BSP's material table.
    pub material_index: u16,
    pub triangles: Vec<[[f32; 3]; 3]>,
}

/// Invented geometry for developing the import route, not E10 geometry.
/// The square floor faces upward; three walls face into the room.
pub fn stand_in() -> Scenario {
    let quad = |a, b, c, d| vec![[a, b, c], [a, c, d]];
    let mut triangles = quad(
        [-5.0, -5.0, 0.0],
        [5.0, -5.0, 0.0],
        [5.0, 5.0, 0.0],
        [-5.0, 5.0, 0.0],
    );
    triangles.extend(quad(
        [-5.0, -5.0, 0.0],
        [-5.0, 5.0, 0.0],
        [-5.0, 5.0, 3.0],
        [-5.0, -5.0, 3.0],
    ));
    triangles.extend(quad(
        [5.0, 5.0, 0.0],
        [5.0, -5.0, 0.0],
        [5.0, -5.0, 3.0],
        [5.0, 5.0, 3.0],
    ));
    triangles.extend(quad(
        [-5.0, 5.0, 0.0],
        [5.0, 5.0, 0.0],
        [5.0, 5.0, 3.0],
        [-5.0, 5.0, 3.0],
    ));
    Scenario {
        bsps: vec![Bsp {
            name: "stand_in".into(),
            materials: vec![MaterialSoup {
                material: "placeholder".into(),
                material_index: 0,
                triangles,
            }],
            collision: None,
            instances: Vec::new(),
            instance_definitions: Vec::new(),
            instance_trees: Vec::new(),
            losses: Vec::new(),
        }],
        player_start: [0.0, 0.0, 0.5],
    }
}

/// Compile one BSP's triangles to the currently supported retail collision
/// layout. Collision retains the compiler's limits until wide collision is
/// admitted by the game. The report names any polygons the compiler drops.
pub fn compile_collision(bsp: &Bsp) -> collision_build::Result<collision_build::Compiled> {
    let mut polygons = Vec::new();
    if let Some(faces) = &bsp.collision {
        for face in faces {
            // Pathfinding-only surfaces are not physical; Halo 2 has no slip
            // flag. `gray_box` records both counts in `Bsp::losses`.
            if face.source_flags & 0x100 != 0 || face.degenerate {
                continue;
            }
            let mut polygon =
                collision_build::Polygon::new(face.points.clone(), face.material_index);
            polygon.flags = (face.source_flags & 0x3f) as u8;
            if face.two_sided {
                polygon = polygon.two_sided();
            }
            polygons.push(polygon);
        }
    } else {
        for material in &bsp.materials {
            let material_index = material.material_index;
            polygons.extend(
                material.triangles.iter().map(|triangle| {
                    collision_build::Polygon::new(triangle.to_vec(), material_index)
                }),
            );
        }
    }
    let opts = collision_build::Options {
        weld: 1e-6,
        limits: collision_build::Limits::STRUCTURE,
        ..Default::default()
    };
    collision_build::build_with(&polygons, &opts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stand_in_collision_stops_a_downward_trace() {
        let source = stand_in();
        let compiled = compile_collision(&source.bsps[0]).expect("compile stand-in collision");
        assert!(compiled.report.dropped.is_empty());
        let trace =
            collision_build::query::vector(&compiled.bsp, [0.2, 0.1, 1.0], [0.2, 0.1, -1.0]);
        let hit = trace.hit.expect("floor hit");
        assert!((hit.t - 0.5).abs() < 0.001);
    }

    #[test]
    fn source_collision_is_independent_of_drawn_triangles() {
        let mut bsp = stand_in().bsps.remove(0);
        bsp.collision = Some(vec![CollisionFace {
            points: vec![
                [-2., -2., -2.],
                [2., -2., -2.],
                [2., 2., -2.],
                [-2., 2., -2.],
            ],
            material_index: 0,
            two_sided: false,
            source_flags: 0,
            degenerate: false,
        }]);
        let compiled = compile_collision(&bsp).unwrap();
        assert!(compiled.report.dropped.is_empty());
        let hit = collision_build::query::vector(&compiled.bsp, [0.2, 0.1, 1.], [0.2, 0.1, -3.])
            .hit
            .unwrap();
        assert!((hit.t - 0.75).abs() < 0.001);
    }

    #[test]
    fn stand_in_render_round_trips_through_host_reader() {
        let source = stand_in();
        let limits = level_geo::GeoLimits {
            section_parts: 256,
            ..level_geo::GeoLimits::RETAIL
        };
        let bytes = wide_render_block(&source.bsps[0], &limits).unwrap();
        let sections = level_geo::wgeo::decode_render(&bytes, &limits).unwrap();
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].vertex_count, 24);
        assert_eq!(sections[0].indices, (0..24).collect::<Vec<_>>());
        assert_eq!(sections[0].parts[0].material, 0);
        assert_eq!(&sections[0].streams[0].data[..4], &(-5.0f32).to_le_bytes());
    }

    #[test]
    fn render_refuses_input_over_declared_limits() {
        let source = stand_in();
        let limits = level_geo::GeoLimits {
            section_vertices: 23,
            ..level_geo::GeoLimits::RETAIL
        };
        assert!(wide_render_block(&source.bsps[0], &limits).is_err());
    }

    #[test]
    fn wide_render_keeps_indices_past_retail_width() {
        let triangle = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let bsp = Bsp {
            name: "large".into(),
            collision: None,
            instances: Vec::new(),
            instance_definitions: Vec::new(),
            instance_trees: Vec::new(),
            losses: Vec::new(),
            materials: vec![MaterialSoup {
                material: "placeholder".into(),
                material_index: 0,
                triangles: vec![triangle; 22_000],
            }],
        };
        let limits = level_geo::GeoLimits {
            section_vertices: 66_000,
            section_indices: 66_000,
            section_parts: 256,
            ..level_geo::GeoLimits::RETAIL
        };
        let block = wide_render_block(&bsp, &limits).unwrap();
        let sections = level_geo::wgeo::decode_render(&block, &limits).unwrap();
        assert_eq!(sections[0].indices.last(), Some(&65_999));
    }

    #[test]
    fn render_twin_retains_retail_collision_and_mopp() {
        use map::build::{Block, BspField, FixupKind, TagPayload, TagSet};
        use map::{CacheType, FourCC, Map};
        use std::io::Cursor;

        let mut set = TagSet::new(CacheType::Multiplayer, "standin", "invented\\standin");
        for g in [b"matg", b"scnr", b"sbsp", b"ltmp", b"shad"] {
            set.add_group(FourCC(*g), None, None);
        }
        set.strings = vec![Some(String::new())];
        let globals = set
            .add_tag(
                FourCC(*b"matg"),
                "globals\\globals",
                TagPayload::Built(Block::zeroed(0x40)),
            )
            .unwrap();
        let scenario = set
            .add_tag(FourCC(*b"scnr"), "invented\\standin", TagPayload::Empty)
            .unwrap();
        let sbsp = set
            .add_tag(FourCC(*b"sbsp"), "invented\\standin", TagPayload::Empty)
            .unwrap();
        let ltmp = set
            .add_tag(FourCC(*b"ltmp"), "invented\\standin", TagPayload::Empty)
            .unwrap();
        let shader = set
            .add_tag(
                FourCC(*b"shad"),
                "invented\\placeholder",
                TagPayload::Built(Block::zeroed(0x40)),
            )
            .unwrap();
        let mut fixture = stand_in();
        fixture.bsps[0]
            .instance_definitions
            .push(vec![CollisionFace {
                points: vec![[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]],
                material_index: 0,
                two_sided: false,
                source_flags: 0,
                degenerate: false,
            }]);
        fixture.bsps[0].instances.push(Instance {
            scale: 2.,
            basis: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            position: [1., 0., 0.],
            definition: 0,
            mesh: 0,
            compression: 0,
            collidable: true,
        });
        let section = write_structure(&fixture.bsps[0], &mut set, sbsp, ltmp, &[shader], &[0])
            .unwrap()
            .section;
        let mut descriptor = Block::zeroed(0x44);
        for (at, field) in [
            (0, BspField::FileOffset),
            (4, BspField::Size),
            (8, BspField::Address),
        ] {
            descriptor.fixup(at, FixupKind::Bsp { section, field });
        }
        descriptor.tag_id(0x14, sbsp).tag_id(0x1c, ltmp);
        let mut scen = Block::zeroed(0x3e0);
        scen.block(0x210, 1, descriptor);
        set.tag_mut(scenario).unwrap().payload = TagPayload::Built(scen);
        set.scenario = scenario;
        set.globals = globals;
        let (bytes, _) = set.build().unwrap();
        let mut source = Map::from_reader(Cursor::new(bytes)).unwrap();
        let original = source.read_tag_bytes(sbsp).unwrap();
        let twin = widen_render_map_with_geometry(&mut source, &fixture.bsps).unwrap();
        struct Raw(Vec<u8>);
        impl tags::geometry::RawSource for Raw {
            fn read_raw(&mut self, p: map::RawPointer, size: u32) -> tags::Result<Vec<u8>> {
                if p.file != map::ResourceFile::Local {
                    return Err(tags::Error::MissingResource(p.file));
                }
                let start = p.offset as usize;
                Ok(self.0[start..start + size as usize].to_vec())
            }
        }
        let mut raw = Raw(twin.bytes.clone());
        let mut map = Map::from_reader(Cursor::new(twin.bytes)).unwrap();
        map.validate_checksum().unwrap();
        let geo = level_geo::store::structure_geo(&mut map, &mut raw, sbsp)
            .unwrap()
            .unwrap();
        assert_eq!(geo.sections[0].vertex_count, 24);
        let payload = map.read_tag_bytes(sbsp).unwrap();
        let word = |p: &[u8], at: usize| u32::from_le_bytes(p[at..at + 4].try_into().unwrap());
        assert_eq!(word(&payload, 0x14), 1);
        assert_eq!(word(&payload, 0x1e0), word(&original, 0x1e0));
        assert_ne!(word(&payload, 0x1e0), 0);
        assert_eq!(word(&payload, 0x138), 1, "one instance definition");
        assert_eq!(word(&payload, 0x140), 1, "one instance placement");
        let address = map.tag(sbsp).unwrap().location.unwrap().address;
        let at = (word(&payload, 0x18) - address) as usize;
        let collision = tags::collision::Bsp::decode_blocks(&payload, address, at).unwrap();
        assert!(
            collision_build::query::vector(&collision, [0.2, 0.1, 1.0], [0.2, 0.1, -1.0])
                .hit
                .is_some()
        );
        let mut large = fixture.bsps.remove(0);
        large.materials[0].triangles = vec![large.materials[0].triangles[0]; 22_000];
        let large_twin = widen_render_map_with_geometry(&mut source, &[large]).unwrap();
        let mut raw = Raw(large_twin.bytes.clone());
        let mut large_map = Map::from_reader(Cursor::new(large_twin.bytes)).unwrap();
        let geo = level_geo::store::structure_geo(&mut large_map, &mut raw, sbsp)
            .unwrap()
            .unwrap();
        assert_eq!(geo.sections[0].indices.last(), Some(&65_999));
    }
}

/// Lower a triangle soup directly into one wide render section. Vertices are
/// independent, so each face gets a flat normal. UVs are placeholders until
/// the source's material and vertex data are decoded.
pub fn wide_render(bsp: &Bsp) -> Result<level_geo::render::WideSection, String> {
    use level_geo::render::{WidePart, WideSection, WideStream, WideSubpart};
    use tags::geometry::{PART_FLAG_TRIANGLE_LIST, VertexKind};

    let mut positions = Vec::new();
    let mut texcoords = Vec::new();
    let mut frames = Vec::new();
    let mut indices = Vec::new();
    let mut parts = Vec::new();
    let mut subparts = Vec::new();
    for soup in &bsp.materials {
        let material = soup.material_index;
        if material == u16::MAX {
            return Err("material index 65535 is reserved".into());
        }
        if soup.triangles.is_empty() {
            continue;
        }
        let first = u32::try_from(indices.len()).map_err(|_| "too many indices".to_owned())?;
        let part = u32::try_from(parts.len()).map_err(|_| "too many parts".to_owned())?;
        for triangle in &soup.triangles {
            if !triangle.iter().flatten().all(|v| v.is_finite()) {
                return Err("non-finite vertex".into());
            }
            let a = std::array::from_fn::<_, 3, _>(|i| triangle[1][i] - triangle[0][i]);
            let b = std::array::from_fn::<_, 3, _>(|i| triangle[2][i] - triangle[0][i]);
            let normal = [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ];
            let len = normal.iter().map(|x| x * x).sum::<f32>().sqrt();
            if !len.is_finite() || len <= 1e-10 {
                return Err("degenerate triangle".into());
            }
            let normal = normal.map(|x| x / len);
            let alen = a.iter().map(|x| x * x).sum::<f32>().sqrt();
            let tangent = a.map(|x| x / alen);
            let binormal = [
                normal[1] * tangent[2] - normal[2] * tangent[1],
                normal[2] * tangent[0] - normal[0] * tangent[2],
                normal[0] * tangent[1] - normal[1] * tangent[0],
            ];
            for vertex in triangle {
                let index =
                    u32::try_from(indices.len()).map_err(|_| "too many vertices".to_owned())?;
                indices.push(index);
                for x in vertex {
                    positions.extend(x.to_le_bytes());
                }
                for x in [vertex[0], vertex[1]] {
                    texcoords.extend(x.to_le_bytes());
                }
                for x in [normal, binormal, tangent] {
                    frames.extend(pack_normal(x).to_le_bytes());
                }
            }
        }
        let end = u32::try_from(indices.len()).map_err(|_| "too many indices".to_owned())?;
        let count = end - first;
        parts.push(WidePart {
            kind: 2,
            flags: PART_FLAG_TRIANGLE_LIST | 3,
            material,
            first_index: first,
            index_count: count,
            first_subpart: part,
            subpart_count: 1,
            raw: Vec::new(),
        });
        subparts.push(WideSubpart {
            first_index: first,
            index_count: count,
            unknown_4: u16::MAX,
            part,
        });
    }
    let vertex_count = u32::try_from(indices.len()).map_err(|_| "too many vertices".to_owned())?;
    let streams = vec![
        WideStream {
            slot: 0,
            kind: VertexKind::Position,
            type_id: 1,
            stride: 12,
            data: positions,
        },
        WideStream {
            slot: 1,
            kind: VertexKind::Texcoord,
            type_id: 0x18,
            stride: 8,
            data: texcoords,
        },
        WideStream {
            slot: 2,
            kind: VertexKind::TangentFrame,
            type_id: 0x1b,
            stride: 12,
            data: frames,
        },
    ];
    Ok(WideSection {
        vertex_count,
        streams,
        indices,
        parts,
        subparts,
        opaque_vertices: vertex_count,
    })
}

/// Encode a render block and verify it against the host reader and limits.
/// This is only the raw block; the importer must supply the matching `sbsp`
/// part table, a `wgeo` root, and the level's collision and metadata.
pub fn wide_render_block(bsp: &Bsp, limits: &level_geo::GeoLimits) -> Result<Vec<u8>, String> {
    let triangles = bsp.materials.iter().try_fold(0usize, |n, soup| {
        n.checked_add(soup.triangles.len())
            .ok_or("triangle count overflow")
    })?;
    let vertices = triangles.checked_mul(3).ok_or("vertex count overflow")?;
    let parts = bsp
        .materials
        .iter()
        .filter(|soup| !soup.triangles.is_empty())
        .count();
    if vertices > limits.section_vertices as usize || vertices > limits.section_indices as usize {
        return Err(format!(
            "{vertices} vertices and indices exceed section limits ({}, {})",
            limits.section_vertices, limits.section_indices
        ));
    }
    if parts > limits.section_parts.min(256) as usize {
        return Err(format!(
            "{parts} parts exceed section limit {}",
            limits.section_parts.min(256)
        ));
    }
    let section = wide_render(bsp)?;
    let block = level_geo::wgeo::encode_render(&[section]);
    if block.len() > level_geo::store::MAX_RENDER_BLOCK as usize {
        return Err("render block exceeds the host read budget".into());
    }
    level_geo::wgeo::decode_render(&block, limits).map_err(|e| e.to_string())?;
    Ok(block)
}

fn instance_physics(
    bsp: &Bsp,
) -> Result<
    (
        h1_convert::instances::Instances<tags::collision::Bsp>,
        Vec<String>,
    ),
    String,
> {
    use h1_convert::instances::{Definition, Instances, Placement};
    let mut out = Instances {
        definitions: Vec::new(),
        placements: Vec::new(),
    };
    let mut mapped = std::collections::BTreeMap::<(usize, u32), i16>::new();
    let mut losses = Vec::new();
    for (index, p) in bsp.instances.iter().enumerate() {
        if !p.collidable {
            continue;
        }
        if p.scale <= 0.0 {
            return Err(format!("instance {index}: nonpositive scale"));
        }
        let source = usize::try_from(p.definition)
            .ok()
            .and_then(|i| bsp.instance_definitions.get(i))
            .ok_or_else(|| format!("instance {index}: invalid definition {}", p.definition))?;
        if source
            .iter()
            .all(|face| face.source_flags & 0x100 != 0 || face.degenerate)
        {
            continue;
        }
        let key = (p.definition as usize, p.scale.to_bits());
        let def = if let Some(&id) = mapped.get(&key) {
            id
        } else {
            let id = i16::try_from(out.definitions.len())
                .map_err(|_| "instance definitions exceed 32768")?;
            let mut faces = source.clone();
            for f in &mut faces {
                for point in &mut f.points {
                    for coordinate in point {
                        *coordinate *= p.scale;
                    }
                }
            }
            let synthetic = Bsp {
                name: bsp.name.clone(),
                materials: Vec::new(),
                collision: Some(faces),
                instances: Vec::new(),
                instance_definitions: Vec::new(),
                instance_trees: Vec::new(),
                losses: Vec::new(),
            };
            let direct = bsp
                .instance_trees
                .get(key.0)
                .filter(|_| source.iter().all(|f| f.source_flags & 0x100 == 0));
            let compiled = if let Some(tree) = direct {
                let mut tree = tree.clone();
                for v in &mut tree.vertices {
                    v.point = v.point.map(|x| x * p.scale);
                }
                for plane in &mut tree.planes {
                    plane.0[3] *= p.scale;
                }
                for node in &mut tree.nodes_2d {
                    node.plane[2] *= p.scale;
                }
                collision_build::Compiled {
                    bsp: tree,
                    surface_source: Vec::new(),
                    report: Default::default(),
                }
            } else {
                match compile_collision(&synthetic) {
                    Ok(c) => c,
                    Err(collision_build::Error::Overlap { .. }) => {
                        let mut polygons: Vec<_> = synthetic
                            .collision
                            .as_ref()
                            .unwrap()
                            .iter()
                            .filter(|f| f.source_flags & 0x100 == 0 && !f.degenerate)
                            .map(|f| {
                                let mut p = collision_build::Polygon::new(
                                    f.points.clone(),
                                    f.material_index,
                                );
                                p.flags = (f.source_flags & 0x3f) as u8;
                                p
                            })
                            .collect();
                        let mut result = None;
                        for _ in 0..3 {
                            let disjoint = collision_build::disjoint::disjoint(&polygons);
                            losses.push(format!("instance definition {}: {} overlapping polygons cut and {} covered polygons omitted", p.definition, disjoint.cut.len(), disjoint.covered.len()));
                            polygons = disjoint.polygons;
                            match collision_build::build_with(
                                &polygons,
                                &collision_build::Options {
                                    weld: 1e-6,
                                    limits: collision_build::Limits::STRUCTURE,
                                    ..Default::default()
                                },
                            ) {
                                Ok(c) => {
                                    result = Some(c);
                                    break;
                                }
                                Err(collision_build::Error::Overlap { .. }) => continue,
                                Err(e) => {
                                    return Err(format!(
                                        "instance definition {} after disjoint: {e}",
                                        p.definition
                                    ));
                                }
                            }
                        }
                        result.ok_or_else(|| format!("instance definition {}: overlapping collision polygons remain after disjoint", p.definition))?
                    }
                    Err(e) => return Err(format!("instance definition {}: {e}", p.definition)),
                }
            };
            if !compiled.report.dropped.is_empty() {
                losses.push(format!(
                    "instance definition {}: collision compiler dropped {} negligible polygons",
                    p.definition,
                    compiled.report.dropped.len()
                ));
            }
            if compiled.bsp.surfaces.len() >= 0x2000 {
                return Err(format!(
                    "instance definition {}: {} surfaces exceed the 8191 Havok instance key limit",
                    p.definition,
                    compiled.bsp.surfaces.len()
                ));
            }
            let (centre, half) = collision_build::coll::bsp_box(&compiled.bsp);
            let radius = half.iter().map(|x| x * x).sum::<f32>().sqrt().max(0.001);
            out.definitions.push(Definition {
                checksum: 0,
                centre,
                radius,
                collision: compiled.bsp,
            });
            mapped.insert(key, id);
            id
        };
        if out.placements.len() >= 0x1_0000 {
            return Err("collidable instance placements exceed 65536".into());
        }
        let d = &out.definitions[def as usize];
        let centre = std::array::from_fn(|axis| {
            p.position[axis]
                + d.centre[0] * p.basis[0][axis]
                + d.centre[1] * p.basis[1][axis]
                + d.centre[2] * p.basis[2][axis]
        });
        out.placements.push(Placement {
            scale: 1.0,
            basis: p.basis,
            position: p.position,
            definition: def,
            collidable: true,
            sphere: (centre, d.radius),
        });
    }
    Ok((out, losses))
}

/// The BSP section index and named collision conversion losses.
#[derive(Debug)]
pub struct StructureWritten {
    pub section: usize,
    pub losses: Vec<String>,
}

/// Write a retail-collision structure into an importer's tag set. The caller
/// supplies one placeholder shader and global material per source material
/// index. Once the scenario map is assembled, `widen_render_map` moves its
/// render geometry to wgeo while leaving this collision and its MOPP intact.
/// This route retains retail collision limits.
pub fn write_structure(
    bsp: &Bsp,
    set: &mut map::build::TagSet,
    sbsp: map::TagId,
    ltmp: map::TagId,
    shaders: &[map::TagId],
    globals: &[u16],
) -> Result<StructureWritten, String> {
    use h1_convert::structure::{self, Mesh, Sound, Structure, Templates, Vertex};
    if shaders.len() != globals.len() || shaders.is_empty() {
        return Err("shader and global material tables must be equally sized and nonempty".into());
    }
    if bsp
        .materials
        .iter()
        .any(|m| usize::from(m.material_index) >= shaders.len())
    {
        return Err("source material index outside the placeholder table".into());
    }
    if bsp.collision.as_ref().is_some_and(|faces| {
        faces
            .iter()
            .any(|f| usize::from(f.material_index) >= globals.len())
    }) {
        return Err("collision material index outside the placeholder table".into());
    }
    if bsp
        .instance_definitions
        .iter()
        .flatten()
        .any(|f| usize::from(f.material_index) >= globals.len())
    {
        return Err("instance collision material index outside the placeholder table".into());
    }
    // The guest needs a part table and accurate cluster bounds, not its own
    // copy of the full mesh. A few source triangles per material preserve
    // those bounds; the complete mesh replaces the twin's render block.
    let mut seen = std::collections::BTreeSet::new();
    let mut seed = Bsp {
        name: bsp.name.clone(),
        materials: Vec::new(),
        collision: None,
        instances: Vec::new(),
        instance_definitions: Vec::new(),
        instance_trees: Vec::new(),
        losses: Vec::new(),
    };
    for soup in &bsp.materials {
        if !seen.insert(soup.material_index) {
            return Err("a material index occurs in more than one soup".into());
        }
        if soup.triangles.is_empty() {
            continue;
        }
        let mut selected = vec![0usize];
        for axis in 0..3 {
            for largest in [false, true] {
                let mut best = (
                    0usize,
                    if largest {
                        f32::NEG_INFINITY
                    } else {
                        f32::INFINITY
                    },
                );
                for (i, triangle) in soup.triangles.iter().enumerate() {
                    for point in triangle {
                        if !point[axis].is_finite() {
                            return Err("non-finite vertex".into());
                        }
                        if (largest && point[axis] > best.1) || (!largest && point[axis] < best.1) {
                            best = (i, point[axis]);
                        }
                    }
                }
                selected.push(best.0);
            }
        }
        let bounds =
            h1_convert::structure::bounds(selected.iter().flat_map(|&i| soup.triangles[i]));
        let centre =
            std::array::from_fn::<_, 3, _>(|axis| (bounds[2 * axis] + bounds[2 * axis + 1]) / 2.0);
        let mut farthest = (0usize, -1.0f32);
        for (i, triangle) in soup.triangles.iter().enumerate() {
            for point in triangle {
                let distance = (0..3)
                    .map(|axis| (point[axis] - centre[axis]).powi(2))
                    .sum::<f32>();
                if distance > farthest.1 {
                    farthest = (i, distance);
                }
            }
        }
        selected.push(farthest.0);
        selected.sort_unstable();
        selected.dedup();
        seed.materials.push(MaterialSoup {
            material: soup.material.clone(),
            material_index: soup.material_index,
            triangles: selected.into_iter().map(|i| soup.triangles[i]).collect(),
        });
    }
    let wide = wide_render(&seed)?;
    let f32_at = |data: &[u8], at: usize| f32::from_le_bytes(data[at..at + 4].try_into().unwrap());
    let u32_at = |data: &[u8], at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
    let mut meshes = Vec::new();
    let mut materials = Vec::new();
    for part in &wide.parts {
        let start = part.first_index as usize;
        let end = start + part.index_count as usize;
        let mut vertices = Vec::with_capacity(end - start);
        for i in start..end {
            let pos = &wide.streams[0].data;
            let uv = &wide.streams[1].data;
            let frame = &wide.streams[2].data;
            let frame = [
                u32_at(frame, i * 12),
                u32_at(frame, i * 12 + 4),
                u32_at(frame, i * 12 + 8),
            ];
            vertices.push(Vertex {
                position: [
                    f32_at(pos, i * 12),
                    f32_at(pos, i * 12 + 4),
                    f32_at(pos, i * 12 + 8),
                ],
                texcoord: [f32_at(uv, i * 8), f32_at(uv, i * 8 + 4)],
                frame,
                lightmap: [0.0; 2],
                incident: frame[0],
            });
        }
        let triangles = (0..vertices.len() as u32 / 3)
            .map(|i| [3 * i, 3 * i + 1, 3 * i + 2])
            .collect();
        meshes.push(Mesh {
            shader: String::new(),
            page: None,
            cluster: 0,
            vertices,
            triangles,
        });
        materials.push(part.material);
    }
    let sections = structure::pack(&meshes, &materials);
    // Splitting a cluster without source visibility and leaf assignments
    // would silently make collision and visibility disagree.
    if sections.len() != 1 {
        return Err(
            "geometry needs more than one retail section; cluster partition is not implemented"
                .into(),
        );
    }
    let compiled = compile_collision(bsp).map_err(|e| e.to_string())?;
    let mut losses = bsp.losses.clone();
    if !compiled.report.dropped.is_empty() {
        losses.push(format!(
            "structure collision compiler dropped {} negligible polygons",
            compiled.report.dropped.len()
        ));
    }
    let (instances, instance_losses) = instance_physics(bsp)?;
    losses.extend(instance_losses);
    let mopp = instances
        .level_mopp(&compiled.bsp)
        .map_err(|e| e.to_string())?;
    let mut templates = Templates::default();
    for (&shader, &global) in shaders.iter().zip(globals) {
        let mut head = [0u8; 16];
        head[4..8].copy_from_slice(&map::TagId::NULL.0.to_le_bytes());
        head[8..12].copy_from_slice(&map::FourCC(*b"shad").as_u32().to_le_bytes());
        head[12..16].copy_from_slice(&shader.0.to_le_bytes());
        templates.material_heads.push(head);
        templates.part_kinds.push(structure::PART_KIND);
        let mut row = [0u8; structure::COLLISION_MATERIAL];
        row[4..8].copy_from_slice(&map::TagId::NULL.0.to_le_bytes());
        row[8..10].copy_from_slice(&global.to_le_bytes());
        row[10..12].copy_from_slice(&(-1i16).to_le_bytes());
        row[12..16].copy_from_slice(&map::FourCC(*b"shad").as_u32().to_le_bytes());
        row[16..20].copy_from_slice(&shader.0.to_le_bytes());
        templates.collision_materials.push(row);
    }
    let material_table: Vec<usize> = (0..shaders.len()).collect();
    let bounds = sections[0].bounds();
    let sound = Sound::default();
    let visibility = h1_convert::clusters::Visibility::default();
    let section = Structure {
        collision: &compiled.bsp,
        collision_materials: shaders.len(),
        sections: &sections,
        materials: &material_table,
        bounds,
        vehicle_limits: (0.0, 0.0),
        mopp: &mopp,
        checksum: 0,
        templates: &templates,
        lightmap_bitmap: map::TagId::NULL,
        sound: &sound,
        visibility: &visibility,
        atmosphere: &[],
    }
    .write(set, sbsp, ltmp)
    .map_err(|e| e.to_string())?;
    let root = match set.tag_mut(sbsp).map(|t| &mut t.payload) {
        Some(map::build::TagPayload::Built(root)) => root,
        _ => return Err("structure writer left no sbsp".into()),
    };
    let placements = (0..instances.placements.len()).map(|i| i as u16).collect();
    instances
        .write_instances(root, map::TagId::NULL, &[placements])
        .map_err(|e| e.to_string())?;
    Ok(StructureWritten { section, losses })
}

/// Widen an assembled map's seed sections, retaining retail collision.
fn widen_render_map<R: std::io::Read + std::io::Seek>(
    map: &mut map::Map<R>,
) -> Result<level_geo::twin::Twin, String> {
    level_geo::twin::write(map, None).map_err(|e| e.to_string())
}

/// Replace the render-only twin's seed sections with full 32-bit geometry.
/// `bsps` is ordered by the scenario's structure slots. The guest part
/// tables and retail collision must have been built for the same sources.
pub fn widen_render_map_with_geometry<R: std::io::Read + std::io::Seek>(
    map: &mut map::Map<R>,
    bsps: &[impl std::borrow::Borrow<Bsp>],
) -> Result<level_geo::twin::Twin, String> {
    use map::build::{Block, RawRef, TagPayload, TagSet};
    use std::io::Cursor;

    let mut twin = widen_render_map(map)?;
    if twin.structures.len() != bsps.len() {
        return Err("one source BSP per structure is required".into());
    }
    let mut widened =
        map::Map::from_reader(Cursor::new(twin.bytes.clone())).map_err(|e| e.to_string())?;
    let tags: Vec<_> = widened
        .tags()
        .iter()
        .filter(|t| t.group.0 == level_geo::wgeo::GROUP)
        .map(|t| t.id)
        .collect();
    if tags.len() != bsps.len() {
        return Err("wide tag count does not match structures".into());
    }
    let mut replacements = Vec::new();
    for id in tags {
        let bytes = widened.read_tag_bytes(id).map_err(|e| e.to_string())?;
        let mut root = level_geo::wgeo::Root::decode(&bytes).map_err(|e| e.to_string())?;
        let slot = root.structure as usize;
        let bsp = bsps
            .get(slot)
            .ok_or("wide tag names an unknown structure slot")?;
        let section = wide_render(bsp.borrow())?;
        let pointer =
            map::RawPointer::decode(root.render.offset).ok_or("twin has no render pointer")?;
        if pointer.file != map::ResourceFile::Local {
            return Err("twin render is not local".into());
        }
        let start = pointer.offset as usize;
        let end = start
            .checked_add(root.render.size as usize)
            .ok_or("twin render range overflow")?;
        let old = twin
            .bytes
            .get(start..end)
            .ok_or("twin render range out of bounds")?;
        let mut old =
            level_geo::wgeo::decode_render(old, &root.limits).map_err(|e| e.to_string())?;
        if old.is_empty()
            || old[0]
                .parts
                .iter()
                .map(|p| p.material)
                .ne(section.parts.iter().map(|p| p.material))
        {
            return Err("wide geometry does not match the guest part table".into());
        }
        let count = u32::try_from(section.indices.len()).map_err(|_| "too many indices")?;
        let vertices = section.vertex_count;
        root.limits.section_vertices = root.limits.section_vertices.max(section.vertex_count);
        root.limits.section_indices = root.limits.section_indices.max(count);
        root.limits.section_parts = 256;
        if section.parts.len() > 256 {
            return Err("wide section exceeds 256 parts".into());
        }
        old[0] = section;
        let block = level_geo::wgeo::encode_render(&old);
        if block.len() > level_geo::store::MAX_RENDER_BLOCK as usize {
            return Err("render block exceeds the host read budget".into());
        }
        level_geo::wgeo::decode_render(&block, &root.limits).map_err(|e| e.to_string())?;
        root.render.size = u32::try_from(block.len()).map_err(|_| "render block past 4 GiB")?;
        root.render.offset = 0;
        replacements.push((id, slot, root, block, vertices, count));
    }
    let mut set = TagSet::from_map(&mut widened).map_err(|e| e.to_string())?;
    if set.cache_type == map::CacheType::Campaign {
        set.file_size_limit = Some(u64::from(map::writer::NATIVE_STORE_CAMPAIGN_FILE_LIMIT));
    }
    for (id, slot, root, block, vertices, indices) in replacements {
        let raw = set.add_raw(block, 0x200);
        let mut data = Block::new(root.encode());
        data.raw(level_geo::wgeo::RAW[0].2 as u32, RawRef::Local(raw));
        set.tag_mut(id).ok_or("wide tag disappeared")?.payload = TagPayload::Built(data);
        twin.structures[slot].vertices = u64::from(vertices);
        twin.structures[slot].indices = u64::from(indices);
        twin.structures[slot].render_bytes = root.render.size as usize;
    }
    let (bytes, layout) = set.build().map_err(|e| e.to_string())?;
    twin.bytes = bytes;
    twin.checksum = layout.checksum;
    Ok(twin)
}

// Signed normalized 11:11:10, the structure vertex tangent frame format.
fn pack_normal(v: [f32; 3]) -> u32 {
    let word = |x: f32, bits: u32| -> u32 {
        let max = (1i32 << (bits - 1)) - 1;
        ((x.clamp(-1.0, 1.0) * max as f32).round() as i32 as u32) & ((1 << bits) - 1)
    };
    word(v[0], 11) | (word(v[1], 11) << 11) | (word(v[2], 10) << 22)
}
