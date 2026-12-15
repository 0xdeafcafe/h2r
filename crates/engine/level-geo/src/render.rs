//! Render sections with 32-bit indices and ranges (docs/engine/wide-geometry.md,
//! "One store, two sources"). A retail section widens losslessly with
//! [`WideSection::from_retail`]; [`WideSection::fits`] says whether one
//! packs back into retail's `u16` fields under a set of limits.

use tags::geometry::{
    Compression, PART_FLAG_TRIANGLE_LIST, Section, VertexKind, Vertices, decode_vertices,
    list_triangles_of, strip_triangles_of,
};

use crate::ids::{Narrow, check, narrow_u16};
use crate::limits::GeoLimits;

/// One vertex stream: its descriptor and its bytes, as the section holds
/// them (one `stride`-byte element per vertex).
#[derive(Clone, Debug, PartialEq)]
pub struct WideStream {
    /// Index of the descriptor in the section's descriptor block.
    pub slot: usize,
    pub kind: VertexKind,
    /// Descriptor byte 0.
    pub type_id: u8,
    /// Descriptor byte 1: bytes per vertex.
    pub stride: u8,
    pub data: Vec<u8>,
}

/// One drawable range of indices (`tags::geometry::Part`, ranges widened).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WidePart {
    pub kind: u16,
    pub flags: u16,
    /// Material index into the owner's material block; `0xffff` is none.
    pub material: u16,
    pub first_index: u32,
    pub index_count: u32,
    pub first_subpart: u32,
    pub subpart_count: u32,
    /// The retail element, when the part came from one.
    pub raw: Vec<u8>,
}

impl WidePart {
    /// Kinds 0 and 5 are never submitted (`tags::geometry::Part::is_drawn`).
    pub fn is_drawn(&self) -> bool {
        self.kind != 0 && self.kind != 5
    }

    /// Whether the part is a list, not a strip ([`PART_FLAG_TRIANGLE_LIST`]).
    pub fn is_triangle_list(&self) -> bool {
        self.flags & PART_FLAG_TRIANGLE_LIST != 0
    }
}

/// A sub-range of a part (`tags::geometry::Subpart`, ranges widened).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WideSubpart {
    pub first_index: u32,
    pub index_count: u32,
    pub unknown_4: u16,
    /// The part whose range holds this subpart.
    pub part: u32,
}

/// A render section: vertex streams, `u32` indices, parts and subparts.
#[derive(Clone, Debug, PartialEq)]
pub struct WideSection {
    /// Vertices every stream holds.
    pub vertex_count: u32,
    /// Streams in descriptor order.
    pub streams: Vec<WideStream>,
    pub indices: Vec<u32>,
    pub parts: Vec<WidePart>,
    pub subparts: Vec<WideSubpart>,
    /// The section info's opaque-vertex count (`+0xc`), which sizes an
    /// instanced placement's lightmap bucket run (the bake's inputs and the
    /// lighting census read it through
    /// `store::StructureSections::opaque_vertices`). A
    /// `tags::geometry::Section` does not carry it: [`Self::from_retail`]
    /// leaves it 0 and its caller sets it from the owner's geometry header
    /// ([`Self::with_opaque_vertices`]).
    pub opaque_vertices: u32,
}

const RECORD: &str = "section";

impl WideSection {
    /// A retail section, every field kept and every range widened.
    pub fn from_retail(section: &Section) -> Self {
        let streams = section
            .vertex_buffers
            .iter()
            .map(|v| WideStream {
                slot: v.slot,
                kind: v.kind,
                type_id: v.type_id,
                stride: v.stride,
                data: section.data(v).to_vec(),
            })
            .collect();
        let parts = section
            .parts
            .iter()
            .map(|p| WidePart {
                kind: p.kind,
                flags: p.flags,
                material: p.material,
                first_index: p.first_index.into(),
                index_count: p.index_count.into(),
                first_subpart: p.first_subpart.into(),
                subpart_count: p.subpart_count.into(),
                raw: p.raw.clone(),
            })
            .collect();
        let subparts = section
            .subparts
            .iter()
            .map(|s| WideSubpart {
                first_index: s.first_index.into(),
                index_count: s.index_count.into(),
                unknown_4: s.unknown_4,
                part: s.part.into(),
            })
            .collect();
        Self {
            // A retail section's streams are under 16 MiB (MAX_BLOCK_SIZE).
            vertex_count: section.vertex_count() as u32,
            streams,
            indices: section.indices.iter().map(|&i| u32::from(i)).collect(),
            parts,
            subparts,
            opaque_vertices: 0,
        }
    }

    /// The section with the owner's opaque-vertex count
    /// ([`Self::opaque_vertices`]): the `u16` at section info `+0xc`
    /// (`GeometryHeader::info`'s `unknown_0c`).
    pub fn with_opaque_vertices(mut self, count: u32) -> Self {
        self.opaque_vertices = count;
        self
    }

    /// The stream of a kind, if present (kinds never repeat).
    pub fn stream(&self, kind: VertexKind) -> Option<&WideStream> {
        self.streams.iter().find(|s| s.kind == kind)
    }

    /// Every interpreted stream decoded, by `tags::geometry`'s decoders
    /// (`Section::vertices`).
    pub fn vertices(&self, compression: Option<&Compression>) -> tags::Result<Vertices> {
        decode_vertices(
            self.streams.iter().map(|s| (s.kind, s.stride, &s.data[..])),
            compression,
        )
    }

    /// A part's indices; `None` when its range is past the index block.
    pub fn part_indices(&self, part: &WidePart) -> Option<&[u32]> {
        let first = usize::try_from(part.first_index).ok()?;
        let count = usize::try_from(part.index_count).ok()?;
        self.indices.get(first..first.checked_add(count)?)
    }

    /// A part's triangles, degenerates dropped (`Section::part_triangles`);
    /// `None` when its range is past the index block.
    pub fn part_triangles(&self, part: &WidePart) -> Option<Vec<[u32; 3]>> {
        let indices = self.part_indices(part)?;
        Some(match part.is_triangle_list() {
            true => list_triangles_of(indices),
            false => strip_triangles_of(indices),
        })
    }

    /// A section with no geometry ([`Self::is_empty`]).
    pub fn none() -> Self {
        Self {
            vertex_count: 0,
            streams: Vec::new(),
            indices: Vec::new(),
            parts: Vec::new(),
            subparts: Vec::new(),
            opaque_vertices: 0,
        }
    }

    /// Whether the section has no geometry: no vertices and no parts, as an
    /// owner whose `sbsp` geometry block is none.
    pub fn is_empty(&self) -> bool {
        self.vertex_count == 0 && self.parts.is_empty()
    }

    /// The section in retail form, for a reader that takes a
    /// `tags::geometry::Section` (docs/engine/wide-geometry.md, "What the
    /// guest keeps"): its parts (a part's retail element when it has one),
    /// subparts, `u16` indices, descriptors and streams encoded as a
    /// structure section's raw block and decoded as `GeometryHeader::load`
    /// decodes one. `None` for a section with no geometry
    /// ([`Self::is_empty`]). A count or range past retail's `u16` fields is
    /// refused naming it (`tags::Error::Field`).
    pub fn to_retail(&self) -> tags::Result<Option<Section>> {
        use map::{RawPointer, ResourceFile, TagId};
        use tags::geometry::{GeometryBlockInfo, LoadedBlock, decode_section};
        use tags::structure::STRUCTURE_SECTION;

        let Some(e) = self.to_retail_block()? else {
            return Ok(None);
        };
        let info = GeometryBlockInfo {
            block: Some(RawPointer { file: ResourceFile::Local, offset: 0 }),
            block_size: e.block.len() as u32,
            section_size: e.section_size,
            resource_size: e.resource_size,
            resources: e.resources,
            owner: TagId::NULL,
            runtime_block_offset: GeometryBlockInfo::SIZE as i16,
            runtime_loaded: 0,
            unknown_1f: 1,
            runtime_cache_handle: u32::MAX,
        };
        let block = LoadedBlock::parse(&info, e.block)?;
        decode_section(block, &STRUCTURE_SECTION, Some(self.vertex_count as usize)).map(Some)
    }

    /// The section's retail raw block, as [`Self::to_retail`] encodes it
    /// before decoding: the `blkh`-framed bytes, the section struct's and
    /// the resource area's lengths and the resource entries a block info
    /// holds. The lightmap store lays a wide structure's sections out from
    /// it as the guest's cache lays out a resident block
    /// (`engine::sim_lightmap`, docs/engine/wide-geometry.md, "Lightmap leaf
    /// runs"). `None` for a section with no geometry; refused as
    /// [`Self::to_retail`] refuses.
    pub fn to_retail_block(&self) -> tags::Result<Option<tags::geometry_write::EncodedSection>> {
        use tags::geometry::ResourceKind;
        use tags::geometry_write::{ResourceData, SectionData, encode_section};
        use tags::structure::STRUCTURE_SECTION;

        if self.is_empty() {
            return Ok(None);
        }
        // Every value of the field, 0xffff included: an index or a count,
        // not an id with a none.
        let narrow = |record: &'static str, field: &'static str, v: u32| {
            u16::try_from(v).map_err(|_| tags::Error::Field {
                record,
                field,
                source: Box::new(tags::Error::Invalid("past retail's 16-bit field")),
            })
        };
        let layout = STRUCTURE_SECTION;
        narrow(RECORD, "vertices", self.vertex_count.saturating_sub(1))?;
        let stride = usize::from(layout.part_stride);
        let mut parts = Vec::with_capacity(self.parts.len() * stride);
        for p in &self.parts {
            let mut e = vec![0u8; stride];
            let keep = p.raw.len().min(stride);
            e[..keep].copy_from_slice(&p.raw[..keep]);
            let fields = [
                (0, p.kind),
                (2, p.flags),
                (4, p.material),
                (6, narrow("part", "first index", p.first_index)?),
                (8, narrow("part", "index count", p.index_count)?),
                (0xa, narrow("part", "first subpart", p.first_subpart)?),
                (0xc, narrow("part", "subpart count", p.subpart_count)?),
            ];
            for (at, v) in fields {
                e[at..at + 2].copy_from_slice(&v.to_le_bytes());
            }
            parts.extend(e);
        }
        let mut subparts = Vec::with_capacity(self.subparts.len() * 8);
        for s in &self.subparts {
            for v in [
                narrow("subpart", "first index", s.first_index)?,
                narrow("subpart", "index count", s.index_count)?,
                s.unknown_4,
                narrow("subpart", "part", s.part)?,
            ] {
                subparts.extend(v.to_le_bytes());
            }
        }
        let mut indices = Vec::with_capacity(self.indices.len() * 2);
        for &i in &self.indices {
            indices.extend(narrow(RECORD, "index", i)?.to_le_bytes());
        }
        let descriptor = usize::from(layout.descriptor_stride);
        let slots = self.streams.iter().map(|s| s.slot + 1).max().unwrap_or(0);
        let mut descriptors = vec![0u8; slots * descriptor];
        for s in &self.streams {
            descriptors[s.slot * descriptor] = s.type_id;
            descriptors[s.slot * descriptor + 1] = s.stride;
        }
        let block = |field: Option<u16>, secondary: u16, bytes: Vec<u8>| {
            field.filter(|_| !bytes.is_empty()).map(|field| ResourceData {
                kind: ResourceKind::Block,
                unknown_1: 2,
                field,
                secondary,
                declared_size: bytes.len() as u32,
                bytes: Some(bytes),
            })
        };
        let mut resources: Vec<ResourceData> = [
            block(layout.parts, layout.part_stride, parts),
            block(layout.subparts, layout.subpart_stride, subparts),
            block(layout.indices, 2, indices),
            block(Some(layout.vertex_buffers), layout.descriptor_stride, descriptors),
        ]
        .into_iter()
        .flatten()
        .collect();
        for s in &self.streams {
            resources.push(ResourceData {
                kind: ResourceKind::VertexBuffer,
                unknown_1: 2,
                field: layout.vertex_buffers,
                secondary: narrow("stream", "slot", s.slot as u32)?,
                declared_size: s.data.len() as u32,
                bytes: Some(s.data.clone()),
            });
        }
        let data = SectionData::new(vec![0; layout.section_size as usize], resources);
        encode_section(&layout, &data).map(Some)
    }

    /// Whether every count and range is within `limits` and packs into
    /// retail's `u16` fields; the first that does not is the refusal.
    pub fn fits(&self, limits: &GeoLimits) -> Result<(), Narrow> {
        check(
            RECORD,
            "vertices",
            self.vertex_count.into(),
            limits.section_vertices.into(),
        )?;
        // Every index names a vertex below the section's vertex limit.
        if let Some(&max) = self.indices.iter().max() {
            check(
                RECORD,
                "index",
                max.into(),
                u64::from(limits.section_vertices).saturating_sub(1),
            )?;
        }
        check(
            RECORD,
            "parts",
            self.parts.len() as u64,
            limits.section_parts.into(),
        )?;
        let indices = u64::from(limits.section_indices);
        for p in &self.parts {
            check("part", "first index", p.first_index.into(), indices)?;
            check("part", "index count", p.index_count.into(), indices)?;
            narrow_u16("part", "first subpart", p.first_subpart)?;
            narrow_u16("part", "subpart count", p.subpart_count)?;
        }
        for s in &self.subparts {
            check("subpart", "first index", s.first_index.into(), indices)?;
            check("subpart", "index count", s.index_count.into(), indices)?;
            check(
                "subpart",
                "part",
                s.part.into(),
                u64::from(limits.section_parts).saturating_sub(1),
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tags::geometry::{
        BlockResource, GeometryBlockInfo, LoadedBlock, ResourceKind, TagView, decode_section,
    };
    use tags::geometry_write::{ResourceData, SectionData, encode_section};
    use tags::structure::STRUCTURE_SECTION;

    fn b16(v: &[u16]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    fn b32(v: impl IntoIterator<Item = u32>) -> Vec<u8> {
        v.into_iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    fn part(first: u16, count: u16) -> Vec<u8> {
        let mut p = vec![0u8; 0x48];
        p[0..2].copy_from_slice(&2u16.to_le_bytes());
        p[2..4].copy_from_slice(&0xbu16.to_le_bytes());
        p[4..6].copy_from_slice(&7u16.to_le_bytes());
        p[6..8].copy_from_slice(&first.to_le_bytes());
        p[8..10].copy_from_slice(&count.to_le_bytes());
        p[0xc..0xe].copy_from_slice(&1u16.to_le_bytes());
        p
    }

    fn resource(kind: ResourceKind, field: u16, secondary: u16, bytes: Vec<u8>) -> ResourceData {
        ResourceData {
            kind,
            unknown_1: 2,
            field,
            secondary,
            declared_size: bytes.len() as u32,
            bytes: Some(bytes),
        }
    }

    /// An invented structure section: a quad of two list triangles with f32
    /// positions and texture coordinates.
    fn retail_section() -> Section {
        let positions = b32([
            0.0f32, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 2.0, 0.0, 2.0, 2.0, 0.0,
        ]
        .map(f32::to_bits));
        let uvs = b32([0.0f32, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 1.0].map(f32::to_bits));
        let mut descriptors = vec![0u8; 0x40];
        descriptors[0..2].copy_from_slice(&[0x01, 12]);
        descriptors[0x20..0x22].copy_from_slice(&[0x18, 8]);
        let data = SectionData::new(
            vec![0; STRUCTURE_SECTION.section_size as usize],
            vec![
                resource(ResourceKind::Block, 0, 0x48, part(0, 6)),
                resource(ResourceKind::Block, 8, 8, b16(&[0, 6, 0xffff, 0])),
                resource(ResourceKind::Block, 0x20, 2, b16(&[0, 1, 2, 1, 3, 2])),
                resource(ResourceKind::Block, 0x38, 0x20, descriptors),
                resource(ResourceKind::VertexBuffer, 0x38, 0, positions),
                resource(ResourceKind::VertexBuffer, 0x38, 1, uvs),
            ],
        );
        let e = encode_section(&STRUCTURE_SECTION, &data).unwrap();

        // The block info record, its resource table at 0x1000 in a view.
        let table: Vec<u8> = e.resources.iter().flat_map(BlockResource::encode).collect();
        let view = TagView::new(&table, 0x1000);
        let mut record = vec![0u8; GeometryBlockInfo::SIZE];
        let mut put = |at: usize, v: u32| record[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(0, 0x4000);
        put(4, e.block.len() as u32);
        put(8, e.section_size);
        put(0xc, e.resource_size);
        put(0x10, e.resources.len() as u32);
        put(0x14, 0x1000);
        put(0x18, 0xe100_0004);
        put(0x20, u32::MAX);
        let info = GeometryBlockInfo::decode(&view, &record, 0).unwrap();
        let block = LoadedBlock::parse(&info, e.block.clone()).unwrap();
        decode_section(block, &STRUCTURE_SECTION, None).unwrap()
    }

    #[test]
    fn from_retail_keeps_every_field() {
        let retail = retail_section();
        let wide = WideSection::from_retail(&retail);
        assert_eq!(wide.vertex_count, 4);
        assert_eq!(wide.indices, [0, 1, 2, 1, 3, 2]);
        assert_eq!(wide.streams.len(), 2);
        for (w, r) in wide.streams.iter().zip(&retail.vertex_buffers) {
            assert_eq!(
                (w.slot, w.kind, w.type_id, w.stride),
                (r.slot, r.kind, r.type_id, r.stride)
            );
            assert_eq!(w.data, retail.data(r));
        }
        assert_eq!(wide.streams[0].kind, VertexKind::Position);
        assert_eq!(wide.streams[1].kind, VertexKind::Texcoord);
        let p = &wide.parts[0];
        assert_eq!((p.kind, p.flags, p.material), (2, 0xb, 7));
        assert_eq!(
            (
                p.first_index,
                p.index_count,
                p.first_subpart,
                p.subpart_count
            ),
            (0, 6, 0, 1)
        );
        assert_eq!(p.raw, retail.parts[0].raw);
        assert_eq!(
            wide.subparts,
            [WideSubpart {
                first_index: 0,
                index_count: 6,
                unknown_4: 0xffff,
                part: 0,
            }]
        );
        assert_eq!(wide.fits(&GeoLimits::RETAIL), Ok(()));
    }

    #[test]
    fn to_retail_reads_back_the_retail_section() {
        let retail = retail_section();
        let wide = WideSection::from_retail(&retail);
        let back = wide.to_retail().unwrap().expect("a section with geometry");
        assert_eq!(back.indices, retail.indices);
        assert_eq!(back.vertex_count(), retail.vertex_count());
        let raw = |s: &Section| s.parts.iter().map(|p| p.raw.clone()).collect::<Vec<_>>();
        assert_eq!(raw(&back), raw(&retail));
        let sub = |s: &Section| {
            s.subparts
                .iter()
                .map(|p| (p.first_index, p.index_count, p.unknown_4, p.part))
                .collect::<Vec<_>>()
        };
        assert_eq!(sub(&back), sub(&retail));
        assert_eq!(WideSection::from_retail(&back), wide);
        // No geometry is no section; a range past `u16` is refused by name.
        let none = WideSection {
            vertex_count: 0,
            streams: Vec::new(),
            indices: Vec::new(),
            parts: Vec::new(),
            subparts: Vec::new(),
            opaque_vertices: 0,
        };
        assert!(none.to_retail().unwrap().is_none());
        let mut long = wide.clone();
        long.parts[0].index_count = 0x1_0000;
        let e = long.to_retail().unwrap_err();
        assert_eq!(e.to_string(), "part.index count: invalid tag: past retail's 16-bit field");
    }

    #[test]
    fn fits_refuses_past_the_limits() {
        let wide = WideSection::from_retail(&retail_section());

        let mut many = wide.clone();
        many.vertex_count = 0x1_0001;
        let e = many.fits(&GeoLimits::RETAIL).unwrap_err();
        assert_eq!(e.to_string(), "geo: section: vertices 65537");

        let mut far = wide.clone();
        far.indices.push(0x1_0000);
        let e = far.fits(&GeoLimits::RETAIL).unwrap_err();
        assert_eq!(e.to_string(), "geo: section: index 65536");

        let mut long = wide.clone();
        long.parts[0].index_count = 0x1_0000;
        let e = long.fits(&GeoLimits::RETAIL).unwrap_err();
        assert_eq!(e.to_string(), "geo: part: index count 65536");

        let mut sub = wide.clone();
        sub.subparts[0].first_index = 0x2_0000;
        let e = sub.fits(&GeoLimits::RETAIL).unwrap_err();
        assert_eq!(e.to_string(), "geo: subpart: first index 131072");

        // The same section fits wider limits.
        let wider = GeoLimits {
            section_vertices: 0x10_0000,
            section_indices: 0x10_0000,
            ..GeoLimits::RETAIL
        };
        assert_eq!(many.fits(&wider), Ok(()));
        assert_eq!(long.fits(&wider), Ok(()));
    }
}
