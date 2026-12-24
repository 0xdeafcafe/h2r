//! The first-person draw's items: what `0x0003fdf0` builds before its
//! layer draws, for its arms and weapon (docs/engine/native-render/objects/native-objects.md,
//! "First person").
//!
//! Each call of `0x0003fdf0` (argument 0 and argument 1) rebuilds them,
//! with the same steps:
//!
//! 1. The prologue (`0x0003fdf0`..`0x0003fe3d`): the sorted list's mark
//!    `[0x004b6284]` takes its count `[0x004b6280]`; scene list 0
//!    (`0x004c1a48`) saves its layers at `+0x10`, clears them, and starts
//!    its first item at its count.
//! 2. The first-person effects `0x00174220` (argument 1),
//!    [`super::first_person_effects`]: they can append sorted entries, so
//!    [`records`] reads the sorted list after them.
//! 3. The record loop (`0x0003fe60`..`0x0003ff93`): each record index in
//!    `0x004c8740` (`[0x0050943c]` of them) that passes the filters
//!    ([`super::items::selected`], with the mode's filter) has its
//!    parts made by `0x000449e0` (the record's geometry), `0x00045ce0`
//!    (the part's material and centre into a scratch), `0x000460d0` (the
//!    part's subparts against the record's mask) and `0x00041040` (the
//!    part's items).
//!
//! `0x00041040` in kind 0 appends one item per part to list 0 (the
//! chooser `0x00040de0` answers list 0 for kind 0; the second-list append
//! at `0x000412e9` is only for a light's kind), and a part whose layers
//! hold bit 15 also takes an entry of the sorted list (`0x0001e2d0`,
//! filled at `0x00041390`..`0x00041474`).
//!
//! [`make`] reads only and returns the guest's writes ([`Writes`]) in the
//! guest's order, with what it appended ([`Made`]). The first person's
//! records are objects' records (`+4` the render model): a structure
//! record, a shader reached through a virtual call, a level table with no
//! levels or a record with no node matrices is a [`Refusal`], and the
//! caller leaves the call to the guest.

use super::guest::NONE;
pub use super::items::LodScales;
use super::items::{ALPHA_SCALE, List, Lod, PART, Subparts, part_visible, record_at, selected};
use super::{Refusal, Result, Writes};
use crate::light_constants::constant::ONE;
use guest_layout::memory::GuestMemory;
use guest_layout::tags::tag_data_raw;
use sim_tags::generated::layout::{Mode, ModeMaterials, ModeSections, Shad};

/// The record indices the first person draws (`u16`, `0xffff` none).
pub const RECORDS: u32 = 0x004c_8740;
/// How many of [`RECORDS`].
pub const RECORD_COUNT: u32 = 0x0050_943c;
/// Scene list 0's header, which the first person's items join.
pub const LIST: u32 = super::items::LISTS;
/// List 0's layers saved by the prologue, restored by the epilogue.
pub const SAVED_LAYERS: u32 = LIST + 0x10;
/// The sorted list: its count, the mark the first person takes, the
/// pointer to its entries, each [`SORTED_ENTRY`] bytes, at most
/// [`SORTED_CAPACITY`].
pub const SORTED_COUNT: u32 = 0x004b_6280;
pub const SORTED_MARK: u32 = 0x004b_6284;
pub const SORTED_ENTRIES: u32 = 0x004b_6288;
pub const SORTED_ENTRY: u32 = 0x70;
pub const SORTED_CAPACITY: u32 = 0x400;
/// A sorted geometry entry's draw (`0x00041020`).
pub const SORTED_DRAW: u32 = 0x0004_1020;
/// The view's position and forward vector the sorted depth is taken
/// along (`0x00041390`).
pub const VIEW_POSITION: u32 = 0x0048_5618;
pub const VIEW_FORWARD: u32 = 0x0048_5624;
pub use super::items::SCREEN_SCALE;

/// The view globals the item build reads: the screen scale a part's pixel
/// size takes ([`SCREEN_SCALE`]) and the position and forward vector the
/// sorted depth is taken along ([`VIEW_POSITION`], [`VIEW_FORWARD`]), the
/// camouflage handler's state ([`Camo`]) and the shader LOD chooser's
/// inputs ([`LodScales`]). The world objects' walk
/// takes them from the view's published record
/// (`frame_scene::ViewRecord::items`); every other walk reads them where
/// the guest keeps them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ItemView {
    pub screen_scale: f32,
    pub position: [f32; 3],
    pub forward: [f32; 3],
    pub camo: Camo,
    pub lod: LodScales,
}

/// The camouflage handler's state (`0x00041cc0`..`0x00041d02`): the sample
/// index ([`CAMO_INDEX`], `-1` none), its off byte ([`CAMO_OFF`]) and two
/// strengths ([`CAMO_STRENGTHS`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Camo {
    pub index: u32,
    pub off: u8,
    pub strengths: [f32; 2],
}

/// The node matrices a record's `+8` offsets into (`0x0001d6b0`).
pub const NODE_MATRICES: u32 = 0x0048_7b1c;
/// The scale of a record's depth bias (`0x00045efc`).
pub const BIAS_SCALE: u32 = 0x0045_dc70;

const PIXEL_SIZES: u32 = 0x004c_0b84;
const ATTACHMENT_BYTES: u32 = 0x004c_0ed6;
const OVERRIDES: u32 = 0x004c_1228;

/// The record filter of mode `eax` (`0x0003fdfe`..`0x0003fe21`).
pub fn filter(mode: u32) -> u32 {
    match mode {
        0 => u32::MAX,
        2 => 0x10,
        _ => 0x20,
    }
}

/// What `0x00045ce0` leaves in the scratch for an object's part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scratch {
    /// `+0`: the material's shader.
    pub shader: u32,
    /// `+4`: the part's centre (its node's translation).
    pub centre: [f32; 3],
    /// `+0x10`: the record's depth bias.
    pub bias: f32,
    /// `+0x28`: the part's size, or 1.
    pub size: f32,
}

/// One part's appends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Made {
    /// The record index and the part.
    pub record: u16,
    pub part: u32,
    /// The list-0 item's index, when appended (not when the list is full
    /// or the part has no layer).
    pub item: Option<u32>,
    /// The sorted entry's index, for a part with layer 15.
    pub sorted: Option<u32>,
    pub shader: u32,
    /// The shader's level of detail the part draws at (`0x0001bf50`), the
    /// list item's byte `+0x15`.
    pub level: u32,
    pub layers: u32,
    /// What the sorted entry is keyed by, for a part with layer 15.
    pub key: Option<SortedKey>,
}

/// A sorted geometry entry's key as `0x00041390`..`0x00041474` writes
/// it: `+0` the class (`0x00040e10` on the shader's flags `+0x16`), `+4`
/// the view depth (the part's centre along the view's forward vector,
/// negated, less the record's depth bias) and `+0x64` the centre. The
/// tie word `+8` is 0 and no plane is set (`+0xc` 0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SortedKey {
    pub class: u32,
    pub depth: f32,
    pub centre: [f32; 3],
}

/// A part whose material is a native family's ([`ModelPart::native`]),
/// as the walk hands it over: where it is and what its sorted key is made
/// from, read from the record and the model, never from the shader.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Native {
    pub record: u16,
    pub part: u32,
    /// The material's shader datum (`mode` material `+0xc`), unread.
    pub shader: u32,
    /// The part's centre (its node's translation) and the record's depth
    /// bias, as a sorted entry's key takes them (`0x00041390`).
    pub centre: [f32; 3],
    pub bias: f32,
    /// The view depth a sorted entry of the part would take: the centre
    /// along the view's forward, negated, less the bias (the same sum as
    /// [`SortedKey::depth`]).
    pub depth: f32,
}

/// A record (`part` none) or a part the record loop left out, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    pub record: u16,
    pub part: Option<u32>,
    pub why: String,
}

/// What one call builds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Items {
    pub writes: Writes,
    pub made: Vec<Made>,
    /// The records and parts the loop left out, each with its cause.
    pub skipped: Vec<Skipped>,
    /// The parts of a native family's material ([`ModelPart::native`]):
    /// no item, no sorted entry, no shader read; the family draws them.
    pub native: Vec<Native>,
    /// List 0's layers after the loop: the layers the call can draw.
    pub layers: u32,
}

/// Fields used by the item and draw walks from a model's 0x48-byte part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelPart {
    pub kind: u16,
    pub flags: u16,
    pub material: u16,
    pub first_subpart: i16,
    pub subpart_count: i16,
    /// Float bits at +0x2c, before the non-positive size rule.
    pub size: u32,
    /// The part's material names a shader of a native family (a Halo 1
    /// group, `tags_material::Drawn::Halo1`), as the loader that mounted
    /// it decided by the tag's group: the walk never reads that shader as
    /// a `shad` (its levels, layers or flags) and hands the part to the
    /// family instead ([`Items::native`];
    /// docs/engine/native-render/h1-shaders.md, "Objects in the frame").
    pub native: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SectionParts {
    pub parts: Vec<ModelPart>,
    pub has_subparts: bool,
    /// The section's subparts as `(first index, index count)`, in disc
    /// order: what a part's visible subparts span.
    pub subparts: Vec<(u16, u16)>,
}

/// Model datum, then section index. Mounted parts retain disc order,
/// including the undrawn kinds, so item and subpart indices stay retail's.
pub type MountedParts = std::collections::HashMap<u32, Vec<SectionParts>>;

enum Parts<'a> {
    Resident { base: u32, count: u32 },
    Mounted(&'a [ModelPart]),
}

impl Parts<'_> {
    fn len(&self) -> usize {
        match self {
            Self::Resident { count, .. } => *count as usize,
            Self::Mounted(parts) => parts.len(),
        }
    }

    fn part(&self, index: usize) -> Part {
        match self {
            Self::Resident { base, .. } => Part::Resident(base.wrapping_add(index as u32 * PART)),
            Self::Mounted(parts) => Part::Mounted(parts[index]),
        }
    }
}

#[derive(Clone, Copy)]
enum Part {
    Resident(u32),
    Mounted(ModelPart),
}

impl Part {
    fn size(self, m: &dyn GuestMemory) -> Result<f32> {
        Ok(match self {
            Self::Resident(at) => m.f32(at.wrapping_add(0x2c))?,
            Self::Mounted(p) => f32::from_bits(p.size),
        })
    }

    fn material(self, m: &dyn GuestMemory) -> Result<u16> {
        Ok(match self {
            Self::Resident(at) => m.u16(at.wrapping_add(4))?,
            Self::Mounted(p) => p.material,
        })
    }

    fn kind(self, m: &dyn GuestMemory) -> Result<u16> {
        Ok(match self {
            Self::Resident(at) => m.u16(at)?,
            Self::Mounted(p) => p.kind,
        })
    }

    /// Whether the family draws the part ([`ModelPart::native`]). A part
    /// of the guest's geometry cache never is: one_frame never fills that
    /// cache, so no model the native loader mounted is read from it.
    fn native(self) -> bool {
        matches!(self, Self::Mounted(p) if p.native)
    }

    fn subparts(self) -> Subparts {
        match self {
            Self::Resident(at) => Subparts::Resident(at),
            Self::Mounted(p) => Subparts::Mounted { first: p.first_subpart, count: p.subpart_count },
        }
    }
}

/// Reload the section table at each use, including the per-part node lookup.
fn model_section(m: &dyn GuestMemory, model: Mode, index: u32) -> Result<ModeSections> {
    let sections = m.u32(model.addr_of(Mode::SECTIONS))?;
    Ok(ModeSections::at(sections.wrapping_add(index * ModeSections::SIZE)))
}

/// `0x000449e0` (DL 0). Native views own their section data in the
/// mounted model. Retail stores a pointer to that data at section +0x34.
fn geometry<'a>(m: &dyn GuestMemory, record: u32, mounted: Option<Mounted<'_, 'a>>) -> Result<Option<(Mode, Parts<'a>)>> {
    let model = m.u32(record + 4)?;
    if model == NONE {
        return Err(Refusal::Unsupported);
    }
    let definition = Mode::at(tag_data_raw(m, model)?);
    let index = (m.u32(record + 0xc)? >> 9) & 0x1ff;
    let parts = if let Some(mounted) = mounted {
        let sections = match mounted {
            Mounted::Map(map) => map.get(&model).map(Vec::as_slice).ok_or(Refusal::Layout)?,
            // A model the caller has not mounted gives the record no
            // parts; the caller names the model (its coverage gap).
            Mounted::By(of) => match of(model) {
                Some(sections) => sections,
                None => return Ok(None),
            },
        };
        let section = sections.get(index as usize).ok_or(Refusal::Layout)?;
        if section.parts.len() > 0x1_0000 {
            return Err(Refusal::Unsupported);
        }
        Parts::Mounted(&section.parts)
    } else {
        let section = model_section(m, definition, index)?;
        let geometry = m.u32(section.addr_of(ModeSections::RUNTIME_SECTION_DATA))?;
        if geometry == 0 {
            return Ok(None);
        }
        let count = m.i32(geometry)?.max(0) as u32;
        if count > 0x1_0000 {
            return Err(Refusal::Unsupported);
        }
        Parts::Resident { base: m.u32(geometry.wrapping_add(4))?, count }
    };
    Ok(Some((definition, parts)))
}

/// `0x00045ce0` for an object's part: the scratch, or
/// `None` when the part is not drawn (section `0xff`).
fn material(m: &dyn GuestMemory, record: u32, definition: Mode, part: Part, kind: u32) -> Result<Option<Scratch>> {
    let size = part.size(m)?;
    // `comiss`, `jbe`: zero, negative or NaN take the image's 1.
    let size = if size > 0.0 { size } else { m.f32(ONE)? };
    let number = part.material(m)? as i16 as i32 as u32;
    let materials = m.u32(definition.addr_of(Mode::MATERIALS))?;
    let material = materials.wrapping_add(number.wrapping_mul(ModeMaterials::SIZE));
    let shader = m.u32(ModeMaterials::SHADER.at(material))?;
    let section = (m.u32(record + 0xc)? >> 9) & 0x1ff;
    if section == 0xff {
        return Ok(None);
    }
    let section = model_section(m, definition, section)?;
    // `0x0001d6b0`: none for -1 or a negative offset, and the guest then
    // reads near zero.
    let offset = m.u32(record + 8)?;
    if offset as i32 <= -1 {
        return Err(Refusal::Unsupported);
    }
    let nodes = NODE_MATRICES.wrapping_add(offset & 0x0fff_ffff);
    let node = m.u16(section.addr_of(ModeSections::RIGID_NODE_INDEX))?;
    let matrix = if node == 0xffff {
        nodes.wrapping_add(0x44)
    } else {
        let node = if m.u8(definition.addr_of(Mode::FLAGS))? & 4 != 0 {
            let remap = nodes.wrapping_add(4).wrapping_add((kind as u16 as i16 as i32 as u32).wrapping_mul(4));
            m.u16(remap)? as i16 as i32 as u32
        } else {
            node as i16 as i32 as u32
        };
        nodes.wrapping_add(node.wrapping_mul(0x30)).wrapping_add(0x44)
    };
    let centre = [
        m.f32(matrix.wrapping_add(0xc))?,
        m.f32(matrix.wrapping_add(0x1c))?,
        m.f32(matrix.wrapping_add(0x2c))?,
    ];
    let packed = m.u8(record + 0x1b)? & 0xf;
    let bias = if packed != 0 {
        (i32::from(packed) - 5) as f32 * m.f32(BIAS_SCALE)?
    } else {
        0.0
    };
    Ok(Some(Scratch { shader, centre, bias, size }))
}

/// The sorted entry's class, `0x00040e10` on the shader's flags `+0x16`
/// (DL bit 0, CL bit 1, `0x000413cd`..`0x000413d8`).
fn sorted_class(flags: u8) -> u32 {
    match (flags & 1 != 0, flags & 2 != 0) {
        (false, false) => 3,
        (false, true) => 2,
        (true, false) => 1,
        (true, true) => 0,
    }
}

/// The prologue's writes (`0x0003fdf0`..`0x0003fe3d`): the sorted list's
/// mark takes its count, list 0 saves its layers, clears them and starts
/// its first item at its count.
pub fn prologue(m: &dyn GuestMemory) -> Result<Writes> {
    let mut out = Writes::new();
    out.word(SORTED_MARK, m.u32(SORTED_COUNT)?);
    let list = List::read(m, 0)?;
    out.word(SAVED_LAYERS, list.layers);
    out.word(LIST + 8, 0);
    out.word(LIST + 0xc, list.count as u32);
    Ok(out)
}

/// The writes and appends of one call of `0x0003fdf0` with EAX `mode`,
/// up to its layer draws, where the first-person effects `0x00174220`
/// change nothing: the prologue ([`prologue`]) and the record loop.
pub fn make(m: &dyn GuestMemory, mode: u32) -> Result<Items> {
    let writes = prologue(m)?;
    let mut list = List::read(m, 0)?;
    list.layers = 0;
    let lists = Lists::Guest { list, sorted_at: m.u32(SORTED_ENTRIES)? };
    record_loop(m, mode, writes, lists, m.u32(SORTED_COUNT)?, None, None)
}

/// Where the record loop appends its items and sorted entries.
enum Lists {
    /// The guest's scene list 0 ([`LIST`]) as it stands and the sorted
    /// list's entries ([`SORTED_ENTRIES`]): the appends are writes there.
    Guest { list: List, sorted_at: u32 },
    /// The world objects' walk's own: no scene list and no sorted list in
    /// guest memory. A part's draw is its [`Made`] (no list item, its
    /// sorted entry counted from 0 and keyed, never written), and the
    /// loop's layers are those of the parts a list would take.
    Own,
}


/// The record loop's writes and appends (`0x0003fe48`..`0x0003ff93`),
/// after the prologue's writes and the first-person effects
/// (`super::first_person_effects`) are in memory: list 0 and the sorted
/// list as they left them.
pub fn records(m: &dyn GuestMemory, mode: u32) -> Result<Items> {
    record_loop(m, mode, Writes::new(), Lists::Guest { list: List::read(m, 0)?, sorted_at: m.u32(SORTED_ENTRIES)? }, m.u32(SORTED_COUNT)?, None, None)
}

/// The same item walk using the native renderer's mounted section parts.
pub fn mounted_records(m: &dyn GuestMemory, mode: u32, mounted: &MountedParts) -> Result<Items> {
    record_loop(m, mode, Writes::new(), Lists::Guest { list: List::read(m, 0)?, sorted_at: m.u32(SORTED_ENTRIES)? }, m.u32(SORTED_COUNT)?, Some(Mounted::Map(mounted)), None)
}

/// [`mounted_records`] with each model's sections from `of` (by model
/// datum): the world objects' walk (`native_scene_lists::frame_models`),
/// whose models one_frame mounts and never makes resident in the guest's
/// geometry cache. A model `of` does not hold makes no items. `view`: the
/// view's globals as the walk publishes them; `None` reads the guest's.
///
/// The walk keeps its own lists ([`Lists::Own`]): it never reads or
/// writes scene list 0 (`0x004c1a48`), the sorted list's count
/// (`0x004b6280`) or its entries (`[0x004b6288]`). What the guest left in
/// them changes no part, layer or key the walk answers: a list item's
/// index and the entries' addresses are the guest's draw's alone, and
/// the walk's draws are its parts.
pub fn mounted_records_by<'a>(
    m: &dyn GuestMemory,
    mode: u32,
    of: &(dyn Fn(u32) -> Option<&'a [SectionParts]> + 'a),
    view: Option<ItemView>,
) -> Result<Items> {
    record_loop(m, mode, Writes::new(), Lists::Own, 0, Some(Mounted::By(of)), view)
}

/// The group data of the record writer (`0x004c152c`, `0x24` a group): its
/// `+0x20` holds the group's cookie (1 camouflage, 3 hologram).
const GROUP_DATA: u32 = 0x004c_152c;
const GROUP_STRIDE: u32 = 0x24;
/// The group `0x00044ac0` walks (the main view's records).
const MAIN_GROUP: u32 = 0x1f;
/// The camouflage handler's state (`0x00041cc0`..`0x00041d02`): the
/// sample index (`-1` none), its off byte, two strengths and the
/// threshold that lifts the second camouflage layer in.
pub const CAMO_INDEX: u32 = 0x004b_9f5c;
pub const CAMO_OFF: u32 = 0x004b_9f88;
pub const CAMO_STRENGTHS: [u32; 2] = [0x004b_9f78, 0x004b_9f7c];
const CAMO_THRESHOLD: u32 = 0x0045_dbd8;
/// The layer masks `0x00041cc0` hands `0x00044c90` per camouflage group:
/// the part's layers keep `and` and gain `or` (`0x0003b9d0`), by whether the
/// record's lighting byte `+0x76` is `0xff`.
const CAMO_LAYERS_UNSET: (u32, u32) = (0x8000, 0x4_0000);
const CAMO_AND: u32 = 0x0011_818e;
const CAMO_OR_ONE: u32 = 0x4_0000;
const CAMO_OR_BOTH: u32 = 0xc_0000;

/// The bits the hologram handler `0x000423c0` adds to the builder's filter
/// (`or esi, 0xffffffcf`, `0x000423dd`): every bit but 4 and 5 is set, which
/// includes bit 0, the one a record needs (`0x00044d04`), so the mode's
/// filter never rejects a hologram's record.
const HOLOGRAM_FILTER_OR: u32 = 0xffff_ffcf;

/// How a record's parts are made: the main view's walk (`0x00044ac0`), a
/// camouflage group's (`0x00044c90` as `0x00041cc0` calls it) or a
/// hologram group's (`0x00044c90` as `0x000423c0` calls it).
#[derive(Clone, Copy)]
enum Walk {
    Main,
    Camouflage,
    Hologram,
}

/// The walk the record's group has (`0x00044c90`'s selector is the group;
/// the cookie names the handler that calls it: 1 `0x00041cc0`, 3
/// `0x000423c0`). A group of another cookie is not walked here.
fn walk_of(m: &dyn GuestMemory, record: u32, filter: u32) -> Result<std::result::Result<Walk, String>> {
    let flags = m.u32(record)?;
    let packed = m.u32(record + 0xc)?;
    let group = (packed >> 4) & 0x1f;
    let cookie = if group == MAIN_GROUP {
        None
    } else {
        Some(m.u32(GROUP_DATA.wrapping_add(group * GROUP_STRIDE).wrapping_add(0x20))?)
    };
    // The hologram handler widens the filter it hands 0x00044c90.
    let filter = if cookie == Some(3) { filter | HOLOGRAM_FILTER_OR } else { filter };
    if flags & filter & 0x1f_ffff == 0 {
        return Ok(Err(format!("record flags {flags:#x} hold none of the walk's {filter:#x}")));
    }
    if flags & 1 == 0 {
        return Ok(Err(format!("record flags {flags:#x} have bit 0 clear")));
    }
    if m.u8(record + 0x1a)? == 0 {
        return Ok(Err("record fade byte is 0".to_owned()));
    }
    Ok(match cookie {
        None => Ok(Walk::Main),
        Some(1) => Ok(Walk::Camouflage),
        Some(3) => Ok(Walk::Hologram),
        Some(cookie) => Err(format!("group {group} has cookie {cookie:#x}: no walk of it is ported (1 is camouflage, 3 hologram)")),
    })
}

/// The groups' count (`0x004c19ac`) and the constant `0x0045dbbc` (one half)
/// the entry's centre is scaled by.
const GROUP_COUNT: u32 = 0x004c_19ac;
const HALF: u32 = 0x0045_dbbc;

/// The sorted entry each camouflage group draws under, as `0x000420a0`
/// builds them: the key (`+0` the class 3, `+4` the depth, `+0x64` the
/// centre) of the entry that holds the group, `None` for a group no entry
/// holds (a group of another cookie that no camouflage group took).
///
/// Each group of cookie 1 not yet held starts an entry (`0x000420e0`..
/// `0x00042140`: class 3, tie 0, handler `0x00041cc0`) and takes, in group
/// order from 0, every group not yet held whose screen rectangle (`+0x10`
/// `xmin`, `+0x14` `xmax`, `+0x18` `ymin`, `+0x1c` `ymax`) overlaps none of
/// the entry's so far (`0x0004224b`..`0x00042282`; the cookie is not
/// checked for these). The entry's depth is 0 less the least of the held
/// groups' `+0` (`0x00042322`..`0x00042366`) and its centre half the sum of
/// their least and greatest `+4`, `+8`, `+0xc` (`0x0004232b`..`0x00042389`).
/// Only a group's own entry's capacity (`0x400`, `0x00042108`) is not
/// modelled: the native list has its own.
pub fn camouflage_entries(m: &dyn GuestMemory) -> Result<Vec<Option<SortedKey>>> {
    let count = m.i32(GROUP_COUNT)?.clamp(0, 0x20) as usize;
    let at = |g: usize, off: u32| GROUP_DATA.wrapping_add(g as u32 * GROUP_STRIDE).wrapping_add(off);
    let half = m.f32(HALF)?;
    let mut held = vec![false; count];
    let mut keys = vec![None; count];
    for i in 0..count {
        if held[i] || m.u32(at(i, 0x20))? != 1 {
            continue;
        }
        held[i] = true;
        let mut members = vec![i];
        let centre = |g: usize| -> Result<[f32; 3]> { Ok([m.f32(at(g, 4))?, m.f32(at(g, 8))?, m.f32(at(g, 0xc))?]) };
        let mut least = centre(i)?;
        let mut greatest = least;
        let mut depth = m.f32(at(i, 0))?;
        for j in 0..count {
            if held[j] {
                continue;
            }
            let b = [m.f32(at(j, 0x10))?, m.f32(at(j, 0x14))?, m.f32(at(j, 0x18))?, m.f32(at(j, 0x1c))?];
            let mut overlaps = false;
            for &k in &members {
                let p = [m.f32(at(k, 0x10))?, m.f32(at(k, 0x14))?, m.f32(at(k, 0x18))?, m.f32(at(k, 0x1c))?];
                if b[1] > p[0] && b[3] > p[2] && p[1] > b[0] && p[3] > b[2] {
                    overlaps = true;
                    break;
                }
            }
            if overlaps {
                continue;
            }
            held[j] = true;
            members.push(j);
            let c = centre(j)?;
            for a in 0..3 {
                // `comiss a, b; ja keep; mov`: the lesser, the first on a tie.
                if !(c[a] > least[a]) {
                    least[a] = c[a];
                }
                if c[a] > greatest[a] {
                    greatest[a] = c[a];
                }
            }
            let d = m.f32(at(j, 0))?;
            if depth > d {
                depth = d;
            }
        }
        let key = SortedKey {
            class: 3,
            depth: 0.0 - depth,
            centre: [(least[0] + greatest[0]) * half, (least[1] + greatest[1]) * half, (least[2] + greatest[2]) * half],
        };
        for &k in &members {
            keys[k] = Some(key);
        }
    }
    Ok(keys)
}

/// The sorted entry each hologram group draws under, as `0x00042760`
/// builds them: one entry per group of cookie 3 (`0x000427a0`; no sharing,
/// no rectangle test), class 3, tie 0 and handler `0x000423c0`
/// (`0x000427d0`..`0x000427d9`), its depth 0 less the group's `+0`
/// (`0x00042818`..`0x0004281c`) and its centre the group's `+4`, `+8`, `+0xc`
/// as they are (`0x000427f0`..`0x00042802`, not halved). `None` for a group
/// of another cookie. The entry's `0x400` capacity (`0x000427ac`) is not
/// modelled.
pub fn hologram_entries(m: &dyn GuestMemory) -> Result<Vec<Option<SortedKey>>> {
    let count = m.i32(GROUP_COUNT)?.clamp(0, 0x20) as usize;
    let mut keys = vec![None; count];
    for (g, key) in keys.iter_mut().enumerate() {
        let at = GROUP_DATA.wrapping_add(g as u32 * GROUP_STRIDE);
        if m.u32(at + 0x20)? != 3 {
            continue;
        }
        *key = Some(SortedKey {
            class: 3,
            depth: 0.0 - m.f32(at)?,
            centre: [m.f32(at + 4)?, m.f32(at + 8)?, m.f32(at + 0xc)?],
        });
    }
    Ok(keys)
}

/// The second layer mask a camouflage group's items gain (`0x00041cc0`),
/// from the handler's state `camo` (`None`: where the guest keeps it) and
/// the threshold, an XBE constant.
fn camo_or(m: &dyn GuestMemory, camo: Option<Camo>) -> Result<u32> {
    let camo = match camo {
        Some(camo) => camo,
        None => Camo {
            index: m.u32(CAMO_INDEX)?,
            off: m.u8(CAMO_OFF)?,
            strengths: [m.f32(CAMO_STRENGTHS[0])?, m.f32(CAMO_STRENGTHS[1])?],
        },
    };
    if camo.index == NONE || camo.off != 0 {
        return Ok(CAMO_OR_ONE);
    }
    let [a, b] = camo.strengths;
    let strongest = if a > b { a } else { b };
    Ok(if strongest > m.f32(CAMO_THRESHOLD)? { CAMO_OR_BOTH } else { CAMO_OR_ONE })
}

/// Where [`record_loop`] reads a record's section parts, when not from
/// the guest's geometry cache: `'a` the parts', `'f` the lookup's.
#[derive(Clone, Copy)]
enum Mounted<'f, 'a> {
    /// A map of models; one missing is a refusal (the first person's).
    Map(&'a MountedParts),
    /// A lookup; a model it does not hold makes no items.
    By(&'f (dyn Fn(u32) -> Option<&'a [SectionParts]> + 'a)),
}

fn record_loop(
    m: &dyn GuestMemory,
    mode: u32,
    writes: Writes,
    mut lists: Lists,
    sorted_count: u32,
    mounted: Option<Mounted<'_, '_>>,
    item_view: Option<ItemView>,
) -> Result<Items> {
    let mut out = Items { writes, ..Items::default() };
    let filter = filter(mode);
    let mut sorted = sorted_count;
    // The layers of the parts the walk's own list would take.
    let mut own_layers = 0;
    let camo = item_view.map(|v| v.camo);
    let ItemView { screen_scale: screen, position: view, forward, lod: lod_view, .. } = match item_view {
        Some(item_view) => item_view,
        None => ItemView {
            screen_scale: m.f32(SCREEN_SCALE)?,
            position: [m.f32(VIEW_POSITION)?, m.f32(VIEW_POSITION + 4)?, m.f32(VIEW_POSITION + 8)?],
            forward: [m.f32(VIEW_FORWARD)?, m.f32(VIEW_FORWARD + 4)?, m.f32(VIEW_FORWARD + 8)?],
            camo: Camo::default(),
            lod: LodScales::read(|at| m.u8(at).ok(), |at| m.f32(at).ok()),
        },
    };
    let alpha = m.f32(ALPHA_SCALE)?;

    let by = matches!(mounted, Some(Mounted::By(_)));
    let camo_keys = if by { camouflage_entries(m)? } else { Vec::new() };
    let holo_keys = if by { hologram_entries(m)? } else { Vec::new() };
    let count = m.i32(RECORD_COUNT)?;
    // The shaders' level tables this walk read (`Lod::read_in`).
    let mut lods = Vec::new();
    for n in 0..count.max(0) as u32 {
        let index = m.u16(RECORDS.wrapping_add(2 * n))?;
        if index == 0xffff {
            continue;
        }
        if index >= 0x8000 {
            return Err(Refusal::Unsupported);
        }
        let i = u32::from(index);
        let record = record_at(i);
        // The world objects' walk (`By`) takes the groups too: the records
        // of a camouflage group are made as `0x00044c90` makes them.
        let walk = if matches!(mounted, Some(Mounted::By(_))) {
            match walk_of(m, record, filter)? {
                Ok(walk) => walk,
                Err(why) => {
                    out.skipped.push(Skipped { record: index, part: None, why });
                    continue;
                }
            }
        } else if selected(m, record, filter)? {
            Walk::Main
        } else {
            continue;
        };
        let kind = m.u32(record + 0xc)? & 0xf;
        let pixel = u32::from(m.u8(PIXEL_SIZES.wrapping_add(i))?);
        let shader_override = match m.u8(ATTACHMENT_BYTES.wrapping_add(i))? {
            0xff => NONE,
            s => m.u32(OVERRIDES + 4 * u32::from(s))?,
        };
        let Some((definition, parts)) = geometry(m, record, mounted)? else {
            out.skipped.push(Skipped { record: index, part: None, why: "the model's section has no parts resident".to_owned() });
            continue;
        };
        for j in 0..parts.len() {
            let part = parts.part(j);
            let j = j as u32;
            let Some(scratch) = material(m, record, definition, part, kind)? else {
                out.skipped.push(Skipped { record: index, part: Some(j), why: "the record's section is 0xff".to_owned() });
                continue;
            };
            // 0x000460d0: the main view's walk only.
            if matches!(walk, Walk::Main) && m.u32(record)? & 0x40 != 0 && !part_visible(m, part.subparts(), m.u32(record + 0x14)?)? {
                out.skipped.push(Skipped { record: index, part: Some(j), why: "no subpart of the part is visible under the record's mask".to_owned() });
                continue;
            }
            // A native family's part leaves the walk here, before any read
            // of a shader (`Lod::read`, the flags `+0x16`) and before an
            // override is taken: its shader is not a `shad`.
            //
            // A main-walk record that carries a shader override (a
            // variant overlay: the shield impact and the overshield, the
            // hlmt row's `shad`, bit 15) is the exception: its override is
            // a Halo 2 shader the Halo 2 layers draw over the part's
            // geometry (`override_sections` compiles every drawn part), so
            // the part takes the override's items like any other. Handing
            // it to the family would draw the part's own look again under
            // the overlay, and the impact would never show on a converted
            // Halo 3 biped. The material's own shader is not a `shad`, so
            // the own-shader check below leaves it out.
            let overlaid = part.native() && matches!(walk, Walk::Main) && shader_override != NONE;
            if part.native() && !overlaid {
                if matches!(part.kind(m)?, 0 | 5) {
                    out.skipped.push(Skipped { record: index, part: Some(j), why: "the part's kind is 0 or 5".to_owned() });
                } else {
                    // The depth a sorted entry of this record takes
                    // (`0x00041390`), so the family's transparents sort
                    // with Halo 2's object entries by one key.
                    let d = [0, 1, 2].map(|k| scratch.centre[k] - view[k]);
                    let along = d[2] * forward[2] + d[1] * forward[1] + d[0] * forward[0];
                    out.native.push(Native {
                        record: index,
                        part: j,
                        shader: scratch.shader,
                        centre: scratch.centre,
                        bias: scratch.bias,
                        depth: (0.0 - along) - scratch.bias,
                    });
                }
                continue;
            }
            // 0x00044c90's shader argument: the record's override only for
            // a record with bit 15, else none (-1) and the material's own.
            let (shader, given) = match walk {
                Walk::Main => match shader_override {
                    NONE => (scratch.shader, true),
                    s => (s, true),
                },
                Walk::Camouflage if m.u32(record)? & 0x8000 != 0 && shader_override != NONE => (shader_override, true),
                // `0x000423c0` hands 0x00044c90 its last argument 1: the
                // attachment's override is the shader whether or not the
                // record has bit 15 (`0x00044e25`..`0x00044e39`).
                Walk::Hologram if shader_override != NONE => (shader_override, true),
                Walk::Camouflage | Walk::Hologram => (scratch.shader, false),
            };
            if shader == NONE {
                out.skipped.push(Skipped { record: index, part: Some(j), why: "the part has no shader".to_owned() });
                continue;
            }
            // 0x00041040, kind 0, the fifth argument 0, masks -1 and 0.
            if matches!(part.kind(m)?, 0 | 5) || scratch.shader == NONE {
                let why = if scratch.shader == NONE { "the part's material has no shader" } else { "the part's kind is 0 or 5" };
                out.skipped.push(Skipped { record: index, part: Some(j), why: why.to_owned() });
                continue;
            }
            let pixels = ((pixel as f32 * scratch.size) * screen) * alpha;
            let lod = Lod::read_in(&mut lods, shader, |s| Lod::read(m, s))?;
            let level = lod.level(&lod_view, |at| m.f32(at), pixels)?;
            let layers = lod.layers(m, level)?;
            // The material's own shader at that level, and the shader's
            // first level (`0x000411c6`..`0x0004129d`).
            // Only a shader given as an argument gets the check; a shader
            // of none (-1) jumps past it (`0x000411c6`).
            if given && !part.native() {
                let own = Lod::read_in(&mut lods, scratch.shader, |s| Lod::read(m, s))?;
                let own_layers = m.u32(own.levels.wrapping_add(level * 10 + 2))?;
                if own_layers & 0x8080 != 0 && own_layers & 0xa == 0 && lod.layers(m, 0)? & (1 << 21) != 0 {
                    out.skipped.push(Skipped { record: index, part: Some(j), why: "the bit-21 shader skip".to_owned() });
                    continue;
                }
            }
            if matches!(walk, Walk::Camouflage) {
                // A group's call keeps its part whatever the layers
                // (`0x000412ad`), takes no sorted entry (`0x00041361`) and
                // its item's layers are masked and joined (`0x0003ba79`).
                let (keep, join) = match m.u8(m.u32(record + 0x10)?.wrapping_add(0x76))? {
                    0xff => CAMO_LAYERS_UNSET,
                    _ => (CAMO_AND, camo_or(m, camo)?),
                };
                out.made.push(Made {
                    record: index,
                    part: j,
                    item: None,
                    sorted: None,
                    shader,
                    level,
                    layers: (layers & keep) | join,
                    // The group's own entry (`0x000420a0`).
                    key: camo_keys.get(((m.u32(record + 0xc)? >> 4) & 0x1f) as usize).copied().flatten(),
                });
                continue;
            }
            if matches!(walk, Walk::Hologram) {
                // The same call, its masks -1 and 0 (the layers as they
                // are, `0x000423f6`..`0x00042401`), its part kept whatever
                // the layers (`0x000412ad`) and no sorted entry of its own
                // (`0x00041361`); the group's entry is `0x00042760`'s.
                out.made.push(Made {
                    record: index,
                    part: j,
                    item: None,
                    sorted: None,
                    shader,
                    level,
                    layers,
                    key: holo_keys.get(((m.u32(record + 0xc)? >> 4) & 0x1f) as usize).copied().flatten(),
                });
                continue;
            }
            let argument = ((pixel << 16 | i) << 8) | j;
            let mut made = Made {
                record: index,
                part: j,
                item: None,
                sorted: None,
                shader,
                level,
                layers,
                key: None,
            };
            match &mut lists {
                Lists::Guest { list, .. } => {
                    if layers & 0xffff_7fff != 0 && list.count < list.capacity {
                        made.item = Some(list.count as u32);
                        // 0x0003b9d0 with the and-mask -1 and the or-mask 0.
                        list.append(&mut out.writes, shader, level, layers, argument);
                    }
                }
                Lists::Own => {
                    if layers & 0xffff_7fff != 0 {
                        own_layers |= layers;
                    }
                }
            }
            if layers & 0x8000 != 0 && sorted < SORTED_CAPACITY {
                // 0x0001e2d0, then the fill.
                made.sorted = Some(sorted);
                sorted += 1;
                let flags = m.u8(Shad::SHADER_FLAGS.at(tag_data_raw(m, shader)?))?;
                let d = [
                    scratch.centre[0] - view[0],
                    scratch.centre[1] - view[1],
                    scratch.centre[2] - view[2],
                ];
                let along = d[2] * forward[2] + d[1] * forward[1] + d[0] * forward[0];
                let depth = (0.0 - along) - scratch.bias;
                made.key = Some(SortedKey {
                    class: sorted_class(flags),
                    depth,
                    centre: scratch.centre,
                });
                let &Lists::Guest { sorted_at, .. } = &lists else {
                    out.made.push(made);
                    continue;
                };
                let entry = sorted_at.wrapping_add(made.sorted.unwrap_or_default() * SORTED_ENTRY);
                out.writes.word(SORTED_COUNT, sorted);
                out.writes.word(entry + 0x24, shader);
                out.writes.word(entry + 0x28, argument);
                out.writes.word(entry, sorted_class(flags));
                out.writes.word(entry + 8, 0);
                out.writes.word(entry + 0x20, SORTED_DRAW);
                out.writes.word(entry + 4, depth.to_bits());
                for (k, c) in scratch.centre.iter().enumerate() {
                    out.writes.word(entry + 0x64 + 4 * k as u32, c.to_bits());
                }
                out.writes.byte(entry + 0xc, 0);
            }
            out.made.push(made);
        }
    }
    out.layers = match lists {
        Lists::Guest { list, .. } => list.layers,
        Lists::Own => own_layers,
    };
    Ok(out)
}

/// The epilogue (`0x0004028e`..`0x0004029c`): list 0's layers back, its
/// first item 0.
pub fn restore(m: &dyn GuestMemory) -> Result<Writes> {
    let mut out = Writes::new();
    out.word(LIST + 8, m.u32(SAVED_LAYERS)?);
    out.word(LIST + 0xc, 0);
    Ok(out)
}

/// The layers call `call` (the stack argument) draws, in its order, and
/// the gate byte each needs set (`0x0003ffa0`..`0x00040284`; layer 2 by
/// `0x00044370` with EDI 2). Each draws only when list 0's layers hold it.
pub const fn layers(call: u32) -> &'static [(u8, Option<u32>)] {
    if call & 0xff != 0 {
        &[(16, None)]
    } else {
        &[
            (1, None),
            (3, None),
            (8, Some(0x004b_a022)),
            (20, None),
            (7, None),
            (2, Some(0x004b_a023)),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::guest::TAGS;

    #[test]
    fn mounted_and_resident_subparts_use_the_same_signed_mask_range() {
        let mut m = world_record(2, 1, 0xff, 0x8008);
        const MASK: u32 = 0x0220_0004;
        const PART_AT: u32 = 0x0230_0000;
        m.put_u32(MASK - 4, 1 << 31).put_u32(MASK, 1 << 29).put_u32(MASK + 4, 1 << 1);
        for (first, count, visible) in [
            (-1i16, 1i16, true), (0, 29, false), (0, 30, true), (30, 3, false),
            (30, 4, true), (33, 0, false), (33, -1, false), (34, 30, false),
        ] {
            m.put_u16(PART_AT + 0xa, first as u16).put_u16(PART_AT + 0xc, count as u16);
            for range in [Subparts::Resident(PART_AT), Subparts::Mounted { first, count }] {
                assert_eq!(part_visible(&m, range, MASK).unwrap(), visible, "{first}, {count}");
            }
        }
    }

    #[test]
    fn the_mode_filters_are_the_guests() {
        assert_eq!(filter(0), u32::MAX);
        assert_eq!(filter(2), 0x10);
        assert_eq!(filter(1), 0x20);
        assert_eq!(filter(3), 0x20);
    }

    #[test]
    fn the_sorted_class_is_0x00040e10s() {
        assert_eq!(sorted_class(0), 3);
        assert_eq!(sorted_class(2), 2);
        assert_eq!(sorted_class(1), 1);
        assert_eq!(sorted_class(3), 0);
    }

    /// One object record of group `group` (cookie `cookie`, lighting byte
    /// `shade`) over a one-part model whose shader has one level of layers
    /// `layers`.
    fn world_record(group: u32, cookie: u32, shade: u8, layers: u32) -> guest_layout::testing::FakeGuest {
        use guest_layout::testing::FakeGuest;
        const TABLE: u32 = 0x0100_0000;
        const DEFINITION: u32 = 0x0100_1000;
        const MATERIALS: u32 = 0x0100_2000;
        const SECTIONS: u32 = 0x0100_3000;
        const SHADER_DATA: u32 = 0x0100_4000;
        const INSTANCE: u32 = 0x0100_5000;
        const TEMPLATE_DATA: u32 = 0x0100_6000;
        const HEADER: u32 = 0x0100_7000;
        const LEVELS: u32 = 0x0100_8000;
        const LIGHTING: u32 = 0x0100_9000;
        let (model, shader, template) = (0x10u32, 0x11u32, 0x12u32);
        let mut m = FakeGuest::new();
        m.put_u32(TAGS, TABLE);
        m.put_u32(TABLE + model * 16 + 8, DEFINITION);
        m.put_u32(TABLE + shader * 16 + 8, SHADER_DATA);
        m.put_u32(TABLE + template * 16 + 8, TEMPLATE_DATA);
        // The model: materials at +0x64, sections at +0x28 (no node).
        m.put_u32(DEFINITION + 0x64, MATERIALS).put_u32(DEFINITION + 0x28, SECTIONS);
        m.put_u32(MATERIALS + 0xc, shader);
        m.put_u16(SECTIONS + 0x2c, 0xffff);
        // The shader: classification 5 (one level, no scales), its template's one level.
        m.put_u16(SHADER_DATA + 0x3c, 5).put_u32(SHADER_DATA + 0x24, INSTANCE);
        m.put_u32(INSTANCE, template);
        m.put_u32(TEMPLATE_DATA + 0x5c, HEADER);
        m.put_u32(HEADER, 1).put_u32(HEADER + 4, LEVELS);
        m.put_u32(LEVELS + 2, layers);
        // The view and the constants.
        m.put_f32(ONE, 1.0).put_f32(SCREEN_SCALE, 1.0).put_f32(ALPHA_SCALE, 1.0);
        m.put_u32(SORTED_ENTRIES, 0x0100_a000).put_u32(CAMO_INDEX, NONE);
        // One record: selected, in `group`, of the model, lit by LIGHTING.
        m.put_u32(RECORD_COUNT, 1).put_u16(RECORDS, 0);
        let record = record_at(0);
        m.put_u32(record, 1).put_u32(record + 4, model);
        m.put_u32(record + 0xc, group << 4).put_u32(record + 0x10, LIGHTING);
        m.put_u8(record + 0x1a, 0xff).put_u8(PIXEL_SIZES, 8).put_u8(ATTACHMENT_BYTES, 0xff);
        m.put_u8(LIGHTING + 0x76, shade).map(LIST, 0x40);
        m.map(VIEW_POSITION, 0x20).map(NODE_MATRICES, 0x100).map(OVERRIDES, 0x100);
        m.put_u32(GROUP_DATA + group * GROUP_STRIDE + 0x20, cookie).put_u32(GROUP_COUNT, group + 1);
        m
    }

    #[test]
    fn resident_parts_follow_the_live_section_and_signed_material_index() {
        let mut m = world_record(2, 1, 0xff, 0x8008);
        let record = record_at(0);
        let model = tag_data_raw(&m, m.u32(record + 4).unwrap()).unwrap();
        let sections = m.u32(model + 0x28).unwrap();
        let materials = m.u32(model + 0x64).unwrap();
        let (header, part, replacement) = (0x0200_0000, 0x0200_1000, 0x0200_2000);
        m.put_u32(record + 0xc, 1 << 9).put_u32(sections + 0x5c + 0x34, header);
        m.put_u32(header, 1).put_u32(header + 4, part);
        m.put_u16(part + 4, 0xffff).put_u32(materials - 0x20 + 0xc, 0xe001_0001);
        let (definition, parts) = geometry(&m, record, None).unwrap().unwrap();
        assert_eq!(parts.len(), 1);

        // Only the replacement section points at the second node matrix.
        m.put_u32(model + 0x28, replacement).put_u16(replacement + 0x5c + 0x2c, 1);
        m.put_f32(NODE_MATRICES + 0x44 + 0x30 + 0xc, 5.0);
        let scratch = material(&m, record, definition, parts.part(0), 0).unwrap().unwrap();
        assert_eq!(scratch.shader, 0xe001_0001);
        assert_eq!(scratch.centre, [5.0, 0.0, 0.0]);
    }

    fn part() -> Vec<SectionParts> {
        vec![SectionParts {
            parts: vec![ModelPart { kind: 2, flags: 0, material: 0, first_subpart: 0, subpart_count: 0, size: 0, native: false }],
            ..SectionParts::default()
        }]
    }

    /// `0x00044c90` as `0x00041cc0` calls it makes a camouflage group's
    /// parts, which `0x00044ac0` (group 31 only) leaves out: each part keeps
    /// the layers the lighting byte's mask keeps and gains layer 18.
    #[test]
    fn a_camouflage_groups_parts_are_made_with_its_masks() {
        let sections = part();
        let of = |_: u32| Some(sections.as_slice());
        // A shader of layers 3 and 15: the lighting byte unset keeps bit 15.
        let m = world_record(2, 1, 0xff, 0x8008);
        let made = mounted_records_by(&m, 0, &of, None).unwrap().made;
        assert_eq!(made.len(), 1);
        assert_eq!((made[0].layers, made[0].item, made[0].sorted), (0x4_8000, None, None));
        assert_eq!(made[0].key.map(|k| (k.class, k.depth)), Some((3, 0.0)));
        // The lighting byte set keeps layers 3 and 15 of 0x11818e.
        let m = world_record(2, 1, 0x40, 0x8008);
        assert_eq!(mounted_records_by(&m, 0, &of, None).unwrap().made[0].layers, 0x4_8008);
        // The camouflage's second layer joins when its strength passes the threshold.
        let mut m = world_record(2, 1, 0x40, 0x8008);
        m.put_u32(CAMO_INDEX, 0).put_f32(CAMO_STRENGTHS[0], 2.0).put_f32(CAMO_THRESHOLD, 1.0);
        assert_eq!(mounted_records_by(&m, 0, &of, None).unwrap().made[0].layers, 0xc_8008);
        // A part with no layers at all is kept, as a group's call keeps it.
        let m = world_record(2, 1, 0xff, 0);
        assert_eq!(mounted_records_by(&m, 0, &of, None).unwrap().made[0].layers, 0x4_0000);
        // A group of a cookie neither handler has is not walked here.
        let m = world_record(2, 2, 0xff, 0x8008);
        let skipped = mounted_records_by(&m, 0, &of, None).unwrap();
        assert!(skipped.made.is_empty() && skipped.skipped[0].why.contains("cookie 0x2"));
    }

    /// The world objects' walk takes the camouflage handler's state from
    /// the view it is given (the view's published record), not the arena.
    #[test]
    fn a_camouflage_groups_second_layer_follows_the_given_views_state() {
        let sections = part();
        let of = |_: u32| Some(sections.as_slice());
        // The arena's state: off. The view's: on and past the threshold.
        let mut m = world_record(2, 1, 0x40, 0x8008);
        m.put_f32(CAMO_THRESHOLD, 1.0);
        let lifted = Camo { index: 0, off: 0, strengths: [0.5, 2.0] };
        let view = |camo| Some(ItemView { screen_scale: 1.0, camo, ..ItemView::default() });
        assert_eq!(mounted_records_by(&m, 0, &of, view(lifted)).unwrap().made[0].layers, 0xc_8008);
        // Switched off in the view, though the arena's strengths pass.
        m.put_u32(CAMO_INDEX, 0).put_f32(CAMO_STRENGTHS[0], 2.0);
        let off = Camo { off: 1, ..lifted };
        assert_eq!(mounted_records_by(&m, 0, &of, view(off)).unwrap().made[0].layers, 0x4_8008);
        let none = Camo { index: NONE, ..lifted };
        assert_eq!(mounted_records_by(&m, 0, &of, view(none)).unwrap().made[0].layers, 0x4_8008);
    }

    /// The level a part takes follows the view it is given: what the guest
    /// writes over the full-LOD byte and the pixel scales after changes
    /// nothing. An input that did not read refuses only a shader using it.
    #[test]
    fn a_parts_level_follows_the_given_views_lod_inputs() {
        const SHADER_DATA: u32 = 0x0100_4000;
        const HEADER: u32 = 0x0100_7000;
        const LEVELS: u32 = 0x0100_8000;
        let sections = part();
        let of = |_: u32| Some(sections.as_slice());
        let mut m = world_record(2, 1, 0x40, 0x8008);
        m.put_f32(CAMO_THRESHOLD, 1.0);
        // Bias 3; two levels, the first only from 100 pixels.
        m.put_u16(SHADER_DATA + 0x3c, 3).put_u32(HEADER, 2);
        m.put_f32(LEVELS + 6, 100.0).put_u32(LEVELS + 12, 0x8002).put_f32(LEVELS + 16, 0.0);
        let given = |scale: f32| {
            let mut lod = LodScales { double: Some(0), ..LodScales::default() };
            lod.scales[3] = Some(scale);
            Some(ItemView { screen_scale: 1.0, lod, ..ItemView::default() })
        };
        let layers = |m: &_, view| mounted_records_by(m, 0, &of, view).map(|items| items.made[0].layers);
        let near = layers(&m, given(20.0)).unwrap();
        let far = layers(&m, given(1.0)).unwrap();
        assert_ne!(near, far);
        m.put_u8(0x004b_a019, 1).put_f32(0x0048_5b28 + 3 * 4, 0.0);
        assert_eq!(layers(&m, given(20.0)).unwrap(), near);
        assert_eq!(layers(&m, given(1.0)).unwrap(), far);
        let unread = Some(ItemView { screen_scale: 1.0, ..ItemView::default() });
        assert_eq!(layers(&m, unread), Err(Refusal::Memory));
        // Bias 7, `lowest`, takes the view's eighth word, not the live one.
        m.put_u16(SHADER_DATA + 0x3c, 7).put_f32(0x0048_5b28 + 7 * 4, 20.0);
        let lowest = |scale: f32| {
            let mut lod = LodScales { double: Some(0), ..LodScales::default() };
            lod.scales[7] = Some(scale);
            Some(ItemView { screen_scale: 1.0, lod, ..ItemView::default() })
        };
        assert_eq!(layers(&m, lowest(0.0)).unwrap(), far);
        assert_eq!(layers(&m, lowest(20.0)).unwrap(), near);
        // A bias past the schema's takes the word the guest's index reaches.
        m.put_u16(SHADER_DATA + 0x3c, 8).put_f32(0x0048_5b28 + 8 * 4, 20.0);
        assert_eq!(layers(&m, given(1.0)).unwrap(), near);
        m.put_u16(SHADER_DATA + 0x3c, 5);
        assert!(layers(&m, unread).is_ok());
    }

    /// The world objects' walk keeps its own lists: what the guest left in
    /// scene list 0 (`0x004c1a48`: room for items here) and the sorted
    /// list (`0x004b6280`: five entries taken) changes nothing. It writes
    /// nothing, takes no list item, and still gives each part its layers
    /// and a layer-15 part its sorted index, counted from 0, and its key.
    #[test]
    fn the_world_walk_reads_no_guest_list() {
        let sections = part();
        let of = |_: u32| Some(sections.as_slice());
        let mut m = world_record(MAIN_GROUP, 0, 0xff, 0x8008);
        m.put_u32(LIST, 0x100).put_u32(LIST + 0x14, 0x0100_b000).map(0x0100_b000, 0x100);
        m.put_u32(SORTED_COUNT, 5);
        let items = mounted_records_by(&m, 0, &of, None).unwrap();
        assert!(items.writes.is_empty(), "no list or sorted write");
        assert_eq!(items.made.len(), 1);
        let made = items.made[0];
        assert_eq!((made.layers, made.item, made.sorted), (0x8008, None, Some(0)));
        assert!(made.key.is_some_and(|k| k.class == sorted_class(0)));
        assert_eq!(items.layers, 0x8008, "the layers a list would take");
    }

    /// Groups of cookie 1 whose rectangles do not overlap share one entry
    /// (`0x000420a0`): class 3, depth 0 less the least `+0`, centre half the
    /// sum of the least and greatest positions. An overlapping group starts
    /// the next entry.
    #[test]
    fn camouflage_groups_share_an_entry_unless_they_overlap() {
        use guest_layout::testing::FakeGuest;
        let mut m = FakeGuest::new();
        m.put_u32(GROUP_COUNT, 3).put_f32(HALF, 0.5);
        // Group: depth, position, rectangle (xmin, xmax, ymin, ymax).
        let groups = [
            (5.0, [2.0, 0.0, 4.0], [0.0, 1.0, 0.0, 1.0]),
            (3.0, [6.0, 8.0, 0.0], [2.0, 3.0, 2.0, 3.0]),
            (9.0, [1.0, 1.0, 1.0], [0.5, 2.5, 0.5, 2.5]),
        ];
        for (g, (depth, p, r)) in groups.iter().enumerate() {
            let at = GROUP_DATA + g as u32 * GROUP_STRIDE;
            m.put_f32(at, *depth).put_u32(at + 0x20, 1);
            for k in 0..3 {
                m.put_f32(at + 4 + 4 * k, p[k as usize]);
            }
            for k in 0..4 {
                m.put_f32(at + 0x10 + 4 * k, r[k as usize]);
            }
        }
        let keys = camouflage_entries(&m).unwrap();
        let first = SortedKey { class: 3, depth: -3.0, centre: [4.0, 4.0, 2.0] };
        assert_eq!(keys[0], Some(first));
        assert_eq!(keys[1], Some(first));
        // Group 2 overlaps group 0's rectangle: an entry of its own.
        assert_eq!(keys[2], Some(SortedKey { class: 3, depth: -9.0, centre: [1.0, 1.0, 1.0] }));
    }

    /// `0x000423c0` calls `0x00044c90` with masks -1 and 0, so a hologram
    /// group's parts keep their layers; the part is kept whatever they are
    /// and takes the group's own entry. Its filter is the mode's with every
    /// bit but 4 and 5 set, which holds bit 0 every record needs.
    #[test]
    fn a_hologram_groups_parts_keep_their_layers_and_take_its_entry() {
        let sections = part();
        let of = |_: u32| Some(sections.as_slice());
        let mut m = world_record(2, 3, 0xff, 0x8008);
        let at = GROUP_DATA + 2 * GROUP_STRIDE;
        m.put_f32(at, 7.0).put_f32(at + 4, 1.0).put_f32(at + 8, 2.0).put_f32(at + 0xc, 3.0);
        let made = mounted_records_by(&m, 0, &of, None).unwrap().made;
        assert_eq!(made.len(), 1);
        assert_eq!((made[0].layers, made[0].item, made[0].sorted), (0x8008, None, None));
        assert_eq!(made[0].key, Some(SortedKey { class: 3, depth: -7.0, centre: [1.0, 2.0, 3.0] }));
        // A part with no layers is kept too.
        let m = world_record(2, 3, 0x40, 0);
        assert_eq!(mounted_records_by(&m, 0, &of, None).unwrap().made[0].layers, 0);
        // Mode 2's filter is 0x10; a record holding bit 0 only passes a
        // hologram's widened filter (bit 0 is in it) but not a camouflage
        // group's.
        let mut m = world_record(2, 3, 0xff, 0x8008);
        m.put_u32(record_at(0), 0x41);
        assert_eq!(mounted_records_by(&m, 2, &of, None).unwrap().made.len(), 1);
        let mut m = world_record(2, 1, 0xff, 0x8008);
        m.put_u32(record_at(0), 0x41);
        let none = mounted_records_by(&m, 2, &of, None).unwrap();
        assert!(none.made.is_empty() && none.skipped[0].why.contains("hold none"));
    }

    /// A part whose material is a native family's (a Halo 1 shader tag)
    /// leaves the walk before any shader read: its shader's data and an
    /// override's both lie on unmapped pages here, so a read of either
    /// (`Lod::read`, the flags `+0x16`) would fault the walk. The part
    /// takes no item and no sorted entry, and comes back as a native part
    /// with its centre and bias, in every walk.
    #[test]
    fn a_native_familys_part_is_handed_over_without_reading_its_shader() {
        const UNMAPPED: u32 = 0x0f00_0000;
        let mut sections = part();
        sections[0].parts[0].native = true;
        let of = |_: u32| Some(sections.as_slice());
        // A main-walk record with an override is not handed over (below),
        // so the main group runs once without one.
        for (group, cookie, overridden) in [(MAIN_GROUP, 0, false), (2, 1, true), (2, 3, true)] {
            let mut m = world_record(group, cookie, 0xff, 0x8008);
            let table = m.u32(TAGS).unwrap();
            // The material's shader (0x11) and an override (0x14), unreadable.
            m.put_u32(table + 0x11 * 16 + 8, UNMAPPED).put_u32(table + 0x14 * 16 + 8, UNMAPPED);
            if overridden {
                m.put_u8(ATTACHMENT_BYTES, 0).put_u32(OVERRIDES, 0x14);
            }
            m.put_u32(record_at(0) + 8, 0).put_u8(record_at(0) + 0x1b, 7).put_f32(BIAS_SCALE, 0.5);
            let items = mounted_records_by(&m, 0, &of, None).unwrap_or_else(|e| panic!("group {group}: {e:?}"));
            assert!(items.made.is_empty(), "group {group}: {:?}", items.made);
            assert_eq!(items.native.len(), 1, "group {group}");
            let n = items.native[0];
            assert_eq!((n.record, n.part, n.shader, n.bias), (0, 0, 0x11, 1.0), "group {group}");
            assert!(items.writes.is_empty(), "group {group}: no list or sorted write");
        }
        // The same part not marked native is read as a `shad`, and faults.
        let mut m = world_record(MAIN_GROUP, 0, 0xff, 0x8008);
        let table = m.u32(TAGS).unwrap();
        m.put_u32(table + 0x11 * 16 + 8, UNMAPPED);
        let plain = part();
        assert!(mounted_records_by(&m, 0, &|_: u32| Some(plain.as_slice()), None).is_err());
    }

    /// A variant overlay's record (the shield impact: a main-walk record
    /// with bit 15 and the hlmt row's `shad` as its override) over a part
    /// whose material is a native family's (a converted Halo 3 biped's) is
    /// not handed over to the family: it takes an item with the override's
    /// shader, as a Halo 2 part does, and reads no shader of the material
    /// (here unreadable). The same record with no override is handed over.
    #[test]
    fn a_native_familys_part_under_a_variant_overlay_draws_the_overlays_shader() {
        const UNMAPPED: u32 = 0x0f00_0000;
        let mut sections = part();
        sections[0].parts[0].native = true;
        let of = |_: u32| Some(sections.as_slice());
        let mut m = world_record(MAIN_GROUP, 0, 0xff, 0x8008);
        let table = m.u32(TAGS).unwrap();
        // The override (0x14) is a shader like the plain part's (0x11);
        // the material's own shader (0x11) is not readable as a `shad`.
        let shader_data = m.u32(table + 0x11 * 16 + 8).unwrap();
        m.put_u32(table + 0x14 * 16 + 8, shader_data).put_u32(table + 0x11 * 16 + 8, UNMAPPED);
        m.put_u32(record_at(0) + 8, 0).put_u8(record_at(0) + 0x1b, 7).put_f32(BIAS_SCALE, 0.5);
        let plain = mounted_records_by(&m, 0, &of, None).unwrap();
        assert_eq!(plain.native.len(), 1, "no override: the family's part");
        m.put_u8(ATTACHMENT_BYTES, 0).put_u32(OVERRIDES, 0x14);
        let items = mounted_records_by(&m, 0, &of, None).unwrap();
        assert!(items.native.is_empty(), "the overlay's part is not the family's: {:?}", items.native);
        assert_eq!(items.made.len(), 1, "{:?}", items.skipped);
        assert_eq!((items.made[0].record, items.made[0].part, items.made[0].shader), (0, 0, 0x14));
    }

    /// `0x00042760`: one entry per group of cookie 3, however their
    /// rectangles lie, the centre as it is.
    #[test]
    fn each_hologram_group_has_its_own_entry() {
        use guest_layout::testing::FakeGuest;
        let mut m = FakeGuest::new();
        m.put_u32(GROUP_COUNT, 3).put_f32(HALF, 0.5);
        for (g, (cookie, depth)) in [(3u32, 5.0f32), (1, 4.0), (3, 2.0)].into_iter().enumerate() {
            let at = GROUP_DATA + g as u32 * GROUP_STRIDE;
            m.put_u32(at + 0x20, cookie).put_f32(at, depth);
            for k in 0..3 {
                m.put_f32(at + 4 + 4 * k, (g as u32 * 10 + k) as f32);
            }
            // The same rectangle: camouflage would not share these.
            for k in 0..4 {
                m.put_f32(at + 0x10 + 4 * k, if k % 2 == 0 { 0.0 } else { 1.0 });
            }
        }
        let keys = hologram_entries(&m).unwrap();
        assert_eq!(keys[0], Some(SortedKey { class: 3, depth: -5.0, centre: [0.0, 1.0, 2.0] }));
        assert_eq!(keys[1], None);
        assert_eq!(keys[2], Some(SortedKey { class: 3, depth: -2.0, centre: [20.0, 21.0, 22.0] }));
    }

    #[test]
    fn the_second_call_draws_layer_16_only() {
        assert_eq!(layers(1), &[(16, None)]);
        let first: Vec<u8> = layers(0).iter().map(|l| l.0).collect();
        assert_eq!(first, [1, 3, 8, 20, 7, 2]);
    }
}
