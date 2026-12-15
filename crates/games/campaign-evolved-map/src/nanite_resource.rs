//! Cooked UE 5.5 Nanite resources, source pages and full-detail leaf geometry.
//!
//! Format reference: CUE4Parse contributors, Apache-2.0, commit
//! `cdfa8a2d2cb351331b017f15e0deeca53dc6ea6f`, NaniteResources.cs,
//! FPageStreamingState.cs and MeshDto.ParseNaniteResources. License:
//! `../third-party/CUE4Parse/LICENSE`.
//!
//! Unversioned UObject properties are not guessed. Discovery accepts exactly
//! one complete native resource record: strip/resource flags, Zen bulk index,
//! root byte array, page states, hierarchy, dependencies and final statistics
//! must all agree. It never uses asset filenames or fixed asset offsets.

use std::collections::BTreeMap;

use crate::{Error, ZenPackage, nanite};

const MAX_EXPORT: usize = 64 << 20;
const MAX_ROOT_BYTES: usize = 16 << 20;
const MAX_PAGES: usize = 4096;
const MAX_CLUSTERS: u32 = 65_536;
const MAX_HIERARCHY: usize = 262_144;
const MAX_DEPENDENCIES: usize = MAX_PAGES * 256;

/// One exact source row from FPageStreamingState.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageState {
    /// Offset in the root byte array or selected streamable bulk region.
    pub bulk_offset: u32,
    /// Source bytes including the page's fixup chunk.
    pub bulk_size: u32,
    /// Bytes after the page's fixup chunk.
    pub page_size: u32,
    /// Actual resource page IDs in serialized dependency order.
    pub dependencies: Vec<u32>,
    /// Source hierarchy depth bound.
    pub max_hierarchy_depth: u8,
    /// Source flags (bit zero denotes relative encoding).
    pub flags: u8,
}

/// Original Zen bulk region containing the streamable pages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamRegion {
    /// Offset in the package's separate .ubulk chunk.
    pub offset: u64,
    /// Number of original serialized bytes.
    pub size: u64,
    /// Source bulk flags.
    pub flags: u32,
    /// Nonzero requires a distinct cooked bulk stream and is refused.
    pub cooked_index: u8,
}

/// Validated source native resource metadata and root pages.
#[derive(Clone, Debug)]
pub struct CookedNanite {
    /// Byte offset of the resource's strip flags within its selected export.
    pub resource_offset: usize,
    /// Bytes consumed by the complete native resource serialization.
    pub consumed: usize,
    /// Original resource flag word.
    pub flags: u32,
    /// Source root page count; root page IDs precede streaming page IDs.
    pub root_pages: u32,
    /// Quantization precision shared by the resource's position grids.
    pub position_precision: i32,
    /// Source normal quantization precision.
    pub normal_precision: u32,
    /// Original mesh input triangle count.
    pub input_triangles: u32,
    /// Original mesh input vertex count.
    pub input_vertices: u32,
    /// Original input mesh count.
    pub input_meshes: u16,
    /// Original UV channel count.
    pub input_uv_channels: u16,
    /// Cluster count including every simplified hierarchy level.
    pub cluster_count: u32,
    /// Source hierarchy node count; full detail uses the source leaf flag.
    pub hierarchy_node_count: u32,
    /// Source hierarchy root indices.
    pub hierarchy_roots: Vec<u32>,
    /// Resource page rows in exact source ID order.
    pub pages: Vec<PageState>,
    /// Original streamable bulk descriptor. Root-only resources may retain a
    /// zero-sized row; use requires_external_bulk before reading a bulk file.
    pub stream: Option<StreamRegion>,
    root_data: Vec<u8>,
}

/// One source full-detail cluster, with its source page/cluster identity.
#[derive(Clone, Debug, PartialEq)]
pub struct LeafCluster {
    /// Original resource page ID.
    pub page: u32,
    /// Original cluster index within that page.
    pub cluster: u16,
    /// Complete original vertices, triangles and material slot indices.
    pub geometry: nanite::ResolvedCluster,
}

/// A contiguous source triangle range belonging to one material section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SectionRange {
    /// Index in DecodedMesh::clusters, not the source page-local index.
    pub leaf_cluster: usize,
    /// First source triangle of the run.
    pub triangle_start: u32,
    /// Number of source triangles in the run.
    pub triangle_count: u32,
}

/// One source material slot's triangle runs, in deterministic source order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialSection {
    /// Index into the source StaticMesh material table.
    pub material: u16,
    /// Original triangle runs without vertex/material substitutions.
    pub ranges: Vec<SectionRange>,
}

/// Full-detail source geometry; simplified parent clusters are excluded.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedMesh {
    /// Actual source full-detail leaves, ordered by source page then cluster.
    pub clusters: Vec<LeafCluster>,
    /// Source material sections, ordered by source slot index.
    pub material_sections: Vec<MaterialSection>,
    /// Original source triangle count, before Nanite preprocessing.
    pub input_triangles: u32,
    /// Original source vertex count, before cluster vertex duplication.
    pub input_vertices: u32,
    /// Source UV channel count.
    pub input_uv_channels: u16,
    /// Number of full-detail triangles emitted, without parent LOD overlap.
    pub triangles: u64,
}

impl CookedNanite {
    /// Whether this validated resource has pages outside its inline root data.
    /// A serialized empty bulk descriptor alone does not require a .ubulk file.
    pub fn requires_external_bulk(&self) -> bool {
        self.pages.len() > self.root_pages as usize
    }

    fn stream_bytes<'a>(&self, bulk: &'a [u8]) -> Result<&'a [u8], String> {
        if !self.requires_external_bulk() {
            return Ok(&[]);
        }
        self.stream
            .as_ref()
            .ok_or("Nanite streaming pages lack a bulk region")?
            .bytes(bulk)
    }

    /// Read one selected Zen export using bounded unique native framing.
    pub fn read(zen: &ZenPackage, package: &[u8], export: usize) -> Result<Self, Error> {
        let bytes = zen.export_payload(package, export)?;
        if bytes.len() > MAX_EXPORT {
            return Err(Error::Format("Nanite export exceeds discovery budget"));
        }
        let regions = bulk_regions(zen, package).map_err(Error::Decode)?;
        let mut found = None;
        let mut refused = None;
        for at in 0..bytes.len().saturating_sub(14) {
            // Magic alone is not a resource. It only avoids attempting the
            // complete native validator at every ordinary property byte.
            if bytes.get(at + 14..at + 16) != Some(&[0x4e, 0x46]) {
                continue;
            }
            match Self::at(bytes, at, &regions) {
                Ok(resource) => {
                    if found.replace(resource).is_some() {
                        return Err(Error::Format("ambiguous validated Nanite resource records"));
                    }
                }
                Err(why) => refused = Some(why),
            }
        }
        found.ok_or_else(|| Error::Decode(refused.unwrap_or_else(|| "no supported, fully validated cooked Nanite resource; native property schema or unsupported layout required".into())))
    }

    fn at(bytes: &[u8], at: usize, regions: &[StreamRegion]) -> Result<Self, String> {
        let mut r = Reader { bytes, at };
        let general = r.byte()?;
        let class = r.byte()?;
        if general & 2 != 0 || class != 0 {
            return Err("Nanite resource is stripped or has unsupported class strip flags".into());
        }
        let flags = r.word()?;
        if flags & !15 != 0 || flags & 4 != 0 {
            return Err("unsupported Nanite resource flags or derived-data storage".into());
        }
        let index = r.word()? as i32;
        let stream = if index == -1 {
            None
        } else {
            let index = usize::try_from(index).map_err(|_| "negative Nanite bulk table index")?;
            Some(
                regions
                    .get(index)
                    .ok_or("Nanite bulk table index out of bounds")?
                    .clone(),
            )
        };
        if let Some(stream) = &stream {
            stream.validate()?;
        }
        let root_len = r.count(MAX_ROOT_BYTES)?;
        if root_len < 8 {
            return Err("Nanite resource has no root page data".into());
        }
        let root_data = r.take(root_len)?.to_vec();
        if root_data[..2] != [0x4e, 0x46] {
            return Err("Nanite root data lacks fixup framing".into());
        }
        let page_count = r.count(MAX_PAGES)?;
        if page_count == 0 {
            return Err("Nanite resource has no pages".into());
        }
        let mut rows = Vec::with_capacity(page_count);
        for _ in 0..page_count {
            let offset = r.word()?;
            let bulk = r.word()?;
            let page = r.word()?;
            let dep_start = r.word()?;
            let deps = r.short()?;
            let depth = r.byte()?;
            let flags = r.byte()?;
            if bulk < 8 || page == 0 || page >= bulk || flags & !1 != 0 || deps as usize > MAX_PAGES
            {
                return Err("invalid Nanite page streaming row".into());
            }
            rows.push((offset, bulk, page, dep_start, deps, depth, flags));
        }
        let hierarchy_count = r.count(MAX_HIERARCHY)?;
        if hierarchy_count == 0 {
            return Err("Nanite resource has no hierarchy".into());
        }
        r.take(
            hierarchy_count
                .checked_mul(208)
                .ok_or("hierarchy byte count overflow")?,
        )?;
        let hierarchy_roots = r.words(MAX_PAGES)?;
        if hierarchy_roots.is_empty()
            || hierarchy_roots
                .iter()
                .any(|&v| v as usize >= hierarchy_count)
        {
            return Err("Nanite hierarchy roots exceed node table".into());
        }
        let dependencies = r.words(MAX_DEPENDENCIES)?;
        if dependencies.iter().any(|&v| v as usize >= page_count) {
            return Err("Nanite dependency page index out of bounds".into());
        }
        let imposters = r.count(1 << 20)?;
        r.take(
            imposters
                .checked_mul(2)
                .ok_or("imposter byte count overflow")?,
        )?;
        let root_pages = r.word()?;
        let position_precision = r.word()? as i32;
        let normal_precision = r.word()?;
        let input_triangles = r.word()?;
        let input_vertices = r.word()?;
        let input_meshes = r.short()?;
        let input_uv_channels = r.short()?;
        let cluster_count = r.word()?;
        if root_pages == 0
            || root_pages as usize > page_count
            || !(-20..=43).contains(&position_precision)
            || !(1..=15).contains(&normal_precision)
            || input_triangles == 0
            || input_vertices == 0
            || input_meshes == 0
            || input_uv_channels > 4
            || cluster_count == 0
            || cluster_count > MAX_CLUSTERS
        {
            return Err("Nanite resource statistics are invalid or unsupported".into());
        }
        if page_count > root_pages as usize && stream.is_none() {
            return Err("Nanite streaming pages lack a bulk region".into());
        }
        let mut pages = Vec::with_capacity(page_count);
        for (page_id, (offset, bulk_size, page_size, dep_start, deps, depth, flags)) in
            rows.into_iter().enumerate()
        {
            let dep_end = (dep_start as usize)
                .checked_add(deps as usize)
                .ok_or("dependency range overflow")?;
            let deps = dependencies
                .get(dep_start as usize..dep_end)
                .ok_or("page dependency range exceeds table")?
                .to_vec();
            if deps.iter().any(|&v| v as usize >= page_id) {
                return Err("Nanite page dependencies do not precede their page".into());
            }
            let end = u64::from(offset) + u64::from(bulk_size);
            let length = if page_id < root_pages as usize {
                root_data.len() as u64
            } else {
                stream.as_ref().map_or(0, |s| s.size)
            };
            if end > length {
                return Err("Nanite page byte range exceeds its source region".into());
            }
            if page_id < root_pages as usize {
                check_page(&root_data[offset as usize..end as usize], page_size)?;
            }
            pages.push(PageState {
                bulk_offset: offset,
                bulk_size,
                page_size,
                dependencies: deps,
                max_hierarchy_depth: depth,
                flags,
            });
        }
        for source in [0..root_pages as usize, root_pages as usize..page_count] {
            let mut ranges: Vec<_> = pages[source]
                .iter()
                .map(|p| {
                    (
                        p.bulk_offset,
                        u64::from(p.bulk_offset) + u64::from(p.bulk_size),
                    )
                })
                .collect();
            ranges.sort_unstable();
            if ranges.windows(2).any(|p| p[0].1 > u64::from(p[1].0)) {
                return Err("overlapping Nanite source page ranges".into());
            }
        }
        Ok(Self {
            resource_offset: at,
            consumed: r.at - at,
            flags,
            root_pages,
            position_precision,
            normal_precision,
            input_triangles,
            input_vertices,
            input_meshes,
            input_uv_channels,
            cluster_count,
            hierarchy_node_count: hierarchy_count as u32,
            hierarchy_roots,
            pages,
            stream,
            root_data,
        })
    }

    /// Load each page once using its exact source row and dependency table.
    /// The returned IDs and dependency order are suitable for resolve_pages.
    pub fn resource_pages(&self, bulk: &[u8]) -> Result<Vec<nanite::ResourcePage>, String> {
        let stream = self.stream_bytes(bulk)?;
        let mut pages = Vec::with_capacity(self.pages.len());
        let mut clusters = 0u32;
        for (id, state) in self.pages.iter().enumerate() {
            let source = if id < self.root_pages as usize {
                &self.root_data[..]
            } else {
                stream
            };
            let begin = state.bulk_offset as usize;
            let end = begin
                .checked_add(state.bulk_size as usize)
                .ok_or("Nanite source page range overflow")?;
            let bytes = source
                .get(begin..end)
                .ok_or("truncated Nanite source page")?;
            check_page(bytes, state.page_size).map_err(|e| format!("page {id}: {e}"))?;
            let geometry = nanite::decode_geometry_page(bytes, nanite::Version::Ue55)
                .map_err(|e| format!("page {id}: {e}"))?;
            clusters = clusters
                .checked_add(geometry.clusters.len() as u32)
                .ok_or("Nanite cluster count overflow")?;
            pages.push(nanite::ResourcePage {
                id: id as u32,
                dependencies: state.dependencies.clone(),
                geometry,
            });
        }
        if clusters != self.cluster_count {
            return Err(format!(
                "Nanite pages contain {clusters} clusters, source statistics declare {}",
                self.cluster_count
            ));
        }
        Ok(pages)
    }

    /// Decode the resource and select its exact full-detail source leaves.
    /// Simplified parent clusters are never emitted alongside their children.
    pub fn decode(&self, bulk: &[u8]) -> Result<DecodedMesh, String> {
        let pages = self.resource_pages(bulk)?;
        let resolved = nanite::resolve_pages(&pages)?;
        let mut leaves = Vec::new();
        let mut total = 0u64;
        let stream = self.stream_bytes(bulk)?;
        for (page_id, page) in resolved.into_iter().enumerate() {
            let state = &self.pages[page_id];
            let source = if page_id < self.root_pages as usize {
                &self.root_data[..]
            } else {
                stream
            };
            let bytes = &source
                [state.bulk_offset as usize..state.bulk_offset as usize + state.bulk_size as usize];
            let topology = &pages[page_id].geometry.topology;
            let count = topology.clusters.len();
            for (cluster_id, geometry) in page.clusters.into_iter().enumerate() {
                let full_leaf = geometry.flags & 4 != 0;
                let at = topology.gpu_header_offset + 16 + cluster_id * 16 + 3 * count * 16 + 14;
                let edge = u16::from_le_bytes(
                    bytes
                        .get(at..at + 2)
                        .ok_or("truncated source leaf edge length")?
                        .try_into()
                        .unwrap(),
                );
                let magnitude = edge & 0x7fff;
                if magnitude >= 0x7c00 {
                    return Err("non-finite source cluster edge length".into());
                }
                let negative_edge = edge & 0x8000 != 0 && magnitude != 0;
                if full_leaf != negative_edge {
                    return Err(format!(
                        "page {page_id} cluster {cluster_id}: full-leaf flag and source edge length disagree"
                    ));
                }
                if !full_leaf {
                    continue;
                }
                total += geometry.triangles.len() as u64;
                leaves.push(LeafCluster {
                    page: page_id as u32,
                    cluster: cluster_id as u16,
                    geometry,
                });
            }
        }
        if leaves.is_empty() || total > u64::from(self.input_triangles) {
            return Err(
                "Nanite full-detail leaves are absent or exceed the source triangle count".into(),
            );
        }
        let mut sections = BTreeMap::<u16, Vec<SectionRange>>::new();
        for (leaf_index, leaf) in leaves.iter().enumerate() {
            let materials = &leaf.geometry.triangle_materials;
            let mut from = 0;
            while from < materials.len() {
                let material = materials[from];
                let mut end = from + 1;
                while end < materials.len() && materials[end] == material {
                    end += 1;
                }
                sections.entry(material).or_default().push(SectionRange {
                    leaf_cluster: leaf_index,
                    triangle_start: from as u32,
                    triangle_count: (end - from) as u32,
                });
                from = end;
            }
        }
        Ok(DecodedMesh {
            clusters: leaves,
            material_sections: sections
                .into_iter()
                .map(|(material, ranges)| MaterialSection { material, ranges })
                .collect(),
            input_triangles: self.input_triangles,
            input_vertices: self.input_vertices,
            input_uv_channels: self.input_uv_channels,
            triangles: total,
        })
    }
}

impl StreamRegion {
    fn validate(&self) -> Result<(), String> {
        // Empty native FByteBulkData rows carry no storage to interpret.
        // Page-row validation separately refuses a streaming page in one.
        if self.size == 0 {
            return Ok(());
        }
        if self.cooked_index != 0
            || self.flags & 0x100 == 0
            || self.flags & (2 | 0x10 | 0x20 | 0x40 | 0x200 | 0x800 | 0x1000 | 0x20000) != 0
        {
            return Err(
                "Nanite requires an unsupported cooked bulk stream or storage flags".into(),
            );
        }
        self.offset
            .checked_add(self.size)
            .ok_or("Nanite bulk region overflow")?;
        Ok(())
    }
    fn bytes<'a>(&self, bulk: &'a [u8]) -> Result<&'a [u8], String> {
        self.validate()?;
        if self.size == 0 {
            return Ok(&[]);
        }
        let from = usize::try_from(self.offset).map_err(|_| "Nanite bulk offset overflow")?;
        let length = usize::try_from(self.size).map_err(|_| "Nanite bulk size overflow")?;
        bulk.get(
            from..from
                .checked_add(length)
                .ok_or("Nanite bulk range overflow")?,
        )
        .ok_or_else(|| "Nanite streamable region exceeds source chunk".into())
    }
}

fn check_page(bytes: &[u8], declared_page_size: u32) -> Result<(), String> {
    if bytes.len() < 8 || bytes[..2] != [0x4e, 0x46] {
        return Err("Nanite source page lacks fixup framing".into());
    }
    let hier = usize::from(u16::from_le_bytes(bytes[4..6].try_into().unwrap()));
    let clusters = usize::from(u16::from_le_bytes(bytes[6..8].try_into().unwrap()));
    let prefix = 8 + hier * 16 + clusters * 8;
    if prefix.checked_add(declared_page_size as usize) != Some(bytes.len()) {
        return Err("Nanite page size and fixup chunk disagree".into());
    }
    nanite::decode_page(bytes)?;
    Ok(())
}

fn bulk_regions(zen: &ZenPackage, bytes: &[u8]) -> Result<Vec<StreamRegion>, String> {
    let mut r = Reader { bytes, at: 0x34 };
    let count = r.count(1 << 20)?;
    let string_bytes = r.word()? as usize;
    if count != zen.names.len() {
        return Err("Nanite Zen name batch disagrees".into());
    }
    r.take(8 + count * 10 + string_bytes)?;
    let padding = usize::try_from(r.long()?).map_err(|_| "Zen padding size overflow")?;
    if padding > 7 || r.take(padding)?.iter().any(|&b| b != 0) {
        return Err("unsupported Zen bulk table padding".into());
    }
    let size = usize::try_from(r.long()?).map_err(|_| "Zen bulk table size overflow")?;
    let endpoint = u32::from_le_bytes(
        bytes
            .get(0x18..0x1c)
            .ok_or("truncated Zen summary")?
            .try_into()
            .unwrap(),
    ) as usize;
    if size % 32 != 0 || size / 32 > 1 << 20 || r.at.checked_add(size) != Some(endpoint) {
        return Err("Nanite Zen bulk table endpoint disagrees".into());
    }
    let mut regions = Vec::with_capacity(size / 32);
    for _ in 0..size / 32 {
        let offset = r.long()?;
        r.long()?; // duplicate/optional offset
        let size = r.long()?;
        let flags = r.word()?;
        let tail = r.take(4)?;
        if tail[1..] != [0; 3] {
            return Err("unsupported Zen bulk record padding".into());
        }
        regions.push(StreamRegion {
            offset,
            size,
            flags,
            cooked_index: tail[0],
        });
    }
    Ok(regions)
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
            .ok_or("Nanite record range overflow")?;
        let bytes = self
            .bytes
            .get(self.at..end)
            .ok_or("truncated Nanite resource record")?;
        self.at = end;
        Ok(bytes)
    }
    fn byte(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn short(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn word(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn long(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn count(&mut self, max: usize) -> Result<usize, String> {
        let value = self.word()? as usize;
        if value > max {
            Err("Nanite array exceeds decode budget".into())
        } else {
            Ok(value)
        }
    }
    fn words(&mut self, max: usize) -> Result<Vec<u32>, String> {
        let count = self.count(max)?;
        if count > self.bytes.len().saturating_sub(self.at) / 4 {
            return Err("truncated Nanite word array".into());
        }
        (0..count).map(|_| self.word()).collect()
    }
}

#[cfg(test)]
#[path = "nanite_resource_tests.rs"]
mod tests;
