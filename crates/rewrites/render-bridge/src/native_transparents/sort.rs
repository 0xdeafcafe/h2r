//! The sorted list's pass, told by the caller's return address
//! (native-only plan, `nor-7a`; docs/rewrites/native-render/world/native-transparents.md, "The
//! sort in Rust").
//!
//! | Guest | Cut |
//! |---|---|
//! | `0x0001e370`'s index fill and `TRANSPARENT_SORT` (`0x0013df80`, comparator `0x0001e700`), `TRANSPARENT_ORDER_BEGIN..TRANSPARENT_ORDER_READY` | the live rows' order from `native_scene_lists::transparents`, written to `[0x004b628c]`, then a jump to `TRANSPARENT_ORDER_READY` |
//!
//! The list has two callers: slot 9's sorted transparents (`0x0002c19a`,
//! returning to `0x0002c19f`) and the first person's sorted pass
//! `0x00040870` in slot 10 (returning to `0x00040875`). [`Pass`] tells
//! them apart by the return address, which sits [`RETURN_OFFSET`] above
//! `esp` at both sites. A call from anywhere else panics
//! (`transparent sort: caller`); the guest sort never runs.

use guest_layout::memory::GuestMemory;
use frame_scene::ViewSlot;

/// Where slot 9's call `0x0002c19a` returns.
pub const WORLD_RETURN: u32 = 0x0002_c19f;
/// Where `0x00040870`'s call returns (slot 10).
pub const FIRST_PERSON_RETURN: u32 = 0x0004_0875;
/// The return address's place above `esp` at `TRANSPARENT_ORDER_BEGIN`
/// and `TRANSPARENT_ORDER_READY`: three saved registers and 8 bytes of
/// locals (`0x0001e370..0x0001e375`); the sort pops its own arguments.
pub const RETURN_OFFSET: u32 = 0x14;

/// Which call of the sorted list this is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    /// Slot 9: the world's sorted transparents and layer 15.
    World,
    /// Slot 10: the first person's sorted pass `0x00040870`.
    FirstPerson,
    /// A caller the call scan does not name.
    Other,
}

impl Pass {
    pub fn of_return(ret: u32) -> Self {
        match ret {
            WORLD_RETURN => Self::World,
            FIRST_PERSON_RETURN => Self::FirstPerson,
            _ => Self::Other,
        }
    }

    /// The pass of the call whose `esp` at either order site is `esp`.
    pub fn at(mem: &dyn GuestMemory, esp: u32) -> Self {
        esp.checked_add(RETURN_OFFSET)
            .and_then(|at| mem.u32(at).ok())
            .map_or(Self::Other, Self::of_return)
    }

    /// The view slot the pass's entries draw in.
    pub fn slot(self) -> Option<ViewSlot> {
        match self {
            Self::World => Some(ViewSlot::Transparents),
            Self::FirstPerson => Some(ViewSlot::FirstPerson),
            Self::Other => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;

    #[test]
    fn the_first_person_sorted_pass_draws_in_slot_10() {
        let esp = 0x1_0000;
        let mut m = FlatMemory::new(esp, 0x40);
        m.set_u32(esp + RETURN_OFFSET, FIRST_PERSON_RETURN).unwrap();
        let pass = Pass::at(&m, esp);
        assert_eq!(pass, Pass::FirstPerson);
        assert_eq!(pass.slot().and_then(ViewSlot::number), Some(10));
        m.set_u32(esp + RETURN_OFFSET, WORLD_RETURN).unwrap();
        assert_eq!(Pass::at(&m, esp).slot().and_then(ViewSlot::number), Some(9));
        m.set_u32(esp + RETURN_OFFSET, 0x0004_1234).unwrap();
        assert_eq!(Pass::at(&m, esp).slot(), None);
    }
}
