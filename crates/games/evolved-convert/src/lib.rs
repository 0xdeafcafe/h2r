//! Parser-independent scenario geometry input for Campaign Evolved.
//!
//! This is plain source data, not a loaded `sbsp` or a `wgeo` tag. The
//! stand-in exists to develop the conversion route before tag decoding.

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
        }],
        player_start: [0.0, 0.0, 0.5],
    }
}

/// Compile one BSP's triangles to the currently supported retail collision
/// layout. Collision retains the compiler's limits until wide collision is
/// admitted by the game. The report names any polygons the compiler drops.
pub fn compile_collision(bsp: &Bsp) -> collision_build::Result<collision_build::Compiled> {
    let mut polygons = Vec::new();
    for material in &bsp.materials {
        let material_index = material.material_index;
        polygons.extend(
            material
                .triangles
                .iter()
                .map(|triangle| collision_build::Polygon::new(triangle.to_vec(), material_index)),
        );
    }
    let opts = collision_build::Options {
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
    fn stand_in_render_round_trips_through_host_reader() {
        let source = stand_in();
        let limits = level_geo::GeoLimits { section_parts: 256, ..level_geo::GeoLimits::RETAIL };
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
        let limits = level_geo::GeoLimits { section_vertices: 23, ..level_geo::GeoLimits::RETAIL };
        assert!(wide_render_block(&source.bsps[0], &limits).is_err());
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
        n.checked_add(soup.triangles.len()).ok_or("triangle count overflow")
    })?;
    let vertices = triangles.checked_mul(3).ok_or("vertex count overflow")?;
    let parts = bsp.materials.iter().filter(|soup| !soup.triangles.is_empty()).count();
    if vertices > limits.section_vertices as usize || vertices > limits.section_indices as usize {
        return Err(format!("{vertices} vertices and indices exceed section limits ({}, {})", limits.section_vertices, limits.section_indices));
    }
    if parts > limits.section_parts.min(256) as usize {
        return Err(format!("{parts} parts exceed section limit {}", limits.section_parts.min(256)));
    }
    let section = wide_render(bsp)?;
    let block = level_geo::wgeo::encode_render(&[section]);
    level_geo::wgeo::decode_render(&block, limits).map_err(|e| e.to_string())?;
    Ok(block)
}

// Signed normalized 11:11:10, the structure vertex tangent frame format.
fn pack_normal(v: [f32; 3]) -> u32 {
    let word = |x: f32, bits: u32| -> u32 {
        let max = (1i32 << (bits - 1)) - 1;
        ((x.clamp(-1.0, 1.0) * max as f32).round() as i32 as u32) & ((1 << bits) - 1)
    };
    word(v[0], 11) | (word(v[1], 11) << 11) | (word(v[2], 10) << 22)
}
