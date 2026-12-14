//! Vertex streams shared by the renderer and offline BSP tools.

use super::{LightmapGroup, load_bucket};
use crate::geometry::{RawSource, Section};

/// One lightmap bucket's per-vertex streams.
#[derive(Clone, Debug, Default)]
pub struct BucketStreams {
    /// Stream `1f`.
    pub lightmap_uvs: Vec<[f32; 2]>,
    /// Stream `30`.
    pub lighting: Vec<[f32; 3]>,
    /// Second descriptor when the colour flag is set. An unreadable
    /// bound stream stays empty, so a part requiring it fails admission.
    pub colors: Option<Vec<[u8; 4]>>,
}

/// Each bucket's streams, loaded once. Flag bit 0 enables the first
/// descriptor and bit 1 the baked colour descriptor.
pub fn bucket_streams(group: &LightmapGroup, raw: &mut dyn RawSource) -> Vec<BucketStreams> {
    group
        .buckets
        .iter()
        .map(|b| {
            let color_bound = b.flags & 2 != 0;
            if !b.is_patched() && !color_bound {
                return BucketStreams::default();
            }
            match load_bucket(b, raw) {
                Ok(Some(s)) => BucketStreams {
                    lightmap_uvs: if b.is_patched() {
                        s.vertices(None)
                            .map(|v| v.lightmap_texcoords)
                            .unwrap_or_default()
                    } else {
                        Vec::new()
                    },
                    lighting: if b.is_patched() {
                        lighting_vectors(&s)
                    } else {
                        Vec::new()
                    },
                    colors: color_bound.then(|| {
                        s.vertex_buffers
                            .iter()
                            .find(|v| v.slot == 1)
                            .and_then(|v| baked_colors(v.type_id, v.stride, s.data(v)))
                            .unwrap_or_default()
                    }),
                },
                _ => BucketStreams {
                    colors: color_bound.then(Vec::new),
                    ..Default::default()
                },
            }
        })
        .collect()
}

/// Instance `index`'s bucket and first vertex in it, as the structure draw
/// binds them (`0x0004d367`..`0x0004d3a4`): its bucket reference (group
/// `+0x54`, one per instance) and the reference's first offset (`None`
/// is the disc's `0xffff`).
pub fn instance_run<'a>(
    group: &LightmapGroup,
    buckets: &'a [BucketStreams],
    index: usize,
) -> Option<(&'a BucketStreams, Option<u16>)> {
    let r = group.instance_bucket_refs.get(index)?;
    Some((
        buckets.get(usize::from(r.bucket))?,
        *r.section_offsets.first()?,
    ))
}

/// `vertices` values of a bucket stream from `offset` (`None` is the
/// disc's `0xffff`), or `None` when they do not fit.
pub fn bucket_slice<T>(stream: &[T], offset: Option<u16>, vertices: usize) -> Option<&[T]> {
    let first = usize::from(offset?);
    stream
        .get(first..first.checked_add(vertices)?)
        .filter(|s| !s.is_empty())
}

/// D3DCOLOR carries alpha; PBYTE3 supplies 1. Both fetches use UNORM8.
pub fn baked_colors(kind: u8, stride: u8, bytes: &[u8]) -> Option<Vec<[u8; 4]>> {
    match (kind, stride) {
        (0x2e, 4) if bytes.len().is_multiple_of(4) => Some(
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&[b, g, r, a]| [r, g, b, a])
                .collect(),
        ),
        (0x2f, 3) if bytes.len().is_multiple_of(3) => Some(
            bytes
                .as_chunks::<3>()
                .0
                .iter()
                .map(|&[r, g, b]| [r, g, b, 255])
                .collect(),
        ),
        _ => None,
    }
}

/// A section's signed lighting vectors (stream `30`, found by
/// `tags::lighting::vertex_lighting`) as the vertex program reads them
/// ([`program_lighting_vector`]); empty without that stream.
pub fn lighting_vectors(s: &Section) -> Vec<[f32; 3]> {
    s.vertex_buffers
        .iter()
        .find_map(|vb| stream_lighting_vectors(vb.type_id, vb.stride, s.data(vb)))
        .unwrap_or_default()
}

/// One stream's signed lighting vectors, when it is a whole stream `30`
/// (`tags::lighting::vertex_lighting`'s vector case); for streams held
/// outside a [`Section`] (the widened ones of `level-geo`).
pub fn stream_lighting_vectors(type_id: u8, stride: u8, bytes: &[u8]) -> Option<Vec<[f32; 3]>> {
    (type_id == 0x30 && stride == 4 && bytes.len().is_multiple_of(4)).then(|| {
        bytes
            .chunks_exact(4)
            .map(|b| program_lighting_vector(u32::from_le_bytes([b[0], b[1], b[2], b[3]])))
            .collect()
    })
}

/// One stream-`30` word as the GPU hands it to the vertex program: the
/// stream format table (`0x0043f408`, type `0x30`) declares its one
/// attribute (semantic 8) with format code 16, `NORMPACKED3`, so the
/// hardware decodes `s / 1023`, `s / 1023`, `s / 511`, clamped at -1
/// (`tags::geometry::unpack_normpacked3`, the D3D path's
/// `xvs_normpacked3`). Not the CPU's midpoint decode
/// (`tags::lighting::unpack_lighting_vector`, `(2 s + 1) / (2^bits - 1)`,
/// docs/formats/tags/lighting.md), which sits up to half a step higher in every
/// component: with it the native world's layer 3 came out one level darker
/// than the D3D path's on about 4% of 03a's pixels (03000), clusters and
/// placements alike.
pub fn program_lighting_vector(word: u32) -> [f32; 3] {
    crate::geometry::unpack_normpacked3(word)
}
