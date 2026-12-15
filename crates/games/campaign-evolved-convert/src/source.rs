//! Conversion from decoded Campaign Evolved BSP records.

use crate::{Bsp, CollisionFace, Instance, MaterialSoup};

/// The subset of the promised parser's `Struct` accessors used here.
pub trait Fields: Sized {
    fn block(&self, name: &str) -> Option<&[Self]>;
    fn structure(&self, name: &str) -> Option<&Self>;
    fn integer(&self, name: &str) -> Option<i64>;
    fn real(&self, name: &str) -> Option<f32>;
    fn flags(&self, name: &str) -> Option<u64>;
    fn point3(&self, name: &str) -> Option<[f32; 3]>;
    fn plane3(&self, name: &str) -> Option<[f32; 4]>;
    fn plane2(&self, name: &str) -> Option<[f32; 3]>;
    fn reference_path(&self, name: &str) -> Option<&str>;
}

impl Fields for campaign_evolved_tags::Struct {
    fn block(&self, n: &str) -> Option<&[Self]> {
        self.block(n)
    }
    fn structure(&self, n: &str) -> Option<&Self> {
        self.structure(n)
    }
    fn integer(&self, n: &str) -> Option<i64> {
        self.integer(n)
    }
    fn real(&self, n: &str) -> Option<f32> {
        self.real(n)
    }
    fn flags(&self, n: &str) -> Option<u64> {
        self.flags(n)
    }
    fn point3(&self, n: &str) -> Option<[f32; 3]> {
        self.point3(n)
    }
    fn plane3(&self, n: &str) -> Option<[f32; 4]> {
        match self.get(n) {
            Some(campaign_evolved_tags::Value::Plane3(p)) => Some(*p),
            _ => None,
        }
    }
    fn plane2(&self, n: &str) -> Option<[f32; 3]> {
        match self.get(n) {
            Some(campaign_evolved_tags::Value::Plane2(p)) => Some(*p),
            _ => None,
        }
    }
    fn reference_path(&self, n: &str) -> Option<&str> {
        self.reference(n).map(|r| r.path.as_str())
    }
}

fn index<T: Fields>(s: &T, name: &str) -> Result<usize, String> {
    s.integer(name)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| format!("missing or negative {name}"))
}

/// Convert an invented or decoded single-cluster BSP's uncompressed raw
/// triangle-list meshes. Other layouts are refused until they are decoded;
/// this does not treat render triangles as source collision.
pub fn from_fields<T: Fields>(name: &str, root: &T) -> Result<Bsp, String> {
    let clusters = root.block("clusters").ok_or("missing clusters")?;
    if clusters.len() != 1 {
        return Err("only one source cluster is supported".into());
    }
    let mesh_index = index(&clusters[0], "mesh index")?;
    let render = root
        .structure("render geometry")
        .ok_or("missing render geometry")?;
    let meshes = render.block("meshes").ok_or("missing meshes")?;
    let mesh = meshes
        .get(mesh_index)
        .ok_or("cluster mesh index out of range")?;
    let temporary = render
        .block("per mesh temporary")
        .ok_or("missing per mesh temporary")?;
    let raw = temporary.get(mesh_index).ok_or(
        "render vertex and index data are absent from per mesh temporary; api resource is opaque",
    )?;
    // Definition's per_mesh_raw_data_flags bit 1 is triangle lists.
    if raw.flags("flags").ok_or("missing raw index flags")? & 2 == 0 {
        return Err("raw indices are not triangle lists".into());
    }
    let vertices = raw.block("raw vertices").ok_or("missing raw vertices")?;
    let positions: Vec<_> = vertices
        .iter()
        .map(|v| v.point3("position").ok_or("missing vertex position"))
        .collect::<Result<_, _>>()?;
    let words = raw.block("raw indices").ok_or("missing raw indices")?;
    let dwords = raw.block("raw indices32").ok_or("missing raw indices32")?;
    if !words.is_empty() && !dwords.is_empty() {
        return Err("both index widths are present".into());
    }
    let (indices, field) = if dwords.is_empty() {
        (words, "word")
    } else {
        (dwords, "dword")
    };
    let indices: Vec<_> = indices
        .iter()
        .map(|i| index(i, field))
        .collect::<Result<_, _>>()?;
    let materials = root.block("materials").ok_or("missing materials")?;
    let mut soups: Vec<MaterialSoup> = Vec::new();
    for part in mesh.block("parts").ok_or("missing mesh parts")? {
        let material = index(part, "render method index")?;
        let source = materials
            .get(material)
            .ok_or("part material out of range")?;
        let start = index(part, "index start")?;
        let count = index(part, "index count")?;
        if count % 3 != 0 {
            return Err("part index count is not triangular".into());
        }
        let end = start
            .checked_add(count)
            .ok_or("part index range overflow")?;
        let run = indices
            .get(start..end)
            .ok_or("part index range out of bounds")?;
        let mut triangles = Vec::with_capacity(count / 3);
        for tri in run.chunks_exact(3) {
            let point = |i: usize| {
                positions
                    .get(i)
                    .copied()
                    .ok_or("vertex index out of bounds")
            };
            triangles.push([point(tri[0])?, point(tri[1])?, point(tri[2])?]);
        }
        let material_index = u16::try_from(material).map_err(|_| "material index past u16")?;
        if let Some(soup) = soups
            .iter_mut()
            .find(|s| s.material_index == material_index)
        {
            soup.triangles.extend(triangles);
            continue;
        }
        soups.push(MaterialSoup {
            material: source
                .reference_path("render method")
                .ok_or("missing render method reference")?
                .into(),
            material_index,
            triangles,
        });
    }
    Ok(Bsp {
        name: name.into(),
        materials: soups,
        collision: None,
        instances: instances(root)?,
        instance_definitions: Vec::new(),
        instance_trees: Vec::new(),
        losses: Vec::new(),
    })
}

/// Extract placement transforms and mesh references in source units.
pub fn instances<T: Fields>(root: &T) -> Result<Vec<Instance>, String> {
    let rows = root
        .block("instanced geometry instances")
        .unwrap_or_default();
    rows.iter()
        .enumerate()
        .map(|(i, row)| {
            let missing = |field: &str| format!("instance {i}: missing {field}");
            let scale = row.real("scale").ok_or_else(|| missing("scale"))?;
            let basis =
                ["forward", "left", "up"].map(|name| row.point3(name).ok_or_else(|| missing(name)));
            let [forward, left, up] = basis;
            let position = row.point3("position").ok_or_else(|| missing("position"))?;
            let instance = Instance {
                scale,
                basis: [forward?, left?, up?],
                position,
                definition: row
                    .integer("instance definition")
                    .ok_or_else(|| missing("instance definition"))?,
                mesh: row
                    .integer("mesh_index")
                    .ok_or_else(|| missing("mesh_index"))?,
                compression: row
                    .integer("compression_index")
                    .ok_or_else(|| missing("compression_index"))?,
                collidable: row.flags("flags").unwrap_or(4) & 4 != 0,
            };
            if !std::iter::once(instance.scale)
                .chain(instance.position)
                .chain(instance.basis.into_iter().flatten())
                .all(f32::is_finite)
            {
                return Err(format!("instance {i}: non-finite transform"));
            }
            Ok(instance)
        })
        .collect()
}

/// Extract collision faces from an inline `raw_items` collision BSP. This
/// walks the source edge topology, not the render mesh. Resource-backed
/// collision cannot be accessed through the present parser contract.
pub fn collision_from_raw_items<T: Fields>(root: &T) -> Result<Vec<CollisionFace>, String> {
    let interface = root
        .structure("resource interface")
        .ok_or("missing resource interface")?;
    let raw = interface
        .block("raw_resources")
        .ok_or("missing raw_resources")?;
    if raw.len() != 1 {
        return Err("inline collision requires exactly one raw_resources entry; tag_resources cannot be accessed by the parser API".into());
    }
    let items = raw[0].structure("raw_items").ok_or("missing raw_items")?;
    let small = items
        .block("collision bsp")
        .ok_or("missing collision bsp")?;
    let large = items
        .block("large collision bsp")
        .ok_or("missing large collision bsp")?;
    let (bsp, plane_mask) = match (small, large) {
        ([bsp], []) => (bsp, 0x7fffusize),
        ([], [bsp]) => (bsp, 0x7fff_ffffusize),
        _ => return Err(
            "expected one inline collision BSP; tag_resources cannot be accessed by the parser API"
                .into(),
        ),
    };
    collision_faces(bsp, plane_mask)
}

/// Extract oriented surface polygons from a decoded collision BSP.
pub fn collision_faces<T: Fields>(
    bsp: &T,
    plane_mask: usize,
) -> Result<Vec<CollisionFace>, String> {
    let surfaces = bsp.block("surfaces").ok_or("missing collision surfaces")?;
    let edges = bsp.block("edges").ok_or("missing collision edges")?;
    let vertices = bsp.block("vertices").ok_or("missing collision vertices")?;
    let planes = bsp.block("planes").ok_or("missing collision planes")?;
    // Retail collision reserves the high bit for a leaf/plane marker.
    if surfaces.len() > 0x7fff {
        return Err(format!(
            "collision surfaces: {} exceeds retail limit 32767",
            surfaces.len()
        ));
    }
    if edges.len() > 0xffff {
        return Err(format!(
            "collision edges: {} exceeds retail limit 65535",
            edges.len()
        ));
    }
    if vertices.len() > 0xffff {
        return Err(format!(
            "collision vertices: {} exceeds retail limit 65535",
            vertices.len()
        ));
    }
    if planes.len() > 0x7fff {
        return Err(format!(
            "collision planes: {} exceeds retail limit 32767",
            planes.len()
        ));
    }
    let mut faces = Vec::with_capacity(surfaces.len());
    for (surface_index, surface) in surfaces.iter().enumerate() {
        let flags = surface
            .flags("flags")
            .ok_or("missing collision surface flags")?;
        if flags & !0x1ff != 0 {
            return Err(format!(
                "collision surface {surface_index}: unsupported flags {flags:#x}"
            ));
        }
        let plane_index = index(surface, "plane index")? & plane_mask;
        let plane = planes
            .get(plane_index)
            .and_then(|p| p.plane3("plane"))
            .ok_or("collision plane out of bounds")?;
        let first = index(surface, "first edge")?;
        let mut edge_index = first;
        let mut points = Vec::new();
        loop {
            if points.len() > edges.len() {
                return Err(format!(
                    "collision surface {surface_index}: edge ring does not close"
                ));
            }
            let edge = edges
                .get(edge_index)
                .ok_or("collision edge out of bounds")?;
            let right = index(edge, "right surface").ok() == Some(surface_index);
            let left = index(edge, "left surface").ok() == Some(surface_index);
            if right == left {
                return Err(format!(
                    "collision surface {surface_index}: edge does not name one side"
                ));
            }
            let vertex = index(edge, if right { "end vertex" } else { "start vertex" })?;
            points.push(
                vertices
                    .get(vertex)
                    .and_then(|v| v.point3("point"))
                    .ok_or("collision vertex out of bounds")?,
            );
            edge_index = index(
                edge,
                if right {
                    "reverse edge"
                } else {
                    "forward edge"
                },
            )?;
            if edge_index == first {
                break;
            }
        }
        if points.len() < 3 {
            return Err(format!(
                "collision surface {surface_index}: fewer than three vertices"
            ));
        }
        let mut normal = [0.0f32; 3];
        for i in 0..points.len() {
            let a = points[i];
            let b = points[(i + 1) % points.len()];
            normal[0] += (a[1] - b[1]) * (a[2] + b[2]);
            normal[1] += (a[2] - b[2]) * (a[0] + b[0]);
            normal[2] += (a[0] - b[0]) * (a[1] + b[1]);
        }
        let dot = normal[0] * plane[0] + normal[1] * plane[1] + normal[2] * plane[2];
        if !dot.is_finite() {
            return Err(format!(
                "collision surface {surface_index}: invalid plane or ring dot={dot:?} plane={plane:?} points={:?}",
                &points[..points.len().min(5)]
            ));
        }
        // collision-build rejects a polygon whose area is at most 1e-8.
        let degenerate = dot.abs() <= 2e-8;
        if (dot < 0.0) != (flags & 0x80 != 0) {
            points.reverse();
        }
        faces.push(CollisionFace {
            points,
            material_index: u16::try_from(index(surface, "material")?)
                .map_err(|_| "collision material past u16")?,
            two_sided: flags & 1 != 0,
            source_flags: flags as u16,
            degenerate,
        });
    }
    Ok(faces)
}

/// Convert an inline 16-bit collision tree with the shared Halo 3 decoder.
fn collision_tree<T: Fields>(bsp: &T) -> Result<tags::collision::Bsp, String> {
    fn integer<T: Fields>(row: &T, name: &str) -> Result<i64, String> {
        row.integer(name).ok_or_else(|| format!("missing {name}"))
    }
    fn put16(out: &mut Vec<u8>, value: i64) -> Result<(), String> {
        if !(-32768..=65535).contains(&value) {
            return Err(format!("collision word {value} exceeds 16 bits"));
        }
        out.extend_from_slice(&(value as u16).to_be_bytes());
        Ok(())
    }
    fn floats<const N: usize>(out: &mut Vec<u8>, values: [f32; N]) {
        for value in values {
            out.extend_from_slice(&value.to_bits().to_be_bytes());
        }
    }
    let rows = |name| {
        bsp.block(name)
            .ok_or_else(|| format!("missing collision {name}"))
    };
    let mut blocks: [Vec<u8>; 8] = Default::default();
    for r in rows("bsp3d nodes")? {
        blocks[0].extend_from_slice(&(integer(r, "node data designator")? as u64).to_be_bytes());
    }
    for r in rows("planes")? {
        floats(
            &mut blocks[1],
            r.plane3("plane").ok_or("missing collision plane")?,
        );
    }
    for r in rows("leaves")? {
        let flags = r.flags("flags").ok_or("missing collision leaf flags")?;
        blocks[2].push(u8::try_from(flags).map_err(|_| "collision leaf flags past byte")?);
        blocks[2].push(0);
        put16(&mut blocks[2], integer(r, "bsp2d reference count")?)?;
        blocks[2].extend_from_slice(&(integer(r, "first bsp2d reference")? as u32).to_be_bytes());
    }
    for r in rows("bsp2d references")? {
        put16(&mut blocks[3], integer(r, "plane")?)?;
        put16(&mut blocks[3], integer(r, "bsp2d node")?)?;
    }
    for r in rows("bsp2d nodes")? {
        floats(
            &mut blocks[4],
            r.plane2("plane").ok_or("missing collision 2d plane")?,
        );
        put16(&mut blocks[4], integer(r, "left child")?)?;
        put16(&mut blocks[4], integer(r, "right child")?)?;
    }
    for r in rows("surfaces")? {
        let flags = r.flags("flags").ok_or("missing collision surface flags")?;
        let plane = integer(r, "plane index")?;
        put16(
            &mut blocks[5],
            (plane & 0x7fff) | if flags & 0x80 != 0 { 0x8000 } else { 0 },
        )?;
        for name in [
            "first edge",
            "material",
            "breakable surface set",
            "breakable surface",
        ] {
            put16(&mut blocks[5], integer(r, name)?)?;
        }
        blocks[5].push(flags as u8);
        blocks[5].push(0);
    }
    for r in rows("edges")? {
        for name in [
            "start vertex",
            "end vertex",
            "forward edge",
            "reverse edge",
            "left surface",
            "right surface",
        ] {
            put16(&mut blocks[6], integer(r, name)?)?;
        }
    }
    for r in rows("vertices")? {
        floats(
            &mut blocks[7],
            r.point3("point").ok_or("missing collision vertex")?,
        );
        put16(&mut blocks[7], integer(r, "first edge")?)?;
        put16(&mut blocks[7], integer(r, "sink")?)?;
    }
    h3_convert::collision::decode(&blocks, |m| {
        u16::try_from(m)
            .map_err(|_| h3_convert::Error::Invalid("negative collision material".into()))
    })
    .map_err(|e| e.to_string())
}

/// Extract render and inline source collision together. Resource-only tags
/// are refused rather than silently deriving collision from drawn triangles.
pub fn from_tag<T: Fields>(name: &str, root: &T) -> Result<Bsp, String> {
    let mut bsp = from_fields(name, root)?;
    bsp.collision = Some(collision_from_raw_items(root)?);
    Ok(bsp)
}

/// Build an untextured render mesh from the source structure and instance
/// collision polygons, retaining definition-local collision separately.
pub fn gray_box<T: Fields>(name: &str, root: &T) -> Result<Bsp, String> {
    let mut structure = collision_from_raw_items(root)?;
    let instances = instances(root)?;
    let items = root
        .structure("resource interface")
        .and_then(|i| i.block("raw_resources"))
        .and_then(|b| b.first())
        .and_then(|r| r.structure("raw_items"))
        .ok_or("missing inline structure resources")?;
    let definitions = items
        .block("instanced geometries definitions")
        .ok_or("missing instance definitions")?;
    let mut shapes = Vec::with_capacity(definitions.len());
    let mut trees = Vec::with_capacity(definitions.len());
    for (i, def) in definitions.iter().enumerate() {
        let collision = def
            .structure("collision info")
            .ok_or_else(|| format!("definition {i}: missing collision info"))?;
        shapes
            .push(collision_faces(collision, 0x7fff).map_err(|e| format!("definition {i}: {e}"))?);
        trees.push(
            collision_tree(collision).map_err(|e| format!("definition {i} collision tree: {e}"))?,
        );
    }
    // Two-sided coincident faces with the same material and flags represent
    // the same collision. The compiler cannot insert overlapping coplanar
    // polygons, so retain one and report the count.
    fn dedup(faces: &mut Vec<CollisionFace>) -> usize {
        let before = faces.len();
        let mut seen = std::collections::BTreeSet::new();
        faces.retain(|f| {
            if !f.two_sided {
                return true;
            }
            let mut points: Vec<[u32; 3]> = f.points.iter().map(|p| p.map(f32::to_bits)).collect();
            points.sort_unstable();
            seen.insert((f.material_index, f.source_flags & !0x80, points))
        });
        before - faces.len()
    }
    let mut duplicates = dedup(&mut structure);
    for shape in &mut shapes {
        duplicates += dedup(shape);
    }
    let source_materials = root
        .block("collision materials")
        .ok_or("missing collision materials")?;
    let mut materials = std::collections::BTreeMap::<u16, MaterialSoup>::new();
    let mut degenerate_triangles = 0usize;
    let mut emit = |face: &CollisionFace, transform: Option<&Instance>| -> Result<(), String> {
        if face.degenerate {
            return Ok(());
        }
        let slot = usize::from(face.material_index);
        if slot >= source_materials.len() {
            return Err(format!(
                "collision material {slot} outside {} records",
                source_materials.len()
            ));
        }
        let name = source_materials[slot]
            .reference_path("render method")
            .or_else(|| source_materials[slot].reference_path("render method{old shader}"))
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("collision_material_{slot}"));
        let soup = materials
            .entry(face.material_index)
            .or_insert_with(|| MaterialSoup {
                material: name,
                material_index: face.material_index,
                triangles: Vec::new(),
            });
        let transform_point = |p: [f32; 3]| match transform {
            None => p,
            Some(t) => std::array::from_fn(|axis| {
                t.position[axis]
                    + t.scale
                        * (p[0] * t.basis[0][axis]
                            + p[1] * t.basis[1][axis]
                            + p[2] * t.basis[2][axis])
            }),
        };
        if transform.is_some_and(|t| t.scale == 0.0) {
            return Err("zero instance scale".into());
        }
        for i in 1..face.points.len().saturating_sub(1) {
            let mut triangle = [
                transform_point(face.points[0]),
                transform_point(face.points[i]),
                transform_point(face.points[i + 1]),
            ];
            if transform.is_some_and(|t| t.scale < 0.0) {
                triangle.swap(1, 2);
            }
            let a = std::array::from_fn::<_, 3, _>(|j| triangle[1][j] - triangle[0][j]);
            let b = std::array::from_fn::<_, 3, _>(|j| triangle[2][j] - triangle[0][j]);
            let cross = [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ];
            if cross.iter().map(|x| x * x).sum::<f32>().sqrt() <= 1e-10 {
                degenerate_triangles += 1;
                continue;
            }
            soup.triangles.push(triangle);
        }
        Ok(())
    };
    for face in &structure {
        emit(face, None)?;
    }
    for (i, instance) in instances.iter().enumerate() {
        let def = usize::try_from(instance.definition)
            .ok()
            .and_then(|j| shapes.get(j))
            .ok_or_else(|| format!("instance {i}: invalid definition {}", instance.definition))?;
        for face in def {
            emit(face, Some(instance))?;
        }
    }
    let all = structure.iter().chain(shapes.iter().flatten());
    let (path_only, slip, degenerate) = all.fold((0usize, 0usize, 0usize), |(p, s, d), f| {
        (
            p + usize::from(f.source_flags & 0x100 != 0),
            s + usize::from(f.source_flags & 0x40 != 0),
            d + usize::from(f.degenerate),
        )
    });
    let mut losses = Vec::new();
    if path_only != 0 {
        losses.push(format!(
            "{path_only} pathfinding-only source surfaces excluded from rebuilt collision"
        ));
    }
    if slip != 0 {
        losses.push(format!("{slip} collision slip flags omitted"));
    }
    if degenerate != 0 {
        losses.push(format!(
            "{degenerate} negligible source polygons omitted from gray render"
        ));
    }
    if degenerate_triangles != 0 {
        losses.push(format!(
            "{degenerate_triangles} negligible render triangles omitted"
        ));
    }
    if duplicates != 0 {
        losses.push(format!(
            "{duplicates} coincident two-sided source polygons deduplicated in gray render"
        ));
    }
    Ok(Bsp {
        name: name.into(),
        materials: materials.into_values().collect(),
        collision: Some(structure),
        instances,
        instance_definitions: shapes,
        instance_trees: trees,
        losses,
    })
}

/// Read a structure BSP's asset and decode it through the tag parser.
pub fn read_structure(
    container: &mut campaign_evolved_map::Container,
    name: &str,
    definitions: &campaign_evolved_tags::Definitions,
) -> Result<Bsp, String> {
    let tag = campaign_evolved_tags::read_tag(container, name, definitions).map_err(|e| e.to_string())?;
    if tag.group != "sbsp" {
        return Err(format!("{name}: expected sbsp, found {}", tag.group));
    }
    from_tag(name, &tag.root).map_err(|e| format!("{name}: {e}"))
}

/// Decode an asset and build its collision-derived gray box.
pub fn read_gray_box(
    container: &mut campaign_evolved_map::Container,
    name: &str,
    definitions: &campaign_evolved_tags::Definitions,
) -> Result<Bsp, String> {
    let tag = campaign_evolved_tags::read_tag(container, name, definitions).map_err(|e| e.to_string())?;
    if tag.group != "sbsp" {
        return Err(format!("{name}: expected sbsp, found {}", tag.group));
    }
    gray_box(name, &tag.root).map_err(|e| format!("{name}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn parser_contract_reads_invented_instance() {
        use campaign_evolved_tags::{Field, Struct, Value};
        let field = |name: &str, value| Field {
            name: name.into(),
            ty: String::new(),
            definition: String::new(),
            value,
        };
        let row = Struct {
            fields: vec![
                field("scale", Value::Real(2.0)),
                field("forward", Value::Point3([1., 0., 0.])),
                field("left", Value::Point3([0., 1., 0.])),
                field("up", Value::Point3([0., 0., 1.])),
                field("position", Value::Point3([3., 4., 5.])),
                field("instance definition", Value::Integer(7)),
                field("mesh_index", Value::Integer(8)),
                field("compression_index", Value::Integer(9)),
            ],
        };
        let root = Struct {
            fields: vec![field(
                "instanced geometry instances",
                Value::Block(vec![row]),
            )],
        };
        let result = instances(&root).unwrap();
        assert_eq!(
            (result[0].scale, result[0].position, result[0].mesh),
            (2.0, [3., 4., 5.], 8)
        );
    }

    #[derive(Default)]
    struct Fake {
        blocks: BTreeMap<&'static str, Vec<Fake>>,
        structs: BTreeMap<&'static str, Fake>,
        ints: BTreeMap<&'static str, i64>,
        reals: BTreeMap<&'static str, f32>,
        flags: BTreeMap<&'static str, u64>,
        points: BTreeMap<&'static str, [f32; 3]>,
        planes: BTreeMap<&'static str, [f32; 4]>,
        refs: BTreeMap<&'static str, &'static str>,
    }
    impl Fields for Fake {
        fn block(&self, n: &str) -> Option<&[Self]> {
            self.blocks.get(n).map(Vec::as_slice)
        }
        fn structure(&self, n: &str) -> Option<&Self> {
            self.structs.get(n)
        }
        fn integer(&self, n: &str) -> Option<i64> {
            self.ints.get(n).copied()
        }
        fn real(&self, n: &str) -> Option<f32> {
            self.reals.get(n).copied()
        }
        fn flags(&self, n: &str) -> Option<u64> {
            self.flags.get(n).copied()
        }
        fn point3(&self, n: &str) -> Option<[f32; 3]> {
            self.points.get(n).copied()
        }
        fn plane3(&self, n: &str) -> Option<[f32; 4]> {
            self.planes.get(n).copied()
        }
        fn plane2(&self, _n: &str) -> Option<[f32; 3]> {
            None
        }
        fn reference_path(&self, n: &str) -> Option<&str> {
            self.refs.get(n).copied()
        }
    }
    fn integer(name: &'static str, n: i64) -> Fake {
        Fake {
            ints: [(name, n)].into(),
            ..Fake::default()
        }
    }
    #[test]
    fn inline_collision_uses_source_edges_and_refuses_resource_only() {
        let surface = Fake {
            ints: [("plane index", 0), ("first edge", 0), ("material", 0)].into(),
            flags: [("flags", 0)].into(),
            ..Fake::default()
        };
        let edges = (0..3)
            .map(|i| Fake {
                ints: [
                    ("start vertex", i),
                    ("end vertex", (i + 1) % 3),
                    ("forward edge", (i + 1) % 3),
                    ("reverse edge", (i + 2) % 3),
                    ("left surface", 0),
                    ("right surface", -1),
                ]
                .into(),
                ..Fake::default()
            })
            .collect();
        let vertices = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]
            .into_iter()
            .map(|p| Fake {
                points: [("point", p)].into(),
                ..Fake::default()
            })
            .collect();
        let plane = Fake {
            planes: [("plane", [0., 0., 1., 0.])].into(),
            ..Fake::default()
        };
        let bsp = Fake {
            blocks: [
                ("surfaces", vec![surface]),
                ("edges", edges),
                ("vertices", vertices),
                ("planes", vec![plane]),
            ]
            .into(),
            ..Fake::default()
        };
        let items = Fake {
            blocks: [
                ("collision bsp", vec![]),
                ("large collision bsp", vec![bsp]),
            ]
            .into(),
            ..Fake::default()
        };
        let row = Fake {
            structs: [("raw_items", items)].into(),
            ..Fake::default()
        };
        let interface = Fake {
            blocks: [("raw_resources", vec![row])].into(),
            ..Fake::default()
        };
        let mut root = Fake {
            structs: [("resource interface", interface)].into(),
            ..Fake::default()
        };
        let faces = collision_from_raw_items(&root).unwrap();
        assert_eq!(
            faces[0].points,
            vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]
        );
        root.structs
            .get_mut("resource interface")
            .unwrap()
            .blocks
            .get_mut("raw_resources")
            .unwrap()
            .clear();
        assert!(
            collision_from_raw_items(&root)
                .unwrap_err()
                .contains("tag_resources")
        );
    }

    #[test]
    fn inline_collision_names_retail_surface_limit() {
        let surfaces = std::iter::repeat_with(Fake::default).take(32_768).collect();
        let bsp = Fake {
            blocks: [
                ("surfaces", surfaces),
                ("edges", vec![]),
                ("vertices", vec![]),
                ("planes", vec![]),
            ]
            .into(),
            ..Fake::default()
        };
        let items = Fake {
            blocks: [
                ("collision bsp", vec![]),
                ("large collision bsp", vec![bsp]),
            ]
            .into(),
            ..Fake::default()
        };
        let row = Fake {
            structs: [("raw_items", items)].into(),
            ..Fake::default()
        };
        let interface = Fake {
            blocks: [("raw_resources", vec![row])].into(),
            ..Fake::default()
        };
        let root = Fake {
            structs: [("resource interface", interface)].into(),
            ..Fake::default()
        };
        assert!(
            collision_from_raw_items(&root)
                .unwrap_err()
                .contains("surfaces: 32768 exceeds retail limit 32767")
        );
    }
    #[test]
    fn invented_fields_convert_and_invalid_indices_are_refused() {
        let part = Fake {
            ints: [
                ("render method index", 0),
                ("index start", 0),
                ("index count", 3),
            ]
            .into(),
            ..Fake::default()
        };
        let mesh = Fake {
            blocks: [("parts", vec![part])].into(),
            ..Fake::default()
        };
        let vertices = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]
            .into_iter()
            .map(|p| Fake {
                points: [("position", p)].into(),
                ..Fake::default()
            })
            .collect();
        let raw = Fake {
            flags: [("flags", 2)].into(),
            blocks: [
                ("raw vertices", vertices),
                (
                    "raw indices",
                    vec![integer("word", 0), integer("word", 1), integer("word", 2)],
                ),
                ("raw indices32", vec![]),
            ]
            .into(),
            ..Fake::default()
        };
        let render = Fake {
            blocks: [("meshes", vec![mesh]), ("per mesh temporary", vec![raw])].into(),
            ..Fake::default()
        };
        let material = Fake {
            refs: [("render method", "materials/floor")].into(),
            ..Fake::default()
        };
        let mut root = Fake {
            blocks: [
                ("clusters", vec![integer("mesh index", 0)]),
                ("materials", vec![material]),
            ]
            .into(),
            structs: [("render geometry", render)].into(),
            ..Fake::default()
        };
        let bsp = from_fields("invented", &root).unwrap();
        assert_eq!(bsp.materials[0].material, "materials/floor");
        assert_eq!(bsp.materials[0].triangles[0][2], [0., 1., 0.]);
        root.structs
            .get_mut("render geometry")
            .unwrap()
            .blocks
            .get_mut("per mesh temporary")
            .unwrap()[0]
            .blocks
            .get_mut("raw indices")
            .unwrap()[2]
            .ints
            .insert("word", 9);
        assert!(
            from_fields("invented", &root)
                .unwrap_err()
                .contains("out of bounds")
        );
    }
}
