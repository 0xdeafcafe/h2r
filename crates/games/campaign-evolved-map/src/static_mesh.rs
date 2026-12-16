//! Retained UE 5.5 cooked StaticMesh LODs, with original native sections.
//!
//! Format references: unrealfs, MIT, copyright (c) 2026 lmmtrr, commit
//! `e4f9b0f44ec1117ed178fb9f972194a6e7fca9f3`, static_mesh.rs and
//! skeletal_mesh.rs; CUE4Parse contributors, Apache-2.0, commit
//! `cdfa8a2d2cb351331b017f15e0deeca53dc6ea6f`, FStaticMeshLODResources,
//! FStaticMeshSection, FStaticMeshVertexBuffer and FRawStaticIndexBuffer.
//! Existing crate third-party notices carry their licenses.
//!
//! Discovery validates a complete native LOD array, not isolated position
//! floats. Every source section, vertex stream, index buffer, auxiliary buffer,
//! sampler and buffer-size trailer must agree. The finest retained inline LOD
//! is returned. External LOD buffers and unsupported layouts are refused.

use crate::ZenPackage;

const MAX_BYTES: usize = 64 << 20;
const MAX_VERTICES: usize = 1_000_000;
const MAX_INDICES: usize = 6_000_000;
const MAX_SECTIONS: usize = 256;
const MAX_LODS: usize = 8;

/// One source section, indexing the original source index and vertex buffers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    /// Original source StaticMesh material slot.
    pub material: u16,
    /// First source triangle-list index.
    pub first_index: u32,
    /// Number of source triangle-list indices.
    pub index_count: u32,
    /// Lowest vertex referenced by this section.
    pub min_vertex: u32,
    /// Highest vertex referenced by this section.
    pub max_vertex: u32,
}

/// Exact native source LOD streams. Axes, centimetres and UVs are unchanged.
#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    /// Source positions.
    pub positions: Vec<[f32; 3]>,
    /// Source packed tangent-Z directions.
    pub normals: Vec<[f32; 3]>,
    /// Source packed tangent-X and tangent-Z handedness.
    pub tangents: Vec<[f32; 4]>,
    /// Source UV channels, each in vertex order.
    pub uvs: Vec<Vec<[f32; 2]>>,
    /// Original source RGBA, absent when no colour stream is serialized.
    pub colors: Option<Vec<[u8; 4]>>,
    /// Original triangle-list indices, widened without changing topology.
    pub indices: Vec<u32>,
    /// Original source material sections.
    pub sections: Vec<Section>,
    /// Byte offset of the complete LOD array in the selected export.
    pub offset: usize,
    /// Bytes consumed by the complete native LOD array.
    pub consumed: usize,
    /// Source array index of the finest retained inline LOD.
    pub lod: u32,
    /// Number of native LODs validated, including stripped rows.
    pub lod_count: u32,
}

/// Read exactly one fully validated native LOD array in a selected Zen export.
/// No asset name or fixed asset byte offset enters native discovery.
pub fn read(zen: &ZenPackage, package: &[u8], export: usize) -> Result<Mesh, String> {
    let bytes = zen
        .export_payload(package, export)
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_BYTES {
        return Err("StaticMesh export exceeds discovery budget".into());
    }
    let mut found = None;
    for offset in 0..bytes.len().saturating_sub(68) {
        let count = u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
        if count == 0 || count > MAX_LODS {
            continue;
        }
        // A cooked LOD starts with editor-stripped data, followed by its
        // independently bounded native section count.
        if bytes[offset + 4] & 1 == 0 || bytes[offset + 4] & 2 != 0 {
            continue;
        }
        let sections =
            u32::from_le_bytes(bytes[offset + 6..offset + 10].try_into().unwrap()) as usize;
        if sections == 0 || sections > MAX_SECTIONS {
            continue;
        }
        let Ok(mesh) = read_array(bytes, offset) else {
            continue;
        };
        if found.replace(mesh).is_some() {
            return Err("ambiguous validated StaticMesh LOD arrays".into());
        }
    }
    found.ok_or_else(|| "no supported, fully validated UE5.5 inline StaticMesh LOD array; stripped/external buffers or another native layout require an explicit reader".into())
}

fn read_array(bytes: &[u8], offset: usize) -> Result<Mesh, String> {
    let mut r = Reader {
        bytes,
        at: offset,
        raw_bytes: 0,
    };
    let count = r.count(MAX_LODS)?;
    if count == 0 {
        return Err("StaticMesh contains no LODs".into());
    }
    let mut selected = None;
    for lod in 0..count {
        let (general, _) = r.strip()?;
        let section_count = r.count(MAX_SECTIONS)?;
        if section_count == 0 {
            return Err("StaticMesh LOD has no sections".into());
        }
        let mut sections = Vec::with_capacity(section_count);
        for _ in 0..section_count {
            let material = r.word()?;
            if material >= MAX_SECTIONS as u32 {
                return Err("StaticMesh material slot exceeds native section budget".into());
            }
            let first_index = r.word()?;
            let triangles = r.word()?;
            let min_vertex = r.word()?;
            let max_vertex = r.word()?;
            for _ in 0..5 {
                r.boolean()?;
            }
            if triangles == 0 || min_vertex > max_vertex {
                return Err("invalid StaticMesh section bounds".into());
            }
            sections.push(Section {
                material: material as u16,
                first_index,
                index_count: triangles
                    .checked_mul(3)
                    .ok_or("section triangle count overflow")?,
                min_vertex,
                max_vertex,
            });
        }
        let deviation = r.real()?;
        if deviation < 0.0 {
            return Err("negative StaticMesh LOD deviation".into());
        }
        let cooked_out = r.boolean()?;
        let inlined = r.boolean()?;
        if general & 2 != 0 || cooked_out {
            continue;
        }
        r.boolean()?; // Source bHasRayTracingGeometry, separate from buffer stripping.
        if !inlined {
            return Err("StaticMesh LOD requires external cooked buffer storage".into());
        }
        let (mut mesh, expected_sizes) = buffers(&mut r, sections)?;
        // FStaticMeshBuffersSize follows the buffers' native samplers.
        let serialized = r.word()? as usize;
        let depth_size = r.word()? as usize;
        let reversed_size = r.word()? as usize;
        if [serialized, depth_size, reversed_size] != expected_sizes {
            return Err(
                "StaticMesh buffer-size trailer disagrees with source stream byte counts".into(),
            );
        }
        mesh.lod = lod as u32;
        if selected.is_none() {
            selected = Some(mesh);
        }
    }
    let mut mesh = selected.ok_or("StaticMesh has no retained inline LOD")?;
    mesh.offset = offset;
    mesh.consumed = r.at - offset;
    mesh.lod_count = count as u32;
    Ok(mesh)
}

fn buffers(r: &mut Reader<'_>, sections: Vec<Section>) -> Result<(Mesh, [usize; 3]), String> {
    let start_raw = r.raw_bytes;
    let (general, class) = r.strip()?;
    if general & 2 != 0 {
        return Err("StaticMesh vertex buffers are stripped".into());
    }
    if r.word()? != 12 {
        return Err("StaticMesh position stride is not float3".into());
    }
    let vertices = r.count(MAX_VERTICES)?;
    if vertices == 0 {
        return Err("StaticMesh has no source vertices".into());
    }
    let (count, raw) = r.bulk(12, MAX_VERTICES)?;
    if count != vertices {
        return Err("StaticMesh position counts differ".into());
    }
    let mut positions = Vec::with_capacity(vertices);
    for row in raw.chunks_exact(12) {
        let value: [f32; 3] = std::array::from_fn(|axis| {
            f32::from_le_bytes(row[axis * 4..axis * 4 + 4].try_into().unwrap())
        });
        finite(&value)?;
        positions.push(value);
    }
    let (vertex_flags, _) = r.strip()?;
    if vertex_flags & 2 != 0 {
        return Err("StaticMesh tangent/UV data is stripped".into());
    }
    let channels = r.count(8)?;
    if channels == 0 {
        return Err("StaticMesh vertex buffer has no UV channels".into());
    }
    if r.count(MAX_VERTICES)? != vertices {
        return Err("StaticMesh tangent vertex count differs".into());
    }
    let full_uv = r.boolean()?;
    let high_tangent = r.boolean()?;
    let tangent_width = if high_tangent { 16 } else { 8 };
    let (count, raw) = r.bulk(tangent_width, MAX_VERTICES)?;
    if count != vertices {
        return Err("StaticMesh tangent buffer count differs".into());
    }
    let mut normals = Vec::with_capacity(vertices);
    let mut tangents = Vec::with_capacity(vertices);
    for row in raw.chunks_exact(tangent_width) {
        let x = packed(&row[..tangent_width / 2], high_tangent);
        let z = packed(&row[tangent_width / 2..], high_tangent);
        let normal = [z[0], z[1], z[2]];
        if normal.iter().map(|n| n * n).sum::<f32>() < 0.01
            || x[..3].iter().map(|n| n * n).sum::<f32>() < 0.01
        {
            return Err("StaticMesh packed normal/tangent has no source direction".into());
        }
        normals.push(normal);
        tangents.push([x[0], x[1], x[2], if z[3] < 0.0 { -1.0 } else { 1.0 }]);
    }
    let uv_width = if full_uv { 8 } else { 4 };
    let uv_count = vertices
        .checked_mul(channels)
        .ok_or("StaticMesh UV count overflow")?;
    let (count, raw) = r.bulk(uv_width, uv_count)?;
    if count != uv_count {
        return Err("StaticMesh UV buffer count differs".into());
    }
    let mut uvs = vec![Vec::with_capacity(vertices); channels];
    for row in raw.chunks_exact(uv_width * channels) {
        for (channel, uv) in row.chunks_exact(uv_width).enumerate() {
            let value: [f32; 2] = std::array::from_fn(|axis| {
                if full_uv {
                    f32::from_le_bytes(uv[axis * 4..axis * 4 + 4].try_into().unwrap())
                } else {
                    half(u16::from_le_bytes(
                        uv[axis * 2..axis * 2 + 2].try_into().unwrap(),
                    ))
                }
            });
            finite(&value)?;
            uvs[channel].push(value);
        }
    }
    let (color_flags, _) = r.strip()?;
    let color_stride = r.word()?;
    let colors = r.count(MAX_VERTICES)?;
    let colors = if colors > 0 {
        if color_flags & 2 != 0 || color_stride != 4 || colors != vertices {
            return Err("StaticMesh colour stream differs from vertex buffer".into());
        }
        let (count, raw) = r.bulk(4, MAX_VERTICES)?;
        if count != vertices {
            return Err("StaticMesh colour buffer count differs".into());
        }
        Some(
            raw.chunks_exact(4)
                .map(|p| [p[2], p[1], p[0], p[3]])
                .collect(),
        ) // native FColor is BGRA
    } else {
        None
    };
    let indices = index_buffer(r, vertices, false)?;
    if indices.is_empty() || indices.len() % 3 != 0 {
        return Err("StaticMesh indices are not a nonempty triangle list".into());
    }
    let mut reversed_bytes = 0;
    if class & 4 == 0 {
        let before = r.raw_bytes;
        index_buffer(r, vertices, true)?;
        reversed_bytes += r.raw_bytes - before;
    }
    let before = r.raw_bytes;
    index_buffer(r, vertices, true)?; // depth-only
    let depth_bytes = r.raw_bytes - before;
    if class & 4 == 0 {
        let before = r.raw_bytes;
        index_buffer(r, vertices, true)?;
        reversed_bytes += r.raw_bytes - before;
    }
    if general & 1 == 0 {
        index_buffer(r, vertices, true)?;
    }
    // UE5.5 removes tessellation/adjacency buffers. Ray tracing geometry is a
    // separately bounded raw byte array, not the primary source triangles.
    if class & 8 == 0 {
        r.bulk_any(MAX_BYTES)?;
    }
    for _ in 0..=sections.len() {
        sampler(r)?;
    }
    let mut covered = vec![false; indices.len()];
    for section in &sections {
        let from = section.first_index as usize;
        let end = from
            .checked_add(section.index_count as usize)
            .ok_or("StaticMesh section range overflow")?;
        if from % 3 != 0 || section.index_count % 3 != 0 || section.max_vertex as usize >= vertices
        {
            return Err("StaticMesh section vertex/index bounds are invalid".into());
        }
        let selected = indices
            .get(from..end)
            .ok_or("StaticMesh section exceeds index buffer")?;
        if selected
            .iter()
            .any(|&v| v < section.min_vertex || v > section.max_vertex)
        {
            return Err("StaticMesh section references vertices outside its source bounds".into());
        }
        for item in covered
            .get_mut(from..end)
            .ok_or("StaticMesh section coverage exceeds index buffer")?
        {
            if *item {
                return Err("overlapping StaticMesh section index ranges".into());
            }
            *item = true;
        }
    }
    if covered.iter().any(|&v| !v) {
        return Err("StaticMesh sections do not cover the source index buffer".into());
    }
    Ok((
        Mesh {
            positions,
            normals,
            tangents,
            uvs,
            colors,
            indices,
            sections,
            offset: 0,
            consumed: 0,
            lod: 0,
            lod_count: 0,
        },
        [r.raw_bytes - start_raw, depth_bytes, reversed_bytes],
    ))
}

fn index_buffer(
    r: &mut Reader<'_>,
    vertices: usize,
    empty_allowed: bool,
) -> Result<Vec<u32>, String> {
    let wide = r.boolean()?;
    let (count, raw) = r.bulk(1, MAX_INDICES * 4)?;
    let width = if wide { 4 } else { 2 };
    if count % width != 0 || (!empty_allowed && count == 0) {
        return Err("invalid StaticMesh index byte count".into());
    }
    r.boolean()?; // native bShouldExpandTo32Bit, independent of stored width
    let indices = raw
        .chunks_exact(width)
        .map(|p| {
            if wide {
                u32::from_le_bytes(p.try_into().unwrap())
            } else {
                u16::from_le_bytes(p.try_into().unwrap()) as u32
            }
        })
        .collect::<Vec<_>>();
    if indices.len() > MAX_INDICES || indices.iter().any(|&v| v as usize >= vertices) {
        return Err("StaticMesh index exceeds source vertex buffer".into());
    }
    Ok(indices)
}

fn sampler(r: &mut Reader<'_>) -> Result<(), String> {
    let probabilities = r.count(MAX_INDICES / 3)?;
    for _ in 0..probabilities {
        let probability = r.real()?;
        if !(0.0..=1.0).contains(&probability) {
            return Err("invalid StaticMesh sampler probability".into());
        }
    }
    let aliases = r.count(MAX_INDICES / 3)?;
    if aliases != probabilities {
        return Err("StaticMesh sampler array counts differ".into());
    }
    for _ in 0..aliases {
        if r.word()? as usize >= aliases {
            return Err("StaticMesh sampler alias out of bounds".into());
        }
    }
    if r.real()? < 0.0 {
        return Err("negative StaticMesh sampler weight".into());
    }
    Ok(())
}

fn packed(bytes: &[u8], high: bool) -> [f32; 4] {
    std::array::from_fn(|axis| {
        if high {
            (i16::from_le_bytes(bytes[axis * 2..axis * 2 + 2].try_into().unwrap()) as f32 / 32767.0)
                .max(-1.0)
        } else {
            (bytes[axis] as i8 as f32 / 127.0).max(-1.0)
        }
    })
}
fn finite(values: &[f32]) -> Result<(), String> {
    if values.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err("non-finite StaticMesh vertex attribute".into())
    }
}
fn half(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = (bits >> 10) & 31;
    let mantissa = bits & 1023;
    match exponent {
        0 => sign * f32::from(mantissa) * 2f32.powi(-24),
        31 if mantissa != 0 => f32::NAN,
        31 => sign * f32::INFINITY,
        _ => sign * (1.0 + f32::from(mantissa) / 1024.0) * 2f32.powi(i32::from(exponent) - 15),
    }
}
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    raw_bytes: usize,
}
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .at
            .checked_add(n)
            .ok_or("StaticMesh native range overflow")?;
        let bytes = self
            .bytes
            .get(self.at..end)
            .ok_or("truncated StaticMesh native LOD")?;
        self.at = end;
        Ok(bytes)
    }
    fn word(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn count(&mut self, max: usize) -> Result<usize, String> {
        let value = self.word()? as usize;
        if value > max {
            Err("StaticMesh count exceeds decode budget".into())
        } else {
            Ok(value)
        }
    }
    fn boolean(&mut self) -> Result<bool, String> {
        match self.word()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("invalid StaticMesh native bool32".into()),
        }
    }
    fn real(&mut self) -> Result<f32, String> {
        let value = f32::from_bits(self.word()?);
        if value.is_finite() {
            Ok(value)
        } else {
            Err("non-finite StaticMesh native scalar".into())
        }
    }
    fn strip(&mut self) -> Result<(u8, u8), String> {
        let flags = self.take(2)?;
        if flags[1] & !15 != 0 {
            return Err("unsupported StaticMesh class strip flags".into());
        }
        Ok((flags[0], flags[1]))
    }
    fn bulk(&mut self, expected: usize, max: usize) -> Result<(usize, &'a [u8]), String> {
        if self.word()? as usize != expected {
            return Err("StaticMesh native bulk element width differs".into());
        }
        let count = self.count(max)?;
        let bytes = self.take(
            expected
                .checked_mul(count)
                .ok_or("StaticMesh bulk size overflow")?,
        )?;
        self.raw_bytes = self
            .raw_bytes
            .checked_add(bytes.len())
            .ok_or("StaticMesh raw buffer size overflow")?;
        Ok((count, bytes))
    }
    fn bulk_any(&mut self, max: usize) -> Result<(), String> {
        let width = self.word()? as usize;
        let count = self.count(max)?;
        let size = width
            .checked_mul(count)
            .ok_or("StaticMesh auxiliary bulk size overflow")?;
        if size > max || (width == 0 && count != 0) {
            return Err("StaticMesh auxiliary bulk exceeds budget".into());
        }
        self.take(size)?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "static_mesh_tests.rs"]
mod tests;
