//! A stripped model or graph keeps its own tag. Only the buffer resource
//! may come from the disc index for a vacant slot or stripped geometry.
use super::{ResourceIndex, SourceSpan};
use crate::bitmap::Span;
use crate::resource::{Play, ResourceData, ResourceEntry, Segment, Zone};
use crate::tag::{Struct, read_root};
use crate::{Error, FourCc, H3Map, Result, Tag, TagId, Value};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek};
use std::sync::{Arc, OnceLock};

// zone.types GUID of the Xbox 360 render_geometry resources.
pub(super) const GEOMETRY: [u8; 16] = 0x8aeb8021_f60a4164_970c7091_23365545u128.to_be_bytes();
pub(super) const ANIMATION: [u8; 16] = 0x09439be6_3bda48b1_9947ad2e_a1280611u128.to_be_bytes();

impl ResourceEntry {
    /// A render geometry definition whose segment explicitly omits both
    /// pages. A missing segment, bad offset or partial page is not this case.
    pub fn stripped_geometry(&self, zone: &Zone, play: &Play) -> bool {
        self.bits == 1 && self.stripped(GEOMETRY, zone, play)
    }

    /// An animation group left out of this map the same way: its definition
    /// is here, its segment omits both pages.
    pub fn stripped_animation(&self, zone: &Zone, play: &Play) -> bool {
        self.stripped(ANIMATION, zone, play)
    }

    fn stripped(&self, guid: [u8; 16], zone: &Zone, play: &Play) -> bool {
        self.flags == 2
            && zone.types.get(self.type_index as usize).is_some_and(|t| t.guid == guid)
            && play.segments.get(self.segment as usize) == Some(&Segment::parse([0xff; 16]))
    }
}

type Cached<T> = OnceLock<std::result::Result<T, String>>;

// Page salts and external table numbers are relative to each cache.
type PageKey = (String, i32, i32, i32, i8, u32);

impl Row {
    fn page_key(&self) -> PageKey {
        let p = self.source.page;
        (self.source.file.clone(), p.offset, p.stored_size, p.size, p.codec, p.checksum)
    }
}

struct Row {
    file: String,
    address: u32,
    index: usize,
    entry: ResourceEntry,
    definitions: Option<(u32, u32)>,
    source: SourceSpan,
    end: usize,
    layout: Cached<(Identity, ResourceData)>,
}

/// Where every part of every segment starts, by page and offset, in order.
pub(super) fn starts(play: &Play) -> Vec<(usize, usize)> {
    let mut starts: Vec<_> = play
        .segments
        .iter()
        .flat_map(|s| [s.required(), s.optional()])
        .flatten()
        .collect();
    starts.sort_unstable();
    starts
}

/// The one span of a segment that holds its whole resource in its primary
/// page, as geometry, animation and structure resources do: where it starts,
/// and the offset it ends at, which is the next part's start ([`starts`]) or
/// the page's end. `None` for a segment with a second part or a size index.
pub(super) fn whole_span<R: Read + Seek>(
    file: &str,
    play: &Play,
    starts: &[(usize, usize)],
    seg: &Segment,
) -> Option<(SourceSpan, usize)> {
    let (page, offset) = seg.required()?;
    if seg.secondary_page != -1 || seg.secondary_offset != -1 || seg.size_indices != [-1; 2] {
        return None;
    }
    let source = ResourceIndex::<R>::span(file, play, Span { page, offset }).ok()?;
    let size = usize::try_from(source.page.size).ok()?;
    let next = starts.partition_point(|&v| v <= (page, offset));
    let end = starts.get(next).filter(|v| v.0 == page).map_or(size, |v| v.1);
    (offset < end && end <= size).then_some((source, end))
}

// A large page can hold several missing parts of one model. Inflate once
// and retain only those parts. No page data is read while indexing.
#[derive(Default)]
struct Slices {
    ranges: Vec<(usize, usize)>,
    data: Cached<HashMap<(usize, usize), Arc<Vec<u8>>>>,
}

#[derive(Default)]
pub(super) struct Streams {
    missing: HashSet<String>,
    rows: HashMap<String, Vec<Row>>,
    pages: HashMap<PageKey, Slices>,
}

impl Streams {
    pub(super) fn index<R: Read + Seek>(
        &mut self,
        file: &str,
        map: &H3Map<R>,
        tags: &[TagId],
        zone: &Zone,
        play: &Play,
        guid: [u8; 16],
    ) {
        let code = FourCc::new(if guid == GEOMETRY { "mode" } else { "jmad" });
        let mut owners = HashSet::new();
        let starts = starts(play);
        for (index, e) in zone.resources.iter().enumerate() {
            if zone.types.get(e.type_index as usize).map(|t| t.guid) != Some(guid)
                || map.tag_group(e.parent).ok() != code
            {
                continue;
            }
            // Keep the other maps' copies when the owner exists here
            // but only the definition was shipped in this cache.
            if e.stripped_geometry(zone, play) || e.stripped_animation(zone, play) {
                continue;
            }
            owners.insert(e.parent);
            let Some(name) = map.tag_name(e.parent) else { continue };
            let Some(seg) = play.segments.get(e.segment as usize) else {
                continue;
            };
            let Some((source, end)) = whole_span::<R>(file, play, &starts, seg) else { continue };
            let Ok(owner) = map.tag(e.parent) else { continue };
            self.rows.entry(name.to_owned()).or_default().push(Row {
                file: file.to_owned(),
                address: owner.vaddr,
                index,
                entry: *e,
                definitions: zone.definitions,
                source,
                end,
                layout: OnceLock::new(),
            });
        }
        for &id in tags {
            if !owners.contains(&id)
                && let Some(name) = map.tag_name(id)
            {
                self.missing.insert(name.to_owned());
            }
        }
    }
}

// Typed block addresses relocate between caches. Compare all the fields
// within the blocks, including stream indices, part ranges and node maps.
#[derive(PartialEq)]
struct Layout {
    checksum: i64,
    node_checksum: i64,
    nodes: Vec<Struct>,
    flags: i64,
    meshes: Vec<Struct>,
    compression: Vec<Struct>,
    node_maps: Vec<Struct>,
}

fn layout(r: &Struct) -> Option<Layout> {
    fn relative(rows: &[Struct]) -> Vec<Struct> {
        let mut out = rows.to_vec();
        fn clear(rows: &mut [Struct]) {
            for row in rows {
                for field in &mut row.values {
                    if let Value::Block(b) = field {
                        b.addr = 0;
                        clear(&mut b.elements);
                    }
                }
            }
        }
        clear(&mut out);
        out
    }
    let checksum = r.int("import_info_checksum")?;
    let meshes = r.block("meshes")?;
    if meshes.is_empty() {
        return None;
    }
    // Node string IDs relocate too. Keep the whole hierarchy and the
    // exact binding transforms even for models with a zero node checksum.
    let mut nodes = relative(r.block("nodes")?);
    for node in &mut nodes {
        node.values[node.def.index("name")?] = Value::StringId(0);
    }
    Some(Layout {
        checksum,
        node_checksum: r.int("node_list_checksum")?,
        nodes,
        flags: r.int("flags_64")?,
        meshes: relative(meshes),
        compression: relative(r.block("compression_info")?),
        node_maps: relative(r.block("per_mesh_node_map")?),
    })
}

impl Streams {
    fn finish(&mut self) {
        let Streams { missing, rows, pages } = self;
        rows.retain(|name, _| missing.contains(name));
        missing.clear();
        rows.shrink_to_fit();
        for row in rows.values().flatten() {
            let key = row.page_key();
            pages.entry(key).or_default().ranges.push((row.source.offset, row.end));
        }
        for page in pages.values_mut() {
            page.ranges.sort_unstable();
            page.ranges.dedup();
        }
    }
}

impl<R: Read + Seek> ResourceIndex<R> {
    pub(crate) fn finish_models(&mut self) {
        self.models.finish();
        self.graphs.finish();
    }

    fn model_slice(&self, streams: &Streams, row: &Row) -> Result<Arc<Vec<u8>>> {
        let key = row.page_key();
        let page = streams
            .pages
            .get(&key)
            .ok_or_else(|| Error::Page("unindexed model page".into()))?;
        let data = page
            .data
            .get_or_init(|| {
                let bytes = self.read(&row.source).map_err(|e| e.to_string())?;
                page.ranges
                    .iter()
                    .map(|&(start, end)| {
                        let slice = bytes
                            .get(start..end)
                            .ok_or_else(|| format!("model span {start}..{end} outside page"))?;
                        Ok(((start, end), Arc::new(slice.to_vec())))
                    })
                    .collect()
            })
            .as_ref()
            .map_err(|e| Error::Page(e.clone()))?;
        data.get(&(row.source.offset, row.end))
            .cloned()
            .ok_or_else(|| Error::Page("missing model span".into()))
    }

    /// Raw render_geometry candidates for missing model data. The converter
    /// must compare all stream hashes, and the local resource definition
    /// when the import checksum is zero.
    pub fn model_geometry(&self, name: &str, tag: &Tag) -> Result<Vec<(String, ResourceData)>> {
        if Some(tag.def.code) != FourCc::new("mode") {
            return Err(Error::Invalid(format!("{name}: expected a render model")));
        }
        let Some(want) = layout(&tag.root) else { return Ok(Vec::new()) };
        self.candidates(&self.models, name, tag, Identity::Mesh(want))
    }

    /// Groups from copies of the same graph with matching clip, skeleton
    /// and resource membership. The caller checks the actual member bytes.
    pub fn animation_group(&self, name: &str, tag: &Tag, group: usize) -> Result<Vec<(String, ResourceData)>> {
        if Some(tag.def.code) != FourCc::new("jmad") {
            return Err(Error::Invalid(format!("{name}: expected an animation graph")));
        }
        let Some(want) = graph_layout(&tag.root, group) else { return Ok(Vec::new()) };
        self.candidates(&self.graphs, name, tag, want)
    }

    /// Whether any map holds the data of a graph of this name. One that is
    /// blank in every map plays nothing in Halo 3 either.
    pub fn has_animation(&self, name: &str) -> bool {
        self.graphs.rows.get(name).is_some_and(|rows| !rows.is_empty())
    }

    fn candidates(&self, streams: &Streams, name: &str, tag: &Tag, want: Identity) -> Result<Vec<(String, ResourceData)>> {
        let mut matches = Vec::new();
        let Some(rows) = streams.rows.get(name) else { return Ok(matches) };
        for row in rows {
            let origin = format!("{} resource {}", row.file, row.index);
            let (key, data) = row
                .layout
                .get_or_init(|| {
                    let file = self.files.get(&row.file).ok_or("missing model source")?;
                    let mut mem = file.lock().map_err(|_| "resource stream poisoned")?;
                    let model = read_root(&mut *mem, row.entry.parent, row.address, tag.def).map_err(|e| e.to_string())?;
                    let datum = ((row.entry.salt as u32) << 16) | row.index as u32;
                    let key = match &want {
                        Identity::Mesh(_) => {
                            if model.root.int("zone_asset_datum").map(|d| d as u32) != Some(datum) {
                                return Err("model does not reference its indexed geometry".into());
                            }
                            Identity::Mesh(layout(&model.root).ok_or("missing source model layout")?)
                        }
                        Identity::Clips { .. } => {
                            let groups = model.root.block("tag_resource_groups").ok_or("no resource groups")?;
                            let i = groups.iter().position(|g| g.int("zone_asset_datum").map(|d| d as u32) == Some(datum))
                                .ok_or("graph does not reference its indexed group")?;
                            graph_layout(&model.root, i).ok_or("missing animation group layout")?
                        }
                    };
                    let data = ResourceData::read_definition(&mut *mem, row.definitions, row.index, &row.entry)
                        .map_err(|e| e.to_string())?;
                    Ok((key, data))
                })
                .as_ref()
                .map_err(|e| Error::Invalid(format!("{name}: {origin}: {e}")))?;
            if *key == want {
                let mut data = (*data).clone();
                let payload = self
                    .model_slice(streams, row)
                    .map_err(|e| Error::Page(format!("{name}: {origin}: {e}")))?;
                data.primary = Some((payload, 0));
                matches.push((origin, data));
            }
        }
        Ok(matches)
    }
}

#[derive(PartialEq)]
enum Identity {
    Mesh(Layout),
    Clips { group: usize, references: i64, nodes: Vec<Struct>, clips: Vec<Vec<Value>> },
}

// String IDs relocate. The binding is the ordered hierarchy, node and
// production checksums, and ordered member descriptors up to frame_events.
// Events and named references stay on the requesting map.
fn graph_layout(root: &Struct, group: usize) -> Option<Identity> {
    let references = root.block("tag_resource_groups")?.get(group)?.int("reference_count")?;
    let mut nodes = root.block("skeleton_nodes")?.to_vec();
    for node in &mut nodes {
        node.values[node.def.index("name")?] = Value::StringId(0);
    }
    let animations = root.block("animations")?;
    if references <= 0 || nodes.is_empty() || animations.is_empty() {
        return None;
    }
    let mut clips = Vec::with_capacity(animations.len());
    for clip in animations {
        if matches!(clip.int("production_checksum")?, 0 | -1)
            || matches!(clip.int("node_list_checksum")?, 0 | -1)
        {
            return None;
        }
        let start = clip.def.index("weight")?;
        let end = clip.def.index("frame_events")?;
        clips.push(clip.values.get(start..end)?.to_vec());
    }
    Some(Identity::Clips { group, references, nodes, clips })
}
