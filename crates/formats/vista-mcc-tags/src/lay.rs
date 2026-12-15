//! A set of Vista/MCC-layout [`LooseTag`]s laid out as a [`VistaMccSet`]: the Vista/MCC
//! counterpart of `tag_repo_build::build::to_tag_set`.
//!
//! Each tag's tree becomes a tree of [`Block`]s: a node is a block (its
//! alignment kept; a node reached twice is one shared block), and each
//! field a fixup. References resolve to this map's slots or, through
//! [`VistaMccOptions::shared`], to the shared map's. The node handling mirrors
//! `tag_repo_build::laid` but is written here: that crate builds Xbox sets.
//!
//! See `docs/formats/tags/vista-mcc-layouts.md`, "Laying out a Vista/MCC map".
use map::build::{Block, RawId, RawRef};
use map::{CacheType, FourCC, ResourceFile, TagGroup, TagId};
use vista_mcc_map::VistaMccKind;
use vista_mcc_map::build::{VistaMccPayload, VistaMccSet, VistaMccSlot};
use std::collections::HashMap;
use tags::repo::{Body, Error, LooseTag, Origin, RawRes, Result, TagKey, TagSource, Tree, Value};

/// Salt of slot 0's datum; slot `n` gets `SALT_BASE + n`, as
/// `map::build::TagSet::add_tag` assigns them.
const SALT_BASE: u16 = 0xe174;

/// Deepest block nesting a tree may have.
const MAX_DEPTH: u32 = 64;

/// Index header address of a map that names the shared map's tags.
const VISTA_MASK: u32 = 0x0140_0000;
/// As [`VISTA_MASK`], for MCC.
const MCC_MASK: u32 = 0x0320_0000;

/// What [`to_vista_mcc_set`] needs besides the tags.
#[derive(Clone, Debug)]
pub struct VistaMccOptions {
    /// Which engine's container.
    pub kind: VistaMccKind,
    /// Cache purpose.
    pub cache_type: CacheType,
    /// Internal name, under 32 bytes.
    pub name: String,
    /// The scenario; must be one of the tags.
    pub scenario: TagKey,
    /// The globals: one of the tags, or of [`VistaMccOptions::shared`].
    pub globals: TagKey,
    /// Creation time, a FILETIME.
    pub created: u64,
    /// The string ids to start from, by index; interned strings are
    /// appended.
    pub strings: Vec<Option<String>>,
    /// The tags of the target's shared map and their datums. Empty means a
    /// map that holds every tag.
    pub shared: Vec<(TagKey, TagId)>,
}

/// The Vista/MCC group table: the retail Xbox one without `fkcu`, with `pixl`
/// and `mcsr` added (no parents), sorted as the retail table is.
pub fn vista_mcc_groups() -> Vec<TagGroup> {
    let mut groups: Vec<TagGroup> = map::target::retail_groups()
        .into_iter()
        .filter(|g| g.class.0 != *b"fkcu")
        .collect();
    for class in [*b"pixl", *b"mcsr"] {
        if !groups.iter().any(|g| g.class.0 == class) {
            groups.push(TagGroup {
                class: FourCC(class),
                parent: None,
                grandparent: None,
            });
        }
    }
    groups.sort_by_key(|g| g.class.0);
    groups
}

/// Lay `tags` out as a Vista/MCC map. The globals take slot 0 (unless they are
/// the shared map's), the scenario the next, then the rest in the order
/// given; each datum's salt is `0xe174` plus its slot. Every tag of
/// [`VistaMccOptions::shared`] gets a slot of the shared map at its datum's
/// index. Local raw resources are read from `src` and stored once per hash.
pub fn to_vista_mcc_set(src: &mut dyn TagSource, tags: &[LooseTag], opts: &VistaMccOptions) -> Result<VistaMccSet> {
    let groups = vista_mcc_groups();
    let in_table = |g: FourCC| groups.iter().any(|t| t.class == g);
    let base = opts.kind.shared_base();

    let scenario = tags
        .iter()
        .position(|t| t.key == opts.scenario)
        .ok_or_else(|| invalid(format!("the scenario {} is not in the set", opts.scenario)))?;
    let globals = tags.iter().position(|t| t.key == opts.globals);
    let mut order: Vec<usize> = globals.into_iter().collect();
    if globals != Some(scenario) {
        order.push(scenario);
    }
    order.extend((0..tags.len()).filter(|&i| i != scenario && Some(i) != globals));

    let limit = if opts.shared.is_empty() { 0xffff } else { base };
    if tags.len() > limit {
        return Err(invalid(format!(
            "{} tags of this map: at most {limit} fit below the shared map's slots",
            tags.len()
        )));
    }

    // The shared map's tags first: a key in both resolves to this map's.
    let mut ids: HashMap<TagKey, TagId> = HashMap::new();
    let mut slots: Vec<Option<VistaMccSlot>> = vec![None; tags.len()];
    for (key, id) in &opts.shared {
        let index = id.index();
        if *id == TagId::NULL || index < base || index >= 0xffff {
            return Err(invalid(format!(
                "{key}: shared datum {:#010x} is outside the shared map's slots (from {base})",
                id.0
            )));
        }
        if !in_table(key.group) {
            return Err(invalid(format!("{key}: group {} is not in the Vista/MCC group table", key.group)));
        }
        if slots.len() <= index {
            slots.resize(index + 1, None);
        }
        if slots[index].is_some() {
            return Err(invalid(format!("{key}: shared slot {index} is named twice")));
        }
        slots[index] = Some(VistaMccSlot {
            group: key.group,
            id: *id,
            name: Some(key.path.clone()),
            payload: VistaMccPayload::Shared,
        });
        ids.insert(key.clone(), *id);
    }
    let mut local = HashMap::new();
    for (slot, &i) in order.iter().enumerate() {
        let key = &tags[i].key;
        let salt = SALT_BASE.wrapping_add(slot as u16);
        let id = TagId((u32::from(salt) << 16) | slot as u32);
        if local.insert(key.clone(), id).is_some() {
            return Err(invalid(format!("{key} is in the set twice")));
        }
        ids.insert(key.clone(), id);
    }
    let globals = *ids.get(&opts.globals).ok_or_else(|| {
        invalid(format!(
            "the globals {} are in neither the set nor the shared map",
            opts.globals
        ))
    })?;

    let mut cx = Ctx {
        src,
        ids: &ids,
        raws: Vec::new(),
        own: match opts.cache_type {
            CacheType::MainMenu => ResourceFile::MainMenu,
            CacheType::Shared => ResourceFile::Shared,
            CacheType::SinglePlayerShared => ResourceFile::SinglePlayerShared,
            _ => ResourceFile::Local,
        },
        raw_ids: HashMap::new(),
        memo: HashMap::new(),
    };
    for (slot, &i) in order.iter().enumerate() {
        let tag = &tags[i];
        if !in_table(tag.key.group) {
            return Err(invalid(format!(
                "{}: group {} is not in the Vista/MCC group table",
                tag.key, tag.key.group
            )));
        }
        let tree = match &tag.body {
            Body::Tree(t) => t,
            Body::Alias { owner, offset } => {
                // A tag the compiler shared whole: the owner's address,
                // no size.
                let target = local.get(owner).copied().filter(|_| *offset == 0).ok_or_else(|| {
                    invalid(format!(
                        "{}: an alias of {owner} at {offset:#x}: a Vista/MCC alias is a whole tag of this map",
                        tag.key
                    ))
                })?;
                if !matches!(tags.iter().find(|t| t.key == *owner), Some(LooseTag { body: Body::Tree(_), .. })) {
                    return Err(invalid(format!("{}: an alias of {owner}, itself an alias", tag.key)));
                }
                slots[slot] = Some(VistaMccSlot {
                    group: tag.key.group,
                    id: ids[&tag.key],
                    name: Some(tag.key.path.clone()),
                    payload: VistaMccPayload::Alias(target),
                });
                continue;
            }
        };
        if tree.nodes.is_empty() {
            return Err(invalid(format!("{}: the tree has no root", tag.key)));
        }
        cx.memo.clear();
        let one = One {
            key: &tag.key,
            tree,
            no: slot as u64,
        };
        let root = cx.block(&one, 0, 0)?;
        slots[slot] = Some(VistaMccSlot {
            group: tag.key.group,
            id: ids[&tag.key],
            name: Some(tag.key.path.clone()),
            payload: VistaMccPayload::Built(root),
        });
    }
    let raws = cx.raws;

    let mask = match (opts.shared.is_empty(), opts.kind) {
        (true, _) => 0,
        (false, VistaMccKind::Vista) => VISTA_MASK,
        (false, VistaMccKind::Mcc) => MCC_MASK,
    };
    Ok(VistaMccSet {
        kind: opts.kind,
        cache_type: opts.cache_type,
        name: opts.name.clone(),
        scenario_path: opts.scenario.path.clone(),
        created: opts.created,
        mask,
        groups,
        strings: opts.strings.clone(),
        slots,
        scenario: ids[&opts.scenario],
        globals,
        raws,
        header: Vec::new(),
    })
}

fn invalid(why: String) -> Error {
    Error::Invalid(why)
}

/// The tag being laid out.
struct One<'t> {
    key: &'t TagKey,
    tree: &'t Tree,
    /// Its slot: salts its blocks' sharing keys.
    no: u64,
}

/// State across a whole set.
struct Ctx<'a, 's> {
    src: &'s mut dyn TagSource,
    /// Every key a reference may name: this map's and the shared map's.
    ids: &'a HashMap<TagKey, TagId>,
    /// Local raw resources, in [`VistaMccSet::raws`] order.
    raws: Vec<Vec<u8>>,
    /// The cache being built, when other maps point into it.
    own: ResourceFile,
    /// Hash → index in `raws`.
    raw_ids: HashMap<[u8; 32], usize>,
    /// The current tag's blocks by node, for a node reached twice.
    memo: HashMap<u32, Block>,
}

impl Ctx<'_, '_> {
    /// Node `n` of `t` and everything below it as a block.
    fn block(&mut self, t: &One<'_>, n: u32, depth: u32) -> Result<Block> {
        if let Some(b) = self.memo.get(&n) {
            return Ok(b.clone());
        }
        if depth > MAX_DEPTH {
            return Err(invalid(format!("{}: blocks nested too deep (a cycle?)", t.key)));
        }
        let node = t
            .tree
            .nodes
            .get(n as usize)
            .ok_or_else(|| invalid(format!("{}: node {n} is not in the tree", t.key)))?;
        let mut b = Block::new(node.bytes.clone()).aligned(node.align.max(1));
        if n != 0 {
            // One key per node of this tag: the builder places it once.
            b = b.shared((t.no << 32) | u64::from(n));
        }
        for (o, v) in &node.fields {
            let o = *o;
            match v {
                Value::Block(c) => {
                    let count = word(t, &node.bytes, o)?;
                    let child = self.block(t, *c, depth + 1)?;
                    b.block(o, count, child);
                }
                Value::Data(c) => {
                    let child = self.block(t, *c, depth + 1)?;
                    b.data(o, child);
                }
                Value::Ref(k) => {
                    let id = *self.ids.get(k).ok_or_else(|| {
                        invalid(format!(
                            "{} names {k}, which is in neither the set nor the shared map",
                            t.key
                        ))
                    })?;
                    b.tag_id(o, id);
                }
                Value::String(s) => {
                    b.string_id(o, s);
                }
                Value::Raw(r) => {
                    let raw = t.tree.raws.get(*r as usize).ok_or_else(|| {
                        invalid(format!("{}: raw {r} is not in the tree", t.key))
                    })?;
                    let raw = self.raw_ref(raw)?;
                    b.raw(o, raw);
                }
                Value::Bsp => {
                    // Vista/MCC scenarios hold no region for a BSP: three zeros.
                    let at = o as usize;
                    let field = b.bytes.get_mut(at..at + 12).ok_or_else(|| {
                        invalid(format!("{}: BSP descriptor at {o:#x} past its node", t.key))
                    })?;
                    field.fill(0);
                }
            }
        }
        self.memo.insert(n, b.clone());
        Ok(b)
    }

    /// The pointer to `r`: a local resource is stored once per hash.
    fn raw_ref(&mut self, r: &RawRes) -> Result<RawRef> {
        match r.origin {
            Origin::External { file, offset } if file != self.own => Ok(RawRef::External { file, offset }),
            // This map's resources, and a shared cache's own: copied in.
            Origin::External { .. } | Origin::Local => {
                if let Some(&i) = self.raw_ids.get(&r.hash) {
                    return Ok(RawRef::Local(RawId(i)));
                }
                let bytes = self.src.raw(r)?;
                let i = self.raws.len();
                self.raws.push(bytes);
                self.raw_ids.insert(r.hash, i);
                Ok(RawRef::Local(RawId(i)))
            }
        }
    }
}

/// The little-endian word at `o` of a node's bytes.
fn word(t: &One<'_>, bytes: &[u8], o: u32) -> Result<u32> {
    let at = o as usize;
    bytes
        .get(at..at + 4)
        .map(|w| u32::from_le_bytes(w.try_into().expect("4 bytes")))
        .ok_or_else(|| invalid(format!("{}: field at {o:#x} past its node", t.key)))
}
