//! Layer lists and the packed geometry arguments used by scene extraction.
//!
//! Research points (Code):
//!
//! - The layer draw `0x00044550` reads the current layer at `0x00467130`
//!   and the current list at `0x00467138`.
//! - A list: `+0` capacity, `+4` count, `+8` the OR of the item masks,
//!   `+0xc` the first item, `+0x14` the items, `0x18` bytes each (appended
//!   by `0x0003b9d0`).
//! - An item: `+0` build, `+4` draw, `+8` shader, `+0xc` argument (render
//!   record index `<< 8`, read back with `sar 8` and `movsx` of the low
//!   word at `0x0004cc02`), `+0x10` layer mask.
//! - Structure and model geometry build with `0x0004cbf0`; its render
//!   record (`0x004ba138 + 0x20 · index`) has `+4` an object's render
//!   model tag datum, `-1` for BSP clusters and instanced geometry (not the
//!   object handle: `crate::layout::objects::record_owner` finds that).
//! - Which BSP geometry a structure item draws (the build `0x0004cbf0`,
//!   `0x0004cec1`..`0x0004cf21`): the record's `+0` bit 12 clear, a cluster
//!   (`+0xc` bits 9..17, the structure BSP's clusters at `+0xa0`, `0xb0`
//!   each); set, an instanced-geometry placement (`+0xc` bits 18..28, the
//!   placements at `+0x144`, `0x58` each); then the argument's low byte
//!   is the index into that section's parts (`[section+4] + 0x48·part`).
//! - The geometry draw `0x0004d0b0` switches the stencil around an item in
//!   layers 1 and 3: before it (`0x0004d640`), with either flag byte
//!   `0x00485a75`, `0x00485a76` set, mode 0 (stencil off); else, when the
//!   render record's `+0` has bit 14, mode 2 (`ALWAYS`, reference `0xff`,
//!   `REPLACE` on pass); after it (`0x0004d720`), on either condition,
//!   mode 1 (the same with reference 0). Modes by `0x00015370`'s table at
//!   `0x00015658`. Bit 14 is the item's visibility flag `0x200` moved up
//!   (`0x001332f0`). An item with neither leaves the stencil as the layer
//!   found it.

use crate::GuestRead;
pub use guest_layout::global::fog_bytes_set;
use frame_scene::Owner;

pub const CURRENT_LAYER: u32 = guest_layout::global::RENDER_LAYER.base;
pub const CURRENT_LIST: u32 = guest_layout::global::RENDER_LIST.base;
pub const RENDER_RECORDS: u32 = guest_layout::global::RENDER_RECORDS.base;
pub const RENDER_RECORD_SIZE: u32 = 0x20;
pub const GEOMETRY_BUILD: u32 = 0x0004_cbf0;
pub const ITEM_SIZE: u32 = 0x18;
/// The lightmap layer the native world replaces in stage 1.
pub const LIGHTMAP_LAYER: u32 = 3;
/// Items walked at most (the list's capacity is far below).
pub const MAX_ITEMS: u32 = 1 << 16;
/// The geometry draw (an item's `+4`) that switches the stencil.
pub const GEOMETRY_DRAW: u32 = 0x0004_d0b0;
/// The word holding the two flag bytes `0x00485a75` and `0x00485a76` (its
/// bytes 1 and 2): either set, layers 1 and 3 draw their items with the
/// stencil off.
pub const STENCIL_OFF_FLAGS: u32 = guest_layout::global::RENDER_FLAGS.base;

/// The geometry build reads bits 8..23 as a signed record index. The
/// high byte belongs to neither the index nor the part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GeometryItem {
    pub record: u16,
    pub part: u8,
}

impl GeometryItem {
    pub fn decode(argument: u32) -> Option<Self> {
        let record = (argument >> 8) as i16;
        Some(Self { record: record.try_into().ok()?, part: argument as u8 })
    }

    pub fn read(mem: &dyn GuestRead, item: u32) -> Option<Self> {
        if mem.read_u32(item)? != GEOMETRY_BUILD {
            return None;
        }
        Self::decode(mem.read_u32(item.checked_add(0xc)?)?)
    }

    pub fn record_address(self) -> u32 {
        RENDER_RECORDS + RENDER_RECORD_SIZE * u32::from(self.record)
    }

    /// The caller has identified the record as structure geometry by its
    /// absent model datum. Bit 12 selects which field holds the owner.
    pub fn structure_owner(flags: u32, packed: u32) -> Owner {
        if flags & (1 << 12) == 0 {
            Owner::Cluster((packed >> 9) & 0x1ff)
        } else {
            Owner::Instance((packed >> 18) & 0x7ff)
        }
    }

    #[cfg(any(feature = "frame-step", test))]
    pub(crate) fn structure(mem: &dyn GuestRead, item: u32) -> Option<Self> {
        let geometry = Self::read(mem, item)?;
        (mem.read_u32(geometry.record_address() + super::object_nodes::RECORD_MODEL)? == u32::MAX)
            .then_some(geometry)
    }

    #[cfg(any(feature = "frame-step", test))]
    pub(crate) fn structure_part(self, mem: &dyn GuestRead) -> Option<(Owner, u32)> {
        let base = self.record_address();
        let packed = mem.read_u32(base + super::object_nodes::RECORD_KEY)?;
        let owner = Self::structure_owner(mem.read_u32(base)?, packed);
        Some((owner, self.part.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Mem;

    #[test]
    fn geometry_argument_uses_a_signed_word_and_an_unsigned_part() {
        assert_eq!(GeometryItem::decode(0xff7f_ffff), Some(GeometryItem { record: 32767, part: 255 }));
        assert_eq!(GeometryItem::decode(0x0080_0000), None);
        assert_eq!(GeometryItem::decode(0x00ff_ff04), None);
    }

    #[test]
    fn a_structure_item_names_its_cluster_or_placement_and_part() {
        let mut m = Mem::default();
        let item = 0x0060_0000;
        let record = RENDER_RECORDS + 2 * RENDER_RECORD_SIZE;
        m.w(item, GEOMETRY_BUILD);
        m.w(item + 0xc, 2 << 8 | 4);
        m.w(record + 4, u32::MAX);
        m.w(record + 0xc, 140 << 18 | 37 << 9 | 0x15);
        m.w(record, 0x40);
        let part = |m: &Mem| GeometryItem::structure(m, item)?.structure_part(m);
        assert_eq!(part(&m), Some((Owner::Cluster(37), 4)));
        m.w(record, 1 << 12);
        assert_eq!(part(&m), Some((Owner::Instance(140), 4)));
        m.w(record + 4, 0xe000_0001);
        assert_eq!(part(&m), None);
        m.w(item, 0);
        assert_eq!(GeometryItem::read(&m, item), None);
        m.w(u32::MAX - 3, GEOMETRY_BUILD);
        assert_eq!(GeometryItem::read(&m, u32::MAX - 3), None);
    }
}
