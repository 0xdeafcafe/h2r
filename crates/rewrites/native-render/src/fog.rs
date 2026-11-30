//! Planar fog, layer 16 (docs/rewrites/native-render/world/native-water-fog.md, "Stage 4b"):
//! the world's materials drawn again with their own layer-16 passes
//! (`crate::fog_gpu`, with the `gpu` feature), blended over the finished
//! scene by the fog the device holds. This module is the skip: what the
//! layer's items are, the layer draw's own gate, and the walk that
//! clears their bit ([`clear_fog`]).
//!
//! Research points (Code, read from the removed lifted ports `scene`
//! and `layer`):
//!
//! - `render_scene_passes` calls `0x0002_5d50` between its state call and
//!   the layer-16 begin (call at `0x0002c0db`), then the layer draw
//!   (returns `0x0002c0e9`). The host reads the device after the drain.
//! - The layer draw draws layer 16 only when `[FOG_MODE] == 3` or either
//!   fog byte (`0x00485a75`, `0x00485a76`) is set (`0x00044582`); a
//!   native pass applies the same gate ([`layer_draws`]).
//! - The layer's items are the scene list's with bit 16 set: the same
//!   structure and object items layer 3 drew. Only the structure items
//!   are cleared here (clusters first: a placement's fog needs the rigid
//!   program and its rows, as its layer 3 does); objects' fog is stage
//!   2's.

use crate::camera::{GuestRead, GuestWrite};
use crate::skip::{
    self, Cleared, CURRENT_LAYER, CURRENT_LIST, GEOMETRY_BUILD, GEOMETRY_DRAW, ITEM_SIZE, MAX_ITEMS,
    RENDER_RECORDS, RENDER_RECORD_SIZE,
};
use crate::world::Owner;

/// The layer this module draws.
pub const FOG_LAYER: usize = 16;
/// The layer draw's own gate (`0x00044582`): the fog mode (`0x0048574c`)
/// and the two fog bytes (`0x00485a75`, `0x00485a76`, the second the
/// player-chain's; the word at `0x00485a74`'s bytes 1 and 2, as
/// [`crate::skip::STENCIL_OFF_FLAGS`] reads it). Layer 16 draws when the
/// mode is 3 or either byte is set; the same test gates a native pass.
pub const FOG_MODE: u32 = 0x0048_574c;
pub const FOG_BYTES: u32 = 0x0048_5a74;
/// The late passes' layer-16 call: the layer draw's return address
/// (`[esp]` at its entry). Other callers of the layer draw with layer 16
/// current are not the scene's fog and stay on the D3D path.
pub use scene_extract::late::SCENE_FOG_RETURN;

/// Layer 16's implementation chooser is the geometry build's own case
/// (`0x0004cbf0`, the jump table entry `0x0004cdc8`; layers 3, 16, 18 and
/// 19 have their own), not `0x00015d70`'s answer. Its inputs are the
/// render record's flag word `+0` and one byte, `[0x004ba004]`, which
/// with both fog bytes ([`FOG_BYTES`]) clear is the planar gate
/// ([`planar_gate`]).
pub const PLANAR_READY: u32 = 0x004b_a004;

/// Bit 7 of the record's `+0`: the record has a layer-16 entry at all.
pub const RECORD_FOG: u32 = 1 << 7;
/// Bit 8 of the record's `+0`: the record's entry exists only without the
/// planar gate (implementation 1); clear, it is implementation 2 with the
/// gate and 0 without.
pub const RECORD_FOG_UNGATED: u32 = 1 << 8;

/// The implementation layer 16's build stores in the entry's byte `+4`
/// for a record with flag word `record` (`0x0004cdc8`..`0x0004ce0c`), or
/// `None` for no entry (the layer draws nothing of the item):
///
/// - bit 7 clear: no entry;
/// - bit 8 clear: 2 with the planar gate, 0 without;
/// - bit 8 set: 1 without the planar gate, no entry with it.
pub fn layer_implementation(record: u32, planar: bool) -> Option<u8> {
    if record & RECORD_FOG == 0 {
        return None;
    }
    match (record & RECORD_FOG_UNGATED != 0, planar) {
        (false, true) => Some(2),
        (false, false) => Some(0),
        (true, false) => Some(1),
        (true, true) => None,
    }
}

/// The planar gate the build tests (`0x0004cdc8`..`0x0004cde7`): the byte
/// `[0x004ba004]` non-zero and both fog bytes clear. `None` when the words
/// do not read.
pub fn planar_gate<M: GuestRead + ?Sized>(mem: &M) -> Option<bool> {
    let ready = mem.read_u32(PLANAR_READY)? & 0xff != 0;
    let bytes = mem.read_u32(FOG_BYTES)? & 0x00ff_ff00 != 0;
    Some(ready && !bytes)
}

/// One structure item of the fog layer: what it draws and its shader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FogItem {
    pub owner: Owner,
    pub part: u8,
    /// The item's shader datum's low word, the tag index.
    pub shader: u16,
    /// The implementation the layer's build binds ([`layer_implementation`]);
    /// only layer 16's build is known here, so any other layer's is `None`.
    pub implementation: Option<u8>,
}

/// Whether the layer draw would draw layer 16 at all: its own gate
/// (`0x00044582`), as the native pass must apply it. `None` when the
/// gate's words do not read.
pub fn layer_draws(mem: &dyn GuestRead) -> Option<bool> {
    if mem.read_u32(FOG_MODE)? == 3 {
        return Some(true);
    }
    Some(mem.read_u32(FOG_BYTES)? & 0x00ff_ff00 != 0)
}

/// Items left to the guest by the late-layer walk, grouped by cause, and
/// each item's list slot with its cause (`build`, `handler`, `record`,
/// `subparts`, `object`, `material`, `order`; the sorted runs' `state`
/// and `entry`): what its `scene_kept_<layer>_<kind>_<cause>` names.
#[derive(Default)]
pub struct LateRefusals {
    pub build: u64,
    pub handler: u64,
    pub record: u64,
    pub subparts: u64,
    pub object: u64,
    pub material: u64,
    pub order: u64,
    /// A sorted run: skipping the item's draw would leave the device
    /// other than drawing it does (`layer_pass::skip_holds`).
    pub state: u64,
    /// A sorted run: an entry whose item the walk reads as building none.
    pub entry: u64,
    pub kept: Vec<(u32, &'static str)>,
}

impl LateRefusals {
    /// Slot `slot` keeps its guest draw under `cause`.
    pub fn keep(&mut self, slot: u32, cause: &'static str) {
        let n = match cause {
            "build" => &mut self.build,
            "handler" => &mut self.handler,
            "record" => &mut self.record,
            "subparts" => &mut self.subparts,
            "object" => &mut self.object,
            "order" => &mut self.order,
            "state" => &mut self.state,
            "entry" => &mut self.entry,
            _ => &mut self.material,
        };
        *n += 1;
        self.kept.push((slot, cause));
    }
}

/// The items of the current list the guest's layer draw still draws for
/// `layer` (6 or 16): those holding its bit
/// ([`crate::layer_items::held_items`], objects included), less, for layer
/// 16, a record with no entry for the layer ([`layer_implementation`]),
/// for which the layer draws nothing. `None` when the list does not read.
pub fn guest_items(mem: &dyn GuestRead, layer: u32) -> Option<Vec<crate::layer_items::Held>> {
    let held = crate::layer_items::held_items(mem, layer, true)?;
    if layer != FOG_LAYER as u32 {
        return Some(held);
    }
    let Some(planar) = planar_gate(mem) else { return Some(held) };
    let list = mem.read_u32(CURRENT_LIST)?;
    let items = mem.read_u32(list.checked_add(0x14)?)?;
    let entry = |slot: u32| -> Option<bool> {
        let arg = mem.read_u32(items.checked_add(ITEM_SIZE.checked_mul(slot)?)?.checked_add(0xc)?)?;
        let record = (arg >> 8) as u16 as i16;
        let flags = mem.read_u32(RENDER_RECORDS + RENDER_RECORD_SIZE * u32::try_from(record).ok()?)?;
        Some(layer_implementation(flags, planar).is_some())
    };
    // An item whose record does not read is kept: the guest may draw it.
    Some(held.into_iter().filter(|h| entry(h.slot) != Some(false)).collect())
}

/// What the walk makes of one list item of the late layer.
enum Class {
    /// Not in the layer, or a record the layer builds no entry for: the
    /// layer draws nothing of it.
    None,
    /// The guest draws it, for this cause.
    Kept(&'static str),
    /// The host draws it: the item's address, its mask and what it draws.
    Native(u32, u32, FogItem),
}

/// The current list of `layer` as the walk reads it: its items' base,
/// the first and the end slot, and the planar gate for layer 16.
struct List {
    items: u32,
    first: u32,
    count: u32,
    planar: Option<bool>,
}

fn list(mem: &dyn GuestRead, layer: u32) -> Option<List> {
    if mem.read_u32(CURRENT_LAYER)? != layer || layer >= 32 {
        return None;
    }
    let list = mem.read_u32(CURRENT_LIST)?;
    if list == 0 {
        return None;
    }
    let count = mem.read_u32(list.checked_add(4)?)?;
    let first = mem.read_u32(list.checked_add(0xc)?)?;
    let items = mem.read_u32(list.checked_add(0x14)?)?;
    if first > count || count - first > MAX_ITEMS {
        return None;
    }
    items.checked_add(count.checked_mul(ITEM_SIZE)?)?;
    let planar = if layer == FOG_LAYER as u32 { Some(planar_gate(mem)?) } else { None };
    Some(List { items, first, count, planar })
}

/// Slot `i` of `list` for `layer`: kept with its cause, the host's, or
/// nothing the layer draws. `native` names why the host does not draw an
/// item it reads. `None` when a word does not read.
fn classify(
    mem: &dyn GuestRead,
    list: &List,
    layer: u32,
    i: u32,
    native: &dyn Fn(FogItem) -> Result<(), &'static str>,
) -> Option<Class> {
    let item = list.items + ITEM_SIZE * i;
    let mask = mem.read_u32(item + 0x10)?;
    if mask & (1u32 << layer) == 0 {
        return Some(Class::None);
    }
    if mem.read_u32(item)? != GEOMETRY_BUILD {
        return Some(Class::Kept("build"));
    }
    let arg = mem.read_u32(item + 0xc)?;
    let record = (arg >> 8) as u16 as i16;
    if record < 0 {
        return Some(Class::Kept("record"));
    }
    let base = RENDER_RECORDS + RENDER_RECORD_SIZE * record as u32;
    let flags = mem.read_u32(base)?;
    let implementation = match list.planar {
        Some(planar) => match layer_implementation(flags, planar) {
            Some(i) => Some(i),
            None => return Some(Class::None),
        },
        None => None,
    };
    if mem.read_u32(item + 4)? != GEOMETRY_DRAW {
        return Some(Class::Kept("handler"));
    }
    // This handler returns before drawing layer 16 when bit 14 is
    // set (0x0004d14e). It still writes the current shader on entry.
    if list.planar.is_some() && flags & (1 << 14) != 0 {
        return Some(Class::Kept("record"));
    }
    if mem.read_u32(base + 4)? != u32::MAX {
        return Some(Class::Kept("object"));
    }
    // The batch owns a complete part. Let the emitter choose its
    // ranges when the render record enables subpart selection.
    if flags & scene_extract::layout::object_walk::RECORD_SUBPARTS != 0 {
        return Some(Class::Kept("subparts"));
    }
    let packed = mem.read_u32(base + 0xc)?;
    let owner = if flags & (1 << 12) == 0 {
        Owner::Cluster((packed >> 9) & 0x1ff)
    } else {
        Owner::Instance((packed >> 18) & 0x7ff)
    };
    let shader = mem.read_u32(item + 8)? as u16;
    let fog_item = FogItem { owner, part: arg as u8, shader, implementation };
    Some(match native(fog_item) {
        Ok(()) => Class::Native(item, mask, fog_item),
        Err(why) => Class::Kept(why),
    })
}

/// Clears `layer`'s bit on `accepted` (address, mask, item), in order.
fn clear(mem: &mut dyn GuestWrite, layer: u32, accepted: Vec<(u32, u32, FogItem)>) -> (Vec<FogItem>, Cleared) {
    let bit = 1u32 << layer;
    let mut cleared = Cleared { layer, items: Vec::with_capacity(accepted.len()) };
    let mut drawn = Vec::with_capacity(accepted.len());
    for (item, mask, fog_item) in accepted {
        if mem.write_u32(item + 0x10, mask & !bit).is_none() {
            break;
        }
        cleared.items.push(item);
        drawn.push(fog_item);
    }
    (drawn, cleared)
}

/// Clears the layer bit for accepted geometry, before the layer's build.
/// A layer-16 geometry build can omit the entry for either an object or
/// structure record. Such a record leaves no entry for the layer sort and
/// keeps its mask unchanged. When a real guest entry shares the layer with
/// accepted items, nothing is cleared here and the accepted items are
/// `order`: the guest's sort decides where each goes, and the bridge
/// draws them over the sorted entries ([`sorted_run`]).
/// Callers preview the writes until reservation commits.
pub fn clear_fog(
    mem: &mut dyn GuestWrite,
    layer: u32,
    native: &dyn Fn(FogItem) -> bool,
) -> Option<(Vec<FogItem>, Cleared, LateRefusals)> {
    let list = list(&*mem, layer)?;
    let native = |item: FogItem| if native(item) { Ok(()) } else { Err("material") };
    let mut accepted = Vec::new();
    let mut refused = LateRefusals::default();
    let mut guest_remainder = false;
    for i in list.first..list.count {
        match classify(&*mem, &list, layer, i, &native)? {
            Class::None => {}
            Class::Kept(why) => {
                refused.keep(i, why);
                guest_remainder = true;
            }
            Class::Native(item, mask, fog_item) => accepted.push((i, item, mask, fog_item)),
        }
    }
    if guest_remainder {
        for &(i, ..) in &accepted {
            refused.keep(i, "order");
        }
        accepted.clear();
    }
    let (drawn, cleared) = clear(mem, layer, accepted.into_iter().map(|(_, item, mask, f)| (item, mask, f)).collect());
    Some((drawn, cleared, refused))
}

/// One run of `layer`'s sorted entries the host draws, from entry `from`
/// ([`sorted_run`]): its items in the guest's order, with their list
/// slots and entry indices, and the entry that ends it, which the guest
/// draws, with its cause.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SortedRun {
    pub drawn: Vec<FogItem>,
    pub slots: Vec<u32>,
    pub entries: Vec<u32>,
    pub stop: Option<(u32, &'static str)>,
}

/// The run of `layer`'s sorted entries (`sorted`, read at the dispatch
/// boundary or after an entry) from entry `from`: each entry whose item
/// the host draws (`native`), up to the first the guest keeps, whose slot
/// and cause end the run (`entry` for one whose item reads as building
/// none). Entries the loop passes over are passed by. Nothing is written:
/// the caller passes the run's entries over once its pass commits
/// ([`crate::sorted_entries::Sorted::pass_over`]), and the guest draws the
/// entry that ended it, then the next run starts after it. `None` when the
/// list or an entry does not read, or an entry names a slot outside the
/// list.
pub fn sorted_run(
    mem: &dyn GuestRead,
    layer: u32,
    sorted: &crate::sorted_entries::Sorted,
    from: u32,
    native: &dyn Fn(FogItem) -> Result<(), &'static str>,
) -> Option<SortedRun> {
    let list = list(mem, layer)?;
    let mut run = SortedRun::default();
    for k in from..sorted.count {
        let e = sorted.entry(mem, k)?;
        if e.passed {
            continue;
        }
        if e.slot < list.first || e.slot >= list.count {
            return None;
        }
        match classify(mem, &list, layer, e.slot, native)? {
            Class::Native(_, _, item) => {
                run.drawn.push(item);
                run.slots.push(e.slot);
                run.entries.push(k);
            }
            Class::Kept(why) => {
                run.stop = Some((e.slot, why));
                break;
            }
            Class::None => {
                run.stop = Some((e.slot, "entry"));
                break;
            }
        }
    }
    Some(run)
}

/// Sets the bits [`clear_fog`] cleared back.
pub fn restore(mem: &mut dyn GuestWrite, cleared: &Cleared) {
    skip::restore(mem, cleared);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::tests::Mem;

    const LIST: u32 = 0x004c_1a48;
    const ITEMS: u32 = 0x0060_0000;
    const DRAW: u32 = 0x0004_d0b0;

    /// A layer-16 list of four items: a BSP cluster, an object, a BSP
    /// placement, and another build's; records 2 (cluster), 5 (object),
    /// 7 (placement).
    fn scene() -> Mem {
        let mut m = Mem::default();
        m.w(CURRENT_LAYER, 16);
        m.w(CURRENT_LIST, LIST);
        m.w(LIST, 100);
        m.w(LIST + 4, 3);
        m.w(LIST + 0xc, 0);
        m.w(LIST + 0x14, ITEMS);
        let item = |m: &mut Mem, i: u32, build: u32, record: u32| {
            let a = ITEMS + ITEM_SIZE * i;
            m.w(a, build);
            m.w(a + 4, DRAW);
            m.w(a + 8, 0xe000_0010 + i);
            m.w(a + 0xc, record << 8 | (i + 1));
            m.w(a + 0x10, 1 << 16 | 1 << 3);
        };
        item(&mut m, 0, GEOMETRY_BUILD, 2);
        item(&mut m, 1, GEOMETRY_BUILD, 5);
        item(&mut m, 2, GEOMETRY_BUILD, 7);
        item(&mut m, 3, 0x0005_0000, 2);
        m.w(RENDER_RECORDS + 0x20 * 2 + 4, u32::MAX);
        m.w(RENDER_RECORDS + 0x20 * 2, RECORD_FOG);
        m.w(RENDER_RECORDS + 0x20 * 2 + 0xc, 37 << 9);
        m.w(RENDER_RECORDS + 0x20 * 5, 0);
        m.w(RENDER_RECORDS + 0x20 * 5 + 4, 0xe1a3_0004);
        m.w(RENDER_RECORDS + 0x20 * 7 + 4, u32::MAX);
        m.w(RENDER_RECORDS + 0x20 * 7, 1 << 12 | RECORD_FOG);
        m.w(RENDER_RECORDS + 0x20 * 7 + 0xc, 140 << 18);
        // The planar gate: the ready byte set, both fog bytes clear.
        m.w(PLANAR_READY, 1);
        m.w(FOG_BYTES, 0);
        m
    }

    fn mask(m: &Mem, i: u32) -> u32 {
        m.read_u32(ITEMS + ITEM_SIZE * i + 0x10).unwrap()
    }

    #[test]
    fn the_gate_is_the_layer_draws_own() {
        let mut m = scene();
        m.w(FOG_MODE, 0);
        m.w(FOG_BYTES, 0);
        assert_eq!(layer_draws(&m), Some(false));
        m.w(FOG_MODE, 3);
        assert_eq!(layer_draws(&m), Some(true));
        m.w(FOG_MODE, 1);
        assert_eq!(layer_draws(&m), Some(false), "mode 1 alone does not draw");
        for word in [0x0000_0100, 0x0001_0000] {
            m.w(FOG_BYTES, word);
            assert_eq!(layer_draws(&m), Some(true), "a fog byte ({word:#x}) draws");
        }
    }

    #[test]
    fn a_native_layer_ignores_items_outside_the_layer_and_list() {
        let mut m = scene();
        m.w(ITEMS + ITEM_SIZE + 0x10, 1 << 3);
        let (drawn, cleared, _) = clear_fog(&mut m, 16, &|_| true).unwrap();
        assert_eq!(
            drawn,
            vec![
                FogItem { owner: Owner::Cluster(37), part: 1, shader: 0x0010, implementation: Some(2) },
                FogItem { owner: Owner::Instance(140), part: 3, shader: 0x0012, implementation: Some(2) },
            ],
            "both layer-16 structure items are accepted"
        );
        assert_eq!(cleared.items, vec![ITEMS, ITEMS + ITEM_SIZE * 2]);
        assert_eq!(mask(&m, 0), 1 << 3, "layer 3 kept, layer 16 gone");
        assert_eq!(mask(&m, 1), 1 << 3, "the object is outside layer 16");
        assert_eq!(mask(&m, 3), 1 << 16 | 1 << 3, "the spare slot is outside the list");
        restore(&mut m, &cleared);
        assert_eq!(mask(&m, 0), 1 << 16 | 1 << 3);
    }

    #[test]
    fn interleaved_draws_stay_for_the_guest_sort_and_count_the_refusals() {
        for layer in [6, 16] {
            for (build, model) in [
                (GEOMETRY_BUILD, 0xe1a3_0004), // An object.
                (0x0005_0000, u32::MAX),       // Another build.
                (GEOMETRY_BUILD, u32::MAX),   // A declined structure item.
            ] {
                let mut m = scene();
                m.w(CURRENT_LAYER, layer);
                m.w(LIST + 4, 4);
                let expected = (1 << layer) | (1 << 3);
                for i in 0..4 {
                    m.w(ITEMS + ITEM_SIZE * i + 0x10, expected);
                }
                m.w(ITEMS + ITEM_SIZE, build);
                let record = RENDER_RECORDS + RENDER_RECORD_SIZE * 5;
                m.w(record, RECORD_FOG);
                m.w(record + 4, model);
                m.w(record + 0xc, 19 << 9);

                let (drawn, cleared, refused) = clear_fog(&mut m, layer, &|item| item.part != 2).unwrap();
                assert!(drawn.is_empty());
                assert!(cleared.items.is_empty());
                assert_eq!(refused.order, 2);
                assert_eq!(refused.build + refused.object + refused.material, 2);
                for i in 0..4 {
                    assert_eq!(mask(&m, i), expected, "layer {layer}, item {i}");
                }
            }
        }
    }

    #[test]
    fn subpart_selection_keeps_the_complete_part_out_of_the_batch() {
        let mut m = scene();
        m.w(RENDER_RECORDS + RENDER_RECORD_SIZE * 2, RECORD_FOG | scene_extract::layout::object_walk::RECORD_SUBPARTS);
        let (drawn, cleared, refused) = clear_fog(&mut m, 16, &|_| true).unwrap();
        assert!(drawn.is_empty() && cleared.items.is_empty());
        assert_eq!((refused.subparts, refused.order), (1, 1));
    }

    #[test]
    fn an_object_without_a_fog_entry_leaves_the_following_placement_eligible() {
        for flags in [0, RECORD_FOG | RECORD_FOG_UNGATED] {
            let mut m = scene();
            m.w(RENDER_RECORDS + RENDER_RECORD_SIZE * 5, flags);
            let (drawn, cleared, refused) = clear_fog(&mut m, 16, &|_| true).unwrap();
            assert_eq!(drawn.len(), 2);
            assert_eq!(cleared.items, [ITEMS, ITEMS + ITEM_SIZE * 2]);
            assert_eq!((refused.object, refused.order), (0, 0));
            assert_eq!(mask(&m, 1), (1 << 16) | (1 << 3));
        }
    }

    #[test]
    fn the_walk_clears_only_what_the_host_accepts() {
        let mut m = scene();
        m.w(RENDER_RECORDS + 0x20 * 7, 1 << 12); // The placement builds no fog entry.
        let native = |i: FogItem| i == FogItem { owner: Owner::Cluster(37), part: 1, shader: 0x0010, implementation: Some(2) };
        let (drawn, cleared, _) = clear_fog(&mut m, 16, &native).unwrap();
        assert_eq!(drawn.len(), 1);
        assert_eq!(cleared.items, vec![ITEMS]);
        assert_eq!(mask(&m, 2), 1 << 16 | 1 << 3, "a placement the host leaves");
        // A shader the host does not draw with: kept, even on the part.
        let other = |i: FogItem| i.shader == 0x0099;
        let mut m = scene();
        assert!(clear_fog(&mut m, 16, &other).unwrap().0.is_empty());
    }

    /// The chooser of `0x0004cdc8`, every row of its table.
    #[test]
    fn the_layer_16_build_picks_the_implementation_from_the_record_and_the_gate() {
        assert_eq!(layer_implementation(0, true), None, "bit 7 clear: no entry");
        assert_eq!(layer_implementation(RECORD_FOG_UNGATED, false), None, "bit 7 clear whatever bit 8 says");
        assert_eq!(layer_implementation(RECORD_FOG, true), Some(2));
        assert_eq!(layer_implementation(RECORD_FOG, false), Some(0));
        assert_eq!(layer_implementation(RECORD_FOG | RECORD_FOG_UNGATED, false), Some(1));
        assert_eq!(layer_implementation(RECORD_FOG | RECORD_FOG_UNGATED, true), None);
    }

    #[test]
    fn the_planar_gate_wants_the_ready_byte_and_both_fog_bytes_clear() {
        let mut m = scene();
        assert_eq!(planar_gate(&m), Some(true));
        m.w(PLANAR_READY, 0x100); // a byte above the one the build reads
        assert_eq!(planar_gate(&m), Some(false));
        m.w(PLANAR_READY, 1);
        for word in [0x0000_0100, 0x0001_0000] {
            m.w(FOG_BYTES, word);
            assert_eq!(planar_gate(&m), Some(false), "a fog byte ({word:#x}) closes it");
        }
        m.w(FOG_BYTES, 0x0000_00ff); // the word's byte 0 is not one of the two
        assert_eq!(planar_gate(&m), Some(true));
        m.0.remove(&PLANAR_READY);
        assert_eq!(planar_gate(&m), None, "an unreadable gate is not a closed one");
    }

    #[test]
    fn the_walk_carries_each_items_implementation_and_skips_records_with_no_entry() {
        // The gate shut: cluster record 2 (bit 8 clear) binds 0, the
        // placement's (bit 8 set) binds 1.
        let mut m = scene();
        m.w(ITEMS + ITEM_SIZE + 0x10, 1 << 3); // the object is not in layer 16
        m.w(FOG_BYTES, 0x0000_0100);
        m.w(RENDER_RECORDS + 0x20 * 7, 1 << 12 | RECORD_FOG | RECORD_FOG_UNGATED);
        let (drawn, _, _) = clear_fog(&mut m, 16, &|_| true).unwrap();
        let got: Vec<_> = drawn.iter().map(|i| (i.owner, i.implementation)).collect();
        assert_eq!(got, vec![(Owner::Cluster(37), Some(0)), (Owner::Instance(140), Some(1))]);
        // The gate open: the placement has no entry, so the guest draws
        // nothing of it: it is not drawn natively and does not stop the
        // prefix, wherever it sits.
        let mut m = scene();
        m.w(ITEMS + ITEM_SIZE + 0x10, 1 << 3);
        m.w(RENDER_RECORDS + 0x20 * 7, 1 << 12 | RECORD_FOG | RECORD_FOG_UNGATED);
        let (drawn, cleared, _) = clear_fog(&mut m, 16, &|_| true).unwrap();
        assert_eq!(drawn.len(), 1);
        assert_eq!(drawn[0].implementation, Some(2));
        assert_eq!(cleared.items, vec![ITEMS]);
        assert_eq!(mask(&m, 2), 1 << 16 | 1 << 3, "the entry-less item keeps its bit: nothing draws it");
        // A record with bit 7 clear: no entry either.
        let mut m = scene();
        m.w(ITEMS + ITEM_SIZE + 0x10, 1 << 3);
        m.w(RENDER_RECORDS + 0x20 * 2, 0);
        let (drawn, _, _) = clear_fog(&mut m, 16, &|_| true).unwrap();
        assert_eq!(drawn.len(), 1);
        assert_eq!(drawn[0].owner, Owner::Instance(140));
        // An unreadable gate refuses the walk.
        let mut m = scene();
        m.0.remove(&PLANAR_READY);
        assert!(clear_fog(&mut m, 16, &|_| true).is_none());
    }

    #[test]
    fn another_layer_or_no_list_writes_nothing() {
        let mut m = scene();
        m.w(CURRENT_LAYER, 3);
        assert!(clear_fog(&mut m, 16, &|_| true).is_none());
        m.w(CURRENT_LAYER, 16);
        m.w(CURRENT_LIST, 0);
        assert!(clear_fog(&mut m, 16, &|_| true).is_none());
        assert_eq!(mask(&m, 0), 1 << 16 | 1 << 3);
    }

    /// The sorted entries of the test list at the dispatch boundary, by
    /// item slot in draw order.
    fn sorted(m: &mut Mem, slots: &[u32]) -> crate::sorted_entries::Sorted {
        const ESP: u32 = 0x0070_0000;
        const TARGET: u32 = 0x0071_0000;
        m.w(TARGET + 0x100, 0);
        let s = crate::sorted_entries::Sorted::at(ESP, slots.len() as u32).unwrap();
        for (k, &slot) in slots.iter().enumerate() {
            let e = s.buffer + crate::sorted_entries::ENTRY_SIZE * k as u32;
            for w in 0..6 {
                m.w(e + 4 * w, 0);
            }
            m.w(e, slot);
            m.w(e + 0x10, TARGET);
        }
        s
    }

    /// The guest's sort put the placement first, the object's fog next and
    /// the cluster last: the first run is the placement, ended by the
    /// object, which the guest draws; the next run, after it, is the
    /// cluster.
    #[test]
    fn a_sorted_run_ends_at_the_entry_the_guest_keeps_and_the_next_starts_after_it() {
        let mut m = scene();
        m.w(RENDER_RECORDS + 0x20 * 5, RECORD_FOG);
        let s = sorted(&mut m, &[2, 1, 0]);
        let run = sorted_run(&m, 16, &s, 0, &|_| Ok(())).unwrap();
        assert_eq!(run.drawn.iter().map(|i| i.owner).collect::<Vec<_>>(), vec![Owner::Instance(140)]);
        assert_eq!((run.slots, run.entries, run.stop), (vec![2], vec![0], Some((1, "object"))));
        let run = sorted_run(&m, 16, &s, 2, &|_| Ok(())).unwrap();
        assert_eq!((run.slots, run.entries, run.stop), (vec![0], vec![2], None));
        assert_eq!(mask(&m, 0), 1 << 16 | 1 << 3, "nothing written");
    }

    /// The host's own cause ends a run; a run from past the end is empty.
    #[test]
    fn a_sorted_run_stops_at_the_hosts_cause() {
        let mut m = scene();
        m.w(ITEMS + ITEM_SIZE + 0x10, 1 << 3);
        let s = sorted(&mut m, &[2, 0]);
        let state = |i: FogItem| if i.owner == Owner::Instance(140) { Err("state") } else { Ok(()) };
        let run = sorted_run(&m, 16, &s, 0, &state).unwrap();
        assert_eq!((run.drawn.len(), run.stop), (0, Some((2, "state"))));
        assert_eq!(sorted_run(&m, 16, &s, 2, &state).unwrap(), SortedRun::default());
    }

    /// An entry naming a slot outside the list refuses the run.
    #[test]
    fn a_sorted_run_refuses_an_entry_outside_the_list() {
        let mut m = scene();
        let s = sorted(&mut m, &[0, 9]);
        assert!(sorted_run(&m, 16, &s, 0, &|_| Ok(())).is_none());
    }

    /// Each item the walk leaves to the guest names its slot and cause,
    /// and the items the guest still draws skip a record with no layer-16
    /// entry: the layer draws nothing of it.
    #[test]
    fn each_kept_item_names_its_slot_and_an_entryless_record_is_not_drawn() {
        let mut m = scene();
        m.w(RENDER_RECORDS + RENDER_RECORD_SIZE * 2, RECORD_FOG | scene_extract::layout::object_walk::RECORD_SUBPARTS);
        let (_, _, refused) = clear_fog(&mut m, 16, &|_| true).unwrap();
        assert_eq!(refused.kept, vec![(0, "subparts"), (2, "order")]);
        let slots: Vec<u32> = guest_items(&m, 16).unwrap().iter().map(|h| h.slot).collect();
        assert_eq!(slots, vec![0, 2], "the object's record has no layer-16 entry");
        m.w(CURRENT_LAYER, 6);
        for i in 0..3 {
            m.w(ITEMS + ITEM_SIZE * i + 0x10, 1 << 6);
        }
        let slots: Vec<u32> = guest_items(&m, 6).unwrap().iter().map(|h| h.slot).collect();
        assert_eq!(slots, vec![0, 1, 2], "layer 6 has no entry test");
    }
}
