//! Converts a geometry section's **vertex streams** between the Xbox cache
//! form ([`crate::geometry`]) and Halo 2 Vista's, both ways. Every other
//! resource of the section (parts, subparts, indices, node maps, data) keeps
//! its bytes; only the vertex-buffer resources and their descriptors'
//! `{type, stride}` change. The type table and each row's evidence are in
//! docs/formats/tags/vista-mcc-geometry.md.
//!
//! One section also changes its indices: the BSP water definition's
//! ([`water_to_vista_mcc`], [`water_from_vista_mcc`]), a quad list on the Xbox and a
//! triangle list on Vista (vista-mcc-geometry.md, "Water section").
//!
//! A stream's descriptor is either an element of the descriptor block its
//! resource names (descriptor index in the resource's `secondary`) or, with
//! `secondary` `0xffff`, the `0x20` bytes of the section field the resource
//! patches (decorator cache blocks, particle models and decorator sets).
//!
//! Vista stores every attribute as floats, but a render model keeps its
//! compression: where the owner's compression flag is set
//! (`ModeSection +0x1a`), Vista's float positions and texture coordinates
//! are the same `[-1, 1]` box units the Xbox's s16 values decode to, and the
//! engine expands them with the model's bounds. So no bounds are needed in
//! either direction: Xbox s16 values become `s16 / 32767` floats, and Vista
//! floats are quantised back with [`quantize`] over `[-1, 1]`.
//!
//! A type whose counterpart on the other side is not settled is refused with
//! [`Error::VertexType`], not guessed.

use crate::bytes::{f32_at, u32_at};
use crate::geometry::{
    GeometryBlockInfo, LoadedBlock, ResourceKind, SectionLayout, unpack_normpacked3,
};
use crate::geometry_write::{
    EncodedSection, ResourceData, SectionData, encode_section, pack_normpacked3, quantize,
};
use crate::{Error, Result};
use map::TagId;

/// Bytes per vertex-buffer descriptor, on both sides (E `0x00223ced`).
const DESCRIPTOR_STRIDE: u16 = 0x20;

/// A vertex resource's `secondary` when its descriptor is the field it
/// patches, not an element of a descriptor block (V: every decorator cache
/// block and particle model block, on both sides, and every Xbox decorator
/// set block).
pub const INLINE_DESCRIPTOR: u16 = 0xffff;

/// Which attributes of a section are in its owner's compression box: the
/// render model section's flags (`ModeSection +0x1a`, bit 0 positions, bit 1
/// texture coordinates). Structure and lightmap sections have none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Packing {
    pub position: bool,
    pub texcoord: bool,
}

impl Packing {
    /// Nothing in a box (structure and lightmap sections).
    pub const NONE: Self = Self {
        position: false,
        texcoord: false,
    };
    /// From a render model section's compression flags.
    pub fn from_flags(flags: u16) -> Self {
        Self {
            position: flags & 1 != 0,
            texcoord: flags & 2 != 0,
        }
    }
}

/// Halo 2 Vista vertex stream type, from byte 0 of the vertex-buffer
/// descriptor. Each row's evidence (V on the owner's Vista maps) is in
/// docs/formats/tags/vista-mcc-geometry.md.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum VistaMccVertexKind {
    /// 0x01, stride 12: f32×3 position; box units when the owner's position
    /// flag is set. Xbox 0x01 and 0x02.
    Position,
    /// 0x02, stride 16: f32×3, u8 node, three zero bytes. Xbox 0x04.
    OneNode,
    /// 0x04, stride 20: f32×3, u8×4 nodes, u8×4 weights; two used. Xbox 0x06.
    TwoNodes,
    /// 0x06, stride 20: as [`Self::TwoNodes`], three used. Xbox 0x08.
    ThreeNodes,
    /// 0x17, stride 8: f32×2 texture coordinate; box units when the owner's
    /// texcoord flag is set. Xbox 0x18 and 0x19.
    Texcoord,
    /// 0x19, stride 36: f32×3 normal, binormal, tangent. Xbox 0x1b.
    TangentFrame,
    /// 0x1d, stride 8: f32×2 lightmap coordinate in `[0, 1]`. Xbox 0x1f.
    LightmapTexcoord,
    /// 0x2f, stride 12: f32×3 vector of length at most 1, beside lightmap
    /// coordinates and in lightmap buckets. Xbox 0x30.
    LightmapVector,
    /// 0x2e, stride 4: a lightmap bucket's vertex colour, the Xbox's three
    /// bytes in their order and a zero byte. Xbox 0x2f (stride 3).
    LightmapColour,
    /// 0x33, stride 32: a decorator decal vertex: f32×3 position, f32×2
    /// texture coordinate, the same coordinate again, 4 colour bytes. Xbox
    /// 0x35 (stride 20).
    DecalVertex,
    /// 0x35, stride 48: a decorator sprite vertex: f32×3 position, two f32×3
    /// vectors, f32×2 texture coordinate, 4 colour bytes. Xbox 0x37 (stride
    /// 28).
    SpriteVertex,
    /// 0x3b, stride 56: a particle model vertex: f32×3 position, three f32×3
    /// vectors (normal, tangent, binormal), f32×2 texture coordinate. Xbox
    /// 0x3d (stride 32).
    ParticleVertex,
    /// 0x31, stride 56: a decorator set vertex (`DECR`): f32×3 position,
    /// three f32×3 vectors (normal, tangent, bitangent), f32×2 texture
    /// coordinate, the layout of the tag's own vertices (`DECR +0x20`).
    /// Xbox 0x33 (stride 32).
    DecoratorVertex,
    /// Any other type.
    Unknown(u8),
}

impl VistaMccVertexKind {
    /// Map a descriptor type byte.
    pub fn from_type(t: u8) -> Self {
        match t {
            0x01 => Self::Position,
            0x02 => Self::OneNode,
            0x04 => Self::TwoNodes,
            0x06 => Self::ThreeNodes,
            0x17 => Self::Texcoord,
            0x19 => Self::TangentFrame,
            0x1d => Self::LightmapTexcoord,
            0x2f => Self::LightmapVector,
            0x2e => Self::LightmapColour,
            0x33 => Self::DecalVertex,
            0x35 => Self::SpriteVertex,
            0x3b => Self::ParticleVertex,
            0x31 => Self::DecoratorVertex,
            v => Self::Unknown(v),
        }
    }
    /// The descriptor type byte.
    pub fn type_id(self) -> u8 {
        match self {
            Self::Position => 0x01,
            Self::OneNode => 0x02,
            Self::TwoNodes => 0x04,
            Self::ThreeNodes => 0x06,
            Self::Texcoord => 0x17,
            Self::TangentFrame => 0x19,
            Self::LightmapTexcoord => 0x1d,
            Self::LightmapVector => 0x2f,
            Self::LightmapColour => 0x2e,
            Self::DecalVertex => 0x33,
            Self::SpriteVertex => 0x35,
            Self::ParticleVertex => 0x3b,
            Self::DecoratorVertex => 0x31,
            Self::Unknown(v) => v,
        }
    }
    /// Bytes per vertex of a settled kind.
    pub fn stride(self) -> Option<u8> {
        Some(match self {
            Self::Position | Self::LightmapVector => 12,
            Self::OneNode => 16,
            Self::TwoNodes | Self::ThreeNodes => 20,
            Self::Texcoord | Self::LightmapTexcoord => 8,
            Self::TangentFrame => 36,
            Self::LightmapColour => 4,
            Self::DecalVertex => 32,
            Self::SpriteVertex => 48,
            Self::ParticleVertex | Self::DecoratorVertex => 56,
            Self::Unknown(_) => return None,
        })
    }
}

/// One Vista vertex stream of a section, as [`vista_mcc_streams`] reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VistaMccStream {
    /// The section field the vertex resource patches.
    pub field: u16,
    /// Descriptor index in the descriptor block at `field`; `None` when the
    /// field itself is the descriptor ([`INLINE_DESCRIPTOR`]).
    pub slot: Option<usize>,
    pub kind: VistaMccVertexKind,
    pub stride: u8,
    /// Vertices: the resource's length over the stride.
    pub count: usize,
}

/// Rewrite an Xbox section's vertex streams in Vista's form.
pub fn to_vista_mcc(block: &EncodedSection) -> Result<EncodedSection> {
    convert(block, xbox_to_vista_mcc, None)
}

/// Rewrite a Vista section's vertex streams in the Xbox form. `packing` is
/// the owner's compression flags ([`Packing::NONE`] for structure and
/// lightmap sections): it says which float streams go back to s16.
pub fn from_vista_mcc(block: &EncodedSection, packing: Packing) -> Result<EncodedSection> {
    convert(block, |t, s, bytes| vista_mcc_to_xbox(t, s, bytes, packing), None)
}

/// The water section's index block field (`sbsp +0x214` definitions, the
/// geometry block info at `+0x10`): u16 indices, element size 2. The Xbox
/// draws them as a quad list (`0x0001c8a0(8, ...)`, `0x0003c598`); Vista
/// stores the same quads as a triangle list.
pub const WATER_INDICES: u16 = 0x20;

/// [`to_vista_mcc`] for a water section: the streams as any section's, and each
/// Xbox quad `[a, b, c, d]` as the two Vista triangles `[a, b, d]`,
/// `[d, b, c]`.
pub fn water_to_vista_mcc(block: &EncodedSection) -> Result<EncodedSection> {
    convert(block, xbox_to_vista_mcc, Some(quads_to_triangles))
}

/// [`from_vista_mcc`] for a water section (no compression box): each pair of
/// Vista triangles `[a, b, d]`, `[d, b, c]` back to the Xbox quad
/// `[a, b, c, d]`. A pair of any other shape is refused.
pub fn water_from_vista_mcc(block: &EncodedSection) -> Result<EncodedSection> {
    convert(
        block,
        |t, s, bytes| vista_mcc_to_xbox(t, s, bytes, Packing::NONE),
        Some(triangles_to_quads),
    )
}

/// Xbox quads (four indices each) as Vista triangles (six each): quad
/// `[a, b, c, d]` is `[a, b, d, d, b, c]`, both triangles in the quad's
/// winding, the diagonal `b`-`d`.
pub fn quads_to_triangles(quads: &[u16]) -> Result<Vec<u16>> {
    if quads.len() % 4 != 0 {
        return Err(Error::Invalid("water indices are not whole quads"));
    }
    Ok(quads
        .chunks_exact(4)
        .flat_map(|q| [q[0], q[1], q[3], q[3], q[1], q[2]])
        .collect())
}

/// The inverse of [`quads_to_triangles`]: each six Vista indices
/// `[a, b, d, d, b, c]` as the quad `[a, b, c, d]`.
pub fn triangles_to_quads(triangles: &[u16]) -> Result<Vec<u16>> {
    if triangles.len() % 6 != 0 {
        return Err(Error::Invalid("water indices are not whole triangle pairs"));
    }
    triangles
        .chunks_exact(6)
        .map(|t| {
            if t[3] != t[2] || t[4] != t[1] {
                return Err(Error::Invalid("water triangles do not pair into quads"));
            }
            Ok([t[0], t[1], t[5], t[2]])
        })
        .collect::<Result<Vec<_>>>()
        .map(|q| q.concat())
}

/// An index rewrite: u16 indices in, u16 indices out.
type Indices = fn(&[u16]) -> Result<Vec<u16>>;

/// Read a Vista section's vertex streams: every kind settled, every stride
/// the kind's, every resource whole vertices, and every stream of the
/// descriptor block the same count (an inline stream counts its own).
pub fn vista_mcc_streams(block: &EncodedSection) -> Result<Vec<VistaMccStream>> {
    let data = open(block)?;
    let vista_mcc_kind = |d: &[u8]| -> Result<(VistaMccVertexKind, u8)> {
        let kind = VistaMccVertexKind::from_type(d[0]);
        if kind.stride() != Some(d[1]) {
            return Err(Error::VertexType {
                platform: "Vista",
                type_id: d[0],
                stride: d[1],
            });
        }
        Ok((kind, d[1]))
    };
    let mut out = Vec::new();
    if let Some((field, descriptors)) = descriptors(&data)? {
        for (slot, d) in descriptors
            .chunks_exact(usize::from(DESCRIPTOR_STRIDE))
            .enumerate()
        {
            let Some(bytes) = vertex_bytes(&data, field, slot, [d[0], d[1]])? else {
                continue;
            };
            let (kind, stride) = vista_mcc_kind(d)?;
            let count = whole_vertices(bytes, stride)?;
            if out.first().is_some_and(|s: &VistaMccStream| s.count != count) {
                return Err(Error::Invalid("vertex streams disagree on vertex count"));
            }
            out.push(VistaMccStream {
                field,
                slot: Some(slot),
                kind,
                stride,
                count,
            });
        }
    }
    for field in inline_fields(&data)? {
        let at = usize::from(field);
        let (kind, stride) = vista_mcc_kind(&data.section[at..at + 2])?;
        let bytes = data
            .resource(ResourceKind::VertexBuffer, field, INLINE_DESCRIPTOR)
            .expect("inline_fields found it");
        out.push(VistaMccStream {
            field,
            slot: None,
            kind,
            stride,
            count: whole_vertices(bytes, stride)?,
        });
    }
    Ok(out)
}

/// One stream converted: its new type, stride and bytes.
type Stream = (u8, u8, Vec<u8>);

/// Validate `block`, convert each present vertex stream with `f`, rewrite
/// its descriptor, rewrite the index block at [`WATER_INDICES`] with
/// `indices` when given, and encode the section again.
fn convert(
    block: &EncodedSection,
    f: impl Fn(u8, u8, &[u8]) -> Result<Stream>,
    indices: Option<Indices>,
) -> Result<EncodedSection> {
    let mut data = open(block)?;
    let table = descriptors(&data)?;
    let inline = inline_fields(&data)?;
    if table.is_none() && inline.is_empty() && indices.is_none() {
        return Ok(block.clone());
    }
    if let Some(g) = indices {
        rewrite_indices(&mut data, g)?;
    }
    let mut field = 0;
    if let Some((at, mut descriptors)) = table {
        field = at;
        let stride = usize::from(DESCRIPTOR_STRIDE);
        for slot in 0..descriptors.len() / stride {
            let d = &mut descriptors[slot * stride..][..stride];
            let Some(bytes) = vertex_bytes(&data, field, slot, [d[0], d[1]])? else {
                continue;
            };
            whole_vertices(bytes, d[1])?;
            let (t, s, new) = f(d[0], d[1], bytes)?;
            d[0] = t;
            d[1] = s;
            let index = slot as u16;
            *data
                .resource_mut(ResourceKind::VertexBuffer, field, index)
                .expect("vertex_bytes found it") = new;
        }
        *data
            .resource_mut(ResourceKind::Block, field, 0)
            .expect("descriptors found it") = descriptors;
    }
    for at in inline {
        let d = usize::from(at);
        let (t, s, new) = {
            let bytes = data
                .resource(ResourceKind::VertexBuffer, at, INLINE_DESCRIPTOR)
                .expect("inline_fields found it");
            let (t, s) = (data.section[d], data.section[d + 1]);
            whole_vertices(bytes, s)?;
            f(t, s, bytes)?
        };
        data.section[d] = t;
        data.section[d + 1] = s;
        *data
            .resource_mut(ResourceKind::VertexBuffer, at, INLINE_DESCRIPTOR)
            .expect("inline_fields found it") = new;
    }
    let layout = SectionLayout {
        section_size: block.section_size,
        parts: None,
        part_stride: 0,
        subparts: None,
        subpart_stride: 0,
        subparts_tile_indices: false,
        indices: None,
        vertex_buffers: field,
        descriptor_stride: DESCRIPTOR_STRIDE,
    };
    encode_section(&layout, &data)
}

/// The u16 index block at [`WATER_INDICES`] through `g`; the encoder
/// writes its new count into the section struct. A section with no index
/// block is left as it is.
fn rewrite_indices(data: &mut SectionData, g: Indices) -> Result<()> {
    let Some(r) = data
        .resources
        .iter()
        .find(|r| r.kind == ResourceKind::Block && r.field == WATER_INDICES)
    else {
        return Ok(());
    };
    if r.secondary != 2 {
        return Err(Error::Invalid("water index block is not u16 indices"));
    }
    let Some(bytes) = data.resource_mut(ResourceKind::Block, WATER_INDICES, 0) else {
        return Ok(());
    };
    let old: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    *bytes = g(&old)?.iter().flat_map(|i| i.to_le_bytes()).collect();
    Ok(())
}

/// The block validated as the decoder validates a loaded one.
fn open(block: &EncodedSection) -> Result<SectionData> {
    let info = GeometryBlockInfo {
        block: None,
        block_size: block.block.len() as u32,
        section_size: block.section_size,
        resource_size: block.resource_size,
        resources: block.resources.clone(),
        owner: TagId::NULL,
        runtime_block_offset: 0,
        runtime_loaded: 0,
        unknown_1f: 0,
        runtime_cache_handle: u32::MAX,
    };
    let loaded = LoadedBlock::parse(&info, block.block.clone())?;
    Ok(SectionData::from_block(&loaded))
}

/// Whether `r` is present vertex data whose descriptor is in a descriptor
/// block (not [`INLINE_DESCRIPTOR`]).
fn in_table(r: &ResourceData) -> bool {
    r.kind == ResourceKind::VertexBuffer && r.bytes.is_some() && r.secondary != INLINE_DESCRIPTOR
}

/// The fields of the present vertex resources that are their own
/// descriptor ([`INLINE_DESCRIPTOR`]), in table order. Each field's `0x20`
/// bytes must lie in the section struct.
fn inline_fields(data: &SectionData) -> Result<Vec<u16>> {
    let mut out = Vec::new();
    for r in &data.resources {
        if r.kind != ResourceKind::VertexBuffer || r.bytes.is_none() || r.secondary != INLINE_DESCRIPTOR {
            continue;
        }
        if usize::from(r.field) + usize::from(DESCRIPTOR_STRIDE) > data.section.len() {
            return Err(Error::Invalid("inline vertex descriptor runs past the section"));
        }
        out.push(r.field);
    }
    Ok(out)
}

/// The field every vertex resource with a descriptor index patches and the
/// descriptor block there. `None` when the section has no such resource.
fn descriptors(data: &SectionData) -> Result<Option<(u16, Vec<u8>)>> {
    let mut fields = data
        .resources
        .iter()
        .filter(|r| in_table(r))
        .map(|r| r.field);
    let Some(field) = fields.next() else {
        return Ok(None);
    };
    if fields.any(|f| f != field) {
        return Err(Error::Invalid("vertex resources patch different fields"));
    }
    let table = data
        .resources
        .iter()
        .find(|r| r.kind == ResourceKind::Block && r.field == field)
        .ok_or(Error::Invalid("vertex resources have no descriptor block"))?;
    if table.secondary != DESCRIPTOR_STRIDE {
        return Err(Error::Invalid("vertex descriptors are not 0x20 bytes"));
    }
    let bytes = table
        .bytes
        .clone()
        .ok_or(Error::Invalid("vertex descriptor block is skipped"))?;
    let slots = bytes.len() / usize::from(DESCRIPTOR_STRIDE);
    let orphan = data
        .resources
        .iter()
        .any(|r| in_table(r) && usize::from(r.secondary) >= slots);
    if orphan {
        return Err(Error::Invalid("vertex resource has no descriptor"));
    }
    Ok(Some((field, bytes)))
}

/// The vertex bytes of descriptor `slot`. `None` for a zeroed slot with no
/// data (lightmap buckets reserve one); any other descriptor needs data.
fn vertex_bytes(data: &SectionData, field: u16, slot: usize, d: [u8; 2]) -> Result<Option<&[u8]>> {
    let bytes = u16::try_from(slot)
        .ok()
        .and_then(|i| data.resource(ResourceKind::VertexBuffer, field, i));
    match bytes {
        Some(b) => Ok(Some(b)),
        None if d == [0, 0] => Ok(None),
        None => Err(Error::Invalid(
            "vertex buffer descriptor has no data resource",
        )),
    }
}

fn whole_vertices(bytes: &[u8], stride: u8) -> Result<usize> {
    if stride == 0 || bytes.len() % usize::from(stride) != 0 {
        return Err(Error::Invalid(
            "vertex data is not a whole number of vertices",
        ));
    }
    Ok(bytes.len() / usize::from(stride))
}

/// The decoder's s16 expansion (`s / 32767`, clamped to -1).
fn snorm(b: &[u8], at: usize) -> f32 {
    (f32::from(i16::from_le_bytes([b[at], b[at + 1]])) / 32767.0).max(-1.0)
}

/// A float in `[-1, 1]` as s16; refused outside by more than a step.
fn to_snorm(v: f32, what: &'static str) -> Result<[u8; 2]> {
    quantize(v, -1.0, 1.0)
        .map(i16::to_le_bytes)
        .ok_or(Error::Invalid(what))
}

/// Three floats in `[-1, 1]` as an 11:11:10 word; refused outside by more
/// than the 10-bit field's step (1/511).
fn to_packed(v: [f32; 3], what: &'static str) -> Result<[u8; 4]> {
    let step = 1.0 / 511.0;
    if v.iter().any(|x| !x.is_finite() || x.abs() > 1.0 + step) {
        return Err(Error::Invalid(what));
    }
    Ok(pack_normpacked3(v).to_le_bytes())
}

fn floats(out: &mut Vec<u8>, v: &[f32]) {
    for x in v {
        out.extend_from_slice(&x.to_le_bytes());
    }
}

fn vec3(b: &[u8], at: usize) -> [f32; 3] {
    [f32_at(b, at), f32_at(b, at + 4), f32_at(b, at + 8)]
}

/// Xbox (type, stride) to Vista. Node indices and weights are bytes on both
/// sides and are copied.
fn xbox_to_vista_mcc(t: u8, s: u8, bytes: &[u8]) -> Result<Stream> {
    let refuse = || Error::VertexType {
        platform: "Xbox",
        type_id: t,
        stride: s,
    };
    let rows = bytes.chunks_exact(usize::from(s));
    let n = rows.len();
    let position =
        |out: &mut Vec<u8>, r: &[u8]| floats(out, &[snorm(r, 0), snorm(r, 2), snorm(r, 4)]);
    let mut out = Vec::new();
    let (nt, ns) = match (t, s) {
        // Float position and texcoord: the same bytes.
        (0x01, 12) | (0x18, 8) => {
            out = bytes.to_vec();
            if t == 0x01 { (0x01, 12) } else { (0x17, 8) }
        }
        (0x02, 6) => {
            out.reserve(n * 12);
            rows.for_each(|r| position(&mut out, r));
            (0x01, 12)
        }
        (0x04, 8) => {
            out.reserve(n * 16);
            for r in rows {
                if r[7] != 0 {
                    return Err(Error::Invalid("one-node vertex has a nonzero pad byte"));
                }
                position(&mut out, r);
                out.extend_from_slice(&[r[6], 0, 0, 0]);
            }
            (0x02, 16)
        }
        (0x06, 12) => {
            out.reserve(n * 20);
            for r in rows {
                if r[6] != 0 || r[7] != 0 {
                    return Err(Error::Invalid("two-node vertex has nonzero pad bytes"));
                }
                position(&mut out, r);
                out.extend_from_slice(&[r[8], r[9], 0, 0, r[10], r[11], 0, 0]);
            }
            (0x04, 20)
        }
        (0x08, 12) => {
            out.reserve(n * 20);
            for r in rows {
                position(&mut out, r);
                out.extend_from_slice(&[r[6], r[7], r[8], 0, r[9], r[10], r[11], 0]);
            }
            (0x06, 20)
        }
        (0x19, 4) | (0x1f, 4) => {
            out.reserve(n * 8);
            rows.for_each(|r| floats(&mut out, &[snorm(r, 0), snorm(r, 2)]));
            if t == 0x19 { (0x17, 8) } else { (0x1d, 8) }
        }
        (0x1b, 12) => {
            out.reserve(n * 36);
            for r in rows {
                for k in 0..3 {
                    floats(&mut out, &unpack_normpacked3(u32_at(r, 4 * k)));
                }
            }
            (0x19, 36)
        }
        (0x30, 4) => {
            out.reserve(n * 12);
            rows.for_each(|r| floats(&mut out, &unpack_normpacked3(u32_at(r, 0))));
            (0x2f, 12)
        }
        (0x2f, 3) => {
            out.reserve(n * 4);
            rows.for_each(|r| out.extend_from_slice(&[r[0], r[1], r[2], 0]));
            (0x2e, 4)
        }
        (0x35, 20) => {
            out.reserve(n * 32);
            for r in rows {
                out.extend_from_slice(&r[0..12]);
                let uv = [snorm(r, 12), snorm(r, 14)];
                floats(&mut out, &uv);
                floats(&mut out, &uv);
                out.extend_from_slice(&r[16..20]);
            }
            (0x33, 32)
        }
        (0x37, 28) => {
            out.reserve(n * 48);
            for r in rows {
                out.extend_from_slice(&r[0..12]);
                floats(&mut out, &unpack_normpacked3(u32_at(r, 12)));
                floats(&mut out, &unpack_normpacked3(u32_at(r, 16)));
                floats(&mut out, &[snorm(r, 20), snorm(r, 22)]);
                out.extend_from_slice(&r[24..28]);
            }
            (0x35, 48)
        }
        (0x3d, 32) => {
            out.reserve(n * 56);
            for r in rows {
                out.extend_from_slice(&r[0..12]);
                for k in 0..3 {
                    floats(&mut out, &unpack_normpacked3(u32_at(r, 12 + 4 * k)));
                }
                out.extend_from_slice(&r[24..32]);
            }
            (0x3b, 56)
        }
        // The decorator set's vertex: the row of the particle model's
        // (0x3d), and the tag's own vertices with the vectors packed.
        (0x33, 32) => {
            out.reserve(n * 56);
            for r in rows {
                out.extend_from_slice(&r[0..12]);
                for k in 0..3 {
                    floats(&mut out, &unpack_normpacked3(u32_at(r, 12 + 4 * k)));
                }
                out.extend_from_slice(&r[24..32]);
            }
            (0x31, 56)
        }
        _ => return Err(refuse()),
    };
    Ok((nt, ns, out))
}

/// Vista (type, stride) to Xbox, quantising what `packing` puts in the box.
fn vista_mcc_to_xbox(t: u8, s: u8, bytes: &[u8], packing: Packing) -> Result<Stream> {
    let kind = VistaMccVertexKind::from_type(t);
    if kind.stride() != Some(s) {
        return Err(Error::VertexType {
            platform: "Vista",
            type_id: t,
            stride: s,
        });
    }
    let rows = bytes.chunks_exact(usize::from(s));
    let n = rows.len();
    let mut out = Vec::new();
    // A skinned Xbox position is always s16 in the box.
    let skinned = |out: &mut Vec<u8>, r: &[u8]| -> Result<()> {
        if !packing.position {
            return Err(Error::Invalid(
                "skinned positions need the position compression flag",
            ));
        }
        for v in vec3(r, 0) {
            out.extend_from_slice(&to_snorm(v, "position outside the compression box")?);
        }
        Ok(())
    };
    let (nt, ns) = match kind {
        VistaMccVertexKind::Position if packing.position => {
            out.reserve(n * 6);
            for r in rows {
                for v in vec3(r, 0) {
                    out.extend_from_slice(&to_snorm(v, "position outside the compression box")?);
                }
            }
            (0x02, 6)
        }
        VistaMccVertexKind::Position => {
            out = bytes.to_vec();
            (0x01, 12)
        }
        VistaMccVertexKind::OneNode => {
            out.reserve(n * 8);
            for r in rows {
                if r[13..16] != [0, 0, 0] {
                    return Err(Error::Invalid("one-node vertex has nonzero pad bytes"));
                }
                skinned(&mut out, r)?;
                out.extend_from_slice(&[r[12], 0]);
            }
            (0x04, 8)
        }
        VistaMccVertexKind::TwoNodes => {
            out.reserve(n * 12);
            for r in rows {
                if r[14..16] != [0, 0] || r[18..20] != [0, 0] {
                    return Err(Error::Invalid("two-node vertex uses more than two nodes"));
                }
                skinned(&mut out, r)?;
                out.extend_from_slice(&[0, 0, r[12], r[13], r[16], r[17]]);
            }
            (0x06, 12)
        }
        VistaMccVertexKind::ThreeNodes => {
            out.reserve(n * 12);
            for r in rows {
                if r[15] != 0 || r[19] != 0 {
                    return Err(Error::Invalid(
                        "three-node vertex uses more than three nodes",
                    ));
                }
                skinned(&mut out, r)?;
                out.extend_from_slice(&[r[12], r[13], r[14], r[16], r[17], r[18]]);
            }
            (0x08, 12)
        }
        VistaMccVertexKind::Texcoord if packing.texcoord => {
            out.reserve(n * 4);
            for r in rows {
                for at in [0, 4] {
                    out.extend_from_slice(&to_snorm(
                        f32_at(r, at),
                        "texcoord outside the compression box",
                    )?);
                }
            }
            (0x19, 4)
        }
        VistaMccVertexKind::Texcoord => {
            out = bytes.to_vec();
            (0x18, 8)
        }
        VistaMccVertexKind::TangentFrame => {
            out.reserve(n * 12);
            for r in rows {
                for k in 0..3 {
                    out.extend_from_slice(&pack_normpacked3(vec3(r, 12 * k)).to_le_bytes());
                }
            }
            (0x1b, 12)
        }
        VistaMccVertexKind::LightmapTexcoord => {
            out.reserve(n * 4);
            for r in rows {
                for at in [0, 4] {
                    out.extend_from_slice(&to_snorm(
                        f32_at(r, at),
                        "lightmap coordinate outside [-1, 1]",
                    )?);
                }
            }
            (0x1f, 4)
        }
        VistaMccVertexKind::LightmapVector => {
            out.reserve(n * 4);
            rows.for_each(|r| out.extend_from_slice(&pack_normpacked3(vec3(r, 0)).to_le_bytes()));
            (0x30, 4)
        }
        VistaMccVertexKind::LightmapColour => {
            out.reserve(n * 3);
            for r in rows {
                if r[3] != 0 {
                    return Err(Error::Invalid("lightmap colour has a nonzero fourth byte"));
                }
                out.extend_from_slice(&r[0..3]);
            }
            (0x2f, 3)
        }
        VistaMccVertexKind::DecalVertex => {
            out.reserve(n * 20);
            for r in rows {
                if r[20..28] != r[12..20] {
                    return Err(Error::Invalid(
                        "decal vertex's second texture coordinate is not its first",
                    ));
                }
                out.extend_from_slice(&r[0..12]);
                for at in [12, 16] {
                    out.extend_from_slice(&to_snorm(
                        f32_at(r, at),
                        "decal texture coordinate outside [-1, 1]",
                    )?);
                }
                out.extend_from_slice(&r[28..32]);
            }
            (0x35, 20)
        }
        VistaMccVertexKind::SpriteVertex => {
            out.reserve(n * 28);
            for r in rows {
                out.extend_from_slice(&r[0..12]);
                for at in [12, 24] {
                    out.extend_from_slice(&to_packed(vec3(r, at), "sprite vector outside [-1, 1]")?);
                }
                for at in [36, 40] {
                    out.extend_from_slice(&to_snorm(
                        f32_at(r, at),
                        "sprite texture coordinate outside [-1, 1]",
                    )?);
                }
                out.extend_from_slice(&r[44..48]);
            }
            (0x37, 28)
        }
        VistaMccVertexKind::ParticleVertex => {
            out.reserve(n * 32);
            for r in rows {
                out.extend_from_slice(&r[0..12]);
                for at in [12, 24, 36] {
                    out.extend_from_slice(&to_packed(
                        vec3(r, at),
                        "particle model vector outside [-1, 1]",
                    )?);
                }
                out.extend_from_slice(&r[48..56]);
            }
            (0x3d, 32)
        }
        VistaMccVertexKind::DecoratorVertex => {
            out.reserve(n * 32);
            for r in rows {
                out.extend_from_slice(&r[0..12]);
                for at in [12, 24, 36] {
                    out.extend_from_slice(&to_packed(
                        vec3(r, at),
                        "decorator set vector outside [-1, 1]",
                    )?);
                }
                out.extend_from_slice(&r[48..56]);
            }
            (0x33, 32)
        }
        VistaMccVertexKind::Unknown(_) => unreachable!("an unknown kind has no stride"),
    };
    Ok((nt, ns, out))
}

#[cfg(test)]
#[path = "vista_mcc_geometry_tests.rs"]
mod tests;
