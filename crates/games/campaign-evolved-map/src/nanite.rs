//! Bounded UE 5.4/5.5 Nanite streaming-page triangle topology.
//!
//! Format reference: CUE4Parse, Apache-2.0, commit
//! `cdfa8a2d2cb351331b017f15e0deeca53dc6ea6f`,
//! `UE4/Assets/Exports/Nanite/{FCluster,FNaniteStreamableData,FPageDiskHeader}.cs`:
//! <https://github.com/FabianFG/CUE4Parse>. This implementation walks the
//! serialized triangle strips in order instead of the reference's random-access
//! GPU-style reconstruction. The source stream supplies every triangle edge.
//!
//! Indices address the cluster's logical vertices, including referenced
//! vertices. [`decode_geometry_page`] adds positions, attributes and material
//! slots; [`resolve_pages`] fills cross-page references. Resource hierarchy
//! and LOD selection remain the caller's responsibility. Triangle topology
//! alone does not constitute a renderable mesh.

const MAX_CLUSTERS: usize = 256;
const MAX_VERTICES: u32 = 256;
const MAX_TRIANGLES: u32 = 128;
const DISK_HEADER: usize = 24;
const CLUSTER_DISK_HEADER: usize = 36;
const GPU_HEADER: usize = 16;
const GPU_CLUSTER_FLOAT4S: usize = 8;

/// One decoded page. Offsets below are relative to the supplied page bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    /// Start of the page disk header, after the fixup chunk.
    pub disk_header_offset: usize,
    /// Start of the GPU header, after all cluster disk headers.
    pub gpu_header_offset: usize,
    /// Local triangle topology, in serialized cluster order.
    pub clusters: Vec<Cluster>,
}

/// A cluster's exact topology and source stream locations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cluster {
    /// Logical vertex slots, both independently encoded and references.
    pub vertex_count: u16,
    /// Vertex slots requiring another cluster/page's data.
    pub referenced_vertices: u16,
    /// Source triangle winding, cyclically rotated to its lowest vertex first.
    pub triangles: Vec<[u16; 3]>,
    /// Source leaf/root flags; callers must select an appropriate LOD.
    pub flags: u32,
    /// Low, middle and high byte streams. They include vertex attributes too.
    pub byte_stream_offsets: [usize; 3],
    /// Per-cluster logical-vertex reference bitmask, 256 bits.
    pub vertex_reference_mask_offset: usize,
}

/// Decode topology from one bounded UE 5.4/5.5 Nanite page with its fixup chunk.
///
/// The caller locates the page using the resource's page streaming table, rather
/// than scanning for magic. UE 5.6 changes vertex packing and 5.7 changes disk
/// headers; those layouts are outside this explicit format entry point.
pub fn decode_page(bytes: &[u8]) -> Result<Page, String> {
    if u16le(bytes, 0)? != 0x464e {
        return Err("Nanite page lacks NF fixup magic".into());
    }
    let count = usize::from(u16le(bytes, 2)?);
    if count == 0 || count > MAX_CLUSTERS {
        return Err(format!(
            "Nanite cluster count {count} exceeds supported page budget"
        ));
    }
    let hierarchy_fixups = usize::from(u16le(bytes, 4)?);
    let cluster_fixups = usize::from(u16le(bytes, 6)?);
    let disk = 8 + hierarchy_fixups * 16 + cluster_fixups * 8;
    if usize::try_from(u32le(bytes, disk)?).map_err(|_| "cluster count overflow")? != count {
        return Err("Nanite fixup and disk cluster counts differ".into());
    }
    let raw_float4s = u32le(bytes, disk + 4)? as usize;
    if raw_float4s < count * GPU_CLUSTER_FLOAT4S {
        return Err("Nanite raw GPU data is shorter than its cluster records".into());
    }
    let strip_masks = absolute(bytes, disk, u32le(bytes, disk + 16)?, count * 48)?;
    let vertex_masks = absolute(bytes, disk, u32le(bytes, disk + 20)?, count * 32)?;
    let headers = disk + DISK_HEADER;
    let gpu = headers + count * CLUSTER_DISK_HEADER;
    range(bytes, headers, count * CLUSTER_DISK_HEADER)?;
    range(
        bytes,
        gpu,
        GPU_HEADER + raw_float4s.checked_mul(16).ok_or("GPU size overflow")?,
    )?;
    if u32le(bytes, gpu)? & 0xffff != count as u32 {
        return Err("Nanite disk and GPU cluster counts differ".into());
    }
    let origin = gpu + GPU_HEADER;
    let mut clusters = Vec::with_capacity(count);
    let mut page_refs = 0u32;
    for i in 0..count {
        let disk_cluster = headers + i * CLUSTER_DISK_HEADER;
        let gpu_cluster = origin + i * 16;
        let vertices = u32le(bytes, gpu_cluster)? & 0x1ff;
        let triangles = u32le(bytes, gpu_cluster + 4)? & 0xff;
        if vertices == 0 || vertices > MAX_VERTICES || triangles == 0 || triangles > MAX_TRIANGLES {
            return Err(format!(
                "Nanite cluster {i} has unsupported vertex/triangle counts {vertices}/{triangles}"
            ));
        }
        let refs = u32le(bytes, disk_cluster + 24)?;
        if refs > vertices {
            return Err(format!(
                "Nanite cluster {i} references more vertices than it contains"
            ));
        }
        page_refs = page_refs
            .checked_add(refs)
            .ok_or("reference count overflow")?;
        let index_base = absolute(bytes, disk, u32le(bytes, disk_cluster)?, 0)?;
        let masks = std::array::from_fn(|word| {
            let at = strip_masks + i * 48 + word * 12;
            // The complete mask table's bounds were checked above.
            [
                read_u32(&bytes[at..at + 4]),
                read_u32(&bytes[at + 4..at + 8]),
                read_u32(&bytes[at + 8..at + 12]),
            ]
        });
        let decoded = decode_cluster(
            bytes,
            index_base,
            vertices,
            triangles,
            masks,
            u32le(bytes, disk_cluster + 28)?,
            u32le(bytes, disk_cluster + 32)?,
        )
        .map_err(|why| format!("Nanite cluster {i}: {why}"))?;
        let byte_stream_offsets = [
            absolute(bytes, disk, u32le(bytes, disk_cluster + 12)?, 0)?,
            absolute(bytes, disk, u32le(bytes, disk_cluster + 16)?, 0)?,
            absolute(bytes, disk, u32le(bytes, disk_cluster + 20)?, 0)?,
        ];
        let reference_mask = vertex_masks + i * 32;
        let mut reference_count = 0u32;
        for vertex in 0..256 {
            let marked = (bytes[reference_mask + vertex / 8] >> (vertex % 8)) & 1 != 0;
            if marked && vertex >= vertices as usize {
                return Err(format!(
                    "Nanite cluster {i} reference mask exceeds its vertex count"
                ));
            }
            reference_count += u32::from(marked);
        }
        if reference_count != refs {
            return Err(format!(
                "Nanite cluster {i} reference mask and count differ"
            ));
        }
        let flags = u32le(bytes, gpu_cluster + 4 * count * 16 + 12)?;
        clusters.push(Cluster {
            vertex_count: vertices as u16,
            referenced_vertices: refs as u16,
            triangles: decoded,
            flags,
            byte_stream_offsets,
            vertex_reference_mask_offset: reference_mask,
        });
    }
    if page_refs != u32le(bytes, disk + 8)? {
        return Err("Nanite page and cluster reference counts differ".into());
    }
    Ok(Page {
        disk_header_offset: disk,
        gpu_header_offset: gpu,
        clusters,
    })
}

fn decode_cluster(
    bytes: &[u8],
    index_base: usize,
    vertices: u32,
    triangle_count: u32,
    masks: [[u32; 3]; 4],
    reference_prefixes: u32,
    new_vertex_prefixes: u32,
) -> Result<Vec<[u16; 3]>, String> {
    let mut next_vertex = 0u32;
    let mut reference_count = 0u32;
    let mut previous = [0u32; 3];
    let mut previous_left = false;
    let mut output = Vec::with_capacity(triangle_count as usize);
    for triangle in 0..triangle_count {
        let word = (triangle / 32) as usize;
        let bit = triangle % 32;
        let [starts, lefts, references] = masks[word];
        let start = starts & (1 << bit) != 0;
        let left = lefts & (1 << bit) != 0;
        let reference = references & (1 << bit) != 0;
        if bit == 0 {
            if !start {
                return Err("each 32-triangle strip word must begin with a start triangle".into());
            }
            if word > 0 {
                let shift = (word - 1) * 10;
                if (reference_prefixes >> shift) & 0x3ff != reference_count
                    || (new_vertex_prefixes >> shift) & 0x3ff != next_vertex
                {
                    return Err("strip prefix counts differ from decoded vertex counts".into());
                }
            }
        }
        let base_vertex = next_vertex.checked_sub(1);
        let mut read_reference = || -> Result<u32, String> {
            let offset =
                usize::try_from(reference_count).map_err(|_| "index bit offset overflow")? * 5;
            let delta = bits5(bytes, index_base, offset)?;
            reference_count += 1;
            base_vertex
                .and_then(|base| base.checked_sub(delta))
                .ok_or_else(|| "triangle reference precedes the cluster's first vertex".into())
        };
        let mut indices = if start {
            let count = u32::from(left) * 2 + u32::from(reference);
            let mut indices = [0; 3];
            for (slot, index) in indices.iter_mut().enumerate() {
                *index = if (slot as u32) < count {
                    read_reference()?
                } else {
                    let index = next_vertex;
                    next_vertex += 1;
                    index
                };
            }
            previous_left = false;
            indices
        } else {
            let head = if reference {
                read_reference()?
            } else {
                let index = next_vertex;
                next_vertex += 1;
                index
            };
            match (left, previous_left) {
                (false, false) => [previous[0], previous[2], head],
                (false, true) => [previous[2], previous[1], head],
                (true, false) => [previous[1], head, previous[2]],
                (true, true) => [previous[0], head, previous[1]],
            }
        };
        if indices.iter().any(|&v| v >= vertices) || next_vertex > vertices {
            return Err("decoded triangle index exceeds the cluster's vertex count".into());
        }
        previous = indices;
        if !start {
            previous_left = left;
        }
        // A cyclic rotation preserves source winding and matches GPU decoding.
        if indices[1] < indices[0].min(indices[2]) {
            indices.rotate_left(1);
        } else if indices[2] < indices[0].min(indices[1]) {
            indices.rotate_left(2);
        }
        output.push(indices.map(|v| v as u16));
    }
    Ok(output)
}

fn bits5(bytes: &[u8], base: usize, bit: usize) -> Result<u32, String> {
    let offset = base.checked_add(bit / 8).ok_or("index offset overflow")?;
    let low = *bytes.get(offset).ok_or("truncated triangle index stream")? as u16;
    let shift = bit % 8;
    let pair = if shift > 3 {
        low | (u16::from(
            *bytes
                .get(offset + 1)
                .ok_or("truncated triangle index stream")?,
        ) << 8)
    } else {
        low
    };
    Ok(u32::from((pair >> shift) & 31))
}

fn absolute(bytes: &[u8], base: usize, offset: u32, size: usize) -> Result<usize, String> {
    let at = base
        .checked_add(offset as usize)
        .ok_or("page offset overflow")?;
    range(bytes, at, size)?;
    Ok(at)
}

fn range(bytes: &[u8], at: usize, size: usize) -> Result<&[u8], String> {
    bytes
        .get(at..at.checked_add(size).ok_or("page range overflow")?)
        .ok_or_else(|| "truncated Nanite page".into())
}

fn read_u32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes.try_into().expect("bounded four-byte word"))
}

fn u32le(bytes: &[u8], at: usize) -> Result<u32, String> {
    Ok(read_u32(range(bytes, at, 4)?))
}
fn u16le(bytes: &[u8], at: usize) -> Result<u16, String> {
    Ok(u16::from_le_bytes(
        range(bytes, at, 2)?
            .try_into()
            .expect("bounded two-byte word"),
    ))
}

#[cfg(test)]
#[path = "nanite_tests.rs"]
mod tests;

/// The two supported attribute header layouts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Version {
    /// UE 5.4 packs UV count from bit 23.
    Ue54,
    /// UE 5.5 introduces the skinning bit and moves UV count to bit 24.
    Ue55,
}

/// One source vertex, in Unreal mesh coordinates and source UV space.
#[derive(Clone, Debug, PartialEq)]
pub struct Vertex {
    /// Source quantized position, also used to transcode vertex references.
    pub raw_position: [i32; 3],
    /// Decoded source position. No unit/axis conversion is performed here.
    pub position: [f32; 3],
    /// Source octahedral unit normal.
    pub normal: [f32; 3],
    /// Explicit tangent and handedness, or none when the source has none.
    pub tangent: Option<[f32; 4]>,
    /// Source vertex colour in serialized channel order.
    pub color: [u8; 4],
    /// Every source UV channel, without clamping UDIM coordinates.
    pub uvs: Vec<[f32; 2]>,
}

/// A reference to a logical vertex in this page or one of its dependencies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VertexReference {
    /// Zero is this page; N names dependencies[N - 1] from its resource row.
    pub dependency: u32,
    /// Referenced page's local cluster index.
    pub cluster: u16,
    /// Referenced cluster's logical vertex slot.
    pub vertex: u16,
}

/// The exact source data for a logical cluster vertex.
#[derive(Clone, Debug, PartialEq)]
pub enum VertexData {
    /// Independently encoded on this page.
    Local(Vertex),
    /// Resolved through the resource's page dependency table.
    Reference(VertexReference),
}

/// Attributes belonging to one topology cluster.
#[derive(Clone, Debug, PartialEq)]
pub struct GeometryCluster {
    /// Logical vertex slots, in exactly the triangle indices' order.
    pub vertices: Vec<VertexData>,
    /// One source material slot per triangle.
    pub triangle_materials: Vec<u16>,
    /// Source position grid precision; one unit is 2^-precision.
    pub position_precision: i32,
    /// Source cluster box, useful for validating decoded positions.
    pub bounds_center: [f32; 3],
    /// Source cluster box half extents.
    pub bounds_extent: [f32; 3],
}

/// Geometry decoded from one page; referenced vertices remain explicit.
#[derive(Clone, Debug, PartialEq)]
pub struct GeometryPage {
    /// Exact triangles and cluster metadata.
    pub topology: Page,
    /// Source vertex streams and material slots, in cluster order.
    pub clusters: Vec<GeometryCluster>,
}

/// Decode positions, normals, explicit tangents, colours, UVs and materials.
///
/// Skinning/voxel extensions and UV layouts beyond four channels are refused.
/// A source without explicit tangents returns `None`, never invented tangents.
/// References must be resolved with the resource's actual dependency table.
pub fn decode_geometry_page(bytes: &[u8], version: Version) -> Result<GeometryPage, String> {
    let topology = decode_page(bytes)?;
    let count = topology.clusters.len();
    let mut clusters = Vec::with_capacity(count);
    for (i, cluster) in topology.clusters.iter().enumerate() {
        let disk = topology.disk_header_offset + DISK_HEADER + i * CLUSTER_DISK_HEADER;
        let gpu = topology.gpu_header_offset + GPU_HEADER + i * 16;
        let lane = |n: usize| gpu + n * count * 16;
        let origin: [i32; 3] =
            std::array::from_fn(|axis| u32le(bytes, lane(1) + axis * 4).unwrap() as i32);
        let packed = u32le(bytes, lane(1) + 12)?;
        let precision = ((packed >> 3) & 63) as i32 - 20;
        let position_bits = [(packed >> 9) & 31, (packed >> 14) & 31, (packed >> 19) & 31];
        let normal_bits = (packed >> 24) & 15;
        let tangent_bits = (packed >> 28) & 15;
        if position_bits.iter().any(|&width| width > 24) || normal_bits == 0 {
            return Err(format!(
                "Nanite cluster {i}: unsupported position/normal precision"
            ));
        }
        let metadata = u32le(bytes, lane(5) + 4)?;
        let has_tangents = metadata & (1 << 22) != 0;
        let (uv_count, variable_color) = match version {
            Version::Ue54 => (((metadata >> 23) & 7) as usize, (metadata >> 26) & 1 != 0),
            Version::Ue55 => {
                if metadata & (1 << 23) != 0 {
                    return Err(format!(
                        "Nanite cluster {i}: skinned vertex extensions are not decoded"
                    ));
                }
                (((metadata >> 24) & 7) as usize, (metadata >> 27) & 1 != 0)
            }
        };
        if uv_count > 4 {
            return Err(format!("Nanite cluster {i}: more than four UV channels"));
        }
        if version == Version::Ue55 && u32le(bytes, lane(6) + 4)? >> 22 != 0 {
            return Err(format!(
                "Nanite cluster {i}: voxel extensions are not decoded"
            ));
        }
        let uv_base = absolute(
            bytes,
            topology.gpu_header_offset,
            metadata & 0x3f_ffff,
            uv_count * 8,
        )?;
        let mut uv_ranges = Vec::with_capacity(uv_count);
        for channel in 0..uv_count {
            let words = [
                u32le(bytes, uv_base + channel * 8)?,
                u32le(bytes, uv_base + channel * 8 + 4)?,
            ];
            let bits = words.map(|w| w & 31);
            if bits.iter().any(|&w| w > 24) {
                return Err(format!(
                    "Nanite cluster {i}: UV delta precision exceeds byte-plane format"
                ));
            }
            uv_ranges.push((words.map(|w| w >> 5), bits));
        }
        let non_refs = usize::from(cluster.vertex_count - cluster.referenced_vertices);
        let mut streams = cluster.byte_stream_offsets;
        let position_stream = take_stream(
            &mut streams,
            bytes_for(position_bits.into_iter().max().unwrap_or(0)),
            non_refs * 3,
        )?;
        let normal_stream = take_stream(&mut streams, bytes_for(normal_bits), non_refs * 2)?;
        let tangent_stream = if has_tangents {
            Some(take_stream(
                &mut streams,
                bytes_for(tangent_bits + 1),
                non_refs,
            )?)
        } else {
            None
        };
        let color_min = u32le(bytes, gpu + 8)?.to_le_bytes();
        let color_widths = u32le(bytes, gpu + 12)? & 0xffff;
        let color_bits = std::array::from_fn::<_, 4, _>(|axis| (color_widths >> (axis * 4)) & 15);
        if color_bits.iter().any(|&w| w > 8) {
            return Err(format!(
                "Nanite cluster {i}: colour precision exceeds one byte"
            ));
        }
        let color_stream = if variable_color {
            Some(take_stream(&mut streams, 1, non_refs * 4)?)
        } else {
            None
        };
        let mut uv_streams = Vec::with_capacity(uv_count);
        for (_, bits) in &uv_ranges {
            uv_streams.push(take_stream(
                &mut streams,
                bytes_for(bits[0].max(bits[1])),
                non_refs * 2,
            )?);
        }
        let mut previous_position = position_bits.map(|w| if w == 0 { 0 } else { 1 << (w - 1) });
        let mut previous_normal = [0; 2];
        let mut previous_tangent = [0];
        let mut previous_color = [0; 4];
        let mut previous_uv = vec![[0; 2]; uv_count];
        let mut vertices = Vec::with_capacity(cluster.vertex_count as usize);
        let mut local_index = 0usize;
        let mut ref_index = 0usize;
        let mut previous_ref_vertex = 0i32;
        let ref_data = absolute(
            bytes,
            topology.disk_header_offset,
            u32le(bytes, disk + 8)?,
            0,
        )?;
        let ref_map = absolute(
            bytes,
            topology.disk_header_offset,
            u32le(bytes, disk + 4)?,
            0,
        )?;
        let page_refs = u32le(bytes, topology.disk_header_offset + 8)? as usize;
        for logical in 0..usize::from(cluster.vertex_count) {
            let referenced =
                (bytes[cluster.vertex_reference_mask_offset + logical / 8] >> (logical % 8)) & 1
                    != 0;
            if referenced {
                let map_index = usize::from(
                    *bytes
                        .get(ref_data + ref_index)
                        .ok_or("truncated vertex reference map index")?,
                );
                let mapping = u32le(bytes, ref_map + map_index * 4)?;
                let code = u32::from(
                    *bytes
                        .get(ref_data + ref_index + page_refs)
                        .ok_or("truncated vertex reference index")?,
                );
                previous_ref_vertex = previous_ref_vertex
                    .checked_add(zigzag(code))
                    .ok_or("vertex reference delta overflow")?;
                vertices.push(VertexData::Reference(VertexReference {
                    dependency: mapping >> 8,
                    cluster: (mapping & 255) as u16,
                    // The disk's reference deltas wrap the eight-bit vertex index.
                    vertex: previous_ref_vertex as u8 as u16,
                }));
                ref_index += 1;
                continue;
            }
            let quantized =
                read_stream(bytes, position_stream, local_index, &mut previous_position)?;
            let mut raw_position = [0; 3];
            for axis in 0..3 {
                raw_position[axis] = origin[axis]
                    .checked_add((quantized[axis] as u32 & mask(position_bits[axis])) as i32)
                    .ok_or("quantized source position overflow")?;
            }
            let position = scaled_position(raw_position, precision)?;
            let encoded_normal =
                read_stream(bytes, normal_stream, local_index, &mut previous_normal)?;
            let normal = decode_normal(
                encoded_normal.map(|v| v as u32 & mask(normal_bits)),
                normal_bits,
            )?;
            let tangent = if let Some(stream) = tangent_stream {
                let value = read_stream(bytes, stream, local_index, &mut previous_tangent)?[0]
                    as u32
                    & mask(tangent_bits + 1);
                let t = decode_tangent(normal, value & mask(tangent_bits), tangent_bits)?;
                Some([
                    t[0],
                    t[1],
                    t[2],
                    if value & (1 << tangent_bits) != 0 {
                        -1.0
                    } else {
                        1.0
                    },
                ])
            } else {
                None
            };
            let color = if let Some(stream) = color_stream {
                let values = read_stream(bytes, stream, local_index, &mut previous_color)?;
                let mut color = [0; 4];
                for axis in 0..4 {
                    let value =
                        (values[axis] as u32 & mask(color_bits[axis])) + u32::from(color_min[axis]);
                    color[axis] =
                        u8::try_from(value).map_err(|_| "source vertex colour overflow")?;
                }
                color
            } else {
                color_min
            };
            let mut uvs = Vec::with_capacity(uv_count);
            for channel in 0..uv_count {
                let values = read_stream(
                    bytes,
                    uv_streams[channel],
                    local_index,
                    &mut previous_uv[channel],
                )?;
                let (min, bits) = uv_ranges[channel];
                let uv: [f32; 2] = std::array::from_fn(|axis| {
                    decode_uv((values[axis] as u32 & mask(bits[axis])).wrapping_add(min[axis]))
                });
                if uv.iter().any(|v| !v.is_finite()) {
                    return Err("non-finite source UV".into());
                }
                uvs.push(uv);
            }
            vertices.push(VertexData::Local(Vertex {
                raw_position,
                position,
                normal,
                tangent,
                color,
                uvs,
            }));
            local_index += 1;
        }
        let bounds_center: [f32; 3] =
            std::array::from_fn(|axis| f32::from_bits(u32le(bytes, lane(3) + axis * 4).unwrap()));
        let bounds_extent: [f32; 3] =
            std::array::from_fn(|axis| f32::from_bits(u32le(bytes, lane(4) + axis * 4).unwrap()));
        if bounds_center
            .iter()
            .chain(&bounds_extent)
            .any(|v| !v.is_finite())
            || bounds_extent.iter().any(|&v| v < 0.0)
        {
            return Err(format!("Nanite cluster {i}: invalid source bounds"));
        }
        let triangle_materials = materials(
            bytes,
            topology.gpu_header_offset,
            u32le(bytes, lane(5) + 12)?,
            cluster.triangles.len(),
        )?;
        clusters.push(GeometryCluster {
            vertices,
            triangle_materials,
            position_precision: precision,
            bounds_center,
            bounds_extent,
        });
    }
    Ok(GeometryPage { topology, clusters })
}

#[derive(Clone, Copy)]
struct Stream {
    offsets: [usize; 3],
    planes: u32,
}

fn bytes_for(bits: u32) -> u32 {
    bits.div_ceil(8)
}
fn mask(bits: u32) -> u32 {
    if bits == 0 { 0 } else { (1 << bits) - 1 }
}
fn zigzag(value: u32) -> i32 {
    ((value >> 1) as i32) ^ -((value & 1) as i32)
}

fn take_stream(offsets: &mut [usize; 3], planes: u32, values: usize) -> Result<Stream, String> {
    if planes > 3 {
        return Err("source stream exceeds three byte planes".into());
    }
    let stream = Stream {
        offsets: *offsets,
        planes,
    };
    for offset in offsets.iter_mut().take(planes as usize) {
        *offset = offset
            .checked_add(values)
            .ok_or("source byte-plane offset overflow")?;
    }
    Ok(stream)
}

fn read_stream<const N: usize>(
    bytes: &[u8],
    stream: Stream,
    vertex: usize,
    previous: &mut [i32; N],
) -> Result<[i32; N], String> {
    let mut value = [0; N];
    for axis in 0..N {
        let mut packed = 0u32;
        for plane in 0..stream.planes as usize {
            let at = stream.offsets[plane]
                .checked_add(vertex * N + axis)
                .ok_or("source byte-plane read overflow")?;
            packed |= u32::from(*bytes.get(at).ok_or("truncated source vertex byte plane")?)
                << (plane * 8);
        }
        value[axis] = previous[axis]
            .checked_add(zigzag(packed))
            .ok_or("source delta overflow")?;
    }
    *previous = value;
    Ok(value)
}

fn scaled_position(raw: [i32; 3], precision: i32) -> Result<[f32; 3], String> {
    let position = raw.map(|v| v as f32 * 2.0f32.powi(-precision));
    if position.iter().all(|v| v.is_finite()) {
        Ok(position)
    } else {
        Err("non-finite source position".into())
    }
}

fn normalized(vector: [f32; 3]) -> Result<[f32; 3], String> {
    let length2 = vector.iter().map(|v| v * v).sum::<f32>();
    if !length2.is_finite() || length2 <= 0.0 {
        return Err("invalid source normal/tangent".into());
    }
    Ok(vector.map(|v| v / length2.sqrt()))
}

fn decode_normal(value: [u32; 2], bits: u32) -> Result<[f32; 3], String> {
    let denominator = mask(bits) as f32;
    let [x, y] = value.map(|v| v as f32 * 2.0 / denominator - 1.0);
    let z = 1.0 - x.abs() - y.abs();
    let fold = (-z).clamp(0.0, 1.0);
    normalized([
        x + if x >= 0.0 { -fold } else { fold },
        y + if y >= 0.0 { -fold } else { fold },
        z,
    ])
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn decode_tangent(mut normal: [f32; 3], angle: u32, bits: u32) -> Result<[f32; 3], String> {
    let swap = normal[2].abs() > normal[0].abs();
    if swap {
        normal.swap(0, 2);
    }
    let x = [-normal[1], normal[0], 0.0];
    let y = cross(normal, x);
    let scale = (x[0] * x[0] + x[1] * x[1]).sqrt().recip();
    let angle = angle as f32 * std::f32::consts::TAU / (1u32 << bits) as f32;
    let mut tangent = std::array::from_fn(|i| (x[i] * angle.cos() + y[i] * angle.sin()) * scale);
    if swap {
        tangent.swap(0, 2);
    }
    normalized(tangent)
}

fn decode_uv(value: u32) -> f32 {
    const MASK: u32 = (1 << 19) - 1;
    let negative = value <= MASK;
    let magnitude = (if negative { !value } else { value }) & MASK;
    let encoded = f32::from_bits(0x3f00_0000u32.wrapping_add(magnitude << 9));
    let result = (encoded * 2.0 - 1.0).min(encoded);
    if negative { -result } else { result }
}

fn materials(
    bytes: &[u8],
    gpu: usize,
    encoding: u32,
    triangles: usize,
) -> Result<Vec<u16>, String> {
    if encoding < 0xfe00_0000 {
        let indices = [encoding & 63, (encoding >> 6) & 63, (encoding >> 12) & 63];
        let first = ((encoding >> 18) & 127) as usize + 1;
        let second = ((encoding >> 25) & 127) as usize;
        if first > triangles || first + second > triangles {
            return Err("source material lengths exceed triangle count".into());
        }
        return Ok((0..triangles)
            .map(|i| {
                indices[if i < first {
                    0
                } else if i < first + second {
                    1
                } else {
                    2
                }] as u16
            })
            .collect());
    }
    let at = absolute(
        bytes,
        gpu,
        (encoding & 0x7ffff) * 4,
        (((encoding >> 19) & 63) as usize + 1) * 4,
    )?;
    let count = ((encoding >> 19) & 63) as usize + 1;
    let mut slots = vec![None; triangles];
    for i in 0..count {
        let packed = u32le(bytes, at + i * 4)?;
        let start = (packed & 255) as usize;
        let length = ((packed >> 8) & 255) as usize;
        let slot = ((packed >> 16) & 63) as u16;
        let end = start.checked_add(length).ok_or("material range overflow")?;
        for target in slots
            .get_mut(start..end)
            .ok_or("source material range exceeds triangle count")?
        {
            if target.replace(slot).is_some() {
                return Err("overlapping source material ranges".into());
            }
        }
    }
    slots
        .into_iter()
        .map(|slot| slot.ok_or_else(|| "source material ranges do not cover every triangle".into()))
        .collect()
}

/// One loaded resource page and its actual resource-table dependency row.
#[derive(Clone, Debug, PartialEq)]
pub struct ResourcePage {
    /// Resource page index, not its position in this input slice.
    pub id: u32,
    /// Actual page IDs, in this page's serialized dependency order.
    pub dependencies: Vec<u32>,
    /// Source page streams and topology.
    pub geometry: GeometryPage,
}

/// One cluster with every logical vertex resolved to real source attributes.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedCluster {
    /// Source vertices in the original triangle indices' order.
    pub vertices: Vec<Vertex>,
    /// Original source triangle winding and logical vertex indices.
    pub triangles: Vec<[u16; 3]>,
    /// Source material slot for each triangle.
    pub triangle_materials: Vec<u16>,
    /// Source Nanite flags. Full-resolution leaves carry bit 2 (`0x4`).
    pub flags: u32,
}

/// One resource page after local and dependency vertex references resolve.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedPage {
    /// Source resource page index.
    pub id: u32,
    /// Clusters remain separate so callers can select the resource's LOD.
    pub clusters: Vec<ResolvedCluster>,
}

/// Resolve all source vertex references, including earlier dependent pages.
///
/// Every page ID is supplied once. Missing pages, invalid targets, cycles and
/// more than 1,048,576 logical vertices are errors. A reference cache stores only
/// its final source address; it does not duplicate decoded attribute buffers.
/// No fallback vertices are generated when a dependency cannot be resolved.
pub fn resolve_pages(pages: &[ResourcePage]) -> Result<Vec<ResolvedPage>, String> {
    use std::collections::{BTreeMap, BTreeSet};
    let mut by_id = BTreeMap::new();
    let mut total = 0usize;
    for page in pages {
        if by_id.insert(page.id, page).is_some() {
            return Err(format!("duplicate Nanite resource page {}", page.id));
        }
        if page.geometry.topology.clusters.len() != page.geometry.clusters.len() {
            return Err(format!(
                "Nanite page {} geometry and topology counts differ",
                page.id
            ));
        }
        for (cluster, topology) in page
            .geometry
            .clusters
            .iter()
            .zip(&page.geometry.topology.clusters)
        {
            if cluster.vertices.len() != usize::from(topology.vertex_count)
                || cluster.triangle_materials.len() != topology.triangles.len()
            {
                return Err(format!(
                    "Nanite page {} has inconsistent cluster data",
                    page.id
                ));
            }
            total = total
                .checked_add(cluster.vertices.len())
                .ok_or("Nanite vertex budget overflow")?;
        }
        if total > 1_048_576 {
            return Err("Nanite resource exceeds 1,048,576 logical-vertex decode budget".into());
        }
    }
    type Address = (u32, u16, u16);
    fn slot<'a>(
        address: Address,
        pages: &std::collections::BTreeMap<u32, &'a ResourcePage>,
    ) -> Result<&'a VertexData, String> {
        let page = pages
            .get(&address.0)
            .ok_or_else(|| format!("missing Nanite dependency page {}", address.0))?;
        page.geometry
            .clusters
            .get(address.1 as usize)
            .and_then(|c| c.vertices.get(address.2 as usize))
            .ok_or_else(|| {
                format!(
                    "Nanite vertex reference is out of bounds: page {}, cluster {}, vertex {}",
                    address.0, address.1, address.2
                )
            })
    }
    fn origin(
        address: Address,
        pages: &std::collections::BTreeMap<u32, &ResourcePage>,
        cache: &mut std::collections::BTreeMap<Address, Address>,
        visiting: &mut std::collections::BTreeSet<Address>,
    ) -> Result<Address, String> {
        if let Some(&known) = cache.get(&address) {
            return Ok(known);
        }
        let value = slot(address, pages)?;
        let VertexData::Reference(reference) = value else {
            return Ok(address);
        };
        if visiting.len() >= 512 || !visiting.insert(address) {
            return Err("cyclic or excessively deep Nanite vertex references".into());
        }
        let page = pages.get(&address.0).expect("slot validated page");
        let source_page = if reference.dependency == 0 {
            address.0
        } else {
            *page
                .dependencies
                .get((reference.dependency - 1) as usize)
                .ok_or_else(|| {
                    format!(
                        "Nanite page {} lacks dependency ordinal {}",
                        address.0, reference.dependency
                    )
                })?
        };
        let target = (source_page, reference.cluster, reference.vertex);
        let resolved = origin(target, pages, cache, visiting)?;
        visiting.remove(&address);
        cache.insert(address, resolved);
        Ok(resolved)
    }
    let mut cache = BTreeMap::new();
    let mut resolved = Vec::with_capacity(pages.len());
    for page in pages {
        let mut clusters = Vec::with_capacity(page.geometry.clusters.len());
        for (cluster_index, (cluster, topology)) in page
            .geometry
            .clusters
            .iter()
            .zip(&page.geometry.topology.clusters)
            .enumerate()
        {
            let mut vertices = Vec::with_capacity(cluster.vertices.len());
            for vertex_index in 0..cluster.vertices.len() {
                let address = (page.id, cluster_index as u16, vertex_index as u16);
                let source = origin(address, &by_id, &mut cache, &mut BTreeSet::new())?;
                let VertexData::Local(vertex) = slot(source, &by_id)? else {
                    unreachable!("resolved local origin")
                };
                let mut vertex = vertex.clone();
                // The resource stores referenced positions on the recipient's grid.
                vertex.position = scaled_position(vertex.raw_position, cluster.position_precision)?;
                vertices.push(vertex);
            }
            clusters.push(ResolvedCluster {
                vertices,
                triangles: topology.triangles.clone(),
                triangle_materials: cluster.triangle_materials.clone(),
                flags: topology.flags,
            });
        }
        resolved.push(ResolvedPage {
            id: page.id,
            clusters,
        });
    }
    Ok(resolved)
}
