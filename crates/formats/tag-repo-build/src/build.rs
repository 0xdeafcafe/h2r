//! Loose tags into a [`TagSet`] laid out from scratch.
//!
//! Every tag becomes a [`TagPayload::Built`] tree (or an alias). Datums are
//! the set's own; string IDs are interned after the starting table (the
//! string IDs every retail map begins with, which the engine may name by
//! index); local raw resources are copied into the map; pointers into the
//! shared caches stay pointers. Each scenario BSP descriptor names an
//! `sbsp` and `ltmp`: that pair becomes a built BSP region, and the
//! descriptor's words its [`FixupKind::Bsp`] fixups.
use crate::laid::{Laid, LaidField, lay};
use tags::repo::{Body, Error, LooseTag, LowDetail, Origin, RawRes, Region, Result, TagKey, TagSource};
use map::build::{Block, BspField, FixupKind, RawId, RawRef, TagPayload, TagSet};
use map::{CacheType, FourCC, TagId};
use std::collections::HashMap;

/// Alignment for copied raw resources (the builder's minimum).
pub const RAW_ALIGN: u32 = 0x200;

/// Groups whose blocks the engine rewrites in place when the map loads,
/// so no two tags may share one: equal blocks are placed once per tag. A
/// `phmo`'s loader (`0x001ea9c0`) turns each rigid body's and list
/// child's `{type, index}` shape reference into a pointer in the block
/// itself; a second tag sharing that block would then read a pointer as
/// a reference, and its shapes resolve to null (a list's child read at
/// `0x002fc139`, the fault of converter version 42's a10, whose
/// `cryotube` vehicle and machine had equal `list_children`).
pub const IN_PLACE: [&[u8; 4]; 1] = [b"phmo"];

/// Groups whose blocks all lie inside the tag's own bytes, as in every
/// retail map, so no block is shared with another tag: equal blocks are
/// placed once per tag. Every retail `bitm` reads back through
/// `tags::DecodedTag`, which takes no block from outside the tag's
/// payload (all 806 of Zanzibar's, all 1,126 of Old Mombasa's). Shared by
/// content, the equal sequence block of Halo 1's single-image bitmaps
/// (one sequence over image 0) would sit in the first one's bytes and no
/// other would decode (docs/games/h1/asset-store.md, "Build on load").
pub const OWN_BLOCKS: [&[u8; 4]; 1] = [b"bitm"];

/// Groups in which every list is its own, as in every retail map: equal lists
/// are not placed once, even inside the tag. The sound gestalt (`ugh!`) holds a
/// timer per promotion rule, zero on disc, that the engine writes as sounds play
/// (`0x126f60`): placed once, two sounds of one rule each would share a timer.
pub const APART: [&[u8; 4]; 1] = [b"ugh!"];

/// Alignment of a low-detail picture in a region, as in every retail
/// region (each picture's offset a multiple of `0x80`).
pub const LOW_DETAIL_ALIGN: usize = 0x80;

// `bitm` (tag-defs-data/defs/bitm.txt): the images block, and in each image the
// low-detail picture's offset into the region, then its size.
const BITMAP_HEADER: usize = 0x4c;
const BITMAP_IMAGES: u32 = 0x44;
const IMAGE_SIZE: usize = 0x74;
const IMAGE_LOW_DETAIL: usize = 0x60;

/// What a map built from loose tags needs besides its tags.
#[derive(Clone, Debug)]
pub struct BuildOptions {
    /// Header `+0x140`.
    pub cache_type: CacheType,
    /// Internal map name.
    pub name: String,
    /// The scenario (written to the header and the index).
    pub scenario: TagKey,
    /// The globals (slot 0).
    pub globals: TagKey,
    /// String-ID table to start from; others are appended.
    pub strings: Vec<Option<String>>,
    /// A 0x800-byte header for the fields the builder does not own.
    pub header_template: Option<Vec<u8>>,
    /// The low-detail bitmap region the build starts from. A picture in
    /// this region (the source reports it as the copy's region, or
    /// reports none) keeps its offset, so a retail map rebuilt with its
    /// own region keeps its bytes. The pictures of other regions are laid
    /// after it ([`LOW_DETAIL_ALIGN`]).
    pub low_detail: Option<Vec<u8>>,
    /// Index header word `+0x14`.
    pub index_word_14: u32,
}

/// What [`to_tag_set`] did.
#[derive(Clone, Debug, Default)]
pub struct BuildReport {
    /// Tags placed.
    pub tags: usize,
    /// Of them, aliases.
    pub aliases: usize,
    /// BSP regions built.
    pub bsps: usize,
    /// Local raw resources copied, and their bytes.
    pub raw: (usize, u64),
    /// Pointers into the shared caches kept.
    pub external: usize,
    /// References to tags not in the set, nulled: (from, to).
    pub dangling: Vec<(TagKey, TagKey)>,
    /// BSP-region tags no descriptor names, left without data.
    pub orphan_bsps: Vec<TagKey>,
    /// Trees laid out by this build ([`lay`]).
    pub laid_out: usize,
    /// Trees taken laid out from the caller ([`to_tag_set_reusing`]).
    pub laid_reused: usize,
    /// Low-detail pictures cut out of another map's region into the
    /// build's, and their bytes (each content placed once).
    pub low_detail_moved: (usize, u64),
}

/// The build's low-detail region: the caller's, then each picture of
/// another region, once.
struct LowDetailBuild {
    /// [`BuildOptions::low_detail`].
    base: Option<LowDetail>,
    bytes: Vec<u8>,
    /// Pictures laid after the base, by content: their offset.
    placed: HashMap<[u8; 32], u32>,
}

struct Ctx<'a> {
    ids: &'a HashMap<TagKey, TagId>,
    set: &'a mut TagSet,
    src: &'a mut dyn TagSource,
    raw_ids: HashMap<[u8; 32], RawId>,
    sections: HashMap<TagId, usize>,
    report: BuildReport,
    /// Local resources already in a pinned file prefix, by hash: pointed
    /// at there instead of copied.
    in_prefix: HashMap<[u8; 32], u32>,
    /// The region a fresh build lays, or the set's own region that
    /// [`add_closure`] grows; `None` onto a retail file whose region is
    /// pinned ([`onto_retail_adding`], [`add_closure`] onto a set with no
    /// region of its own): pictures stay as the source has them.
    low_detail: Option<LowDetailBuild>,
}

/// Turn `tags` (a closure: every reference should be among them) into a set.
/// Slot 0 is the globals, then the tags in the order given.
pub fn to_tag_set(
    src: &mut dyn TagSource,
    tags: &[LooseTag],
    opts: &BuildOptions,
) -> Result<(TagSet, BuildReport)> {
    let (set, report, _) = to_tag_set_reusing(src, tags, opts, &HashMap::new())?;
    Ok((set, report))
}

/// [`to_tag_set`], taking a tag's laid tree from `laid` where it holds one
/// and laying out ([`lay`]) only the others, which come back with the set
/// for the next build to reuse. A tree in `laid` must be [`lay`] of its
/// tag as `tags` gives it (a caller keeps it by the tag's exact file
/// form): then the set is the one [`to_tag_set`] makes. [`BuildReport::laid_out`] and
/// [`BuildReport::laid_reused`] count each.
pub fn to_tag_set_reusing(
    src: &mut dyn TagSource,
    tags: &[LooseTag],
    opts: &BuildOptions,
    laid: &HashMap<TagKey, Laid>,
) -> Result<(TagSet, BuildReport, Vec<(TagKey, Laid)>)> {
    let mut set = TagSet::new(opts.cache_type, &opts.name, &opts.scenario.path);
    set.strings = opts.strings.clone();
    set.header_template = opts.header_template.clone();
    set.index_word_14 = opts.index_word_14;
    let used: std::collections::HashSet<FourCC> = tags.iter().map(|t| t.key.group).collect();
    let all = src.groups();
    for g in &all {
        if used.contains(&g.class) {
            for c in [g.grandparent, g.parent].into_iter().flatten() {
                if let Some(a) = all.iter().find(|a| a.class == c) {
                    set.add_group(a.class, a.parent, a.grandparent);
                }
            }
            set.add_group(g.class, g.parent, g.grandparent);
        }
    }
    for t in tags {
        if !set.groups.iter().any(|g| g.class == t.key.group) {
            set.add_group(t.key.group, None, None);
        }
    }
    let mut order: Vec<usize> = (0..tags.len()).collect();
    order.sort_by_key(|&i| tags[i].key != opts.globals);
    let mut ids = HashMap::new();
    for &i in &order {
        let id = set.add_tag(tags[i].key.group, &tags[i].key.path, TagPayload::Empty)?;
        ids.insert(tags[i].key.clone(), id);
    }
    let find = |k: &TagKey| {
        ids.get(k)
            .copied()
            .ok_or_else(|| Error::Invalid(format!("{k} is not in the set")))
    };
    set.scenario = find(&opts.scenario)?;
    set.globals = find(&opts.globals)?;
    if let Some(ld) = &opts.low_detail {
        set.low_detail = Some(set.add_raw(ld.clone(), RAW_ALIGN));
    }
    let base = opts.low_detail.clone().map(LowDetail::new);
    let mut cx = Ctx {
        ids: &ids,
        set: &mut set,
        src,
        raw_ids: HashMap::new(),
        sections: HashMap::new(),
        report: BuildReport::default(),
        in_prefix: HashMap::new(),
        low_detail: Some(LowDetailBuild {
            bytes: opts.low_detail.clone().unwrap_or_default(),
            base,
            placed: HashMap::new(),
        }),
    };
    let mut payloads = Vec::new();
    let mut fresh = Vec::new();
    // An alias whose owner is itself an alias reads the last owner's bytes:
    // the chain is followed and the offsets added.
    let alias_of: HashMap<&TagKey, (&TagKey, u32)> = tags
        .iter()
        .filter_map(|t| match &t.body {
            Body::Alias { owner, offset } => Some((&t.key, (owner, *offset))),
            Body::Tree(_) => None,
        })
        .collect();
    for t in tags {
        let id = ids[&t.key];
        let payload = match &t.body {
            Body::Alias { owner, offset } => {
                cx.report.aliases += 1;
                let (mut owner, mut offset) = (owner, *offset);
                let mut hops = 0;
                while let Some(&(next, more)) = alias_of.get(owner) {
                    hops += 1;
                    if hops > alias_of.len() {
                        return Err(Error::Invalid(format!("{}: an alias cycle", t.key)));
                    }
                    owner = next;
                    offset = offset.checked_add(more).ok_or_else(|| {
                        Error::Invalid(format!("{}: alias offsets overflow", t.key))
                    })?;
                }
                let tag = *ids.get(owner).ok_or_else(|| {
                    Error::Invalid(format!("{}: alias of {owner}, not in the set", t.key))
                })?;
                TagPayload::Alias { tag, offset }
            }
            Body::Tree(tree) => match laid.get(&t.key) {
                Some(l) => {
                    cx.report.laid_reused += 1;
                    TagPayload::Built(cx.root(&t.key, l)?)
                }
                None => {
                    let l = lay(&t.key, tree)?;
                    cx.report.laid_out += 1;
                    let root = cx.root(&t.key, &l)?;
                    fresh.push((t.key.clone(), l));
                    TagPayload::Built(root)
                }
            },
        };
        payloads.push((id, payload));
        cx.report.tags += 1;
    }
    let sections = cx.sections.clone();
    let mut report = cx.report;
    if let Some(ld) = cx.low_detail.as_mut().filter(|ld| !ld.placed.is_empty()) {
        let bytes = std::mem::take(&mut ld.bytes);
        match set.low_detail {
            Some(id) => set.raw[id.0].bytes = bytes,
            None => set.low_detail = Some(set.add_raw(bytes, RAW_ALIGN)),
        }
    }
    for (id, payload) in payloads {
        set.tag_mut(id).expect("added").payload = payload;
    }
    // BSP-region tags must belong to a section.
    let in_section: std::collections::HashSet<TagId> = set
        .bsps
        .iter()
        .flat_map(|s| [Some(s.bsp), s.lightmap])
        .flatten()
        .collect();
    for t in tags {
        if t.tree().is_some_and(|tr| tr.region == Region::Bsp) && !in_section.contains(&ids[&t.key])
        {
            set.tag_mut(ids[&t.key]).expect("added").payload = TagPayload::Empty;
            report.orphan_bsps.push(t.key.clone());
        }
    }
    // An alias needs an owner with metadata of its own.
    for t in tags {
        if let Body::Alias { owner, .. } = &t.body {
            let mut owner = owner;
            while let Some(&(next, _)) = alias_of.get(owner) {
                owner = next;
            }
            let ok = matches!(
                set.tag(ids[owner]).map(|e| &e.payload),
                Some(TagPayload::Built(_))
            );
            if !ok {
                return Err(Error::Invalid(format!(
                    "{} is an alias of {owner}, which has no metadata of its own",
                    t.key
                )));
            }
        }
    }
    report.bsps = sections.len();
    Ok((set, report, fresh))
}

impl Ctx<'_> {
    fn raw_ref(&mut self, r: &RawRes) -> Result<RawRef> {
        match r.origin {
            Origin::External { file, offset } => {
                self.report.external += 1;
                Ok(RawRef::External { file, offset })
            }
            Origin::Local => {
                if let Some(&offset) = self.in_prefix.get(&r.hash) {
                    self.report.external += 1;
                    return Ok(RawRef::External {
                        file: map::ResourceFile::Local,
                        offset,
                    });
                }
                if let Some(&id) = self.raw_ids.get(&r.hash) {
                    return Ok(RawRef::Local(id));
                }
                let bytes = self.src.raw(r)?;
                self.report.raw.0 += 1;
                self.report.raw.1 += bytes.len() as u64;
                let id = self.set.add_raw(bytes, RAW_ALIGN);
                self.raw_ids.insert(r.hash, id);
                Ok(RawRef::Local(id))
            }
        }
    }

    /// The root block of tag `key` from its laid tree: references to this
    /// set's datums (a dangling one nulled), raws placed, BSP descriptors
    /// their section's fixups. Done in field order, so raws and sections
    /// are numbered as a walk of the tree meets them.
    fn root(&mut self, key: &TagKey, laid: &Laid) -> Result<Block> {
        let mut root = self.resolve(key, laid)?;
        root.share = None;
        if key.group.0 == *b"bitm" {
            self.place_low_detail(key, &mut root)?;
        }
        if key.group.0 == *b"jmad" {
            sort_graph_lookups(&mut root);
        }
        if key.group.0 == *b"matg" {
            sort_damage_table(&mut root);
        }
        Ok(root)
    }

    /// Point each image of bitmap `key` at its low-detail picture in the
    /// build's region. A picture of the base region keeps its offset; one
    /// of another map's region (the one
    /// [`TagSource::low_detail_region`] reports for this copy) is cut out
    /// of it and laid after the base, once per content. A picture no
    /// region holds, or one past its region's end, fails naming the tag.
    fn place_low_detail(&mut self, key: &TagKey, root: &mut Block) -> Result<()> {
        if root.bytes.len() != BITMAP_HEADER || self.low_detail.is_none() {
            return Ok(());
        }
        let Some((count, images)) = root.fixups.iter_mut().find_map(|f| match &mut f.kind {
            FixupKind::Block { count, child } if f.offset == BITMAP_IMAGES => {
                Some((*count as usize, child))
            }
            _ => None,
        }) else {
            return Ok(());
        };
        if images.bytes.len() != count * IMAGE_SIZE {
            return Ok(());
        }
        let word = |b: &[u8], o: usize| u32::from_le_bytes(b[o..o + 4].try_into().expect("4"));
        let mut region: Option<Option<LowDetail>> = None;
        for i in 0..count {
            let at = i * IMAGE_SIZE + IMAGE_LOW_DETAIL;
            let (offset, size) = (word(&images.bytes, at), word(&images.bytes, at + 4));
            if size == 0 {
                continue;
            }
            if region.is_none() {
                region = Some(self.src.low_detail_region(key)?);
            }
            let picture =
                format!("{key}: image {i}'s low-detail picture ({size:#x} bytes at {offset:#x})");
            let fits = |r: &[u8]| {
                (offset as usize)
                    .checked_add(size as usize)
                    .is_some_and(|end| end <= r.len())
            };
            let ld = self.low_detail.as_mut().expect("checked");
            let from = match region.as_ref().expect("read") {
                Some(r) if ld.base.as_ref().is_some_and(|b| b.hash == r.hash) => None,
                Some(r) => Some(r),
                None if ld.base.is_some() => None,
                None => {
                    return Err(Error::Invalid(format!(
                        "{picture}: no region holds it (the source names no map region for this copy, and the build starts from none)"
                    )));
                }
            };
            let Some(r) = from else {
                let base = ld.base.as_ref().expect("checked");
                if !fits(&base.bytes) {
                    return Err(Error::Invalid(format!(
                        "{picture} lies outside the build's region ({:#x} bytes)",
                        base.bytes.len()
                    )));
                }
                continue;
            };
            if !fits(&r.bytes) {
                return Err(Error::Invalid(format!(
                    "{picture} lies outside its map's region {} ({:#x} bytes)",
                    tags::repo::hex(&r.hash),
                    r.bytes.len()
                )));
            }
            let bytes = &r.bytes[offset as usize..(offset + size) as usize];
            let hash = tags::repo::sha256(bytes);
            let placed = match ld.placed.get(&hash) {
                Some(&at) => at,
                None => {
                    let at = u32::try_from(ld.bytes.len().next_multiple_of(LOW_DETAIL_ALIGN))
                        .map_err(|_| {
                            Error::Invalid(format!("{picture}: the build's region is over 4 GiB"))
                        })?;
                    ld.bytes.resize(at as usize, 0);
                    ld.bytes.extend_from_slice(bytes);
                    ld.placed.insert(hash, at);
                    self.report.low_detail_moved.0 += 1;
                    self.report.low_detail_moved.1 += u64::from(size);
                    at
                }
            };
            if placed != offset {
                images.bytes[at..at + 4].copy_from_slice(&placed.to_le_bytes());
                images.share = None;
            }
        }
        Ok(())
    }

    fn resolve(&mut self, key: &TagKey, l: &Laid) -> Result<Block> {
        let mut b = Block::new(l.bytes.clone())
            .aligned(l.align.max(1))
            .shared(l.share);
        for (o, f) in &l.fields {
            let o = *o;
            match f {
                LaidField::Block { count, child } => {
                    let child = self.resolve(key, child)?;
                    b.block(o, *count, child);
                }
                LaidField::Data(child) => {
                    let child = self.resolve(key, child)?;
                    b.data(o, child);
                }
                LaidField::Ref(k) => match self.ids.get(k) {
                    Some(&id) => {
                        b.tag_id(o, id);
                    }
                    None => {
                        b.bytes[o as usize..o as usize + 4].fill(0xff);
                        self.report.dangling.push((key.clone(), k.clone()));
                    }
                },
                LaidField::String(s) => {
                    b.string_id(o, s);
                }
                LaidField::Raw(r) => {
                    let r = self.raw_ref(r)?;
                    b.raw(o, r);
                }
                LaidField::Bsp(refs) => {
                    let mut bsp = None;
                    let mut lightmap = None;
                    for r in refs {
                        match &r.group.0 {
                            b"sbsp" => bsp = self.ids.get(r).copied(),
                            b"ltmp" => lightmap = self.ids.get(r).copied(),
                            _ => {}
                        }
                    }
                    let Some(bsp) = bsp else {
                        return Err(Error::Invalid(format!(
                            "{key}: a BSP descriptor names no structure BSP in the set"
                        )));
                    };
                    let section = match self.sections.get(&bsp) {
                        Some(&s) => s,
                        None => {
                            let s = self.set.add_bsp(bsp, lightmap);
                            self.sections.insert(bsp, s);
                            s
                        }
                    };
                    for (k, field) in [
                        (0, BspField::FileOffset),
                        (4, BspField::Size),
                        (8, BspField::Address),
                    ] {
                        b.fixup(o + k, FixupKind::Bsp { section, field });
                    }
                }
            }
        }
        Ok(b)
    }
}

/// An animation graph's lookup tree (`jmad`, tag-defs-data/defs/jmad.txt): modes at
/// `+0x34`, each mode's classes at `+0x4`, each class's types at `+0x4`,
/// and in each type its actions (`+0x4`), overlays (`+0xc`) and damage
/// sets (`+0x14`). [`TYPE_LISTS`] is (offset in the type, stride).
const GRAPH_MODES: u32 = 0x34;
const MODE_STRIDE: u32 = 0x14;
const CLASS_STRIDE: u32 = 0x14;
const TYPE_STRIDE: u32 = 0x34;
const TYPE_LISTS: [(u32, u32); 3] = [(0x4, 0x8), (0xc, 0x8), (0x14, 0xc)];

/// Lays out every level of `root`'s lookup tree (an animation graph's
/// root block) in ascending string-ID order, once the build has interned
/// the names ([`Block::sort_by_string_id`]).
///
/// The engine finds a mode, class, type and action by binary search over
/// the full string ID (E `0x001db170` calls `0x001dd560` for each level;
/// `engine::animation_manager::graph_lookup::find_record`), so a level out
/// of ID order hides names. A string ID is known only when the map is
/// built: a stored tag names its strings, and a name outside the starting
/// table takes the next free index here. Laid out in name order, a Halo 1
/// weapon's first-person graph had `firing` before `idle` and `ready`, the
/// slot never bound `idle`, and the first person drew nothing
/// (`first_person_gather_pose_zero_no_slot_on`); a retail graph's modes
/// lost their order the same way (`warthog_g` re-interned past
/// `banshee_d`). Retail maps hold every level in ID order, so a graph
/// whose names keep their retail IDs is laid out as it was.
///
/// A sorted block shares only with blocks sorted the same way: its key is
/// salted by its stride, so an equal block laid out in its own order
/// elsewhere is never the one this tree points at.
fn sort_graph_lookups(root: &mut Block) {
    fn sorted(b: &mut Block, stride: u32) {
        b.sort_by_string_id = Some(stride);
        b.share = b.share.map(|k| k ^ 0x5157_0000_0000_0000 ^ u64::from(stride));
    }
    fn children(b: &mut Block, stride: u32, at: u32) -> impl Iterator<Item = &mut Block> {
        b.fixups.iter_mut().filter_map(move |f| match &mut f.kind {
            FixupKind::Block { child, .. } if f.offset % stride == at => Some(child),
            _ => None,
        })
    }
    let Some(modes) = root.fixups.iter_mut().find_map(|f| match &mut f.kind {
        FixupKind::Block { child, .. } if f.offset == GRAPH_MODES => Some(child),
        _ => None,
    }) else {
        return;
    };
    sorted(modes, MODE_STRIDE);
    for classes in children(modes, MODE_STRIDE, 4) {
        sorted(classes, CLASS_STRIDE);
        for types in children(classes, CLASS_STRIDE, 4) {
            sorted(types, TYPE_STRIDE);
            for (at, stride) in TYPE_LISTS {
                for list in children(types, TYPE_STRIDE, at) {
                    sorted(list, stride);
                }
            }
        }
    }
}

/// The globals' damage table (`matg +0xd0`, tag-defs-data/defs/matg.txt):
/// each element's `damage_groups` (`+0x0`, `0xc` apiece) and each group's
/// `armor_modifiers` (`+0x4`, `0x8` apiece), each keyed by the string ID
/// of its first word.
const DAMAGE_TABLE: u32 = 0xd0;
const DAMAGE_TABLE_STRIDE: u32 = 0x8;
const DAMAGE_GROUP_STRIDE: u32 = 0xc;
const ARMOR_MODIFIER_STRIDE: u32 = 0x8;

/// Lays out the globals' damage groups and their armour modifiers in
/// ascending string-ID order, once the build has interned the names
/// ([`Block::sort_by_string_id`]).
///
/// The damage lookup (E `0x000d5bc0`) finds a damage group by each of the
/// damage effect's two damage names, and in it an armour modifier by each
/// of the material's two armour names, by binary search over the full
/// string ID (`0x0013ddd0`), so a list out of ID order hides names. Retail
/// globals hold both lists in ID order; a group or armour name a build adds
/// (Halo 3's damage table, `workspace::sandbox_globals::merge_damage_table`)
/// takes the next free index, so the lists are sorted again here. A list
/// whose names keep their retail IDs is laid out as it was.
fn sort_damage_table(root: &mut Block) {
    fn sorted(b: &mut Block, stride: u32) {
        b.sort_by_string_id = Some(stride);
        b.share = b.share.map(|k| k ^ 0x5157_0000_0000_0000 ^ u64::from(stride));
    }
    fn children(b: &mut Block, stride: u32, at: u32) -> impl Iterator<Item = &mut Block> {
        b.fixups.iter_mut().filter_map(move |f| match &mut f.kind {
            FixupKind::Block { child, .. } if f.offset % stride == at => Some(child),
            _ => None,
        })
    }
    let Some(table) = root.fixups.iter_mut().find_map(|f| match &mut f.kind {
        FixupKind::Block { child, .. } if f.offset == DAMAGE_TABLE => Some(child),
        _ => None,
    }) else {
        return;
    };
    for groups in children(table, DAMAGE_TABLE_STRIDE, 0) {
        sorted(groups, DAMAGE_GROUP_STRIDE);
        for modifiers in children(groups, DAMAGE_GROUP_STRIDE, 4) {
            sorted(modifiers, ARMOR_MODIFIER_STRIDE);
        }
    }
}

/// A map's scenario, closed over and laid out from a repository: options
/// from the manifest of `map` (or of the map whose scenario this is), its
/// variants, the repository's starting string IDs. Roots are the scenario
/// and the globals.
pub fn from_repo(
    repo_root: &std::path::Path,
    scenario: &str,
    map: Option<&str>,
) -> Result<(TagSet, BuildReport, tags::repo::Closure)> {
    let base = tags::repo::TagRepo::open(repo_root)?;
    let map = match map {
        Some(m) => m.to_owned(),
        None => base.map_of_scenario(scenario)?.ok_or_else(|| {
            Error::Invalid(format!(
                "no manifest names {scenario}; pass the map to take options from"
            ))
        })?,
    };
    let m = base.manifest(&map)?;
    let mut repo = tags::repo::TagRepo::for_map(repo_root, &map)?;
    let scenario = TagKey::new(FourCC(*b"scnr"), scenario);
    let globals = m
        .globals
        .clone()
        .unwrap_or_else(|| TagKey::new(FourCC(*b"matg"), "globals\\globals"));
    let low_detail = match &m.low_detail {
        Some(h) => Some(repo.raw_by_hash(h)?),
        None => None,
    };
    let opts = BuildOptions {
        cache_type: m.cache_type(),
        name: m.name.clone(),
        scenario: scenario.clone(),
        globals: globals.clone(),
        strings: repo.strings()?,
        header_template: (m.cache_type() != CacheType::Multiplayer).then(|| repo.header(&map)).transpose()?,
        low_detail,
        index_word_14: m.index_word_14,
    };
    // Sounds reference rows by index. No tag reference reaches the table.
    let mut roots = vec![globals, scenario];
    roots.extend(m.tags.iter().filter(|(key, _)| key.group.0 == *b"ugh!").map(|(key, _)| key.clone()));
    let (mut set, report, closure) = from_source(&mut repo, &roots, &opts)?;
    crate::locales::place(repo_root, &mut set, &closure.tags, &mut repo)?;
    Ok((set, report, closure))
}

/// The closure of `roots` through `src`, laid out from scratch by `opts`:
/// the build of a map from any [`TagSource`] and explicit options, with no
/// retail manifest. A key a tag names that `src` does not hold fails the
/// build, naming each key and the tag that names it (the first eight).
/// The format table of a set built from `tags` (a [`from_source`]
/// closure): each tag in another game's format, by the datum the set gave
/// it. A tag the set does not hold is left out.
pub fn format_table(set: &TagSet, tags: &[LooseTag]) -> tags::repo::FormatTable {
    let by_key: HashMap<(FourCC, &str), TagId> = set
        .slots
        .iter()
        .filter_map(|s| {
            let t = s.tag.as_ref()?;
            Some(((t.group, s.name.as_deref()?), t.id))
        })
        .collect();
    tags.iter()
        .filter(|t| t.format() != tags::repo::TagFormat::Halo2)
        .filter_map(|t| {
            let id = by_key.get(&(t.key.group, t.key.path.as_str()))?;
            Some((id.0, t.format()))
        })
        .collect()
}

pub fn from_source(
    src: &mut dyn TagSource,
    roots: &[TagKey],
    opts: &BuildOptions,
) -> Result<(TagSet, BuildReport, tags::repo::Closure)> {
    let closure = tags::repo::closure(src, roots)?;
    if !closure.missing.is_empty() {
        let list: Vec<String> = closure
            .missing
            .iter()
            .take(8)
            .map(|(k, from)| format!("{k} (named by {from})"))
            .collect();
        return Err(Error::Invalid(format!(
            "{} tags missing from the repository: {}",
            closure.missing.len(),
            list.join(", ")
        )));
    }
    let (set, report) = to_tag_set(src, &closure.tags, opts)?;
    Ok((set, report, closure))
}

/// A map's own answer for the sounds a copied closure brings. A `snd!`
/// is 20 bytes of indices into its map's sound gestalt (`ugh!`), so a tag
/// copied between maps takes its gestalt rows with it, and only the one
/// that holds the gestalt can say how.
pub trait SoundAnswer {
    /// The `snd!` `tag`, as `src` holds it (its indices are into the
    /// gestalt of the map `src` was read for), placed in `set`: the rows it
    /// names added to the set's gestalt, its raw resources copied, and the
    /// tag's 20 bytes returned with the indices rewritten for the set. What
    /// a tag holds past them is laid as any tag's.
    fn place(
        &mut self,
        set: &mut TagSet,
        src: &mut dyn TagSource,
        tag: &LooseTag,
    ) -> Result<Vec<u8>>;
}

/// What [`add_closure`] did.
#[derive(Clone, Debug, Default)]
pub struct Added {
    /// The tags added, roots first and then breadth first. Tags the set
    /// held already are not here.
    pub keys: Vec<TagKey>,
    /// Each root's tag in the set, in the order given: added, or the one
    /// the set held.
    pub roots: Vec<TagId>,
    /// Local raw resources copied into the set, and their bytes.
    pub raw: (usize, u64),
    /// Of the tags added, the sounds the [`SoundAnswer`] placed.
    pub sounds: usize,
}

/// `roots` and every tag they reach that `set` lacks, from `src`, added to
/// `set` as new tags laid out as [`onto_retail_adding`] lays out its added
/// ones. A tag the set holds (same group and path) is reused, and what it
/// reaches is the set's own: the walk stops there. References between the
/// added tags and the set's resolve by key.
///
/// A tag the set lacks and `src` does not hold, one held with losses, in a
/// BSP region or as an alias is an error naming every one of them and the
/// tag that names it; nothing is added then. A `snd!` is placed by `sounds`;
/// with none it is an error naming the sound. An error part way through
/// leaves `set` part written: the caller drops it.
pub fn add_closure(
    set: &mut TagSet,
    src: &mut dyn TagSource,
    roots: &[TagKey],
    mut sounds: Option<&mut dyn SoundAnswer>,
) -> Result<Added> {
    const SND: FourCC = FourCC(*b"snd!");
    let mut ids: HashMap<TagKey, TagId> = HashMap::new();
    let mut found: Vec<LooseTag> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    let mut refused: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<TagKey> = std::collections::HashSet::new();
    let mut todo: std::collections::VecDeque<(TagKey, Option<TagKey>)> =
        roots.iter().map(|k| (k.clone(), None)).collect();
    while let Some((key, from)) = todo.pop_front() {
        if !seen.insert(key.clone()) {
            continue;
        }
        if let Some(id) = set.find(key.group, &key.path) {
            ids.insert(key, id);
            continue;
        }
        let Some(tag) = src.read(&key)? else {
            missing.push(match &from {
                Some(from) => format!("{key} (named by {from})"),
                None => key.to_string(),
            });
            continue;
        };
        match &tag.body {
            Body::Alias { .. } => {
                refused.push(format!("{key}: an alias, which has no bytes of its own"));
                continue;
            }
            Body::Tree(tr) if !tr.losses.is_empty() || tr.region == Region::Bsp => {
                refused.push(format!(
                    "{key}: not held exactly ({})",
                    tr.losses.join("; ")
                ));
                continue;
            }
            Body::Tree(_) => {}
        }
        for r in tag.references() {
            if !seen.contains(&r) {
                todo.push_back((r, Some(key.clone())));
            }
        }
        found.push(tag);
    }
    if !missing.is_empty() || !refused.is_empty() {
        let mut why = Vec::new();
        if !missing.is_empty() {
            why.push(format!(
                "{} tags the repository does not hold: {}",
                missing.len(),
                missing.join(", ")
            ));
        }
        why.extend(refused);
        return Err(Error::Invalid(why.join("; ")));
    }
    let groups = src.groups();
    for t in &found {
        let k = &t.key;
        if !set.groups.iter().any(|g| g.class == k.group) {
            match groups.iter().find(|g| g.class == k.group) {
                Some(g) => set.add_group(g.class, g.parent, g.grandparent),
                None => set.add_group(k.group, None, None),
            }
        }
        let id = set.add_tag(k.group, &k.path, TagPayload::Empty)?;
        ids.insert(k.clone(), id);
    }
    let low_detail_base = set.low_detail.and_then(|id| set.raw.get(id.0)).map(|r| LowDetail::new(r.bytes.clone()));
    let mut payloads = Vec::new();
    let mut heard = Vec::new();
    let raw = {
        let mut cx = Ctx {
            ids: &ids,
            set: &mut *set,
            src: &mut *src,
            raw_ids: HashMap::new(),
            sections: HashMap::new(),
            report: BuildReport::default(),
            in_prefix: HashMap::new(),
            // A set with its own region (a starter's import, [`TagSet::low_detail`])
            // takes each other map's pictures into it; otherwise the region
            // is the retail file's, pinned, and pictures stay as they are.
            low_detail: low_detail_base.map(|base| LowDetailBuild {
                bytes: base.bytes.to_vec(),
                base: Some(base),
                placed: HashMap::new(),
            }),
        };
        for t in &found {
            let Body::Tree(tree) = &t.body else {
                unreachable!("aliases are refused above")
            };
            let l = lay(&t.key, tree)?;
            let root = cx.root(&t.key, &l)?;
            if t.key.group == SND {
                heard.push((t, root));
                continue;
            }
            payloads.push((ids[&t.key], TagPayload::Built(root)));
        }
        if let (Some(ld), Some(id)) = (cx.low_detail.as_mut().filter(|ld| !ld.placed.is_empty()), cx.set.low_detail) {
            cx.set.raw[id.0].bytes = std::mem::take(&mut ld.bytes);
        }
        cx.report.raw
    };
    let sound_count = heard.len();
    for (t, mut root) in heard {
        let answer = sounds.as_mut().ok_or_else(|| {
            Error::Invalid(format!(
                "{}: a sound needs the sound gestalt of its map, and none was given",
                t.key
            ))
        })?;
        // The placed header over the tag's own: what a converted game's
        // sound carries after it, another sound it names among it, stays.
        let header = answer.place(set, src, t)?;
        if root.bytes.len() < header.len() {
            root.bytes.resize(header.len(), 0);
        }
        root.bytes[..header.len()].copy_from_slice(&header);
        payloads.push((ids[&t.key], TagPayload::Built(root.aligned(4))));
    }
    for (id, payload) in payloads {
        set.tag_mut(id).expect("added above").payload = payload;
    }
    Ok(Added {
        keys: found.iter().map(|t| t.key.clone()).collect(),
        roots: roots.iter().map(|k| ids[k]).collect(),
        raw,
        sounds: sound_count,
    })
}

/// What [`onto_retail`] did.
#[derive(Clone, Debug, Default)]
pub struct OntoReport {
    /// Tags of the retail map now built from the source.
    pub replaced: usize,
    /// Of them, aliases of a replaced tag.
    pub aliases: usize,
    /// Tags left pinned: not movable in the retail map (slot 0, BSP-region
    /// tags, `scnr`, tags others point into), lossy in the source, or not
    /// in it.
    pub pinned: usize,
    /// Of the pinned, those the source lacks.
    pub missing: Vec<TagKey>,
    /// Of the pinned, those the source has with losses.
    pub lossy: Vec<TagKey>,
    /// Tags the retail map lacks, added from the source ([`onto_retail_adding`]).
    pub added: Vec<TagKey>,
    /// The tree conversion's counts.
    pub build: BuildReport,
}

/// The retail map decomposed with every tag pinned
/// ([`TagSet::from_map`]), then every tag that can move
/// ([`tags::schema::Relocator::movable`], slot 0 apart) and that `src` has
/// exactly replaced by `src`'s tree, laid out anew. References resolve to
/// the retail datums by key; local raw resources point at the retail
/// file's copy (same bytes, by hash) instead of being copied. The BSP
/// regions, the scenario and anything lossy stay the disc's bytes: a load
/// test of the repository's contents that does not depend on the parts the
/// schema cannot rebuild.
pub fn onto_retail<R: std::io::Read + std::io::Seek>(
    schema: &tags::schema::Schema,
    retail: map::Map<R>,
    src: &mut dyn TagSource,
) -> Result<(TagSet, OntoReport)> {
    onto_retail_adding(schema, retail, src, &[])
}

/// [`onto_retail`], and the tags `add` (keys the retail map lacks) added
/// from `src` as new tags laid out like the replaced ones. An added tag
/// the source lacks, holds with losses, holds as an alias or that the map
/// already has is an error naming it. References between added and
/// replaced tags resolve by key.
pub fn onto_retail_adding<R: std::io::Read + std::io::Seek>(
    schema: &tags::schema::Schema,
    retail: map::Map<R>,
    src: &mut dyn TagSource,
    add: &[TagKey],
) -> Result<(TagSet, OntoReport)> {
    onto_retail_adding_with(schema, retail, src, add, true)
}

/// [`onto_retail_adding`]; with `exact` false an added tag's losses do not
/// refuse it (a BSP-region tag still does). The edited build uses it: an
/// added tag is another game's converted tag, laid out as a fresh build lays
/// it out, and the losses its tree lists (a sort done at build) are not
/// bytes of the retail map.
pub(crate) fn onto_retail_adding_with<R: std::io::Read + std::io::Seek>(
    schema: &tags::schema::Schema,
    mut retail: map::Map<R>,
    src: &mut dyn TagSource,
    add: &[TagKey],
    exact: bool,
) -> Result<(TagSet, OntoReport)> {
    let rel = tags::schema::Relocator::new(schema, &mut retail)?;
    let movable: std::collections::HashSet<TagId> = rel
        .movable()
        .into_iter()
        .filter(|id| id.index() != 0)
        .collect();
    drop(rel);
    let mut set = TagSet::from_map(&mut retail)?;
    set.reverse_built = true;
    let tags = retail.tags().to_vec();
    // Where the retail file holds each local resource, by hash.
    let mut none = crate::extract::SharedFiles::default();
    none.unread_ok = true;
    let mut own = crate::extract::MapSource::new(schema, retail, &mut none)?;
    let mut in_prefix = HashMap::new();
    for t in &tags {
        if !movable.contains(&t.id) {
            continue;
        }
        if let Ok(tag) = own.extract(t.id)?
            && let Some(tree) = tag.tree()
        {
            for r in &tree.raws {
                if r.origin == Origin::Local
                    && let Some((map::ResourceFile::Local, offset, _)) = own.raw_place(&r.hash)
                {
                    in_prefix.insert(r.hash, offset);
                }
            }
        }
    }
    drop(own);
    let mut ids: HashMap<TagKey, TagId> = tags
        .iter()
        .map(|t| {
            (
                TagKey::new(t.group, t.name.clone().unwrap_or_default()),
                t.id,
            )
        })
        .collect();
    let mut report = OntoReport::default();
    let mut chosen = Vec::new();
    for t in &tags {
        let key = TagKey::new(t.group, t.name.clone().unwrap_or_default());
        if !movable.contains(&t.id) {
            report.pinned += 1;
            continue;
        }
        match src.read(&key)? {
            None => {
                report.pinned += 1;
                report.missing.push(key);
            }
            Some(tag) => {
                let lossy = tag
                    .tree()
                    .is_some_and(|tr| !tr.losses.is_empty() || tr.region == Region::Bsp);
                if lossy {
                    report.pinned += 1;
                    report.lossy.push(key);
                } else {
                    chosen.push((t.id, tag));
                }
            }
        }
    }
    let groups = src.groups();
    for k in add {
        if ids.contains_key(k) {
            return Err(Error::Invalid(format!(
                "{k} is in the map already: it is replaced, not added"
            )));
        }
        let tag = src.read(k)?.ok_or_else(|| {
            Error::Invalid(format!(
                "{k} is to be added, and the source does not hold it"
            ))
        })?;
        match tag.tree() {
            None => {
                return Err(Error::Invalid(format!(
                    "{k} is an alias: an added tag has bytes of its own"
                )));
            }
            Some(tr) if (exact && !tr.losses.is_empty()) || tr.region == Region::Bsp => {
                return Err(Error::Invalid(format!(
                    "{k} is not held exactly ({}): an added tag must be",
                    tr.losses.join("; ")
                )));
            }
            Some(_) => {}
        }
        if !set.groups.iter().any(|g| g.class == k.group) {
            match groups.iter().find(|g| g.class == k.group) {
                Some(g) => set.add_group(g.class, g.parent, g.grandparent),
                None => set.add_group(k.group, None, None),
            }
        }
        let id = set.add_tag(k.group, &k.path, TagPayload::Empty)?;
        ids.insert(k.clone(), id);
        report.added.push(k.clone());
        chosen.push((id, tag));
    }
    let replaced: std::collections::HashSet<TagId> = chosen.iter().map(|c| c.0).collect();
    let mut cx = Ctx {
        ids: &ids,
        set: &mut set,
        src,
        raw_ids: HashMap::new(),
        sections: HashMap::new(),
        report: BuildReport::default(),
        in_prefix,
        low_detail: None,
    };
    let mut payloads = Vec::new();
    for (id, tag) in &chosen {
        let payload = match &tag.body {
            Body::Tree(tree) => {
                let l = lay(&tag.key, tree)?;
                cx.report.laid_out += 1;
                TagPayload::Built(cx.root(&tag.key, &l)?)
            }
            Body::Alias { owner, offset } => {
                let o = ids[owner];
                if !replaced.contains(&o) {
                    // Its owner stays where it is, so it does too.
                    continue;
                }
                report.aliases += 1;
                TagPayload::Alias {
                    tag: o,
                    offset: *offset,
                }
            }
        };
        payloads.push((*id, payload));
    }
    report.build = cx.report;
    // Aliases the retail map has of a replaced tag that the source holds
    // as trees of their own (or not at all) still follow their owner.
    for (id, payload) in payloads {
        set.tag_mut(id).expect("in the set").payload = payload;
        report.replaced += 1;
    }
    report.pinned += chosen.len() - report.replaced;
    // Added tags are not replacements.
    report.replaced -= report.added.len();
    Ok((set, report))
}

mod edited;
pub use edited::{EditedReport, Patched, PinnedEdit, onto_edited, patch_pinned};
