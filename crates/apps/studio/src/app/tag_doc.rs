//! The tag editor's document, with no UI toolkit in sight: the open map's
//! tags, ordinary metadata and BSP regions, the field edits, their undo
//! stack, block element add / remove / duplicate, and what may not be
//! written and why.
//!
//! Edits are an overlay on the source's metadata and BSP region bytes.
//! The [`App`] hands each changed run to the scenario session for the dirty
//! mark and the lossless `MapEditor` save path shared by maps and packages.
//!
//! Layouts come from [`tags::registry`]: every byte of every root and
//! block element as a labelled field.
//!
//! A block in ordinary metadata grows past its source capacity while
//! growth is allowed (the session's switch, [`TagDoc::allow_growth`]):
//! its elements are copied to a new place past the end of the metadata
//! (provisional addresses the document alone uses) and its pair pointed
//! there. On save each such block is appended to the metadata
//! (`MapEditor::append_metadata`) and its pair pointed at the real
//! address ([`TagDoc::grown`], [`scenario_edit::TagGrown`]). Its old
//! elements stay as dead bytes; its elements' own child blocks keep
//! pointing where they did. A list inside a grown list's elements grows
//! too: the outer one is then saved whole with the lists that grew inside
//! it ([`TagDoc::grown_trees`]).
//!
//! A data reference changes length the same way ([`TagDoc::resize_data`]):
//! a shorter payload is written in place with its size patched (the tail
//! stays as dead bytes); a longer one is copied past the end of the
//! metadata, grown like a block of one-byte elements, and saved with
//! `MapEditor::append_metadata`. See docs/apps/studio/rich-editors.md, "Data
//! that changes length".
//!
//! Every write, block change, resize, string add, undo and redo reports a
//! [`Change`] with its class (Field, or Shape where the layout or the
//! strings change), which the fan-out takes each frame
//! ([`TagDoc::take_changes`], docs/apps/studio/live-editors.md, "One write,
//! three deliveries").
//!
//! Every step is numbered as it is made ([`TagDoc::next_step`]), and the
//! editors of a tag whose edits are not writes of its bytes (a sound's
//! mouth curve, a bitmap's pixels, an animation graph's documents) number
//! theirs on the same counter. A tag's tab undoes and redoes all of them in
//! the order they were made, whichever stack holds them
//! (docs/apps/studio/studio-flow.md, "Shared patterns").
//!
//! [`App`]: crate::App
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Seek};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use map::{AddressSpace, FourCC, Map, TagId};
use scenario_edit::{
    BspPatch,
    layout::{BLOCKS, BlockDef},
};
use tags::registry::{Kind, Layout, Registry};
use tags::repo::TagFormat;

use super::live::{Change, Class};

mod brought;
mod copies;
pub mod strings;
pub(crate) use brought::{Brought, BroughtMap};

#[cfg(test)]
thread_local! {
    pub(crate) static TAG_READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Why a tag's bytes can be read but not written.
pub const SCENARIO_OWNED: &str = "A level's own tag is changed in World. This shows it as \
     it is stored";
/// Why a tag has no fields here.
pub const NO_DATA: &str = "no data in this map: the tag lives in a shared map";
/// Why the browser shows no fields of a structure's own tags.
#[cfg(not(feature = "native"))]
pub const BSP_NOT_SENT: &str = "Not in the browser: it lies in a structure's own bytes, which the page is not sent";
pub const NO_LAYOUT: &str = "no layout for this group in the registry";
pub const TOO_SHORT: &str = "shorter than its group's root layout";
/// Why a block may not grow past the elements it had in the source: the
/// owner turned growing off.
pub const GROWTH_REFUSAL: &str = "can't add more on this map: the list already fills the room the map \
     gave it (Edit > Allow growing full blocks lets it grow)";
/// Why a data reference may not grow past the length it had in the source.
pub const DATA_GROWTH_REFUSAL: &str = "can't make this longer on this map: the data already fills the \
     room the map gave it (Edit > Allow growing full blocks lets it grow)";
/// Why a data reference in a BSP region does not change length.
pub const DATA_BSP_REFUSAL: &str =
    "a data reference in a structure BSP region cannot change length";
/// Why a BSP block may not grow past its original allocation.
pub const BSP_GROWTH_REFUSAL: &str =
    "the block is full: blocks in a structure BSP region cannot grow past their source capacity";
/// Why an element with child arrays is not duplicated.
pub const SHARED_CHILDREN: &str = "the element has nonempty child blocks or data: a copy would \
     share those arrays with it";
/// How a refusal of a write into data another tag shares begins: the tab
/// answers **Edit both** once ([`TagDoc::allow_shared`]) and the write goes
/// through, filed under every owner.
pub const SHARED_PREFIX: &str = "shared:";
/// What [`TagDoc::try_out`] set aside, for [`TagDoc::take_back`].
pub struct TryOut {
    mark: usize,
    redo: Vec<Step>,
    shared_ok: std::collections::BTreeSet<TagId>,
}
/// Why a structural field is shown only: a count, address or resource
/// pointer, which by hand would corrupt the map.
pub const STRUCTURAL: &str = "Set by the editor. Add or remove list items to change it.";

/// What may be done with a tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Access {
    /// Fields shown and written.
    Edit,
    /// Fields shown, not written: why.
    Read(&'static str),
    /// Nothing to show: why.
    None(&'static str),
}

/// One tag of the open map.
#[derive(Clone, Debug)]
pub struct TagEntry {
    pub id: TagId,
    pub group: FourCC,
    /// Its path, or `#<index>` when the map has none.
    pub name: String,
    /// Payload virtual address and size (zero without data).
    pub address: u32,
    pub size: u32,
    pub access: Access,
    /// The separate region that owns this BSP or lightmap payload.
    pub bsp: Option<BspTag>,
    /// For a tag with no data here: the shared map that has a tag of the
    /// same group and name with data (`shared`, `single_player_shared`,
    /// `mainmenu`), when one was found ([`TagDoc::set_elsewhere`]).
    pub elsewhere: Option<String>,
    /// Which game's format the tag is in: Halo 2's unless the map came with
    /// a format table ([`TagDoc::set_formats`]). Listings show it after the
    /// group ([`TagEntry::group_label`]); it decides whether a root carries
    /// its engine extension.
    pub format: TagFormat,
}

/// What may be done with a tag of `group` in `format` that holds `size`
/// bytes, going by its root.
fn access_of(registry: &Registry, group: FourCC, format: TagFormat, size: u32) -> Access {
    match registry.root(group, format) {
        None => Access::Read(NO_LAYOUT),
        Some(root) if size < root.size => Access::Read(TOO_SHORT),
        _ => Access::Edit,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BspTag {
    /// Index in the scenario's structure BSP block, when available.
    pub index: Option<usize>,
    pub space: AddressSpace,
}

/// One write of a field's bytes (one undo step, or merged into the last by
/// its key: every frame of one drag).
#[derive(Clone, Debug, PartialEq)]
pub struct TagWrite {
    pub tag: TagId,
    /// Virtual address in the tag's own region.
    pub address: u32,
    pub bytes: Vec<u8>,
    /// For the undo step: the field's name.
    pub label: String,
    pub merge: Option<u64>,
}

/// A change to a block's elements.
#[derive(Clone, Debug, PartialEq)]
pub enum BlockOp {
    /// Append a blank element.
    Add,
    /// Insert a copy of element `i` after it.
    Duplicate(u32),
    /// Remove element `i`; later elements move down one.
    Remove(u32),
    /// Insert a blank element at index `i`; the element there and the
    /// later ones move up one. `i` equal to the count appends.
    Insert(u32),
    /// Remove every element (the form's **Delete all**).
    Clear,
}

/// What changed a list's elements, for a view that holds one by its index.
#[derive(Clone, Debug, PartialEq)]
pub enum ListChange {
    Op(BlockOp),
    /// The old indices in their new order.
    Order(Vec<u32>),
}

/// How many list changes [`TagDoc::block_ops_since`] reaches back.
const BLOCK_OPS_KEPT: usize = 64;

/// Why **Delete all** is off on a list with no elements.
pub const ALREADY_EMPTY: &str = "the list has no elements";

/// Why a field of an element the edits made has no file value.
pub const NEW_ELEMENT: &str = "It is a new element: the loaded file has no value for it.";

/// Where the elements of a block that a block operation changed lay in
/// the loaded file: per element, in order, its address there, `None` for
/// one the edits made ([`TagDoc::element_origin`]).
#[derive(Clone, Debug, PartialEq)]
struct Origins {
    /// Bytes per element.
    size: u32,
    from: Vec<Option<u32>>,
}

/// The draft's state of one tag's own bytes and its lists' origins
/// ([`TagDoc::snapshot`]): what a checkpoint holds.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TagSnapshot {
    pub tag: TagId,
    /// The draft's bytes that differ from Saved, by address.
    pub bytes: BTreeMap<u32, u8>,
    origins: BTreeMap<(TagId, u32), Origins>,
}

impl TagSnapshot {
    /// How many bytes of the tag differ from Saved.
    pub fn changed(&self) -> usize {
        self.bytes.len()
    }

    /// Where the element at `at` of `doc`'s draft lay when this was taken;
    /// none when its list had no such element then.
    pub(crate) fn place(&self, doc: &TagDoc, at: u32) -> Option<u32> {
        let entries = || self.origins.iter().flat_map(|((_, a), o)| (0..).zip(&o.from).map(move |(i, from)| (a + i * o.size, *from)));
        match doc.element_origin(self.tag, at) {
            Ok(from) => match entries().find(|(_, f)| *f == Some(from)) {
                Some((then, _)) => Some(then),
                // Taken out of its list by then, or of a list as the file has it.
                None => (!self.origins.iter().any(|((_, a), o)| (*a..a + o.size * o.from.len() as u32).contains(&from))).then_some(from),
            },
            Err(_) => entries().find(|(then, f)| *then == at && f.is_none()).map(|(then, _)| then),
        }
    }
}

/// A change of one block's [`Origins`] by a step: the tag and the block's
/// elements address, and the origins before and after (`None`: the block
/// has none of its own).
type OriginEdit = ((TagId, u32), Option<Origins>, Option<Origins>);

/// The tag editor's commands (through [`crate::Action::Tag`]).
#[derive(Clone, Debug, PartialEq)]
pub enum TagAction {
    /// Show a tag's fields.
    Select(TagId),
    Write(TagWrite),
    /// Edit a physics primitive or hull as one fixed-size tag edit.
    SetPhysicsShape {
        tag: TagId,
        kind: tags::collision::ShapeType,
        index: usize,
        edit: tags::collision::shape_edit::ShapeEdit,
    },
    /// Change the elements of the block whose `(count, address)` pair is
    /// at `pair`, with `layout` its element.
    Block {
        tag: TagId,
        pair: u32,
        layout: Arc<Layout>,
        op: BlockOp,
    },
    /// Set the string ID field at `address` to `text`, adding the string
    /// to the map when it has none (see [`TagDoc::set_string`]).
    SetString {
        tag: TagId,
        address: u32,
        text: String,
        label: String,
    },
    /// Give the data reference at field `field` of the element at
    /// `element` (laid out as `layout`) the payload `bytes`, which may
    /// have another length (see [`TagDoc::resize_data`]).
    ResizeData {
        tag: TagId,
        element: u32,
        layout: Arc<Layout>,
        field: u32,
        bytes: Vec<u8>,
        label: String,
    },
    /// Write fields of one or of several tags as one undo step (see
    /// [`TagDoc::write_many`]).
    WriteMany(ManyWrites),
    /// End the current merge run.
    Seal,
}

/// Writes that belong together: the ticked colours of one drag.
#[derive(Clone, Debug, PartialEq)]
pub struct ManyWrites {
    /// The undo step's name.
    pub label: String,
    /// One change, over all its frames. Its later writes join its step.
    pub run: u64,
    pub writes: Vec<TagBytes>,
}

/// Bytes at an address in a tag's own region.
pub type TagBytes = (TagId, u32, Vec<u8>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Region {
    Metadata,
    Bsp(AddressSpace),
}

impl TagEntry {
    /// The group as a listing shows it: `bipd`, `bipd·h3`.
    pub fn group_label(&self) -> String {
        self.format.label(self.group)
    }

    fn region(&self) -> Region {
        self.bsp
            .map_or(Region::Metadata, |bsp| Region::Bsp(bsp.space))
    }
}

/// A block a block operation changed, and whether a running game can be
/// given the result by an `edit.batch` move (docs/apps/studio/realtime-edits.md,
/// "The editor"): the tag is a live one, the pair lies in the
/// loaded metadata, and the operation shifts no element another block may
/// index (an append, or the removal or copy of the last element).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockEdit {
    pub tag: TagId,
    /// The `(count, address)` pair's address.
    pub pair: u32,
    /// Bytes per element.
    pub size: u32,
    pub live: bool,
}

#[derive(Clone, Debug, Default)]
struct Step {
    label: String,
    /// `((region, address), before, after)`.
    writes: Vec<((Region, u32), Vec<u8>, Vec<u8>)>,
    merge: Option<u64>,
    reload: Vec<(String, Vec<(u32, u32)>)>,
    /// String IDs this step added (the last of the document's).
    strings: Vec<String>,
    /// The copies this step put in the document ([`TagDoc::copy_tag`]).
    made: Vec<(TagEntry, copies::Copied)>,
    /// The copies this step took out of the document
    /// ([`TagDoc::drop_copies`]), after everything else it did.
    gone: Vec<(TagEntry, copies::Copied)>,
    /// The map before and after a brought vehicle is rebuilt in place.
    brought: Option<(Arc<brought::BroughtMap>, Arc<brought::BroughtMap>)>,
    /// The overlay to resume when an appended model is redone.
    brought_append: Option<Arc<brought::BroughtMap>>,
    /// The step changed a block's count or a data reference's length.
    shape: bool,
    /// The tag the step edits: its document's undo stack
    /// ([`TagDoc::undo_tag`]). `None` for a step over several tags (an
    /// import squashed into one).
    tag: Option<TagId>,
    /// The block a block operation changed ([`TagDoc::live_blocks`]).
    blocks: Vec<BlockEdit>,
    /// The element origins the step changed, in order
    /// ([`TagDoc::element_origin`]): an undo puts each back.
    origins: Vec<OriginEdit>,
    /// When the step was made beside every other step of the open map's
    /// tags ([`TagDoc::next_step`]): a tab's undo takes the newest.
    serial: u64,
    /// The counter's value when it was last undone: a step with a later number
    /// was made since.
    undone_at: u64,
}

impl Step {
    /// The fan-out's class of the step: Shape when it changed a layout or
    /// added strings, else Field.
    fn class(&self) -> Class {
        if self.shape || !self.reload.is_empty() || !self.strings.is_empty() {
            Class::Shape
        } else {
            Class::Field
        }
    }

    fn ranges(&self) -> Vec<(u32, u32)> {
        self.writes
            .iter()
            .map(|((_, a), _, after)| (*a, after.len() as u32))
            .collect()
    }
}

/// Two steps that may not be undone or redone out of order: one writes
/// bytes the other writes, or both add strings (string IDs are numbered
/// in the order they were added).
fn conflicts(a: &Step, b: &Step) -> bool {
    if !a.strings.is_empty() && !b.strings.is_empty() {
        return true;
    }
    if [&a.made, &a.gone].into_iter().any(|list| copies::writes_in(list, b)) || [&b.made, &b.gone].into_iter().any(|list| copies::writes_in(list, a)) {
        return true;
    }
    if (a.brought.is_some() && (!b.made.is_empty() || b.brought.is_some()))
        || (b.brought.is_some() && !a.made.is_empty())
    {
        return true;
    }
    a.writes.iter().any(|((ra, aa), _, wa)| {
        b.writes.iter().any(|((rb, ab), _, wb)| {
            let (a0, a1) = (u64::from(*aa), u64::from(*aa) + wa.len() as u64);
            let (b0, b1) = (u64::from(*ab), u64::from(*ab) + wb.len() as u64);
            ra == rb && a0 < b1 && b0 < a1
        })
    })
}

/// A map's tags as [`TagDoc::load`] reads them, with no edits: made off the
/// UI thread ([`TagDoc::into_read`]) and taken by [`TagDoc::adopt`].
pub(crate) struct TagRead(Loaded);

// A read crosses from the open's worker to the UI thread.
const _: fn() = || {
    fn send<T: Send>() {}
    send::<TagRead>();
};

/// [`TagDoc::draft_space`].
pub(crate) struct DraftSpace {
    pub(crate) bytes: Vec<u8>,
    /// The virtual address of the first byte.
    pub(crate) base: u32,
    /// The map's strings, then those added.
    pub(crate) strings: Vec<Option<String>>,
}

/// The open map's tags and the edits over them.
#[derive(Clone)]
struct Loaded {
    tags: Vec<TagEntry>,
    by_id: HashMap<TagId, usize>,
    /// Group → (parent, grandparent), for reference filters.
    parents: HashMap<FourCC, [Option<FourCC>; 2]>,
    strings: Arc<Vec<Option<String>>>,
    string_ids: Arc<HashMap<String, u32>>,
    /// String IDs added, after the map's own.
    new_strings: Vec<String>,
    /// Virtual address of `meta[0]`.
    base: u32,
    /// The source's ordinary metadata.
    meta: Arc<Vec<u8>>,
    /// Source BSP regions, keyed by file offset. Virtual addresses can
    /// repeat in different regions.
    bsp_regions: Arc<HashMap<u64, Vec<u8>>>,
    /// Changed bytes by region and address: the draft over the Saved
    /// source.
    overlay: BTreeMap<Region, BTreeMap<u32, u8>>,
    /// The disc's byte at each address the Saved layer changed
    /// ([`TagDoc::fold_base`], [`TagDoc::settle`]): the source buffers hold
    /// Saved (disc and enabled packages), and these say the disc.
    disc: BTreeMap<Region, BTreeMap<u32, u8>>,
    /// The scenario payload `[lo, hi)`.
    scenario: Option<(u32, u32)>,
    /// Provisional address of grown elements (past the metadata's end,
    /// aligned); `ext` zero bytes of room there so far.
    ext_base: u32,
    ext: Vec<u8>,
    /// Pairs that were grown at some point, in the source or in `ext`:
    /// pair → element size. Exported while they point into `ext`.
    grown: BTreeMap<u32, u32>,
    /// Grown allocations: provisional address → elements they hold.
    allocs: BTreeMap<u32, u32>,
    /// Where a grown block's elements stood before: provisional address →
    /// the old address and its length. Nothing reaches the old elements
    /// while a pair points at the new ones.
    left: BTreeMap<u32, (u32, u32)>,
    /// The tags a package adds: copies of the map's own ([`copies`]).
    copies: BTreeMap<TagId, copies::Copied>,
    /// The copies a package makes that a step took out, with their names
    /// ([`TagDoc::taken_out`]).
    taken_out: BTreeMap<TagId, (FourCC, String)>,
    /// The models brought in as mesh files, and the map they are drawn from
    /// ([`brought`]).
    brought: Option<Arc<BroughtMap>>,
}

/// The elements of a grown list where they lie in `Loaded::ext`.
#[derive(Clone, Copy, Debug)]
struct Room {
    at: u32,
    count: u32,
    /// Bytes of one element.
    size: u32,
}

impl Room {
    fn len(&self) -> u32 {
        self.count.saturating_mul(self.size)
    }
}

impl Loaded {
    fn src_range(&self, region: Region, address: u32, len: u32) -> Option<&[u8]> {
        if let Region::Bsp(space) = region {
            let offset = space.translate(address, len).ok()? - space.file_offset;
            let start = offset as usize;
            return self
                .bsp_regions
                .get(&space.file_offset)?
                .get(start..start + len as usize);
        }
        let (buf, start) = if address >= self.ext_base {
            (&self.ext, self.ext_base)
        } else {
            (self.meta.as_ref(), self.base)
        };
        let at = address.checked_sub(start)? as usize;
        buf.get(at..at.checked_add(len as usize)?)
    }

    /// The source buffer's byte at `address`, to write: what a fold of the
    /// draft into Saved changes ([`TagDoc::fold_base`]).
    fn src_byte_mut(&mut self, region: Region, address: u32) -> Option<&mut u8> {
        if let Region::Bsp(space) = region {
            let offset = (space.translate(address, 1).ok()? - space.file_offset) as usize;
            return Arc::make_mut(&mut self.bsp_regions)
                .get_mut(&space.file_offset)?
                .get_mut(offset);
        }
        if address >= self.ext_base {
            return self.ext.get_mut((address - self.ext_base) as usize);
        }
        let at = address.checked_sub(self.base)? as usize;
        Arc::make_mut(&mut self.meta).get_mut(at)
    }

    /// Make the draft's bytes at `addresses` of `region` the source's
    /// (Saved), keeping each one's disc byte the first time it changes.
    fn fold(&mut self, region: Region, addresses: &[u32]) {
        let Some(mut over) = self.overlay.remove(&region) else {
            return;
        };
        let mut disc = self.disc.remove(&region).unwrap_or_default();
        for &a in addresses {
            let Some(b) = over.remove(&a) else { continue };
            let Some(src) = self.src_byte_mut(region, a) else {
                // Not a source byte: it stays in the draft.
                over.insert(a, b);
                continue;
            };
            let was = std::mem::replace(src, b);
            match disc.get(&a) {
                Some(&d) if d == b => {
                    disc.remove(&a);
                }
                Some(_) => {}
                None => {
                    disc.insert(a, was);
                }
            }
        }
        if !over.is_empty() {
            self.overlay.insert(region, over);
        }
        if !disc.is_empty() {
            self.disc.insert(region, disc);
        }
    }

    /// The disc's byte at `address` (the source's where Saved left it).
    fn disc_byte(&self, region: Region, address: u32) -> Option<u8> {
        if let Some(&d) = self.disc.get(&region).and_then(|m| m.get(&address)) {
            return Some(d);
        }
        self.src_range(region, address, 1).map(|b| b[0])
    }

    /// The bytes of `region` that differ from the disc, Saved and draft
    /// together: what the map's file save writes.
    fn disc_diff(&self, region: Region) -> BTreeMap<u32, u8> {
        let mut out = BTreeMap::new();
        if let Some(disc) = self.disc.get(&region) {
            for (&a, &d) in disc {
                let now = self
                    .overlay
                    .get(&region)
                    .and_then(|o| o.get(&a).copied())
                    .or_else(|| self.src_range(region, a, 1).map(|b| b[0]));
                if let Some(now) = now
                    && now != d
                {
                    out.insert(a, now);
                }
            }
        }
        if let Some(over) = self.overlay.get(&region) {
            for (&a, &b) in over {
                if self.disc_byte(region, a) != Some(b) {
                    out.insert(a, b);
                }
            }
        }
        out
    }
}

/// The tag editor's document.
pub struct TagDoc {
    registry: &'static Registry,
    /// Datums resident in the checksum-matched game (including shared tags).
    pub(crate) live_datums: Option<Arc<std::collections::HashSet<TagId>>>,
    loaded: Option<Loaded>,
    /// The tag shown.
    pub selected: Option<TagId>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    sealed: bool,
    /// Bumped on every change of the bytes.
    rev: u64,
    /// The session's map revision this was loaded for.
    pub(crate) for_rev: Option<u64>,
    /// Why the last load failed.
    pub error: Option<String>,
    /// Whether a full block may grow (the session's switch).
    pub allow_growth: bool,
    /// Bumped whenever block counts or addresses may have changed (load,
    /// block changes, undo, redo): what [`Self::homes_cache`] is keyed by.
    shape_rev: u64,
    /// Numbers every step of the open map's tags as it is made
    /// ([`Self::next_step`]).
    steps: Arc<AtomicU64>,
    /// Each tag's raw pointers by map, as counted for `shape_rev`
    /// (`shared_refs::TagDoc::homes`).
    pub(super) homes_cache:
        std::cell::RefCell<(u64, HashMap<TagId, Option<super::shared_refs::Homes>>)>,
    /// The reverse reference index over the map's tags, as built for
    /// `rev` ([`Self::reverse_index`], read by `tag_api::uses`).
    pub(super) uses_cache: std::cell::RefCell<(u64, std::sync::Arc<super::tag_api::UsesIndex>)>,
    /// Every use of every name (`app::string_ids`).
    pub(super) string_uses_cache: std::cell::RefCell<super::string_ids::Counting>,
    /// The lists the game finds entries of by name
    /// ([`super::string_ids::SORTED`]), which every edit leaves in order.
    pub(crate) searched: &'static [([u8; 4], &'static str)],
    /// Those the last edit put back in order: the list, and its entries' old
    /// numbers in their new order ([`Self::sorted_path`]).
    pub(crate) sorted: Vec<(TagId, String, Vec<u32>)>,
    /// Writes not yet taken by the fan-out ([`Self::take_changes`]).
    changes: Vec<Change>,
    /// The latest block operations, oldest first, each with the shape
    /// revision it made ([`Self::block_ops_since`]).
    block_ops: std::collections::VecDeque<(u64, TagId, u32, ListChange)>,
    /// Where the elements of each block a block operation changed lay in
    /// the loaded file, by tag and the block's elements address now
    /// ([`Self::element_origin`]). A block with no entry has its file's
    /// elements where they were.
    origins: BTreeMap<(TagId, u32), Origins>,
    /// The tabs that answered **Edit both** for shared data
    /// ([`Self::allow_shared`]), asked once per tab.
    shared_ok: std::collections::BTreeSet<TagId>,
    /// The `(address, length)` of every metadata write a tab made past its
    /// own payload, by the writing tag: into data another tag holds, or into
    /// a list its fields reach that no tag's payload holds. A changed byte
    /// there is the writer's change, and the holder's too
    /// ([`Self::is_changed`]).
    shared_writes: BTreeMap<TagId, std::collections::BTreeSet<(u32, u32)>>,
}

impl Default for TagDoc {
    fn default() -> Self {
        Self::new(Registry::builtin())
    }
}

fn u32_at(b: &[u8]) -> u32 {
    u32::from_le_bytes(b[..4].try_into().unwrap())
}

fn changed_runs<'a>(bytes: impl IntoIterator<Item = (&'a u32, &'a u8)>) -> Vec<(u32, Vec<u8>)> {
    let mut out: Vec<(u32, Vec<u8>)> = Vec::new();
    for (&address, &byte) in bytes {
        match out.last_mut() {
            Some((start, run)) if address - *start == run.len() as u32 => run.push(byte),
            _ => out.push((address, vec![byte])),
        }
    }
    out
}

impl TagDoc {
    pub fn new(registry: &'static Registry) -> Self {
        Self {
            registry,
            live_datums: None,
            loaded: None,
            selected: None,
            undo: Vec::new(),
            redo: Vec::new(),
            sealed: true,
            rev: 0,
            for_rev: None,
            error: None,
            allow_growth: false,
            shape_rev: 0,
            steps: Arc::new(AtomicU64::new(0)),
            homes_cache: Default::default(),
            uses_cache: Default::default(),
            string_uses_cache: Default::default(),
            searched: super::string_ids::SORTED,
            sorted: Vec::new(),
            changes: Vec::new(),
            block_ops: std::collections::VecDeque::new(),
            origins: BTreeMap::new(),
            shared_ok: Default::default(),
            shared_writes: BTreeMap::new(),
        }
    }

    /// The writes since the last call, oldest first, each with its class.
    pub fn take_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.changes)
    }

    /// The number of the next step of the open map's tags, whoever makes
    /// it: a write of this document, or the edit of a tag's editor that is
    /// not a write of its bytes. A tag's tab undoes the steps of its
    /// document in the order of these numbers, whichever stack they are in
    /// (`App::undo_redo_doc`).
    pub fn next_step(&self) -> u64 {
        self.steps.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// The counter [`Self::next_step`] numbers steps on, for a tool's own
    /// documents to share (`AnimDoc::share_steps`).
    pub fn step_clock(&self) -> Arc<AtomicU64> {
        self.steps.clone()
    }

    /// The number of `tag`'s newest step not undone.
    pub fn step_serial(&self, tag: TagId) -> Option<u64> {
        self.undo
            .iter()
            .rev()
            .find(|s| s.tag == Some(tag))
            .map(|s| s.serial)
    }

    /// The number of `tag`'s oldest undone step, the next a redo of the
    /// tag takes ([`Self::redo_tag`]).
    pub fn redo_serial(&self, tag: TagId) -> Option<u64> {
        self.redo
            .iter()
            .rev()
            .find(|s| s.tag == Some(tag))
            .map(|s| s.serial)
    }

    /// Reports a write of `ranges` to `tag`. Consecutive writes of one
    /// tag, class and label (every frame of a drag) are one change, and
    /// a document nobody drains keeps the last [`super::live::KEEP`].
    fn changed(
        &mut self,
        class: Class,
        tag: Option<TagId>,
        ranges: Vec<(u32, u32)>,
        label: &str,
    ) {
        if let Some(last) = self.changes.last_mut()
            && last.class == class
            && last.tag == tag
            && last.label == label
        {
            for r in ranges {
                if !last.ranges.contains(&r) {
                    last.ranges.push(r);
                }
            }
            return;
        }
        if self.changes.len() >= super::live::KEEP {
            self.changes.remove(0);
        }
        self.changes.push(Change::new(class, tag, ranges, label));
    }

    /// Reports an undone or redone step's writes, in its class. The tag is
    /// the one owning its last write (a block's pair, in its tag's root
    /// or elements; a grown block's copy lies past the metadata).
    fn changed_step(&mut self, step: &Step) {
        let tag = step.writes.iter().rev().find_map(|(at, _, _)| self.owner(*at));
        self.changed(step.class(), tag, step.ranges(), &step.label);
    }

    /// Reports a new step of `tag`'s, in its class.
    fn changed_tag_step(&mut self, tag: TagId, step: &Step) {
        self.changed(step.class(), Some(tag), step.ranges(), &step.label);
    }

    /// The loaded tag whose payload holds `address` in `region`.
    fn owner(&self, (region, address): (Region, u32)) -> Option<TagId> {
        self.tags()
            .iter()
            .find(|t| {
                t.region() == region && address.checked_sub(t.address).is_some_and(|o| o < t.size)
            })
            .map(|t| t.id)
    }

    pub fn registry(&self) -> &'static Registry {
        self.registry
    }

    /// A worker's read view of the current tag values, including unsaved
    /// edits and grown blocks. The file's immutable metadata, BSP bytes and
    /// strings are shared; a later write changes only the editor's overlay.
    pub(super) fn search_snapshot(&self) -> Self {
        let mut snapshot = Self::new(self.registry);
        snapshot.loaded = self.loaded.clone();
        snapshot.shared_writes.clone_from(&self.shared_writes);
        snapshot.rev = self.rev;
        snapshot
    }

    /// What [`Self::load`] read, taken out to cross threads: a level's
    /// open reads the tags on its worker and the landing makes them the
    /// document ([`Self::adopt`], docs/apps/studio/loading.md, "The tag
    /// document"). `None` when nothing is loaded.
    pub(crate) fn into_read(mut self) -> Option<TagRead> {
        self.loaded.take().map(TagRead)
    }

    /// Make `read` the document, as [`Self::load`] of the same map leaves
    /// it: every edit of the old one dropped.
    pub(crate) fn adopt(&mut self, read: TagRead) {
        self.close();
        self.loaded = Some(read.0);
        self.rev += 1;
        self.shape_rev += 1;
    }

    /// Read `map`'s tags, ordinary metadata and BSP regions. Drops every edit.
    pub fn load<R: Read + Seek>(&mut self, map: &mut Map<R>) -> map::Result<()> {
        self.close();
        let space = map.metadata_space();
        let meta = match space {
            Some(s) => map.read_file_range(s.file_offset, u64::from(s.size))?,
            None => Vec::new(),
        };
        let scenario = map
            .scenario()
            .and_then(|t| t.location)
            .map(|l| (l.address, l.address.saturating_add(l.size)));
        let bsp_indices: HashMap<TagId, usize> =
            scenario_edit::geometry::scenario_bsp_lightmaps(map)
                .unwrap_or_default()
                .into_iter()
                .enumerate()
                .flat_map(|(i, (bsp, lightmap))| {
                    std::iter::once((bsp, i)).chain(lightmap.map(|id| (id, i)))
                })
                .collect();
        let mut bsp_sizes = HashMap::<u64, u32>::new();
        let mut tags = Vec::new();
        for t in map.tags() {
            let bsp = t.location.filter(|l| Some(l.space) != space).map(|l| {
                bsp_sizes
                    .entry(l.space.file_offset)
                    .and_modify(|size| *size = (*size).max(l.space.size))
                    .or_insert(l.space.size);
                BspTag {
                    index: bsp_indices.get(&t.id).copied(),
                    space: l.space,
                }
            });
            let (address, size, access) = match t.location {
                None => (0, 0, Access::None(NO_DATA)),
                Some(l) if l.size == 0 => (l.address, 0, Access::None(NO_DATA)),
                Some(l) if t.group.0 == *b"scnr" => {
                    (l.address, l.size, Access::Read(SCENARIO_OWNED))
                }
                Some(l) => {
                    (l.address, l.size, access_of(self.registry, t.group, TagFormat::Halo2, l.size))
                }
            };
            tags.push(TagEntry {
                id: t.id,
                group: t.group,
                name: t
                    .name
                    .clone()
                    .unwrap_or_else(|| format!("#{}", t.id.index())),
                address,
                size,
                access,
                bsp,
                elsewhere: None,
                format: TagFormat::Halo2,
            });
        }
        let mut bsp_regions = HashMap::new();
        for (offset, size) in bsp_sizes {
            let region = map.read_file_range(offset, u64::from(size));
            // The page is sent the metadata and not each structure's bytes
            // (docs/apps/studio-web/viewport-desk.md, "What the page is sent").
            #[cfg(not(feature = "native"))]
            if region.is_err() {
                let of = |t: &&mut TagEntry| t.bsp.as_ref().is_some_and(|b| b.space.file_offset == offset);
                tags.iter_mut().filter(of).for_each(|t| t.access = Access::None(BSP_NOT_SENT));
                continue;
            }
            bsp_regions.insert(offset, region?);
        }
        let by_id = tags.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
        let parents = map
            .groups()
            .iter()
            .map(|g| (g.class, [g.parent, g.grandparent]))
            .collect();
        let strings = map.strings().to_vec();
        let string_ids = strings
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let s = s.as_ref()?;
                let len = u32::try_from(s.len()).ok().filter(|l| *l < 256)?;
                Some((s.clone(), i as u32 | len << 24))
            })
            .collect();
        let base = space.map_or(0, |s| s.virtual_base);
        let ext_base = (base as u64 + meta.len() as u64).next_multiple_of(0x1000);
        let ext_base = u32::try_from(ext_base).unwrap_or(u32::MAX);
        self.loaded = Some(Loaded {
            tags,
            by_id,
            parents,
            strings: Arc::new(strings),
            string_ids: Arc::new(string_ids),
            new_strings: Vec::new(),
            base,
            meta: Arc::new(meta),
            bsp_regions: Arc::new(bsp_regions),
            overlay: BTreeMap::new(),
            disc: BTreeMap::new(),
            scenario,
            ext_base,
            ext: Vec::new(),
            grown: BTreeMap::new(),
            allocs: BTreeMap::new(),
            left: BTreeMap::new(),
            copies: BTreeMap::new(),
            taken_out: BTreeMap::new(),
            brought: None,
        });
        self.rev += 1;
        self.shape_rev += 1;
        Ok(())
    }

    /// Forget the map and every edit.
    pub fn close(&mut self) {
        self.live_datums = None;
        self.loaded = None;
        self.selected = None;
        self.undo.clear();
        self.redo.clear();
        self.origins.clear();
        self.sealed = true;
        self.error = None;
        self.shared_ok.clear();
        self.shared_writes.clear();
        self.string_uses_cache = Default::default();
        self.rev += 1;
        self.shape_rev += 1;
    }

    pub fn is_open(&self) -> bool {
        self.loaded.is_some()
    }
    pub fn rev(&self) -> u64 {
        self.rev
    }
    /// Changes when block counts or addresses may have (not on field
    /// writes).
    pub fn shape_rev(&self) -> u64 {
        self.shape_rev
    }
    /// The reverse reference index over the map's tags, cached by the
    /// document's revision: what `tag_api::uses` walks up from a tag.
    /// `skip` leaves a tag out of it (the scenario's, whose references
    /// are the placements').
    pub(crate) fn reverse_index(
        &self,
        skip: Option<TagId>,
    ) -> std::sync::Arc<super::tag_api::UsesIndex> {
        let rev = self.rev();
        {
            let cache = self.uses_cache.borrow();
            if cache.0 == rev {
                return cache.1.clone();
            }
        }
        let index = std::sync::Arc::new(super::tag_api::build_uses_index(self, skip));
        *self.uses_cache.borrow_mut() = (rev, index.clone());
        index
    }
    pub fn tags(&self) -> &[TagEntry] {
        self.loaded.as_ref().map_or(&[], |l| &l.tags)
    }
    pub fn tag(&self, id: TagId) -> Option<&TagEntry> {
        let l = self.loaded.as_ref()?;
        l.tags.get(*l.by_id.get(&id)?)
    }
    /// Marks each tag with its format from the map's format table (a store
    /// level's image entry, `tags::repo::FormatTable`); a tag the table
    /// does not hold is Halo 2's. A root is as long as its format's.
    pub fn set_formats(&mut self, table: &tags::repo::FormatTable) {
        let registry = self.registry;
        if let Some(l) = self.loaded.as_mut() {
            for t in &mut l.tags {
                t.format = table.of(t.id.0);
                if matches!(t.access, Access::Edit | Access::Read(TOO_SHORT)) {
                    t.access = access_of(registry, t.group, t.format, t.size);
                }
            }
        }
    }
    pub(crate) fn resident(&self, id: TagId) -> bool {
        if self.copied(id).is_some() {
            return false;
        }
        self.live_datums.as_ref().map_or_else(
            || self.tag(id).is_some_and(|t| t.size != 0),
            |loaded| loaded.contains(&id),
        )
    }

    /// The root layout of a tag: its group's, as far as the tag's format has
    /// it ([`Registry::root`]).
    pub fn layout(&self, id: TagId) -> Option<&Arc<Layout>> {
        let tag = self.tag(id)?;
        let layout = self.registry.root(tag.group, tag.format)?;
        if (tag.bsp.is_some() || tag.group.0 == *b"scnr") && tag.size < layout.size {
            return None;
        }
        Some(layout)
    }

    /// The Scene block that owns this scenario root pair. A palette jumps
    /// to the block whose placements use it.
    pub(crate) fn scene_block(&self, tag: TagId, pair: u32) -> Option<&'static BlockDef> {
        let entry = self.tag(tag)?;
        if entry.access != Access::Read(SCENARIO_OWNED) {
            return None;
        }
        let offset = pair.checked_sub(entry.address)?;
        BLOCKS.iter().find(|def| {
            def.offset == offset || def.palette.as_ref().is_some_and(|p| p.offset == offset)
        })
    }

    /// Read bytes in a tag's region, with edits applied.
    pub fn read(&self, tag: TagId, address: u32, len: u32) -> Option<Vec<u8>> {
        self.read_in(self.tag(tag)?.region(), address, len)
    }

    /// Borrow an unedited payload, applying the overlay only if it touches the span.
    pub(crate) fn read_view(&self, tag: TagId, address: u32, len: u32) -> Option<Cow<'_, [u8]>> {
        self.read_view_in(self.tag(tag)?.region(), address, len)
    }

    pub(crate) fn read_metadata(&self, address: u32, len: u32) -> Option<Vec<u8>> {
        self.read_in(Region::Metadata, address, len)
    }

    fn read_in(&self, region: Region, address: u32, len: u32) -> Option<Vec<u8>> {
        self.read_view_in(region, address, len).map(Cow::into_owned)
    }

    fn read_view_in(&self, region: Region, address: u32, len: u32) -> Option<Cow<'_, [u8]>> {
        #[cfg(test)]
        TAG_READS.with(|n| n.set(n.get() + 1));
        let l = self.loaded.as_ref()?;
        let mut out = Cow::Borrowed(l.src_range(region, address, len)?);
        if let Some(bytes) = l.overlay.get(&region) {
            for (&a, &b) in bytes
                .range(address..)
                .take_while(|&(&a, _)| a - address < len)
            {
                out.to_mut()[(a - address) as usize] = b;
            }
        }
        Some(out)
    }

    /// Read source bytes in a tag's region (zeros in grown room).
    pub fn read_source(&self, tag: TagId, address: u32, len: u32) -> Option<&[u8]> {
        self.loaded
            .as_ref()?
            .src_range(self.tag(tag)?.region(), address, len)
    }

    /// The loaded file's bytes of a structure BSP region (`space`) at a
    /// virtual address in it.
    pub(crate) fn read_bsp_source(&self, space: AddressSpace, address: u32, len: u32) -> Option<&[u8]> {
        self.loaded.as_ref()?.src_range(Region::Bsp(space), address, len)
    }

    /// The scenario's structure BSP index of the region `space`.
    pub(crate) fn bsp_index(&self, space: AddressSpace) -> Option<usize> {
        self.tags()
            .iter()
            .filter_map(|t| t.bsp)
            .find(|b| b.space == space)
            .and_then(|b| b.index)
    }

    pub(crate) fn read_metadata_source(&self, address: u32, len: u32) -> Option<&[u8]> {
        self.loaded
            .as_ref()?
            .src_range(Region::Metadata, address, len)
    }

    /// Whether `address` is a grown block's provisional place in metadata.
    pub fn is_grown_room(&self, address: u32) -> bool {
        self.loaded.as_ref().is_some_and(|l| address >= l.ext_base && !l.in_copy(address))
    }

    fn pair_in(&self, region: Region, pair: u32) -> Option<(u32, u32)> {
        let bytes = self.read_in(region, pair, 8)?;
        Some((u32_at(&bytes), u32_at(&bytes[4..])))
    }

    /// A block or data reference's `(count, address)` at `pair`.
    pub fn pair(&self, tag: TagId, pair: u32) -> Option<(u32, u32)> {
        self.pair_in(self.tag(tag)?.region(), pair)
    }

    /// The elements of the block at `pair` if they lie in the tag's region.
    pub fn block(&self, tag: TagId, pair: u32, layout: &Layout) -> Option<(u32, u32)> {
        let (n, a) = self.pair(tag, pair)?;
        if n == 0 {
            return Some((0, a));
        }
        let len = n.checked_mul(layout.size)?;
        self.read_source(tag, a, len).map(|_| (n, a))
    }

    /// Elements the block at `pair` may hold without growing: as many as
    /// it had in the source, when it still points where it did.
    pub fn capacity(&self, tag: TagId, pair: u32) -> u32 {
        let (Some((n, a)), Some(src)) = (self.pair(tag, pair), self.read_source(tag, pair, 8))
        else {
            return 0;
        };
        if self.tag(tag).is_some_and(|t| t.bsp.is_none())
            && let Some(cap) = self.loaded.as_ref().and_then(|l| l.allocs.get(&a))
        {
            return (*cap).max(n);
        }
        let (sn, sa) = (u32_at(src), u32_at(&src[4..]));
        if sa == a { sn.max(n) } else { n }
    }

    /// The element at `path` from the tag's root: per step, the block
    /// field's offset and the element index. Returns its address and
    /// layout.
    pub fn resolve(&self, tag: TagId, path: &[(u32, u32)]) -> Option<(u32, Arc<Layout>)> {
        let mut at = self.tag(tag)?.address;
        let mut layout = self.layout(tag)?.clone();
        for &(field, index) in path {
            let Kind::Block(child) = &layout.field_at(field)?.kind else {
                return None;
            };
            let child = child.clone();
            let (n, a) = self.block(tag, at.checked_add(field)?, &child)?;
            if index >= n {
                return None;
            }
            at = a + index * child.size;
            layout = child;
        }
        Some((at, layout))
    }

    /// Why `tag` may not be written, if it may not.
    pub fn refusal(&self, tag: TagId) -> Option<&'static str> {
        match &self.tag(tag)?.access {
            Access::Edit => None,
            Access::Read(why) | Access::None(why) => Some(why),
        }
    }

    /// Whether `tag` may write `len` bytes at `address`, and the region they
    /// are in. A write it allows into data another tag holds (the tab
    /// answered **Edit both**) is noted as `tag`'s too.
    fn check(&mut self, tag: TagId, address: u32, len: u32) -> Result<Region, String> {
        let (region, noted) = self.writable(tag, address, len, self.shared_ok.contains(&tag))?;
        if noted {
            self.shared_writes.entry(tag).or_default().insert((address, len));
        }
        Ok(region)
    }

    /// [`Self::check`] with nothing noted: the region of a write `tag` may
    /// make, and whether it lands past the tag's own payload. `both`
    /// allows data another tag holds as well.
    fn writable(&self, tag: TagId, address: u32, len: u32, both: bool) -> Result<(Region, bool), String> {
        if let Some(why) = self.refusal(tag) {
            return Err(why.into());
        }
        let entry = self.tag(tag).ok_or("no such tag")?;
        let region = entry.region();
        let own = address
            .checked_sub(entry.address)
            .is_some_and(|offset| u64::from(offset) + u64::from(len) <= u64::from(entry.size));
        let l = self.loaded.as_ref().ok_or("no scenario is open")?;
        if l.src_range(region, address, len).is_none() {
            return Err(format!("{address:#x} is outside the tag's address space"));
        }
        if entry.group.0 == *b"shad" && !self.is_grown_room(address) && !own {
            return Err(
                "shader field is stored outside this tag's payload; use asset.fork with the field path"
                    .into(),
            );
        }
        match region {
            Region::Metadata => {
                if let Some((lo, hi)) = l.scenario
                    && address < hi
                    && u64::from(lo) < u64::from(address) + u64::from(len)
                {
                    return Err(SCENARIO_OWNED.into());
                }
                let others: Vec<&TagEntry> = self.sharers(tag, address, len);
                if !others.is_empty() && !both {
                    let names: Vec<&str> = others.iter().map(|t| t.name.as_str()).collect();
                    return Err(format!(
                        "{SHARED_PREFIX} {address:#x} is in data this tag shares with {}: an edit here changes {} too. Answer Edit both for this tab (tag.set shared: \"both\") to edit them together",
                        names.join(", "),
                        if names.len() == 1 { "it" } else { "them" }
                    ));
                }
                // Past its own payload: data another tag holds, or a list
                // its fields reach that no tag's payload holds (a grown
                // list is the tag's through its pair, `grown`).
                let noted = !others.is_empty() || (!own && !self.is_grown_room(address));
                Ok((region, noted))
            }
            Region::Bsp(space) if address - space.virtual_base < 16 => {
                Err("the BSP region header is read-only".into())
            }
            Region::Bsp(_) => Ok((region, false)),
        }
    }

    /// Why `tag` may not write `len` bytes at `address`, with nothing
    /// changed; `both` allows data another tag holds as well.
    pub(crate) fn write_refusal(&self, tag: TagId, address: u32, len: u32, both: bool) -> Option<String> {
        self.writable(tag, address, len, both || self.shared_ok.contains(&tag)).err()
    }

    /// Whether two tags' fields are the same bytes of the map.
    pub(crate) fn same_place(&self, a: (TagId, u32), b: (TagId, u32)) -> bool {
        a.1 == b.1 && self.tag(a.0).map(TagEntry::region) == self.tag(b.0).map(TagEntry::region)
    }

    /// The other tags whose own payload holds bytes of
    /// `address..address+len` when they lie outside `tag`'s: a block or data
    /// the map stores once and points two tags at (two shaders'
    /// parameters). A write there lands in their bytes, is their change in
    /// the dirty marks, the diff and the package too, and reaches all of
    /// them in the game.
    fn sharers(&self, tag: TagId, address: u32, len: u32) -> Vec<&TagEntry> {
        let end = u64::from(address) + u64::from(len);
        let within = |t: &TagEntry| {
            u64::from(t.address) <= u64::from(address) && end <= u64::from(t.address) + u64::from(t.size)
        };
        if self.tag(tag).is_some_and(within) {
            return Vec::new();
        }
        self.tags()
            .iter()
            .filter(|t| {
                t.id != tag
                    && t.bsp.is_none()
                    && t.size > 0
                    && u64::from(t.address) < end
                    && u64::from(address) < u64::from(t.address) + u64::from(t.size)
            })
            .collect()
    }

    fn put(&mut self, (region, address): (Region, u32), bytes: &[u8]) {
        let l = self.loaded.as_mut().expect("map open");
        let mut overlay = l.overlay.remove(&region).unwrap_or_default();
        let source = l
            .src_range(region, address, bytes.len() as u32)
            .expect("checked");
        for (k, (&byte, &original)) in bytes.iter().zip(source).enumerate() {
            let a = address + k as u32;
            if byte == original {
                overlay.remove(&a);
            } else {
                overlay.insert(a, byte);
            }
        }
        if !overlay.is_empty() {
            l.overlay.insert(region, overlay);
        }
        self.string_uses_cache.get_mut().wrote(address, bytes.len() as u32);
        self.rev += 1;
    }

    /// Show `bytes` at `address` without an undo step: for a tool that
    /// keeps its own edits and history (the HUD tool) and draws them with
    /// `crate::fields::panel_with_marks`. Outside the metadata, nothing.
    pub fn mirror(&mut self, address: u32, bytes: &[u8]) {
        let len = bytes.len() as u32;
        if self
            .read_metadata(address, len)
            .is_some_and(|now| now != bytes)
        {
            self.put((Region::Metadata, address), bytes);
        }
    }

    /// Write a field, as one undo step (or merged into the last by key).
    pub fn write(&mut self, w: TagWrite) -> Result<(), String> {
        let len = u32::try_from(w.bytes.len()).map_err(|_| "too long")?;
        let region = self.check(w.tag, w.address, len)?;
        let at = (region, w.address);
        let before = self.read_in(region, w.address, len).expect("checked");
        if before == w.bytes {
            return Ok(());
        }
        self.put(at, &w.bytes);
        let label = format!("set {}", w.label);
        self.changed(Class::Field, Some(w.tag), vec![(w.address, len)], &label);
        if let Some(last) = self.undo.last_mut()
            && !self.sealed
            && w.merge.is_some()
            && last.merge == w.merge
            // A step another of the map's stacks took since ends the run.
            && last.serial == self.steps.load(Ordering::Relaxed)
            && last.tag == Some(w.tag)
            && last
                .writes
                .first()
                .is_some_and(|(dest, _, _)| dest.0 == region)
        {
            match last
                .writes
                .iter_mut()
                .find(|(a, b, _)| *a == at && b.len() == w.bytes.len())
            {
                Some((_, _, after)) => *after = w.bytes,
                None => last.writes.push((at, before, w.bytes)),
            }
        } else {
            let serial = self.next_step();
            self.undo.push(Step {
                label: format!("set {}", w.label),
                writes: vec![(at, before, w.bytes)],
                merge: w.merge,
                tag: Some(w.tag),
                serial,
                ..Step::default()
            });
        }
        self.forget_redo_against_last();
        self.sealed = w.merge.is_none();
        Ok(())
    }

    /// [`Self::write`] into data another tag holds too, for an edit that
    /// means every tag it is in; the tab's own answer stays as it was.
    pub(crate) fn write_all(&mut self, w: TagWrite) -> Result<(), String> {
        let tag = w.tag;
        let asked = self.shared_ok.insert(tag);
        let done = self.write(w);
        if asked {
            self.shared_ok.remove(&tag);
        }
        done
    }

    /// The writes that change something, checked before any is made, with
    /// where each goes and what is there now.
    fn checked(&mut self, writes: Vec<TagBytes>) -> Result<Vec<(TagId, (Region, u32), Vec<u8>, Vec<u8>)>, String> {
        let mut out = Vec::new();
        for (tag, address, bytes) in writes {
            let len = u32::try_from(bytes.len()).map_err(|_| "too long")?;
            let region = self.check(tag, address, len)?;
            let before = self.read_in(region, address, len).expect("checked");
            if before != bytes {
                out.push((tag, (region, address), before, bytes));
            }
        }
        Ok(out)
    }

    /// Writes fields of one or of several tags, all or none, as one undo
    /// step. More of the same run joins that step while it is the newest.
    pub fn write_many(&mut self, many: ManyWrites) -> Result<(), String> {
        let ManyWrites { label, run, writes } = many;
        let writes = self.checked(writes)?;
        if writes.is_empty() {
            return Ok(());
        }
        if !self.is_newest_run(run) {
            let serial = self.next_step();
            self.undo.push(Step { label: label.clone(), merge: Some(run), tag: Some(writes[0].0), serial, ..Step::default() });
        }
        for (tag, at, before, after) in writes {
            self.put(at, &after);
            self.changed(Class::Field, Some(tag), vec![(at.1, after.len() as u32)], &label);
            let step = self.undo.last_mut().expect("pushed");
            if step.tag != Some(tag) {
                step.tag = None;
            }
            match step.writes.iter_mut().find(|(a, b, _)| *a == at && b.len() == after.len()) {
                Some((_, _, last)) => *last = after,
                None => step.writes.push((at, before, after)),
            }
        }
        self.forget_redo_against_last();
        self.sealed = true;
        Ok(())
    }

    /// Whether `run` made the newest step of the map. A field let go of
    /// elsewhere does not end it.
    fn is_newest_run(&self, run: u64) -> bool {
        self.undo.last().is_some_and(|last| last.merge == Some(run) && last.serial == self.steps.load(Ordering::Relaxed))
    }

    /// Undoes the step of `run` and forgets it. Whether it was the newest:
    /// one that is not is left.
    pub fn take_back(&mut self, run: u64) -> bool {
        let newest = self.is_newest_run(run);
        if newest {
            self.undo();
            self.redo.pop();
        }
        newest
    }

    /// Writes with no undo step here: another history has them in a step of
    /// its own (`app::environment_undo`). Answers what was there.
    pub(crate) fn write_unlisted(&mut self, label: &str, writes: Vec<TagBytes>) -> Result<Vec<TagBytes>, String> {
        let writes = self.checked(writes)?;
        self.sealed = true;
        Ok(writes
            .into_iter()
            .map(|(tag, at, before, after)| {
                self.put(at, &after);
                self.changed(Class::Field, Some(tag), vec![(at.1, after.len() as u32)], label);
                (tag, at.1, before)
            })
            .collect())
    }

    /// Apply disjoint, fixed-size words as a single tag edit.
    pub(crate) fn write_words(
        &mut self,
        tag: TagId,
        label: String,
        words: Vec<(u32, [u8; 4])>,
    ) -> Result<(), String> {
        if words.is_empty() {
            return Ok(());
        }
        let mut step = Step { label, ..Step::default() };
        for (address, word) in words {
            let region = self.check(tag, address, 4)?;
            let before = self.read_in(region, address, 4).expect("checked");
            step.writes.push(((region, address), before, word.to_vec()));
        }
        for (at, _, after) in &step.writes {
            self.put(*at, after);
        }
        self.changed_tag_step(tag, &step);
        self.push_step(tag, step);
        self.seal();
        Ok(())
    }

    /// Change a block's elements, as one undo step.
    pub fn block_op(
        &mut self,
        tag: TagId,
        pair: u32,
        layout: &Layout,
        op: &BlockOp,
    ) -> Result<(), String> {
        if let Some(why) = self.block_refusal(tag, pair, layout, op) {
            return Err(why.into());
        }
        let (n, a) = self.pair(tag, pair).ok_or("no block here")?;
        let size = layout.size;
        if matches!(op, BlockOp::Add | BlockOp::Duplicate(_) | BlockOp::Insert(_))
            && n >= self.capacity(tag, pair)
        {
            self.grow(tag, pair, layout, op, n, a)?;
            self.note_block_op(tag, pair, ListChange::Op(op.clone()));
            return Ok(());
        }
        let elem = |i: u32| a + i * size;
        let mut step = Step {
            label: match op {
                BlockOp::Add => format!("add {}", layout.name),
                BlockOp::Duplicate(i) => format!("duplicate {} {i}", layout.name),
                BlockOp::Remove(i) => format!("remove {} {i}", layout.name),
                BlockOp::Insert(i) => format!("insert {} {i}", layout.name),
                BlockOp::Clear => format!("delete all {}", layout.name),
            },
            shape: true,
            ..Step::default()
        };
        let (from, bytes, count) = match *op {
            BlockOp::Add => (n, layout.blank(), n + 1),
            BlockOp::Duplicate(i) => {
                // Elements i..n move up one; i is copied into i + 1.
                let mut b = self
                    .read(tag, elem(i), (n - i) * size)
                    .ok_or("block unreadable")?;
                let copy = b[..size as usize].to_vec();
                b.splice(0..0, copy);
                (i, b, n + 1)
            }
            BlockOp::Remove(i) => {
                // Elements i+1..n move down one; the last slot keeps its
                // bytes (dead until re-added).
                let b = if i + 1 == n {
                    Vec::new()
                } else {
                    self.read(tag, elem(i + 1), (n - i - 1) * size)
                        .ok_or("block unreadable")?
                };
                (i, b, n - 1)
            }
            BlockOp::Insert(i) => {
                // Elements i..n move up one; a blank one takes i.
                let mut b = if i == n {
                    Vec::new()
                } else {
                    self.read(tag, elem(i), (n - i) * size)
                        .ok_or("block unreadable")?
                };
                b.splice(0..0, layout.blank());
                (i, b, n + 1)
            }
            // The count alone: the slots keep their bytes (dead until
            // re-added), as a removed last element's does.
            BlockOp::Clear => (0, Vec::new(), 0),
        };
        let mut writes = Vec::new();
        if !bytes.is_empty() {
            writes.push((elem(from), bytes));
        }
        writes.push((pair, count.to_le_bytes().to_vec()));
        for (at, after) in writes {
            let region = self.check(tag, at, after.len() as u32)?;
            let before = self
                .read_in(region, at, after.len() as u32)
                .expect("checked");
            step.writes.push(((region, at), before, after));
        }
        for (at, _, after) in &step.writes {
            self.put(*at, after);
        }
        step.blocks.push(BlockEdit {
            tag,
            pair,
            size,
            live: self.block_live(tag, pair, op, n),
        });
        if self.tag(tag).is_some_and(|t| t.bsp.is_none()) && !step.blocks[0].live {
            step.reload.push((
                step.label.clone(),
                step.writes
                    .iter()
                    .map(|((_, a), _, b)| (*a, b.len() as u32))
                    .collect(),
            ));
        }
        self.follow_grown(tag, pair, layout);
        step.origins = self.reorigin(tag, a, a, size, n, op);
        self.changed_tag_step(tag, &step);
        self.push_step(tag, step);
        self.sealed = true;
        self.shape_rev += 1;
        self.note_block_op(tag, pair, ListChange::Op(op.clone()));
        Ok(())
    }

    /// Move the origins of the block of `n` elements that lay at `from`
    /// as `op` moves its elements, the block now at `to` (`from` unless it
    /// grew), and return the change for the step to undo.
    fn reorigin(
        &mut self,
        tag: TagId,
        from: u32,
        to: u32,
        size: u32,
        n: u32,
        op: &BlockOp,
    ) -> Vec<OriginEdit> {
        let old = self.origins.get(&(tag, from)).cloned();
        let mut list = match &old {
            Some(o) => o.from.clone(),
            None => (0..n).map(|j| self.element_origin(tag, from + j * size).ok()).collect(),
        };
        list.resize(n as usize, None);
        match *op {
            BlockOp::Add => list.push(None),
            // The copy is the one after `i`.
            BlockOp::Duplicate(i) => list.insert((i as usize + 1).min(list.len()), None),
            BlockOp::Insert(i) => list.insert((i as usize).min(list.len()), None),
            BlockOp::Remove(i) if (i as usize) < list.len() => {
                list.remove(i as usize);
            }
            BlockOp::Remove(_) => {}
            BlockOp::Clear => list.clear(),
        }
        let new = Origins { size, from: list };
        if to == from {
            self.origins.insert((tag, from), new.clone());
            return vec![((tag, from), old, Some(new))];
        }
        self.origins.remove(&(tag, from));
        let before = self.origins.insert((tag, to), new.clone());
        vec![((tag, from), old, None), ((tag, to), before, Some(new))]
    }

    fn set_origins(&mut self, key: (TagId, u32), origins: Option<Origins>) {
        match origins {
            Some(o) => self.origins.insert(key, o),
            None => self.origins.remove(&key),
        };
    }

    /// The loaded file's address of the element at `at` of `tag`, as the
    /// block operations since the load moved it: an element that moved
    /// up or down its list keeps its own file value for **Reset to file
    /// value** and the changed mark. `Err` with the reason for an element
    /// the edits made, which the file has no value for. An element of a
    /// block no operation changed (and the tag's root) is where it was.
    pub fn element_origin(&self, tag: TagId, at: u32) -> Result<u32, &'static str> {
        if let Some((&(_, a), o)) = self.origins.range((tag, 0)..=(tag, at)).next_back()
            && o.size > 0
            && (at - a) % o.size == 0
            && let Some(from) = o.from.get(((at - a) / o.size) as usize)
        {
            return from.ok_or(NEW_ELEMENT);
        }
        if self.tag(tag).is_some_and(|t| t.bsp.is_none()) && self.is_grown_room(at) {
            return Err(NEW_ELEMENT);
        }
        Ok(at)
    }

    /// The loaded file's `len` bytes at `offset` into the element at `at`
    /// of `tag`, wherever that element lay in the file
    /// ([`Self::element_origin`]). `Ok(None)` when the file has no bytes
    /// there.
    pub fn read_origin(
        &self,
        tag: TagId,
        at: u32,
        offset: u32,
        len: u32,
    ) -> Result<Option<&[u8]>, &'static str> {
        let from = self.element_origin(tag, at)?;
        Ok(self.read_source(tag, from + offset, len))
    }

    /// Keep `op` of the block at `pair` in the short journal a view reads to
    /// keep an element it holds by index ([`Self::block_ops_since`]).
    fn note_block_op(&mut self, tag: TagId, pair: u32, op: ListChange) {
        if self.block_ops.len() == BLOCK_OPS_KEPT {
            self.block_ops.pop_front();
        }
        self.block_ops.push_back((self.shape_rev, tag, pair, op));
    }

    /// The block operations made after shape revision `rev`, oldest first:
    /// the block's `(count, address)` pair and the operation. A view that
    /// holds an element by its index (the field panel's selected row,
    /// `fields::PanelState`) moves it as an insert, a removal or a new
    /// order moved the element. `None` when the journal no longer reaches back to `rev`,
    /// or an undo, redo or load changed the shape since.
    pub fn block_ops_since(&self, rev: u64) -> Option<Vec<(TagId, u32, &ListChange)>> {
        if rev == self.shape_rev {
            return Some(Vec::new());
        }
        let ops: Vec<_> = self.block_ops.iter().filter(|(made, ..)| *made > rev).collect();
        // Every revision since `rev` is one of these operations.
        let whole = ops.len() as u64 == self.shape_rev - rev.min(self.shape_rev)
            && ops.iter().zip(rev + 1..).all(|((made, ..), want)| *made == want);
        whole.then(|| ops.into_iter().map(|(_, tag, pair, op)| (*tag, *pair, op)).collect())
    }

    /// Whether a running game can be given `op`'s result as a block move:
    /// a live tag's block in the loaded metadata, and an operation that
    /// leaves every element's index where it was (the definitions do not
    /// say which blocks other blocks index, so only an append and the
    /// removal or copy of the last element qualify).
    fn block_live(&self, tag: TagId, pair: u32, op: &BlockOp, n: u32) -> bool {
        self.tag(tag).is_some_and(|t| {
            t.bsp.is_none() && !matches!(&t.group.0, b"sbsp" | b"ltmp" | b"coll" | b"phmo")
        }) && self.copied(tag).is_none()
            && !self.is_grown_room(pair)
            && match *op {
                BlockOp::Add => true,
                BlockOp::Duplicate(i) | BlockOp::Remove(i) => i + 1 == n,
                BlockOp::Insert(i) => i == n,
                // As the removal of a list's only element.
                BlockOp::Clear => n == 1,
            }
    }

    /// The blocks the undo stack's block operations changed, once each; a
    /// block is live when every operation on it is.
    pub fn live_blocks(&self) -> Vec<BlockEdit> {
        let mut blocks: BTreeMap<(u32, u32), BlockEdit> = BTreeMap::new();
        for b in self.undo.iter().flat_map(|s| &s.blocks) {
            blocks
                .entry((b.tag.0, b.pair))
                .and_modify(|held| held.live &= b.live)
                .or_insert(*b);
        }
        blocks.into_values().collect()
    }

    /// Add or duplicate past the block's room: copy its elements, with the
    /// new one, to new room in `ext` (twice the elements, so the next adds
    /// fit) and point the pair there, as one undo step.
    fn grow(
        &mut self,
        tag: TagId,
        pair: u32,
        layout: &Layout,
        op: &BlockOp,
        n: u32,
        a: u32,
    ) -> Result<(), String> {
        let size = layout.size;
        let mut bytes = if n == 0 {
            Vec::new()
        } else {
            self.read(tag, a, n * size).ok_or("block unreadable")?
        };
        let label = match *op {
            BlockOp::Add => {
                bytes.extend(layout.blank());
                format!("add {} (grown)", layout.name)
            }
            BlockOp::Duplicate(i) => {
                let at = (i * size) as usize;
                let copy = bytes[at..at + size as usize].to_vec();
                bytes.splice(at..at, copy);
                format!("duplicate {} {i} (grown)", layout.name)
            }
            BlockOp::Insert(i) => {
                let at = (i * size) as usize;
                bytes.splice(at..at, layout.blank());
                format!("insert {} {i} (grown)", layout.name)
            }
            BlockOp::Remove(_) | BlockOp::Clear => unreachable!("removal never grows"),
        };
        let cap = (n + 1).max(n * 2).max(4);
        let room = cap.checked_mul(size).ok_or("block too large")?;
        let l = self.loaded.as_mut().ok_or("no scenario is open")?;
        let at = (l.ext_base as u64 + l.ext.len() as u64).next_multiple_of(16);
        let end = at + u64::from(room);
        let at = u32::try_from(at)
            .ok()
            .filter(|_| end <= u64::from(u32::MAX))
            .ok_or("no address room left to grow into")?;
        l.ext.resize((end - u64::from(l.ext_base)) as usize, 0);
        l.allocs.insert(at, cap);
        l.left.insert(at, (a, n * size));
        l.grown.insert(pair, size);
        let mut pair_bytes = (n + 1).to_le_bytes().to_vec();
        pair_bytes.extend(at.to_le_bytes());
        let live = self.block_live(tag, pair, op, n);
        let mut step = Step {
            label,
            shape: true,
            blocks: vec![BlockEdit {
                tag,
                pair,
                size,
                live,
            }],
            ..Step::default()
        };
        for (to, after) in [(at, bytes), (pair, pair_bytes)] {
            let region = self.check(tag, to, after.len() as u32)?;
            let before = self
                .read_in(region, to, after.len() as u32)
                .expect("checked");
            step.writes.push(((region, to), before, after));
        }
        for (to, _, after) in &step.writes {
            self.put(*to, after);
        }
        if !live {
            step.reload.push((
                step.label.clone(),
                step.writes
                    .iter()
                    .map(|((_, a), _, b)| (*a, b.len() as u32))
                    .collect(),
            ));
        }
        self.follow_grown(tag, pair, layout);
        step.origins = self.reorigin(tag, a, at, size, n, op);
        self.changed_tag_step(tag, &step);
        self.push_step(tag, step);
        self.sealed = true;
        self.shape_rev += 1;
        Ok(())
    }

    /// Why a block of `tag` may not hold more elements than it has room
    /// for, if it may not.
    pub fn growth_refusal(&self, tag: TagId) -> Option<&'static str> {
        if self.tag(tag).is_some_and(|t| t.bsp.is_some()) {
            Some(BSP_GROWTH_REFUSAL)
        } else if !self.allow_growth && self.copied(tag).is_none() {
            // A copy is never in the map's file, whose room this is.
            Some(GROWTH_REFUSAL)
        } else {
            None
        }
    }

    /// The nested lists and data of the elements of the block at `pair`
    /// that lie in grown room: each its `(count, address)` pair and the
    /// size of one of its elements.
    fn grown_in(&self, tag: TagId, pair: u32, layout: &Layout) -> Vec<(u32, u32)> {
        if self.loaded.as_ref().is_none_or(|l| l.grown.is_empty()) {
            return Vec::new();
        }
        let nested: Vec<(u32, u32)> = layout
            .fields
            .iter()
            .filter_map(|f| match &f.kind {
                Kind::Block(child) => Some((f.offset, child.size)),
                Kind::Data => Some((f.offset, 1)),
                _ => None,
            })
            .collect();
        if nested.is_empty() {
            return Vec::new();
        }
        let Some((n, first)) = self.block(tag, pair, layout) else {
            return Vec::new();
        };
        (0..n)
            .flat_map(|i| nested.iter().map(move |&(at, size)| (first + i * layout.size + at, size)))
            .filter(|&(p, _)| self.pair(tag, p).is_some_and(|(_, a)| self.is_grown_room(a)))
            .collect()
    }

    /// The elements of the block at `pair` changed places, their nested
    /// lists with them: one that lies in grown room is written at the save
    /// through the pair it has here ([`Self::grown`]).
    fn follow_grown(&mut self, tag: TagId, pair: u32, layout: &Layout) {
        let moved = self.grown_in(tag, pair, layout);
        if let Some(l) = self.loaded.as_mut() {
            l.grown.extend(moved);
        }
    }

    /// Why `op` may not be done to the block at `pair`, if it may not.
    pub fn block_refusal(
        &self,
        tag: TagId,
        pair: u32,
        layout: &Layout,
        op: &BlockOp,
    ) -> Option<&'static str> {
        if let Some(why) = self.refusal(tag) {
            return Some(why);
        }
        let Some((n, _)) = self.block(tag, pair, layout) else {
            return Some("the block's elements are outside the tag's address space");
        };
        match *op {
            BlockOp::Insert(i) if i > n => Some("no such element"),
            BlockOp::Clear if n == 0 => Some(ALREADY_EMPTY),
            BlockOp::Add | BlockOp::Duplicate(_) | BlockOp::Insert(_)
                if n >= self.capacity(tag, pair) =>
            {
                if let Some(why) = self.growth_refusal(tag) {
                    return Some(why);
                }
                match *op {
                    BlockOp::Duplicate(i) if i >= n => Some("no such element"),
                    BlockOp::Duplicate(i) if self.has_children(tag, pair, layout, i) => Some(SHARED_CHILDREN),
                    _ => None,
                }
            }
            BlockOp::Duplicate(i) | BlockOp::Remove(i) if i >= n => Some("no such element"),
            BlockOp::Duplicate(i) if self.has_children(tag, pair, layout, i) => {
                Some(SHARED_CHILDREN)
            }
            _ => None,
        }
    }

    /// Why the data reference at `pair` may not be given `len` bytes, if it
    /// may not.
    pub fn data_refusal(&self, tag: TagId, pair: u32, len: u32) -> Option<&'static str> {
        if let Some(why) = self.refusal(tag) {
            return Some(why);
        }
        if self.tag(tag).is_some_and(|t| t.bsp.is_some()) {
            return Some(DATA_BSP_REFUSAL);
        }
        let Some((n, a)) = self.pair(tag, pair) else {
            return Some("the data reference is outside the tag's address space");
        };
        if n > 0 && self.read_source(tag, a, n).is_none() {
            return Some("the data is outside the tag's address space");
        }
        (len > self.capacity(tag, pair) && self.growth_refusal(tag).is_some()).then_some(DATA_GROWTH_REFUSAL)
    }

    /// Give the data reference at `field` of the element at `element`
    /// (laid out as `layout`) the payload `bytes`, as one undo step.
    ///
    /// A payload no longer than the source's (or than the room an earlier
    /// growth made) is written in place and the size patched; the tail
    /// stays as dead bytes. A longer one is copied to new room past the
    /// metadata's end and the pair pointed there; the save appends it
    /// ([`Self::grown`]). Growth is refused while [`Self::allow_growth`]
    /// is off. That the metadata ends the file, and the cache's size
    /// limit, are checked by the save (`MapEditor::append_metadata`).
    pub fn resize_data(
        &mut self,
        tag: TagId,
        element: u32,
        layout: &Layout,
        field: u32,
        bytes: &[u8],
        label: &str,
    ) -> Result<(), String> {
        let f = layout
            .field_at(field)
            .filter(|f| f.offset == field && matches!(f.kind, Kind::Data))
            .ok_or("no data reference at that field")?;
        let name = f.name.clone();
        let pair = element.checked_add(field).ok_or("address overflow")?;
        let len = u32::try_from(bytes.len()).map_err(|_| "the data is too long")?;
        if let Some(why) = self.data_refusal(tag, pair, len) {
            return Err(why.into());
        }
        let (n, a) = self.pair(tag, pair).ok_or("no data here")?;
        if n == len && (len == 0 || self.read(tag, a, len).as_deref() == Some(bytes)) {
            return Ok(());
        }
        let mut step = Step {
            label: format!(
                "resize {}",
                if label.is_empty() {
                    name.as_str()
                } else {
                    label
                }
            ),
            shape: true,
            ..Step::default()
        };
        let mut writes: Vec<(u32, Vec<u8>)> = Vec::new();
        if len <= self.capacity(tag, pair) {
            if len > 0 {
                writes.push((a, bytes.to_vec()));
            }
            writes.push((pair, len.to_le_bytes().to_vec()));
        } else {
            let cap = len
                .checked_next_multiple_of(16)
                .ok_or("the data is too long")?;
            let l = self.loaded.as_mut().ok_or("no scenario is open")?;
            let at = (l.ext_base as u64 + l.ext.len() as u64).next_multiple_of(16);
            let end = at + u64::from(cap);
            let at = u32::try_from(at)
                .ok()
                .filter(|_| end <= u64::from(u32::MAX))
                .ok_or("no address room left to grow into")?;
            l.ext.resize((end - u64::from(l.ext_base)) as usize, 0);
            l.allocs.insert(at, cap);
            l.grown.insert(pair, 1);
            step.label.push_str(" (grown)");
            let mut pair_bytes = len.to_le_bytes().to_vec();
            pair_bytes.extend(at.to_le_bytes());
            writes.push((at, bytes.to_vec()));
            writes.push((pair, pair_bytes));
        }
        for (to, after) in writes {
            let region = self.check(tag, to, after.len() as u32)?;
            let before = self
                .read_in(region, to, after.len() as u32)
                .expect("checked");
            step.writes.push(((region, to), before, after));
        }
        for (to, _, after) in &step.writes {
            self.put(*to, after);
        }
        step.reload.push((
            step.label.clone(),
            step.writes
                .iter()
                .map(|((_, a), _, b)| (*a, b.len() as u32))
                .collect(),
        ));
        self.changed_tag_step(tag, &step);
        self.push_step(tag, step);
        self.sealed = true;
        self.shape_rev += 1;
        Ok(())
    }

    fn has_children(&self, tag: TagId, pair: u32, layout: &Layout, i: u32) -> bool {
        let Some((_, a)) = self.pair(tag, pair) else {
            return true;
        };
        let at = a + i * layout.size;
        layout.fields.iter().any(|f| {
            matches!(f.kind, Kind::Block(_) | Kind::Data)
                && self
                    .read(tag, at + f.offset, 4)
                    .is_none_or(|b| u32_at(&b) != 0)
        })
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    /// Undo the last step; returns its label.
    pub fn undo(&mut self) -> Option<String> {
        let last = self.undo.len().checked_sub(1)?;
        Some(self.undo_at(last))
    }

    /// The number of the newest step not undone, of any tag.
    pub fn newest_step(&self) -> Option<u64> {
        self.undo.iter().map(|s| s.serial).max()
    }

    /// The number and the label of each step Undo (`undo`), or Redo, can
    /// take, the last one done (or undone) first: of `tag`, or of any tag.
    pub fn steps(&self, undo: bool, tag: Option<TagId>) -> impl Iterator<Item = (u64, &str)> {
        self.stack(undo, 0).filter(move |s| tag.is_none() || s.tag == tag).map(|s| (s.serial, s.label.as_str()))
    }

    /// The next name-only edit. Strings can take it without changing fields.
    #[cfg(not(feature = "native"))]
    pub(crate) fn string_name_step(&self, undo: bool) -> Option<u64> {
        let step = self.stack(undo, 0).next()?;
        (!step.strings.is_empty() && step.writes.is_empty() && !step.shape && step.made.is_empty() && step.gone.is_empty())
            .then_some(step.serial)
    }

    /// Those of any tag that are good while `made` is the number of the map's
    /// newest step: an undone one that was undone before it was made is gone
    /// (`App::map_made`).
    pub fn steps_in_turn(&self, undo: bool, made: u64) -> impl Iterator<Item = (u64, &str)> {
        self.stack(undo, made).map(|s| (s.serial, s.label.as_str()))
    }

    /// [`Self::steps_in_turn`] of the tags whose group `of` takes.
    pub fn group_steps(&self, undo: bool, made: u64, of: fn([u8; 4]) -> bool) -> impl Iterator<Item = (u64, &str)> {
        let of = move |s: &&Step| s.tag.and_then(|id| self.tag(id)).is_some_and(|t| of(t.group.0));
        self.stack(undo, made).filter(of).map(|s| (s.serial, s.label.as_str()))
    }

    fn stack(&self, undo: bool, made: u64) -> impl Iterator<Item = &Step> {
        let stack = if undo { &self.undo } else { &self.redo };
        stack.iter().rev().filter(move |s| undo || s.undone_at >= made)
    }

    /// Whether step number `serial` is one to undo (`undo`) or do again.
    pub fn has_step(&self, serial: u64, undo: bool) -> bool {
        let list = if undo { &self.undo } else { &self.redo };
        list.iter().any(|s| s.serial == serial)
    }

    /// Undo step number `serial` ([`Self::newest_step`]); its label.
    /// Refused as [`Self::undo_tag`] is.
    pub fn undo_step(&mut self, serial: u64) -> Result<String, String> {
        let i = self.undo.iter().rposition(|s| s.serial == serial).ok_or("that step is gone")?;
        self.undo_clear(i)
    }

    /// Redo step number `serial` ([`Self::steps_in_turn`]); its label.
    /// Refused as [`Self::redo_tag`] is.
    pub fn redo_step(&mut self, serial: u64) -> Result<String, String> {
        let i = self.redo.iter().rposition(|s| s.serial == serial).ok_or("that step is gone")?;
        self.redo_clear(i)
    }

    /// Undo step `i` of the undo stack: the last, or one whose later
    /// steps write none of its bytes ([`Self::undo_tag`]).
    fn undo_at(&mut self, i: usize) -> String {
        let mut step = self.undo.remove(i);
        step.undone_at = self.steps.load(Ordering::Relaxed);
        if let Some(l) = self.loaded.as_mut() {
            if let Some((before, _)) = &step.brought {
                // A replacement may reuse the same ids as the previous build.
                for (tag, _) in &step.made {
                    l.drop_copy(tag.id);
                }
                l.brought = Some(before.clone());
            }
            step.gone.iter().rev().for_each(|gone| l.bring_back(gone.clone()));
            if let Some((before, after)) = &step.brought {
                for old in &before.models {
                    if let Some(id) = old.vehicle()
                        && after.models.iter().find(|m| m.vehicle() == Some(id))
                            .is_some_and(|m| !Arc::ptr_eq(&old.glb, &m.glb))
                        && let Some(copy) = l.copies.get_mut(&id)
                    {
                        copy.filed = false;
                    }
                }
            }
        }
        for (at, before, _) in step.writes.iter().rev() {
            self.put(*at, before);
        }
        for (key, before, _) in step.origins.iter().rev() {
            self.set_origins(*key, before.clone());
        }
        self.changed_step(&step);
        if let Some(l) = self.loaded.as_mut() {
            // They stay when a package's tags took theirs after them: a
            // string's value is its place.
            if l.new_strings.ends_with(&step.strings) {
                l.new_strings.truncate(l.new_strings.len() - step.strings.len());
            }
            if step.brought.is_none() {
                for (t, _) in step.made.iter().rev() {
                    l.drop_copy(t.id);
                }
            }
        }
        if !step.strings.is_empty() || !step.made.is_empty() || !step.gone.is_empty() {
            self.rev += 1;
        }
        let label = step.label.clone();
        self.redo.push(step);
        self.sealed = true;
        self.shape_rev += 1;
        label
    }
    pub fn redo(&mut self) -> Option<String> {
        let last = self.redo.len().checked_sub(1)?;
        Some(self.redo_at(last))
    }

    /// Redo step `i` of the redo stack: the last, or one that no step
    /// undone after it writes the same bytes as ([`Self::redo_tag`]).
    fn redo_at(&mut self, i: usize) -> String {
        let step = self.redo.remove(i);
        if let Some(l) = self.loaded.as_mut() {
            if let Some((_, after)) = &step.brought {
                for (tag, _) in &step.gone {
                    l.drop_copy(tag.id);
                }
                l.brought = Some(after.clone());
            } else if let Some(after) = step.brought_append.as_ref().filter(|_| !step.made.is_empty()) {
                l.brought = Some(after.clone());
            }
            for made in &step.made {
                l.add_copy(made.clone());
            }
        }
        for (at, _, after) in &step.writes {
            self.put(*at, after);
        }
        for (key, _, after) in &step.origins {
            self.set_origins(*key, after.clone());
        }
        self.changed_step(&step);
        if let Some(l) = self.loaded.as_mut() {
            if !step.strings.iter().all(|s| l.new_strings.contains(s)) {
                l.new_strings.extend(step.strings.iter().cloned());
            }
            if step.brought.is_none() {
                step.gone.iter().for_each(|gone| l.take_out(gone));
            }
        }
        if !step.strings.is_empty() || !step.made.is_empty() || !step.gone.is_empty() {
            self.rev += 1;
        }
        let label = step.label.clone();
        self.undo.push(step);
        self.sealed = true;
        self.shape_rev += 1;
        label
    }

    /// Undo `tag`'s last step, leaving every other tag's edits as they
    /// are: each tag's document has its own undo stack over the map's
    /// one overlay (docs/apps/studio/studio-redesign.md, "The shell"). Refused
    /// while a later step of another tag writes the same bytes, or adds a
    /// string after one this step added: that one is undone first.
    /// `Ok(None)` when the tag has nothing to undo.
    pub fn undo_tag(&mut self, tag: TagId) -> Result<Option<String>, String> {
        let Some(i) = self.undo.iter().rposition(|s| s.tag == Some(tag)) else {
            return Ok(None);
        };
        self.undo_clear(i).map(Some)
    }

    /// [`Self::undo_at`], unless a later step writes the same bytes.
    fn undo_clear(&mut self, i: usize) -> Result<String, String> {
        if let Some(later) = self.undo[i + 1..].iter().find(|l| conflicts(l, &self.undo[i])) {
            return Err(format!(
                "a later edit ({}) writes the same bytes: undo it first",
                later.label
            ));
        }
        Ok(self.undo_at(i))
    }

    /// Redo `tag`'s last undone step. Refused while a step undone after it
    /// (made before it) writes the same bytes and is still undone.
    pub fn redo_tag(&mut self, tag: TagId) -> Result<Option<String>, String> {
        let Some(i) = self.redo.iter().rposition(|s| s.tag == Some(tag)) else {
            return Ok(None);
        };
        self.redo_clear(i).map(Some)
    }

    /// [`Self::redo_at`], unless a step undone after it writes the same
    /// bytes.
    fn redo_clear(&mut self, i: usize) -> Result<String, String> {
        if let Some(earlier) = self.redo[i + 1..].iter().find(|e| conflicts(e, &self.redo[i])) {
            return Err(format!(
                "an earlier edit ({}) writes the same bytes and is undone: redo it first",
                earlier.label
            ));
        }
        Ok(self.redo_at(i))
    }

    /// Push a new step of `tag`'s and drop the redo steps it makes wrong.
    fn push_step(&mut self, tag: TagId, mut step: Step) {
        step.tag = Some(tag);
        step.serial = self.next_step();
        self.undo.push(step);
        self.forget_redo_against_last();
    }

    /// A new edit drops the redo steps of its own tag, and any other's it
    /// conflicts with (the same bytes, or both adding strings); the rest
    /// keep their redo. A step over several tags drops every redo step.
    fn forget_redo_against_last(&mut self) {
        let Some(new) = self.undo.last() else {
            return;
        };
        self.redo.retain(|r| {
            new.tag.is_some() && r.tag.is_some() && r.tag != new.tag && !conflicts(r, new)
        });
    }

    pub fn seal(&mut self) {
        self.sealed = true;
    }

    /// The undo stack, oldest first: each step's tag (`None` for a step
    /// over several) and number ([`Self::next_step`]). What an Agent
    /// request's steps are told apart by (`app::agent_edit`).
    pub fn undo_steps(&self) -> Vec<(Option<TagId>, u64)> {
        self.undo.iter().map(|s| (s.tag, s.serial)).collect()
    }

    /// Undo steps so far: a mark for [`Self::rollback`] and
    /// [`Self::squash`].
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }
    /// What the steps past `mark` wrote: each one's tag and spans. A step
    /// over several tags has none.
    pub(crate) fn written_since(&self, mark: usize) -> Vec<(TagId, Vec<(u32, u32)>)> {
        self.undo.iter().skip(mark).filter_map(|s| Some((s.tag?, s.ranges()))).collect()
    }

    /// The label of undo step `i`, oldest first.
    pub(crate) fn step_label_at(&self, i: usize) -> Option<String> {
        self.undo.get(i).map(|s| s.label.clone())
    }

    /// Undo every step past `mark` and forget them (an import that failed
    /// part way leaves the document as it was).
    pub fn rollback(&mut self, mark: usize) {
        let undone = self.undo.len() > mark;
        while self.undo.len() > mark {
            self.undo();
        }
        if undone {
            self.redo.clear();
        }
    }
    /// Edits from here on may be taken back whole ([`Self::take_back_tried`]).
    /// What Redo had is set aside, for a new edit drops it.
    pub fn try_out(&mut self) -> TryOut {
        self.seal();
        TryOut { mark: self.undo.len(), redo: std::mem::take(&mut self.redo), shared_ok: self.shared_ok.clone() }
    }

    /// Take back every edit since `tried` as if none had been made: Undo,
    /// Redo and the tabs that answered **Edit both** are as they were.
    pub fn take_back_tried(&mut self, tried: TryOut) {
        self.rollback(tried.mark);
        self.redo = tried.redo;
        self.shared_ok = tried.shared_ok;
    }

    /// Make the steps past `mark` one undo step named `label` (an import
    /// is one step). Undoing it reverts their writes newest first and
    /// takes back the strings they added.
    pub fn squash(&mut self, mark: usize, label: String) {
        if self.undo.len() <= mark {
            return;
        }
        let steps: Vec<Step> = self.undo.drain(mark..).collect();
        let mut one = Step {
            label,
            // Numbered past the steps it stands for: it is the newest.
            serial: self.next_step(),
            ..Step::default()
        };
        one.tag = steps.first().and_then(|s| s.tag);
        for s in steps {
            if s.tag != one.tag {
                one.tag = None;
            }
            one.shape |= s.shape;
            one.reload.extend(s.reload);
            one.writes.extend(s.writes);
            one.origins.extend(s.origins);
            one.strings.extend(s.strings);
            one.made.extend(s.made);
            one.gone.extend(s.gone);
            if let Some((before, after)) = s.brought {
                let before = one.brought.take().map_or(before, |(first, _)| first);
                one.brought = Some((before, after));
            }
            if s.brought_append.is_some() {
                one.brought_append = s.brought_append;
            }
        }
        self.undo.push(one);
        self.sealed = true;
    }

    /// Record that tag `id`, which has no data here, has data in shared
    /// map `map`.
    pub fn set_elsewhere(&mut self, id: TagId, map: &str) {
        let Some(l) = self.loaded.as_mut() else {
            return;
        };
        if let Some(&i) = l.by_id.get(&id) {
            l.tags[i].elsewhere = Some(map.to_owned());
        }
    }

    pub(crate) fn structural_edits(&self) -> impl Iterator<Item = &(String, Vec<(u32, u32)>)> {
        self.undo.iter().flat_map(|s| &s.reload)
    }

    /// Every changed run in the source's metadata: `(address, bytes)`,
    /// ascending. A grown block's elements and its pair are not here: see
    /// [`Self::grown`]. A grown block emptied again by removals has its
    /// pair written as `(0, 0)`.
    pub fn patches(&self) -> Vec<(u32, Vec<u8>)> {
        let Some(l) = self.loaded.as_ref() else {
            return Vec::new();
        };
        // Pairs pointing into grown room: written at save, not patched.
        let mut skip: BTreeMap<u32, Option<[u8; 8]>> = BTreeMap::new();
        for &p in l.grown.keys() {
            if let Some((n, a)) = self.pair_in(Region::Metadata, p)
                && a >= l.ext_base
            {
                skip.insert(p, (n == 0).then_some([0; 8]));
            }
        }
        // Against the disc: Saved (folded into the source) and the draft.
        let mut bytes = l.disc_diff(Region::Metadata);
        for (p, empty) in &skip {
            for k in 0..8u32 {
                bytes.remove(&(p + k));
                if let Some(e) = empty
                    && l.disc_byte(Region::Metadata, p + k) != Some(e[k as usize])
                {
                    bytes.insert(p + k, e[k as usize]);
                }
            }
        }
        changed_runs(bytes.range(..l.ext_base))
    }

    /// Fixed-length edits in structure BSP regions, ordered by region and address.
    pub fn bsp_patches(&self) -> Vec<BspPatch> {
        let Some(l) = self.loaded.as_ref() else {
            return Vec::new();
        };
        let mut patches = Vec::new();
        let regions: std::collections::BTreeSet<Region> =
            l.overlay.keys().chain(l.disc.keys()).copied().collect();
        for region in regions {
            if let Region::Bsp(space) = region {
                let bytes = l.disc_diff(region);
                patches.extend(
                    changed_runs(&self.without_copies(region, bytes))
                        .into_iter()
                        .map(|(address, bytes)| BspPatch {
                            space,
                            address,
                            bytes,
                        }),
                );
            }
        }
        patches
    }

    /// The blocks and data references grown past their source room, with
    /// every element (for data, every byte, and `count` the length) as it
    /// stands, for the save to append and repoint. One with grown lists
    /// inside it is in [`Self::grown_trees`] instead.
    pub fn grown(&self) -> Vec<scenario_edit::TagGrown> {
        self.grown_roots()
            .into_iter()
            .filter(|(_, room)| self.grown_inside(room).is_empty())
            .filter_map(|(root, room)| {
                Some(scenario_edit::TagGrown {
                    root,
                    count: room.count,
                    bytes: self.read_metadata(room.at, room.len())?,
                })
            })
            .collect()
    }

    /// The grown blocks whose elements hold grown lists or data of their
    /// own: each whole, its elements and then what grew inside them, for
    /// the save to append in one piece and repoint.
    pub fn grown_trees(&self) -> Vec<scenario_edit::TreeGrown> {
        self.grown_roots()
            .into_iter()
            .filter(|(_, room)| !self.grown_inside(room).is_empty())
            .filter_map(|(root, room)| self.grown_tree(root, room))
            .collect()
    }

    fn grown_tree(&self, root: u32, room: Room) -> Option<scenario_edit::TreeGrown> {
        let mut bytes = self.read_metadata(room.at, room.len())?;
        let mut rebase = Vec::new();
        // Each room and where it lies in `bytes`.
        let mut todo = vec![(room, 0u32)];
        while let Some((outer, to)) = todo.pop() {
            for (pair, inner) in self.grown_inside(&outer) {
                let slot = to + (pair - outer.at);
                let mut place = 0;
                if inner.count > 0 {
                    bytes.resize(bytes.len().next_multiple_of(16), 0);
                    place = u32::try_from(bytes.len()).ok()?;
                    bytes.extend(self.read_metadata(inner.at, inner.len())?);
                    rebase.push(slot + 4);
                    todo.push((inner, place));
                }
                let words = bytes.get_mut(slot as usize..slot as usize + 8)?;
                words[..4].copy_from_slice(&inner.count.to_le_bytes());
                words[4..].copy_from_slice(&place.to_le_bytes());
            }
        }
        Some(scenario_edit::TreeGrown { root, count: room.count, bytes, rebase })
    }

    /// The loaded file's own pairs that point into grown room, and the
    /// elements each has there. A list inside the elements a grown block
    /// left behind is not one: its pair is in the block's new room.
    fn grown_roots(&self) -> Vec<(u32, Room)> {
        let Some(l) = self.loaded.as_ref() else {
            return Vec::new();
        };
        let mut out = self.grown_pairs(0, u32::MAX);
        let left: Vec<(u32, u32)> = out.iter().filter_map(|(_, room)| l.left.get(&room.at)).copied().collect();
        out.retain(|(pair, room)| *pair < l.ext_base && room.count > 0 && !left.iter().any(|(at, len)| pair.wrapping_sub(*at) < *len));
        out
    }

    /// The pairs of the elements in `room` that point into grown room, one
    /// emptied again included: its address is a provisional one too.
    fn grown_inside(&self, room: &Room) -> Vec<(u32, Room)> {
        self.grown_pairs(room.at, room.at.saturating_add(room.len()))
    }

    /// The pairs in `lo..hi` that point into grown room.
    fn grown_pairs(&self, lo: u32, hi: u32) -> Vec<(u32, Room)> {
        let Some(l) = self.loaded.as_ref() else {
            return Vec::new();
        };
        l.grown
            .range(lo..hi)
            .filter_map(|(&pair, &size)| {
                let (count, at) = self.pair_in(Region::Metadata, pair)?;
                (at >= l.ext_base).then_some((pair, Room { at, count, size }))
            })
            .collect()
    }

    /// Any byte in the tag's own payload differs from the source, or any
    /// byte its tab wrote past it (data another tag holds, a list no
    /// payload holds): a shared change is every owner's
    /// (docs/apps/studio/editor-tags.md, "The document").
    pub fn is_changed(&self, id: TagId) -> bool {
        let (Some(l), Some(t)) = (self.loaded.as_ref(), self.tag(id)) else {
            return false;
        };
        let own = l.overlay.get(&t.region()).is_some_and(|bytes| {
            bytes
                .range(t.address..)
                .next()
                .is_some_and(|(&a, _)| a - t.address < t.size)
        });
        let unfiled = l.copies.get(&id).is_some_and(|c| !c.filed);
        own || unfiled || self.shared_writes.get(&id).is_some_and(|ranges| {
            l.overlay.get(&Region::Metadata).is_some_and(|bytes| {
                ranges.iter().any(|&(at, len)| bytes.range(at..).next().is_some_and(|(&a, _)| a - at < len))
            })
        })
    }
    /// A number for what the tag's edits, saved or not, make of it: 0 with
    /// none, and another when a byte of the tag, of data its tab wrote past
    /// it or of a list it grew changes. What was read of the tag is read
    /// again when it moves.
    pub(crate) fn draft_mark(&self, id: TagId) -> u64 {
        let (Some(l), Some(t)) = (self.loaded.as_ref(), self.tag(id)) else {
            return 0;
        };
        let region = t.region();
        let mut ranges = vec![(t.address, t.size)];
        ranges.extend(self.shared_writes.get(&id).into_iter().flatten().copied());
        if l.grown.range(t.address..).next().is_some_and(|(&root, _)| root - t.address < t.size) {
            ranges.push((l.ext_base, l.ext.len() as u32));
        }
        let draft = l.overlay.get(&region);
        let mut mark = 0_u64;
        for bytes in [draft, l.disc.get(&region)].into_iter().flatten() {
            for &(at, len) in &ranges {
                for (&a, _) in bytes.range(at..).take_while(|&(&a, _)| a - at < len) {
                    let saved = || l.src_range(region, a, 1).map_or(0, |b| b[0]);
                    let byte = draft.and_then(|d| d.get(&a)).copied().unwrap_or_else(saved);
                    let one = ((u64::from(a) << 8) | u64::from(byte)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                    mark = mark.wrapping_add(one ^ (one >> 29));
                }
            }
        }
        mark
    }

    /// The metadata as the draft has it, in one piece with the room grown
    /// lists took past its end, for a decoder that follows a tag's
    /// addresses itself.
    pub(crate) fn draft_space(&self) -> Option<DraftSpace> {
        let l = self.loaded.as_ref()?;
        let mut bytes = l.meta.to_vec();
        if !l.ext.is_empty() {
            bytes.resize((l.ext_base - l.base) as usize, 0);
            bytes.extend_from_slice(&l.ext);
        }
        for (&a, &b) in l.overlay.get(&Region::Metadata).into_iter().flatten() {
            if let Some(at) = bytes.get_mut((a - l.base) as usize) {
                *at = b;
            }
        }
        let added = l.new_strings.iter().cloned().map(Some);
        Some(DraftSpace {
            bytes,
            base: l.base,
            strings: l.strings.iter().cloned().chain(added).collect(),
        })
    }

    /// The addresses in the tag's own payload whose byte differs from the
    /// source, in order: what an edit line of the tag has to account for
    /// (`app/edit_lines.rs`).
    pub fn changed_addresses(&self, id: TagId) -> Vec<u32> {
        let (Some(l), Some(t)) = (self.loaded.as_ref(), self.tag(id)) else {
            return Vec::new();
        };
        l.overlay.get(&t.region()).map_or_else(Vec::new, |bytes| {
            bytes
                .range(t.address..)
                .take_while(|&(&a, _)| a - t.address < t.size)
                .map(|(&a, _)| a)
                .collect()
        })
    }
    /// Whether `id` is in the project. A tag the disc ships comes in with
    /// its first edit, with nothing asked, and goes back out when it holds
    /// the disc's bytes again (draft and Saved alike).
    pub fn in_project(&self, id: TagId) -> bool {
        self.is_changed(id) || self.is_edited(id)
    }

    /// Whether Saved differs from the disc in the tag's own payload: an
    /// enabled package changes it ([`Self::fold_base`]).
    pub fn is_edited(&self, id: TagId) -> bool {
        let (Some(l), Some(t)) = (self.loaded.as_ref(), self.tag(id)) else {
            return false;
        };
        l.copies.contains_key(&id) || l.disc.get(&t.region()).is_some_and(|bytes| {
            bytes
                .range(t.address..)
                .next()
                .is_some_and(|(&a, _)| a - t.address < t.size)
        })
    }

    /// The disc's bytes at `address` of `tag`'s region: the map as shipped,
    /// under Saved and the draft.
    pub fn read_disc(&self, tag: TagId, address: u32, len: u32) -> Option<Vec<u8>> {
        let l = self.loaded.as_ref()?;
        let region = self.tag(tag)?.region();
        let mut out = l.src_range(region, address, len)?.to_vec();
        if let Some(disc) = l.disc.get(&region) {
            for (&a, &d) in disc.range(address..).take_while(|&(&a, _)| a - address < len) {
                out[(a - address) as usize] = d;
            }
        }
        Some(out)
    }

    /// Make the draft Saved: every change folds into the source the
    /// document compares against, the disc's bytes kept beside it, and the
    /// undo history, the element origins and the changes not yet taken
    /// start again. What the enabled packages' patches applied on open
    /// become (docs/apps/studio/editor-tags.md, "The document"): the base
    /// layer, never undo steps.
    pub fn fold_base(&mut self) {
        let Some(l) = self.loaded.as_mut() else {
            return;
        };
        let regions: Vec<Region> = l.overlay.keys().copied().collect();
        for region in regions {
            let addresses: Vec<u32> = l.overlay[&region].keys().copied().collect();
            l.fold(region, &addresses);
        }
        self.undo.clear();
        self.redo.clear();
        self.origins.clear();
        self.block_ops.clear();
        self.changes.clear();
        self.sealed = true;
        self.rev += 1;
        self.shape_rev += 1;
    }

    /// Make the draft's bytes of `tag` Saved (a Save the package's build
    /// applied, `App::save_tags`): its own payload, and the grown room its
    /// lists and data point into. Its elements are where Saved has them, so
    /// its origins start again. Undo still reaches the steps before.
    pub fn settle_tag(&mut self, tag: TagId) {
        let Some(t) = self.tag(tag).cloned() else {
            return;
        };
        let region = t.region();
        let Some(l) = self.loaded.as_ref() else {
            return;
        };
        // What grew inside the tag, and inside that.
        let mut rooms = if region == Region::Metadata {
            self.grown_pairs(t.address, t.address.saturating_add(t.size))
        } else {
            Vec::new()
        };
        let mut next = 0;
        while let Some((_, room)) = rooms.get(next).copied() {
            rooms.extend(self.grown_inside(&room));
            next += 1;
        }
        let mut addresses: Vec<u32> = l
            .overlay
            .get(&region)
            .map(|o| {
                o.range(t.address..)
                    .take_while(|&(&a, _)| a - t.address < t.size)
                    .map(|(&a, _)| a)
                    .collect()
            })
            .unwrap_or_default();
        if region == Region::Metadata {
            if let Some(o) = l.overlay.get(&region) {
                for (_, room) in &rooms {
                    let end = room.at.saturating_add(room.len());
                    addresses.extend(o.range(room.at..end).map(|(&x, _)| x));
                }
            }
            // What its tab wrote into a list no tag's payload holds.
            if let (Some(ranges), Some(o)) = (self.shared_writes.get(&tag), l.overlay.get(&region)) {
                for &(at, len) in ranges {
                    if self.sharers(tag, at, len).is_empty() {
                        let end = u64::from(at) + u64::from(len);
                        addresses.extend(o.range(at..).take_while(|&(&x, _)| u64::from(x) < end).map(|(&x, _)| x));
                    }
                }
            }
        }
        if let Some(l) = self.loaded.as_mut() {
            l.fold(region, &addresses);
        }
        self.origins.retain(|(k, _), _| *k != tag);
        for s in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            s.origins.retain(|((k, _), _, _)| *k != tag);
        }
        self.rev += 1;
        self.shape_rev += 1;
    }

    /// Make the draft's `len` bytes at `address` of `tag`'s region Saved: a
    /// field whose line the package's build applied.
    pub fn settle(&mut self, tag: TagId, address: u32, len: u32) {
        let Some(region) = self.tag(tag).map(TagEntry::region) else {
            return;
        };
        if let Some(l) = self.loaded.as_mut() {
            let addresses: Vec<u32> = (address..address.saturating_add(len)).collect();
            l.fold(region, &addresses);
        }
        self.rev += 1;
    }

    /// The region of `tag`'s bytes, as a [`FieldAddr`](super::field_addr::FieldAddr) names it.
    pub fn region_of(&self, tag: TagId) -> Option<super::field_addr::Region> {
        Some(match self.tag(tag)?.region() {
            Region::Metadata => super::field_addr::Region::Metadata,
            Region::Bsp(space) => super::field_addr::Region::Bsp(space),
        })
    }

    /// The storage owners of `len` bytes at `address` written from `tag`'s
    /// tab (docs/apps/studio/editor-tags.md, "The document"): `tag`,
    /// and every other tag whose own payload holds some of them (a block
    /// or data the map stores once for two tags). The scenario's bytes are
    /// the World's.
    pub fn owners(&self, tag: TagId, address: u32, len: u32) -> super::tag_changes::Owners {
        let mut out = super::tag_changes::Owners::default();
        let Some(t) = self.tag(tag) else {
            return out;
        };
        out.read_only = self.refusal(tag);
        out.tags.push(tag);
        let region = t.region();
        let end = u64::from(address) + u64::from(len);
        if let Some((lo, hi)) = self.loaded.as_ref().and_then(|l| l.scenario)
            && region == Region::Metadata
            && address < hi
            && u64::from(lo) < end
        {
            out.world = true;
        }
        for other in self.sharers(tag, address, len) {
            if !out.tags.contains(&other.id) {
                out.tags.push(other.id);
            }
        }
        out
    }

    /// Edit shared data from `tag`'s tab (the answer **Edit both**, asked
    /// once per tab): its writes into another tag's bytes are no longer
    /// refused, and are that tag's change too.
    pub fn allow_shared(&mut self, tag: TagId) {
        self.shared_ok.insert(tag);
    }

    /// Whether `tag`'s tab answered **Edit both**.
    pub fn shares_allowed(&self, tag: TagId) -> bool {
        self.shared_ok.contains(&tag)
    }

    /// The element origins of the block whose elements lie at `elements`
    /// of `tag`: per element, its source (Saved) address, `None` for one
    /// the draft made. `None` when no block operation changed the block:
    /// its elements are where Saved has them.
    pub(crate) fn origins_at(&self, tag: TagId, elements: u32) -> Option<&[Option<u32>]> {
        self.origins.get(&(tag, elements)).map(|o| o.from.as_slice())
    }

    /// Element `from` of the block at `pair` takes slot `to`, the elements
    /// between shifting one: one write of their bytes and one undo step,
    /// the elements keeping their origins (a Save says it as a `move`
    /// line).
    pub fn move_element(
        &mut self,
        tag: TagId,
        pair: u32,
        layout: &Layout,
        from: u32,
        to: u32,
        label: &str,
    ) -> Result<(), String> {
        if let Some(why) = self.refusal(tag) {
            return Err(why.into());
        }
        let (n, _) = self.block(tag, pair, layout).ok_or("the list is outside the tag's address space")?;
        if from >= n || to >= n {
            return Err(format!("the list has {n} elements"));
        }
        if from == to {
            return Err("it is already there".into());
        }
        let mut order: Vec<u32> = (0..n).collect();
        let e = order.remove(from as usize);
        order.insert(to as usize, e);
        self.reorder(tag, pair, layout, &order, &format!("move {label} {from} to {to}"))
    }

    /// The elements of the block at `pair` in a new order (`order[k]` is
    /// the element that takes slot `k`): one write of the slots that
    /// change and one undo step (`label`), each element keeping its origin
    /// (a Save says it as `move` lines).
    pub fn reorder(&mut self, tag: TagId, pair: u32, layout: &Layout, order: &[u32], label: &str) -> Result<(), String> {
        if let Some(why) = self.refusal(tag) {
            return Err(why.into());
        }
        let (n, first) = self.block(tag, pair, layout).ok_or("the list is outside the tag's address space")?;
        let mut sorted = order.to_vec();
        sorted.sort_unstable();
        if !sorted.iter().copied().eq(0..n) {
            return Err(format!("a new order names each of the {n} elements once"));
        }
        // The slots that change: the order keeps every element outside
        // `lo..=hi` where it is, so the elements of those slots are theirs.
        let moved = |k: &usize| order[*k] as usize != *k;
        let (Some(lo), Some(hi)) = ((0..order.len()).find(moved), (0..order.len()).rfind(moved)) else {
            return Err("it is already there".into());
        };
        let size = layout.size;
        let at = first + lo as u32 * size;
        let len = (hi - lo + 1) as u32 * size;
        let before = self.read(tag, at, len).ok_or("the list is unreadable")?;
        let after: Vec<u8> = order[lo..=hi]
            .iter()
            .flat_map(|&i| &before[(i as usize - lo) * size as usize..][..size as usize])
            .copied()
            .collect();
        let region = self.check(tag, at, len)?;
        let old = self.origins.get(&(tag, first)).cloned();
        let mut list = match &old {
            Some(o) => o.from.clone(),
            None => (0..n).map(|j| self.element_origin(tag, first + j * size).ok()).collect(),
        };
        list.resize(n as usize, None);
        let new = Origins { size, from: order.iter().map(|&i| list[i as usize]).collect() };
        self.put((region, at), &after);
        self.follow_grown(tag, pair, layout);
        self.origins.insert((tag, first), new.clone());
        let step = Step {
            label: label.to_owned(),
            writes: vec![((region, at), before, after)],
            origins: vec![((tag, first), old, Some(new))],
            ..Step::default()
        };
        self.changed_tag_step(tag, &step);
        self.push_step(tag, step);
        self.sealed = true;
        self.shape_rev += 1;
        self.note_block_op(tag, pair, ListChange::Order(order.to_vec()));
        Ok(())
    }

    /// The draft's state of `tag`'s own bytes, for a checkpoint
    /// (`app/tag_checkpoint.rs`): its changed bytes and its lists' origins.
    pub(crate) fn snapshot(&self, tag: TagId) -> Option<TagSnapshot> {
        let l = self.loaded.as_ref()?;
        let t = self.tag(tag)?;
        let bytes = l
            .overlay
            .get(&t.region())
            .map(|o| {
                o.range(t.address..)
                    .take_while(|&(&a, _)| a - t.address < t.size)
                    .map(|(&a, &b)| (a, b))
                    .collect()
            })
            .unwrap_or_default();
        let origins = self
            .origins
            .iter()
            .filter(|((k, _), _)| *k == tag)
            .map(|(k, o)| (*k, o.clone()))
            .collect();
        Some(TagSnapshot { tag, bytes, origins })
    }

    /// The `len` bytes at `address` of the tag of `snap` as it has them.
    pub(crate) fn read_kept(&self, snap: &TagSnapshot, address: u32, len: u32) -> Option<Vec<u8>> {
        let mut out = self.read_source(snap.tag, address, len)?.to_vec();
        for (at, byte) in snap.bytes.range(address..address.checked_add(len)?) {
            out[(at - address) as usize] = *byte;
        }
        Some(out)
    }

    /// Put `tag`'s own bytes and origins back as `snap` had them, as one
    /// undo step named `label` (a checkpoint's **Restore**). `Ok(false)`
    /// when they are already so.
    pub(crate) fn restore(&mut self, snap: &TagSnapshot, label: &str) -> Result<bool, String> {
        let tag = snap.tag;
        let t = self.tag(tag).cloned().ok_or("no such tag")?;
        if let Some(why) = self.refusal(tag) {
            return Err(why.into());
        }
        let region = t.region();
        let l = self.loaded.as_ref().ok_or("no map is open")?;
        let now: BTreeMap<u32, u8> = l
            .overlay
            .get(&region)
            .map(|o| {
                o.range(t.address..)
                    .take_while(|&(&a, _)| a - t.address < t.size)
                    .map(|(&a, &b)| (a, b))
                    .collect()
            })
            .unwrap_or_default();
        let mut differ: Vec<u32> = now
            .keys()
            .chain(snap.bytes.keys())
            .copied()
            .filter(|a| now.get(a) != snap.bytes.get(a))
            .collect();
        differ.sort_unstable();
        differ.dedup();
        let mut step = Step {
            label: format!("restore {label}"),
            shape: true,
            ..Step::default()
        };
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for a in differ {
            match runs.last_mut() {
                Some((s, n)) if *s + *n == a => *n += 1,
                _ => runs.push((a, 1)),
            }
        }
        for (a, n) in runs {
            let before = self.read_in(region, a, n).ok_or("unreadable")?;
            let mut after = self.read_source(tag, a, n).ok_or("unreadable")?.to_vec();
            for (k, b) in after.iter_mut().enumerate() {
                if let Some(&s) = snap.bytes.get(&(a + k as u32)) {
                    *b = s;
                }
            }
            step.writes.push(((region, a), before, after));
        }
        let keys: std::collections::BTreeSet<(TagId, u32)> = self
            .origins
            .keys()
            .filter(|(k, _)| *k == tag)
            .chain(snap.origins.keys())
            .copied()
            .collect();
        for key in keys {
            let (old, new) = (self.origins.get(&key).cloned(), snap.origins.get(&key).cloned());
            if old != new {
                step.origins.push((key, old, new));
            }
        }
        if step.writes.is_empty() && step.origins.is_empty() {
            return Ok(false);
        }
        for (at, _, after) in &step.writes {
            self.put(*at, after);
        }
        for (key, _, after) in &step.origins {
            self.set_origins(*key, after.clone());
        }
        self.changed_tag_step(tag, &step);
        self.push_step(tag, step);
        self.sealed = true;
        self.shape_rev += 1;
        Ok(true)
    }
    /// Whether anything differs from the source.
    pub fn has_edits(&self) -> bool {
        self.loaded
            .as_ref()
            .is_some_and(|l| !l.overlay.is_empty() || !l.new_strings.is_empty())
    }

    pub(crate) fn source_string(&self, id: u32) -> bool {
        self.loaded.as_ref().is_some_and(|l| {
            tags::StringId(id)
                .resolve(&l.strings)
                .ok()
                .flatten()
                .is_some()
        })
    }

    /// The string of a string ID's value, if the map has it (or it was
    /// added).
    pub fn string(&self, value: u32) -> Option<&str> {
        let l = self.loaded.as_ref()?;
        if let Some(s) = tags::StringId(value).resolve(&l.strings).ok().flatten() {
            return Some(s);
        }
        let index = (value & 0x00ff_ffff) as usize;
        let s = l.new_strings.get(index.checked_sub(l.strings.len())?)?;
        (s.len() == (value >> 24) as usize).then_some(s.as_str())
    }
    /// The value of the string ID for `text`, if the map has the string
    /// (or it was added).
    pub fn string_id(&self, text: &str) -> Option<u32> {
        let l = self.loaded.as_ref()?;
        if let Some(v) = l.string_ids.get(text) {
            return Some(*v);
        }
        let k = l.new_strings.iter().position(|s| s == text)?;
        Some(((l.strings.len() + k) as u32) | (text.len() as u32) << 24)
    }
    /// The string IDs added, in order, after the map's own.
    pub fn new_strings(&self) -> &[String] {
        self.loaded.as_ref().map_or(&[], |l| &l.new_strings)
    }

    /// String IDs with their current names, including additions.
    pub(crate) fn string_names(&self) -> impl Iterator<Item = (&str, u32)> {
        self.loaded.iter().flat_map(|l| {
            let source = l.string_ids.iter().map(|(name, &id)| (name.as_str(), id));
            let added = l.new_strings.iter().enumerate().map(|(index, name)| {
                let id = (l.strings.len() + index) as u32 | (name.len() as u32) << 24;
                (name.as_str(), id)
            });
            source.chain(added)
        })
    }

    /// The same, with the index of the first: what a map that is read with
    /// the edits laid over it needs ([`map::Map::add_strings`]).
    pub(crate) fn strings_from(&self) -> (usize, Vec<String>) {
        self.loaded.as_ref().map_or_else(Default::default, |l| (l.strings.len(), l.new_strings.clone()))
    }

    /// The map's strings and those added that match `query`, best first,
    /// at most `limit` ([`strings::find`]): what a string ID box suggests
    /// and `tag.choices` lists. Empty with no map open.
    pub fn string_matches(&self, query: &str, limit: usize) -> strings::Found {
        let Some(l) = self.loaded.as_ref() else {
            return strings::Found::default();
        };
        let own = l.string_ids.iter().map(|(s, v)| (s.as_str(), *v, false));
        let added = l.new_strings.iter().enumerate().map(|(k, s)| {
            let v = ((l.strings.len() + k) as u32) | (s.len() as u32) << 24;
            (s.as_str(), v, true)
        });
        strings::find(own.chain(added), query, limit)
    }

    /// The value `text` would take as a new string ID (after the map's own
    /// and those added), or why it cannot be one: the map has it already,
    /// or [`strings::new_text_problem`]. What [`Self::set_string`] checks
    /// before it adds a string, and what the string ID box shows before
    /// **Add**.
    pub fn check_new_string(&self, text: &str) -> Result<u32, String> {
        let l = self.loaded.as_ref().ok_or("no scenario is open")?;
        if self.string_id(text).is_some() {
            return Err(format!("the map already has {text:?}"));
        }
        if let Some(why) = strings::new_text_problem(text, map::build::FIXED_STRING_SLOT) {
            return Err(why);
        }
        let index = l.strings.len() + l.new_strings.len();
        map::build::string_id(index, text).map_err(|e| e.to_string())
    }

    /// Add `text` to the map's strings with no field using it yet, as one
    /// undo step of no tag's.
    pub(crate) fn add_string(&mut self, text: &str) -> Result<u32, String> {
        let value = self.check_new_string(text)?;
        self.loaded.as_mut().ok_or("no scenario is open")?.new_strings.push(text.to_owned());
        self.rev += 1;
        let step = Step {
            label: format!("new name {text:?}"),
            strings: vec![text.to_owned()],
            serial: self.next_step(),
            ..Step::default()
        };
        self.changed_step(&step);
        self.undo.push(step);
        self.forget_redo_against_last();
        self.sealed = true;
        Ok(value)
    }

    /// Set the string ID field at `address` to `text`, as one undo step.
    /// A string the map lacks is added after its own (saved with the map:
    /// `MapEditor::add_string`); undoing the step takes it back.
    pub fn set_string(
        &mut self,
        tag: TagId,
        address: u32,
        text: &str,
        label: &str,
    ) -> Result<(), String> {
        let (value, new) = match self.string_id(text) {
            Some(v) => (v, false),
            None => (self.check_new_string(text)?, true),
        };
        let region = self.check(tag, address, 4)?;
        let at = (region, address);
        let after = value.to_le_bytes().to_vec();
        let before = self.read_in(region, address, 4).expect("checked");
        if before == after && !new {
            return Ok(());
        }
        self.put(at, &after);
        let mut step = Step {
            label: format!("set {label}"),
            writes: vec![(at, before, after)],
            ..Step::default()
        };
        if new {
            step.label = format!("set {label} (new string {text:?})");
            step.strings.push(text.to_owned());
            if let Some(l) = self.loaded.as_mut() {
                l.new_strings.push(text.to_owned());
            }
            self.rev += 1;
        }
        self.changed_tag_step(tag, &step);
        self.push_step(tag, step);
        self.sealed = true;
        Ok(())
    }

    /// Whether a tag of `group` fits a reference allowing `groups` (empty:
    /// any): its group or a parent of it.
    pub fn fits(&self, group: FourCC, groups: &[FourCC]) -> bool {
        if groups.is_empty() || groups.contains(&group) {
            return true;
        }
        let Some(l) = self.loaded.as_ref() else {
            return false;
        };
        l.parents
            .get(&group)
            .is_some_and(|p| p.iter().flatten().any(|g| groups.contains(g)))
    }

    /// `group: name` of a datum, `none` for null.
    pub fn tag_label(&self, id: u32) -> String {
        if id == u32::MAX {
            return "none".into();
        }
        match self.tag(TagId(id)) {
            Some(t) => {
                let name = if super::tag_api::path_leaf(&t.name).is_none() {
                    super::tag_api::display_name(self, t.id)
                } else {
                    t.name.clone()
                };
                format!("{}: {name}", tags::defs::fourcc_text(t.group))
            }
            None => format!("missing {id:#010x}"),
        }
    }
}

#[cfg(test)]
mod order_tests {
    use super::*;

    fn step(tag: u32, at: u32, len: usize) -> Step {
        Step {
            label: format!("step of {tag}"),
            writes: vec![((Region::Metadata, at), vec![0; len], vec![1; len])],
            tag: Some(TagId(tag)),
            ..Step::default()
        }
    }

    /// Steps of two tags may be undone out of order only when neither
    /// writes the other's bytes and they do not both add strings.
    #[test]
    fn steps_conflict_on_shared_bytes_or_two_new_strings() {
        assert!(conflicts(&step(1, 0x10, 4), &step(2, 0x12, 4)));
        assert!(!conflicts(&step(1, 0x10, 4), &step(2, 0x14, 4)));
        let space = AddressSpace {
            virtual_base: 0,
            file_offset: 0x100,
            size: 0x100,
        };
        let bsp = Step {
            writes: vec![((Region::Bsp(space), 0x10), vec![0; 4], vec![1; 4])],
            ..step(2, 0x10, 4)
        };
        assert!(!conflicts(&step(1, 0x10, 4), &bsp), "another region");
        let mut a = step(1, 0x10, 4);
        a.strings.push("a".into());
        let mut b = step(2, 0x40, 4);
        b.strings.push("b".into());
        assert!(conflicts(&a, &b));
        assert!(!conflicts(&a, &step(2, 0x40, 4)));
    }

    /// A tag's undo under a later step that writes its bytes is refused,
    /// naming that step; so is a redo over an earlier step still undone.
    #[test]
    fn an_out_of_order_step_over_the_same_bytes_is_refused() {
        let mut doc = TagDoc::default();
        assert_eq!(doc.undo_tag(TagId(1)), Ok(None));
        doc.undo.push(step(1, 0x10, 4));
        doc.undo.push(step(2, 0x12, 4));
        assert!(
            doc.step_serial(TagId(1)).is_some() && doc.step_serial(TagId(2)).is_some(),
            "both tags have a step not undone"
        );
        let e = doc.undo_tag(TagId(1)).unwrap_err();
        assert!(e.contains("step of 2"), "{e}");
        assert_eq!(doc.undo.len(), 2, "nothing undone");

        let mut doc = TagDoc::default();
        // Undone in order: the later step first.
        doc.redo.push(step(2, 0x12, 4));
        doc.redo.push(step(1, 0x10, 4));
        let e = doc.redo_tag(TagId(2)).unwrap_err();
        assert!(e.contains("step of 1"), "{e}");
        assert!(
            doc.redo_serial(TagId(2)).is_some() && doc.step_serial(TagId(2)).is_none(),
            "tag 2's step is still undone"
        );
    }
}

/// The form's block commands and the bring-in, on the invented weapon of
/// `app/tag_tests.rs`: two parts (the kit with value 7; none with 9) in a
/// block with room for two.
#[cfg(test)]
mod form_tests {
    use super::*;
    use crate::app::{Action, App, tag_api, tag_tests};
    use serde_json::{Value, json};

    struct Temp(std::path::PathBuf);
    impl Temp {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("h2studio-form-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn block(app: &mut App, op: BlockOp) -> Result<(), String> {
        let action = tag_api::block(&app.tags, tag_tests::weap_id(), "parts", op)?;
        app.dispatch(Action::Tag(action));
        Ok(())
    }

    fn values(app: &App) -> Vec<Value> {
        let fields = tag_api::read_tag(&app.tags, tag_tests::weap_id()).unwrap()["fields"].clone();
        fields["parts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["value"].clone())
            .collect()
    }

    /// Insert puts a blank element at the index and moves the rest up;
    /// the count is a place too (an append); past it there is none.
    #[test]
    fn insert_puts_a_blank_element_at_the_index() {
        let t = Temp::new("insert");
        let (mut app, ..) = tag_tests::app(&t.0);
        // Full: no room to insert.
        assert_eq!(block(&mut app, BlockOp::Insert(0)), Err(GROWTH_REFUSAL.into()));
        block(&mut app, BlockOp::Remove(1)).unwrap();
        assert_eq!(values(&app), [json!(7)]);
        assert_eq!(block(&mut app, BlockOp::Insert(2)), Err("no such element".into()));
        block(&mut app, BlockOp::Insert(0)).unwrap();
        assert_eq!(values(&app), [json!(0), json!(7)]);
        let fields = tag_api::read_tag(&app.tags, tag_tests::weap_id()).unwrap()["fields"].clone();
        assert_eq!(fields["parts"][0]["item"], json!(null), "a blank reference names no tag");
        // One undo step: the element is gone and the kit is first again.
        app.dispatch(Action::Undo);
        assert_eq!(values(&app), [json!(7)]);
        block(&mut app, BlockOp::Insert(1)).unwrap();
        assert_eq!(values(&app), [json!(7), json!(0)], "the count appends");
        app.dispatch(Action::Undo);
        app.dispatch(Action::Undo);
        assert_eq!(values(&app), [json!(7), json!(9)]);
        assert!(app.tags.patches().is_empty(), "{:x?}", app.tags.patches());
    }

    /// A full block grows for an insert while growth is allowed, the new
    /// element in its place among the copied ones.
    #[test]
    fn insert_grows_a_full_block_when_allowed() {
        let t = Temp::new("insert-grow");
        let (mut app, ..) =
            tag_tests::app_with_registry(&t.0, tag_tests::map_at_end(), tag_tests::registry());
        app.dispatch(Action::SetAllowGrowth(true));
        block(&mut app, BlockOp::Insert(1)).unwrap();
        assert_eq!(values(&app), [json!(7), json!(0), json!(9)]);
        assert_eq!(app.tags.capacity(tag_tests::weap_id(), tag_tests::WEAP + 8), 4);
        app.dispatch(Action::Undo);
        assert_eq!(values(&app), [json!(7), json!(9)]);
    }

    /// Delete all empties the list in one undo step and keeps its room;
    /// an empty list has nothing to delete.
    #[test]
    fn delete_all_empties_the_list_and_keeps_its_room() {
        let t = Temp::new("clear");
        let (mut app, ..) = tag_tests::app(&t.0);
        let weap = tag_tests::weap_id();
        block(&mut app, BlockOp::Clear).unwrap();
        assert!(values(&app).is_empty());
        assert_eq!(app.tags.capacity(weap, tag_tests::WEAP + 8), 2);
        assert_eq!(block(&mut app, BlockOp::Clear), Err(ALREADY_EMPTY.into()));
        // The room the source had takes two new elements, not a third.
        block(&mut app, BlockOp::Add).unwrap();
        block(&mut app, BlockOp::Add).unwrap();
        assert_eq!(values(&app), [json!(0), json!(0)]);
        assert_eq!(block(&mut app, BlockOp::Add), Err(GROWTH_REFUSAL.into()));
        app.dispatch(Action::Undo);
        app.dispatch(Action::Undo);
        assert!(values(&app).is_empty());
        app.dispatch(Action::Undo);
        assert_eq!(values(&app), [json!(7), json!(9)], "one step brings both back");
        assert!(app.tags.patches().is_empty(), "{:x?}", app.tags.patches());
    }

    /// The first edit of a disc tag brings it into the project, a field
    /// write or a block command alike; an undo to the disc's bytes takes
    /// it out, and a redo brings it back. Other tags stay the disc's.
    #[test]
    fn the_first_edit_brings_a_disc_tag_into_the_project() {
        let t = Temp::new("bring-in");
        let (mut app, ..) = tag_tests::app(&t.0);
        let weap = tag_tests::weap_id();
        let kit = scenario_edit::fixture::id(3);
        assert!(!app.tags.in_project(weap), "as the disc ships it");
        let set = tag_api::set_field(&app.tags, weap, "speed", &json!(4.0)).unwrap();
        app.dispatch(Action::Tag(set));
        assert!(app.tags.in_project(weap));
        assert!(!app.tags.in_project(kit), "an untouched tag stays the disc's");
        app.dispatch(Action::Undo);
        assert!(!app.tags.in_project(weap), "back to the disc's bytes");
        app.dispatch(Action::Redo);
        assert!(app.tags.in_project(weap));
        app.dispatch(Action::Undo);
        block(&mut app, BlockOp::Remove(0)).unwrap();
        assert!(app.tags.in_project(weap), "a block command brings it in too");
    }

    /// Reset to file value and the changed mark follow each element across
    /// a removal, an insert and their undo and redo: an element that moved
    /// to another slot keeps its own file value, and a new element has
    /// none.
    #[test]
    fn reset_and_the_changed_mark_follow_the_element_across_list_edits() {
        let t = Temp::new("reset-identity");
        let (mut app, ..) = tag_tests::app(&t.0);
        let weap = tag_tests::weap_id();
        let reset = |app: &App, path: &str| tag_api::reset(&app.tags, weap, path);
        let set = |app: &mut App, path: &str, v: i64| {
            let a = tag_api::set_field(&app.tags, weap, path, &json!(v)).unwrap();
            app.dispatch(Action::Tag(a));
            app.dispatch(Action::Tag(TagAction::Seal));
        };
        assert_eq!(values(&app), [json!(7), json!(9)]);
        // A (7) goes; B (9) moves into its slot with its own file value.
        block(&mut app, BlockOp::Remove(0)).unwrap();
        assert_eq!(values(&app), [json!(9)]);
        assert_eq!(reset(&app, "parts[0].value"), Ok(None), "B is as the file has it");
        assert_eq!(crate::fields::row::unsaved(&app.tags, weap), Some(1), "only the count changed");
        set(&mut app, "parts[0].value", 5);
        let back = reset(&app, "parts[0].value").unwrap().expect("B changed");
        app.dispatch(Action::Tag(back));
        assert_eq!(values(&app), [json!(9)], "B's own value, not A's");
        // A blank element before B: B moves up, the new one has no file value.
        block(&mut app, BlockOp::Insert(0)).unwrap();
        assert_eq!(values(&app), [json!(0), json!(9)]);
        assert_eq!(reset(&app, "parts[0].value"), Err(NEW_ELEMENT.into()));
        assert_eq!(reset(&app, "parts[1].value"), Ok(None));
        // Undo the insert, the reset, the set and the removal: each element
        // is back where the file has it.
        for _ in 0..4 {
            app.dispatch(Action::Undo);
        }
        assert_eq!(values(&app), [json!(7), json!(9)]);
        assert_eq!(reset(&app, "parts[0].value"), Ok(None));
        assert_eq!(reset(&app, "parts[1].value"), Ok(None));
        // Redo the removal: B is in slot 0 again with its own file value.
        app.dispatch(Action::Redo);
        assert_eq!(values(&app), [json!(9)]);
        set(&mut app, "parts[0].value", 3);
        let back = reset(&app, "parts[0].value").unwrap().expect("B changed");
        app.dispatch(Action::Tag(back));
        assert_eq!(values(&app), [json!(9)]);
    }
}
