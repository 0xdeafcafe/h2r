//! Bounded readers for UE5 cooked skeletal LOD vertex streams.
//!
//! The caller supplies the native stream boundary after resolving a cooked
//! object's properties and bulk references. [`discover_streams`] locates
//! independently validated stream frames for inspection when class mappings
//! are unavailable; it does not guess UObject properties or attach a material
//! or skeleton. Positions retain Unreal's axes and centimetres. Section bone
//! indices remain local until the caller supplies the serialized bone maps.
//!
//! Layout reference: unrealfs `src/skeletal_mesh.rs`, MIT, copyright
//! (c) 2026 lmmtrr. This reader is independently implemented. The relevant
//! layouts are position/index bulk arrays, static vertex buffers and UE5
//! skin weight buffers; no reference implementation code is included.

/// Resource budgets, checked before allocating decoded arrays.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Maximum source bytes inspected in a discovery operation.
    pub bytes: usize,
    /// Maximum vertices in one LOD.
    pub vertices: usize,
    /// Maximum triangle indices in one LOD.
    pub indices: usize,
    /// Maximum independently framed LOD candidates.
    pub candidates: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            bytes: 64 << 20,
            vertices: 1_000_000,
            indices: 6_000_000,
            candidates: 16,
        }
    }
}

/// One serialized skin influence. The bone is local to a render section.
#[derive(Clone, Debug, PartialEq)]
pub struct Influence {
    /// Index into the section's serialized bone map.
    pub bone: u16,
    /// Weight in [0, 1], retaining all serialized influences.
    pub weight: f32,
}

/// Decoded native streams, without invented section or asset bindings.
#[derive(Clone, Debug, PartialEq)]
pub struct Streams {
    /// Triangle-list indices.
    pub indices: Vec<u32>,
    /// Positions in source centimetres and axes.
    pub positions: Vec<[f32; 3]>,
    /// Source normals from the packed tangent Z vectors.
    pub normals: Vec<[f32; 3]>,
    /// Texture coordinate channels, each in vertex order.
    pub uvs: Vec<Vec<[f32; 2]>>,
    /// All nonzero influences, one list per vertex.
    pub bone_weights: Vec<Vec<Influence>>,
    /// Number of source bytes consumed through the skin lookup buffer.
    /// Colour and optional trailing buffers remain outside this reader.
    pub consumed: usize,
}

/// One serialized section and its local-to-skeleton bone mapping.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    /// Material slot index. Resolving it to an object is the package reader's job.
    pub material: u16,
    /// First triangle-list index.
    pub first_index: u32,
    /// Number of triangle-list indices.
    pub index_count: u32,
    /// First vertex of this section.
    pub first_vertex: u32,
    /// Number of vertices belonging to the section.
    pub vertex_count: u32,
    /// Section-local bone index to source skeleton node index.
    pub bone_map: Vec<u16>,
}

/// A structurally validated native frame found in a bounded source slice.
#[derive(Clone, Debug, PartialEq)]
pub struct Located {
    /// Offset in the supplied source slice, never a hardcoded package offset.
    pub offset: usize,
    /// Decoded stream frame.
    pub streams: Streams,
}

/// A uniquely validated section table preceding a discovered stream frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SectionBinding {
    /// Source section-table byte offset.
    pub offset: usize,
    /// Selected native section extension width.
    pub extension_bytes: usize,
    /// Source section definitions including local bone maps.
    pub sections: Vec<Section>,
    /// Serialized source active-bone indices.
    pub active_bones: Vec<u16>,
}

/// Locate a unique serialized section/active-bone table ending at this
/// frame. This is bounded structural discovery, not UObject schema parsing.
/// The tables must own every vertex, reference valid indices, and map each
/// weighted bone to the declared active set. Ambiguous layouts are refused.
pub fn discover_sections(
    bytes: &[u8],
    frame: &Located,
    limits: Limits,
) -> Result<SectionBinding, String> {
    if bytes.len() > limits.bytes || frame.offset > bytes.len() {
        return Err("skeletal section discovery exceeds source byte budget".into());
    }
    let mut found = None;
    let start = frame.offset.saturating_sub(1 << 20);
    for offset in start..frame.offset.saturating_sub(8) {
        let candidate = &bytes[offset..frame.offset];
        let count = u32::from_le_bytes(candidate[..4].try_into().unwrap());
        if count == 0
            || count > 256
            || candidate[4] & !7 != 0
            || candidate[4] & 3 != 1
            || candidate[5] > 7
        {
            continue;
        }
        for extra in [0, 4, 8] {
            let Ok((sections, consumed)) = read_sections(candidate, extra, limits) else {
                continue;
            };
            let mut r = Reader {
                bytes: candidate,
                at: consumed,
            };
            let Ok(count) = r.count(65_536) else { continue };
            if count == 0 {
                continue;
            }
            let Ok(raw) = r.take(count * 2) else { continue };
            let active_bones: Vec<_> = raw
                .chunks_exact(2)
                .map(|p| u16::from_le_bytes(p.try_into().unwrap()))
                .collect();
            if active_bones.windows(2).any(|p| p[0] >= p[1]) {
                continue;
            }
            let Ok(size) = r.u32() else { continue };
            if r.at != candidate.len() || (size as usize) < frame.streams.consumed {
                continue;
            }
            if sections
                .iter()
                .flat_map(|s| &s.bone_map)
                .any(|bone| active_bones.binary_search(bone).is_err())
            {
                continue;
            }
            if mapped_weights(&frame.streams, &sections, 65_536).is_err() {
                continue;
            }
            let binding = SectionBinding {
                offset,
                extension_bytes: extra,
                sections,
                active_bones,
            };
            if found.is_some() {
                return Err("ambiguous skeletal section tables; resolve the native boundary from the class schema".into());
            }
            found = Some(binding);
        }
    }
    found.ok_or_else(|| "no complete skeletal section table matches the native streams".into())
}

/// Read UE5 cooked render sections at a caller-resolved section table.
/// `extra` is the selected serialized section layout's extension width
/// (0, 4 or 8); this function does not guess it from arbitrary bytes.
/// Returns the sections and consumed byte count, leaving active bones and
/// the following LOD resource header to the caller.
pub fn read_sections(
    bytes: &[u8],
    extra: usize,
    limits: Limits,
) -> Result<(Vec<Section>, usize), String> {
    if !matches!(extra, 0 | 4 | 8) {
        return Err("unsupported UE5 skeletal section layout".into());
    }
    let mut r = Reader { bytes, at: 0 };
    let count = r.count(256)?;
    if count == 0 {
        return Err("skeletal LOD has no render sections".into());
    }
    let mut sections = Vec::with_capacity(count);
    for _ in 0..count {
        r.strip()?;
        let class_flags = bytes[r.at - 1];
        let material = r.u16()?;
        if material > i16::MAX as u16 {
            return Err("negative skeletal material slot".into());
        }
        let first_index = r.u32()?;
        let triangles = r.count(limits.indices / 3)?;
        r.boolean()?;
        r.u8()?;
        r.boolean()?;
        r.take(extra)?;
        let first_vertex = r.u32()?;
        let cloth = r.count(65_536)?;
        r.take(
            cloth
                .checked_mul(64)
                .ok_or("skeletal cloth range overflow")?,
        )?;
        let bones = r.count(65_536)?;
        let mut bone_map = Vec::with_capacity(bones);
        for _ in 0..bones {
            bone_map.push(r.u16()?);
        }
        let vertex_count = r.count(limits.vertices)? as u32;
        let influences = r.count(12)?;
        if influences == 0 {
            return Err("skeletal section has no influences".into());
        }
        r.take(22)?;
        if class_flags & 1 == 0 {
            let duplicated = r.count(limits.vertices)?;
            r.take(
                duplicated
                    .checked_mul(4)
                    .ok_or("skeletal duplicated vertex range overflow")?,
            )?;
            let duplicated = r.count(limits.vertices)?;
            r.take(
                duplicated
                    .checked_mul(8)
                    .ok_or("skeletal duplicated index range overflow")?,
            )?;
        }
        r.boolean()?;
        sections.push(Section {
            material,
            first_index,
            index_count: (triangles * 3) as u32,
            first_vertex,
            vertex_count,
            bone_map,
        });
    }
    Ok((sections, r.at))
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, size: usize) -> Result<&'a [u8], String> {
        let end = self
            .at
            .checked_add(size)
            .ok_or("skeletal stream range overflow")?;
        let bytes = self.bytes.get(self.at..end).ok_or_else(|| {
            format!(
                "truncated skeletal stream at {} requesting {size} bytes",
                self.at
            )
        })?;
        self.at = end;
        Ok(bytes)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn boolean(&mut self) -> Result<bool, String> {
        match self.u32()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("invalid skeletal stream boolean".into()),
        }
    }
    fn count(&mut self, max: usize) -> Result<usize, String> {
        let count = self.u32()? as usize;
        if count > max {
            return Err("skeletal stream count exceeds budget".into());
        }
        Ok(count)
    }
    fn strip(&mut self) -> Result<(), String> {
        let global = self.u8()?;
        self.u8()?;
        if global & 2 != 0 {
            return Err("skeletal audio-visual data was stripped".into());
        }
        Ok(())
    }
    fn bulk(&mut self, stride: usize, max: usize) -> Result<(usize, &'a [u8]), String> {
        if self.u32()? as usize != stride {
            return Err("unsupported skeletal bulk element width".into());
        }
        let count = self.count(max)?;
        let bytes = self.take(
            stride
                .checked_mul(count)
                .ok_or("skeletal bulk size overflow")?,
        )?;
        Ok((count, bytes))
    }
}

fn finite(values: &[f32]) -> Result<(), String> {
    if values.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err("non-finite skeletal vertex attribute".into())
    }
}

/// Decode one cooked UE5 frame starting at its strip flags and index buffer.
/// Supports 16/32-bit indices, 8/16-bit signed packed normals, half/full UVs,
/// and fixed or variable influences with 8/16-bit bone indices and weights.
/// Older engine weight layouts and stripped buffers are explicit errors.
pub fn read_streams(bytes: &[u8], limits: Limits) -> Result<Streams, String> {
    let mut r = Reader { bytes, at: 0 };
    r.strip()?;
    let width = r.u8()? as usize;
    if !matches!(width, 2 | 4) {
        return Err("unsupported skeletal index width".into());
    }
    let (index_count, raw) = r.bulk(width, limits.indices)?;
    if index_count == 0 || index_count % 3 != 0 {
        return Err("skeletal indices are not a nonempty triangle list".into());
    }
    let indices: Vec<u32> = raw
        .chunks_exact(width)
        .map(|p| {
            if width == 2 {
                u16::from_le_bytes(p.try_into().unwrap()) as u32
            } else {
                u32::from_le_bytes(p.try_into().unwrap())
            }
        })
        .collect();
    if r.u32()? != 12 {
        return Err("unsupported skeletal position stride".into());
    }
    let vertices = r.count(limits.vertices)?;
    if vertices == 0 {
        return Err("skeletal LOD contains no vertices".into());
    }
    let (count, raw) = r.bulk(12, limits.vertices)?;
    if count != vertices {
        return Err("skeletal position counts disagree".into());
    }
    let mut positions = Vec::with_capacity(vertices);
    for p in raw.chunks_exact(12) {
        let position =
            std::array::from_fn(|i| f32::from_le_bytes(p[i * 4..i * 4 + 4].try_into().unwrap()));
        finite(&position)?;
        positions.push(position);
    }
    if indices.iter().any(|&i| i as usize >= vertices) {
        return Err("skeletal index is outside the vertex buffer".into());
    }
    r.strip()?;
    let channels = r.count(8)?;
    if channels == 0 {
        return Err("skeletal vertex buffer has no UV channels".into());
    }
    if r.count(limits.vertices)? != vertices {
        return Err("skeletal tangent vertex count disagrees".into());
    }
    let full_uv = r.boolean()?;
    let high_tangent = r.boolean()?;
    let tangent_width = if high_tangent { 16 } else { 8 };
    let (count, raw) = r.bulk(tangent_width, limits.vertices)?;
    if count != vertices {
        return Err("skeletal tangent count disagrees".into());
    }
    let mut normals = Vec::with_capacity(vertices);
    for p in raw.chunks_exact(tangent_width) {
        let z = &p[tangent_width / 2..];
        let normal = std::array::from_fn(|i| {
            if high_tangent {
                (i16::from_le_bytes(z[i * 2..i * 2 + 2].try_into().unwrap()) as f32 / 32767.0)
                    .max(-1.0)
            } else {
                (z[i] as i8 as f32 / 127.0).max(-1.0)
            }
        });
        if normal.iter().map(|x| x * x).sum::<f32>() < 0.01 {
            return Err("skeletal packed normal has no direction".into());
        }
        normals.push(normal);
    }
    let uv_width = if full_uv { 8 } else { 4 };
    let uv_count = vertices
        .checked_mul(channels)
        .ok_or("skeletal UV count overflow")?;
    let (count, raw) = r.bulk(uv_width, uv_count)?;
    if count != uv_count {
        return Err("skeletal UV count disagrees".into());
    }
    let mut uvs = vec![Vec::with_capacity(vertices); channels];
    for row in raw.chunks_exact(uv_width * channels) {
        for (channel, p) in row.chunks_exact(uv_width).enumerate() {
            let uv = std::array::from_fn(|i| {
                if full_uv {
                    f32::from_le_bytes(p[i * 4..i * 4 + 4].try_into().unwrap())
                } else {
                    half(u16::from_le_bytes(p[i * 2..i * 2 + 2].try_into().unwrap()))
                }
            });
            finite(&uv)?;
            uvs[channel].push(uv);
        }
    }
    let bone_weights = weights(&mut r, vertices)?;
    Ok(Streams {
        indices,
        positions,
        normals,
        uvs,
        bone_weights,
        consumed: r.at,
    })
}

fn half(bits: u16) -> f32 {
    let sign = if bits & 0x8000 == 0 { 1.0 } else { -1.0 };
    let exp = (bits >> 10) & 31;
    let mantissa = bits & 1023;
    match exp {
        0 => sign * f32::from(mantissa) * 2f32.powi(-24),
        31 if mantissa != 0 => f32::NAN,
        31 => sign * f32::INFINITY,
        _ => sign * (1.0 + f32::from(mantissa) / 1024.0) * 2f32.powi(i32::from(exp) - 15),
    }
}

fn weights(r: &mut Reader<'_>, vertices: usize) -> Result<Vec<Vec<Influence>>, String> {
    r.strip()?;
    let variable = r.boolean()?;
    let maximum = r.count(12)?;
    if maximum == 0 {
        return Err("skeletal skin buffer has no influences".into());
    }
    let total = r.count(
        vertices
            .checked_mul(maximum)
            .ok_or("skin influence count overflow")?,
    )?;
    if r.count(vertices)? != vertices {
        return Err("skeletal skin vertex count disagrees".into());
    }
    let index_width = if r.boolean()? { 2 } else { 1 };
    let weight_width = if r.boolean()? { 2 } else { 1 };
    let max_data = vertices
        .checked_mul(maximum)
        .and_then(|n| n.checked_mul(index_width + weight_width))
        .ok_or("skin data size overflow")?;
    let (data_count, raw) = r.bulk(1, max_data)?;
    r.strip()?;
    let lookup_vertices = r.count(vertices)?;
    let (lookup_count, lookup) = r.bulk(4, vertices)?;
    if variable && (lookup_vertices != vertices || lookup_count != vertices) {
        return Err("skeletal variable influence lookup count disagrees".into());
    }
    if !variable
        && (lookup_vertices != 0
            || lookup_count != 0
            || total != vertices * maximum
            || data_count != max_data)
    {
        return Err("unsupported fixed skeletal influence or lookup layout".into());
    }
    let mut result = Vec::with_capacity(vertices);
    let mut actual_total = 0usize;
    for vertex in 0..vertices {
        let (offset, count) = if variable {
            let entry = u32::from_le_bytes(lookup[vertex * 4..vertex * 4 + 4].try_into().unwrap());
            ((entry >> 8) as usize, (entry & 255) as usize)
        } else {
            (vertex * maximum * (index_width + weight_width), maximum)
        };
        if count == 0 || count > maximum {
            return Err("skeletal vertex influence count exceeds maximum".into());
        }
        actual_total = actual_total
            .checked_add(count)
            .ok_or("skin influence count overflow")?;
        let end = offset
            .checked_add(count * (index_width + weight_width))
            .ok_or("skin vertex range overflow")?;
        let bytes = raw
            .get(offset..end)
            .ok_or("skin vertex extends outside its data buffer")?;
        let mut influences = Vec::with_capacity(count);
        for i in 0..count {
            let bone = if index_width == 2 {
                u16::from_le_bytes(bytes[i * 2..i * 2 + 2].try_into().unwrap())
            } else {
                u16::from(bytes[i])
            };
            let at = count * index_width + i * weight_width;
            let weight = if weight_width == 2 {
                u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
            } else {
                u16::from(bytes[at])
            };
            if weight != 0 {
                influences.push(Influence {
                    bone,
                    weight: f32::from(weight) / if weight_width == 2 { 65535.0 } else { 255.0 },
                });
            }
        }
        if influences.is_empty() {
            return Err("skeletal vertex has no nonzero skin weight".into());
        }
        result.push(influences);
    }
    if actual_total != total {
        return Err("skeletal total influence count disagrees".into());
    }
    Ok(result)
}

/// Find complete, nonoverlapping stream frames, without guessing property
/// widths. Every candidate must agree across indices, positions, tangents,
/// UVs and skin weights. This does not resolve sections or UObject links.
pub fn discover_streams(bytes: &[u8], limits: Limits) -> Result<Vec<Located>, String> {
    if bytes.len() > limits.bytes {
        return Err("skeletal stream discovery exceeds source byte budget".into());
    }
    let mut found = Vec::<Located>::new();
    let mut offset = 0usize;
    let mut attempts = 0usize;
    while offset.checked_add(27).is_some_and(|end| end <= bytes.len()) {
        let candidate = &bytes[offset..];
        let width = usize::from(candidate[2]);
        let count = u32::from_le_bytes(candidate[7..11].try_into().unwrap()) as usize;
        let header_width = u32::from_le_bytes(candidate[3..7].try_into().unwrap()) as usize;
        let position = width.checked_mul(count).and_then(|n| n.checked_add(11));
        let plausible = candidate[0] & !7 == 0
            && candidate[0] & 2 == 0
            && candidate[1] <= 7
            && matches!(width, 2 | 4)
            && header_width == width
            && count > 0
            && count <= limits.indices
            && count % 3 == 0
            && position
                .and_then(|at| at.checked_add(16).and_then(|end| candidate.get(at..end)))
                .is_some_and(|v| {
                    let vertices = u32::from_le_bytes(v[4..8].try_into().unwrap()) as usize;
                    v[..4] == 12u32.to_le_bytes()
                        && v[8..12] == 12u32.to_le_bytes()
                        && v[4..8] == v[12..16]
                        && vertices > 0
                        && vertices <= limits.vertices
                });
        if plausible {
            attempts += 1;
            if attempts > limits.candidates.saturating_mul(16).max(16) {
                return Err("skeletal stream discovery exceeds frame validation budget".into());
            }
            if let Ok(streams) = read_streams(candidate, limits) {
                if found.len() >= limits.candidates {
                    return Err(
                        "skeletal stream discovery has too many validated candidates".into(),
                    );
                }
                let consumed = streams.consumed;
                found.push(Located { offset, streams });
                offset += consumed;
                continue;
            }
        }
        offset += 1;
    }
    Ok(found)
}

/// Validate actual serialized section ranges and map every weighted local
/// bone through its section's bone map. Refuse missing/overlapping ranges
/// or unknown bones instead of silently binding them to node zero.
pub fn mapped_weights(
    streams: &Streams,
    sections: &[Section],
    bones: usize,
) -> Result<Vec<Vec<Influence>>, String> {
    let mut mapped = vec![None; streams.positions.len()];
    for section in sections {
        let start = section.first_vertex as usize;
        let end = start
            .checked_add(section.vertex_count as usize)
            .ok_or("section vertex range overflow")?;
        let index_end = (section.first_index as usize)
            .checked_add(section.index_count as usize)
            .ok_or("section index range overflow")?;
        if end > mapped.len() || index_end > streams.indices.len() || section.index_count % 3 != 0 {
            return Err("skeletal section range exceeds LOD".into());
        }
        if streams.indices[section.first_index as usize..index_end]
            .iter()
            .any(|&v| (v as usize) < start || v as usize >= end)
        {
            return Err("skeletal section index references another section's vertices".into());
        }
        if section
            .bone_map
            .iter()
            .any(|&bone| usize::from(bone) >= bones)
        {
            return Err("skeletal section maps to an unknown source bone".into());
        }
        for vertex in start..end {
            if mapped[vertex].is_some() {
                return Err("skeletal section vertex ranges overlap".into());
            }
            let influences = streams
                .bone_weights
                .get(vertex)
                .ok_or("skin vertex count differs from positions")?;
            let mut out = Vec::with_capacity(influences.len());
            for influence in influences {
                let bone = *section
                    .bone_map
                    .get(usize::from(influence.bone))
                    .ok_or("skin bone is outside section bone map")?;
                out.push(Influence {
                    bone,
                    weight: influence.weight,
                });
            }
            mapped[vertex] = Some(out);
        }
    }
    mapped
        .into_iter()
        .map(|entry| entry.ok_or_else(|| "skeletal vertex has no owning section".into()))
        .collect()
}

#[cfg(test)]
#[path = "skeletal_mesh_tests.rs"]
mod tests;
