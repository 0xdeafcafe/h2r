//! `memory.tags` (docs/extensions/agent/agent-api-world.md, "`memory.tags`"):
//! where the loaded map's tag memory sits in the physical arena and how
//! much room lies after it, so the multiplayer tag-memory bound
//! (`map::writer::MULTIPLAYER_METADATA_BOUND`) can be set from a number.
//!
//! The loader `0x1228f0` takes the header's `+0x1c`, rounded up to a page,
//! from the arena's low cursor and keeps the base in `[0x5476fc]`; the game
//! carves from the high cursor down; `0x12c1e0` then hands the pages
//! between the cursors to one pool (docs/formats/map/map-format.md, "The tag
//! arena" and "Growing the metadata"). Cursors are physical addresses
//! (`map::arena::ALIAS + p` is the virtual one); each is an array indexed by
//! the arena's stack depth `[0x4e6420]`.

use guest_layout::GuestMemory;
use map::arena::{ALIAS, cursors};
use serde_json::{Value, json};

use crate::{Access, Agent};

/// The arena's stack depth.
const DEPTH: u32 = 0x004e_6420;
/// The base the loader placed the map at (virtual).
const LOADER_BASE: u32 = 0x0054_76fc;
/// The header copy the loader read; `+0x10` index, `+0x14` index size,
/// `+0x18` metadata size, `+0x1c` total.
const LOADER_HEADER: u32 = 0x0054_7700;
const PAGE: u32 = 0x1000;
/// Cursors per side (`cursors::HIGH - cursors::LOW` is five words).
const DEPTHS: u32 = 5;

/// `memory.tags`' answer. A word that cannot be read is `null`, and so is
/// every figure that needs it.
pub fn tags(m: &dyn GuestMemory) -> Value {
    let word = |at: u32| m.u32(at).ok();
    let depth = word(DEPTH).filter(|d| *d < DEPTHS);
    let at_depth = |first: u32| depth.and_then(|d| word(first + 4 * d));
    let (low, high) = (at_depth(cursors::LOW), at_depth(cursors::HIGH));
    let base = word(LOADER_BASE).filter(|b| *b != 0);
    let asked = word(LOADER_HEADER + 0x1c);
    let taken = asked.and_then(|a| a.checked_add(PAGE - 1)).map(|a| a & !(PAGE - 1));
    let virt = |p: u32| ALIAS.checked_add(p);
    // The loader's end: the base plus the pages it took.
    let loader_end = base.zip(taken).and_then(|(b, t)| b.checked_add(t));
    let high_v = high.and_then(virt);
    let low_v = low.and_then(virt);
    // What lies between the cursors: the pages `0x12c1e0` gives the pool.
    let gap = low.zip(high).map(|(l, h)| i64::from(h) - i64::from(l));
    // The room after the loader's pages up to the next allocation, and the
    // largest header `+0x1c` that would have fit before it.
    let after_tags = loader_end.zip(high_v).map(|(e, h)| i64::from(h) - i64::from(e));
    let largest = base.zip(high_v).map(|(b, h)| i64::from(h) - i64::from(b));
    json!({
        "loaded": base.is_some(),
        "base": base,
        "header_total": asked,
        "header_index": word(LOADER_HEADER + 0x10),
        "header_index_size": word(LOADER_HEADER + 0x14),
        "header_metadata_size": word(LOADER_HEADER + 0x18),
        "pages_taken": taken,
        "loader_end": loader_end,
        "depth": depth,
        "low_bound": word(cursors::LOW_BOUND),
        "high_bound": word(cursors::HIGH_BOUND),
        "low_cursor": low,
        "high_cursor": high,
        "low_cursor_virtual": low_v,
        "next_allocation": high_v,
        "gap_between_cursors": gap,
        "room_after_tags": after_tags,
        "largest_total_that_fits": largest,
    })
}

/// Registers `memory.tags`.
pub fn install(agent: &Agent) {
    agent.add_game_method("memory.tags", Access::Read, |_, ctx| {
        let mut v = ctx.with_guest(|m| Ok(tags(m)))?;
        v["at"] = json!(ctx.at);
        Ok(v)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    /// A retail-shaped state: a map of `total` bytes at the tag base, the
    /// low cursor after it, the high cursor `room` bytes above that.
    fn loaded(total: u32, room: u32) -> FakeGuest {
        let mut m = FakeGuest::new();
        let low = 0x61000 + total.next_multiple_of(PAGE);
        m.put_u32(DEPTH, 0)
            .put_u32(cursors::LOW_BOUND, 0x61000)
            .put_u32(cursors::HIGH_BOUND, 0x3945000)
            .put_u32(cursors::LOW, low)
            .put_u32(cursors::HIGH, low + room)
            .put_u32(LOADER_BASE, map::arena::TAG_CACHE_BASE)
            .put_u32(LOADER_HEADER + 0x1c, total);
        m
    }

    #[test]
    fn an_unloaded_game_reads_as_not_loaded_with_null_figures() {
        let v = tags(&FakeGuest::new());
        assert_eq!(v["loaded"], false);
        assert!(v["base"].is_null() && v["room_after_tags"].is_null());
        assert!(v["largest_total_that_fits"].is_null());
    }

    #[test]
    fn the_room_is_the_gap_from_the_pages_the_loader_took_to_the_high_cursor() {
        let m = loaded(0xf2_d123, 0x20_0000);
        let v = tags(&m);
        assert_eq!(v["loaded"], true);
        assert_eq!(v["base"], 0x8006_1000u32);
        assert_eq!(v["header_total"], 0xf2_d123u32);
        assert_eq!(v["pages_taken"], 0xf2_e000u32);
        assert_eq!(v["loader_end"], 0x8006_1000u32 + 0xf2_e000);
        assert_eq!(v["next_allocation"], 0x8006_1000u32 + 0xf2_e000 + 0x20_0000);
        assert_eq!(v["gap_between_cursors"], 0x20_0000);
        assert_eq!(v["room_after_tags"], 0x20_0000);
        assert_eq!(v["largest_total_that_fits"], 0xf2_e000 + 0x20_0000);
    }

    #[test]
    fn the_cursors_are_read_at_the_arena_depth() {
        let mut m = loaded(0x10_0000, 0x1000);
        m.put_u32(DEPTH, 2)
            .put_u32(cursors::LOW + 8, 0x200_0000)
            .put_u32(cursors::HIGH + 8, 0x300_0000);
        let v = tags(&m);
        assert_eq!(v["depth"], 2);
        assert_eq!(v["low_cursor"], 0x200_0000u32);
        assert_eq!(v["next_allocation"], 0x8000_0000u32 + 0x300_0000);
        // A depth past the table is unreadable, not a wild read.
        m.put_u32(DEPTH, 9);
        assert!(tags(&m)["high_cursor"].is_null());
    }

    #[test]
    fn a_high_cursor_below_the_loader_end_reads_as_negative_room() {
        assert_eq!(tags(&loaded(0x40_0000, 0))["room_after_tags"], 0);
        let mut m = loaded(0x40_0000, 0);
        m.put_u32(cursors::HIGH, 0x61000 + 0x30_0000);
        assert_eq!(tags(&m)["room_after_tags"], -0x10_0000);
    }
}
