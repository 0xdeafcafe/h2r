//! The physical arena the tag cache loads into, and how far ours is grown
//! past retail's. One table for the runtime that reserves it, the hook that
//! moves the game's cursors, and the writer's metadata bounds. See
//! docs/formats/map/map-format.md, "The tag arena".
//!
//! Retail `0x0012b400` stores the arena's cursors (low `0x61000`, high
//! `0x3145000`, at `0x004e6424..`) and calls `XPhysicalAlloc(0x30e4000,
//! 0x61000, 0, PAGE_READWRITE)`. The cache loader (`0x1228f0`) takes the
//! map's `+0x1c` from the low end at `TAG_CACHE_BASE`, the game carves from
//! the high end, and `0x12c1e0` hands every page left between the cursors
//! to one pool (`0x13d8b0`). Growing the arena's high end moves nothing the
//! maps name: every tag address is relative to the fixed low end.

use std::ops::Range;

/// Physical RAM of a retail Xbox.
pub const RETAIL_RAM: u32 = 0x0400_0000;

/// The arena as retail `0x0012b400` reserves it (physical, end exclusive).
pub const RETAIL_ARENA: Range<u32> = 0x0006_1000..0x0314_5000;

/// What our runtime adds to the arena's high end and to guest RAM: 32 MiB.
/// This is the one setting; everything sized by the arena or by guest RAM
/// follows it ([`arena_for`], [`ram_for`]): `runtime::guest::RAM_SIZE`,
/// the kernel's physical memory, `lowering::fastmem::RAM_SIZE` and the
/// generated code's `H2_RAM_SIZE` (emit passes it with the build flags, so
/// the build stamp changes with it), the bounce ring, the hot-tags window
/// and the writer's metadata bounds. Changing it rebuilds the game image.
///
/// Every map's tag growth comes out of the pool that takes the arena's
/// free pages after the load, so growing the arena by this much lets a
/// map's `+0x1c` grow by this much while that pool stays as large as
/// retail's worst case. Guest RAM grows by the same amount, so what lies
/// after the arena (the XBE image, stacks, the kernel's and our own
/// physical allocations) keeps the room it had on a retail console.
/// Joined structures, navigation and mixed sandbox dependencies must fit
/// together. What to raise it to is read from `memory.tags`
/// (docs/formats/map/map-format.md, "The tag arena").
pub const GROWTH: u32 = 0x0200_0000;

/// The raise the tests exercise beside [`GROWTH`]: 96 MiB, guest RAM 160 MiB.
pub const RAISED_GROWTH: u32 = 0x0600_0000;

/// The end of the contiguous window: guest RAM must fit below it at
/// [`ALIAS`].
pub const ALIAS_END: u32 = 0xa000_0000;

/// The largest growth: guest RAM fills the window (448 MiB).
pub const GROWTH_MAX: u32 = ALIAS_END - ALIAS - RETAIL_RAM;

/// Growth comes in steps of one dirty-bitmap word: 64 pages of 4 KiB
/// (`lowering::fastmem::DIRTY_WORDS` is `RAM >> 18`).
pub const GROWTH_STEP: u32 = 0x0004_0000;

/// Why `growth` cannot be the arena's growth, or `None` when it can.
pub const fn growth_refusal(growth: u32) -> Option<&'static str> {
    if growth % GROWTH_STEP != 0 {
        Some("the arena's growth is not a whole number of 256 KiB steps")
    } else if growth > GROWTH_MAX {
        Some("the arena's growth puts guest RAM past the contiguous window")
    } else {
        None
    }
}

const _: () = assert!(growth_refusal(GROWTH).is_none() && growth_refusal(GROWTH + POOL_ROOM + HEAP_ROOM).is_none() && growth_refusal(RAISED_GROWTH).is_none());

/// The arena grown by `growth` (physical, end exclusive).
pub const fn arena_for(growth: u32) -> Range<u32> {
    RETAIL_ARENA.start..RETAIL_ARENA.end + growth
}

/// Guest RAM with the arena grown by `growth`.
pub const fn ram_for(growth: u32) -> u32 {
    RETAIL_RAM + growth
}

/// Bytes past the tag arena for the pools a running game fills beyond the
/// original's sizes (docs/engine/pool-sizes/pool-sizes.md): 8 MiB. The
/// runtime reserves them with the arena and guest RAM grows by them, but the
/// game's cursors stop short of them, so no tag or carve lands there.
/// Changing it rebuilds the game image, as [`GROWTH`] does.
pub const POOL_ROOM: u32 = 0x0080_0000;

/// Guest RAM past retail's for the physics heap's extra pages: 3 MiB. The
/// game commits that heap whole at boot from the memory after the arena, so
/// the raise (`pool_sizes`, "Physics memory") comes with this room and what
/// else lives there, live tag edits above all, keeps retail's. Changing it
/// rebuilds the game image, as [`GROWTH`] does.
pub const HEAP_ROOM: u32 = 0x0030_0000;

/// The arena the tag cache and the game's carves share (physical, end
/// exclusive).
pub const TAGS: Range<u32> = arena_for(GROWTH);

/// The larger pools' memory (physical, end exclusive), straight after
/// [`TAGS`].
pub const POOLS: Range<u32> = TAGS.end..TAGS.end + POOL_ROOM;

/// The arena our runtime reserves (physical, end exclusive): [`TAGS`] and
/// [`POOLS`].
pub const ARENA: Range<u32> = arena_for(GROWTH + POOL_ROOM);

/// Guest RAM in our runtime: retail's, [`GROWTH`], [`POOL_ROOM`] and
/// [`HEAP_ROOM`].
pub const RAM: u32 = ram_for(GROWTH + POOL_ROOM + HEAP_ROOM);

/// The contiguous alias base: physical `p` is visible at `ALIAS + p`.
pub const ALIAS: u32 = 0x8000_0000;

/// Where the loader places the tag index (`ALIAS + ARENA.start`).
pub const TAG_CACHE_BASE: u32 = ALIAS + RETAIL_ARENA.start;

/// The game's arena state at `0x004e6420`: the stack depth, then the
/// arena bounds and the per-depth low and high cursors.
pub mod cursors {
    /// Low bound (`0x61000`).
    pub const LOW_BOUND: u32 = 0x004e_6424;
    /// High bound (`0x3145000` on retail).
    pub const HIGH_BOUND: u32 = 0x004e_6428;
    /// Depth-0 low cursor.
    pub const LOW: u32 = 0x004e_642c;
    /// Depth-0 high cursor; the game carves down from it.
    pub const HIGH: u32 = 0x004e_6440;
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: u32 = 0x1000;

    #[test]
    fn the_grown_arena_keeps_its_base_and_fits_page_aligned_in_ram() {
        assert_eq!(TAGS, arena_for(GROWTH));
        assert_eq!(ARENA, TAGS.start..POOLS.end);
        assert_eq!(RAM, ram_for(GROWTH) + POOL_ROOM + HEAP_ROOM);
        // What lies after the arena has retail's room and the physics heap's.
        assert_eq!(RAM - ARENA.end, RETAIL_RAM - RETAIL_ARENA.end + HEAP_ROOM);
        assert_eq!(TAG_CACHE_BASE, 0x8006_1000);
        for growth in [GROWTH, GROWTH + POOL_ROOM, GROWTH + POOL_ROOM + HEAP_ROOM, RAISED_GROWTH] {
            let (arena, ram) = (arena_for(growth), ram_for(growth));
            assert_eq!(arena.start, RETAIL_ARENA.start, "tag addresses stay put");
            for v in [arena.start, arena.end, growth, ram] {
                assert_eq!(v % PAGE, 0, "{v:#x} is not page aligned");
            }
            // The XBE image, stacks and kernel pages keep retail's room after it.
            assert_eq!(ram - arena.end, RETAIL_RAM - RETAIL_ARENA.end);
            assert!(arena.end <= ram);
            // No overlap with the window above the alias.
            assert!(u64::from(ALIAS) + u64::from(ram) <= u64::from(ALIAS_END));
            assert_eq!(arena.end - arena.start, 0x030e_4000 + growth);
            // The dirty bitmap holds whole words.
            assert_eq!(ram % (64 * PAGE), 0);
        }
        assert_eq!(ram_for(RAISED_GROWTH), 0x0a00_0000);
    }

    #[test]
    fn a_growth_off_the_step_or_past_the_window_is_refused() {
        assert_eq!(growth_refusal(0), None);
        assert_eq!(growth_refusal(GROWTH_MAX), None);
        assert!(growth_refusal(GROWTH_MAX + GROWTH_STEP).is_some());
        assert!(growth_refusal(GROWTH + PAGE).is_some());
        assert_eq!(u64::from(ALIAS) + u64::from(ram_for(GROWTH_MAX)), u64::from(ALIAS_END));
    }

    #[test]
    fn joined_campaign_structures_keep_the_retail_pool() {
        use crate::{CacheType, writer};

        // Measured index and BSP region plus rebuilt metadata, both page aligned.
        let joined_campaigns = [
            (0x00ce_4000, 0x0080_6000),
            (0x0158_4000, 0x00b2_1000),
            (0x0176_e000, 0x009c_8000),
        ];
        let limit = writer::max_metadata_size(CacheType::Campaign).unwrap();
        let retail = writer::retail_max_metadata_size(CacheType::Campaign).unwrap();
        for (structures, metadata) in joined_campaigns {
            assert!(structures + metadata <= limit);
        }
        assert!(ARENA.end - ARENA.start - limit >= RETAIL_ARENA.end - RETAIL_ARENA.start - retail);
        // The raised arena leaves the pool the same at its own bound.
        let raised = writer::max_metadata_size_for(CacheType::Campaign, RAISED_GROWTH).unwrap();
        let arena = arena_for(RAISED_GROWTH);
        assert_eq!(arena.end - arena.start - raised, RETAIL_ARENA.end - RETAIL_ARENA.start - retail);
    }

    #[test]
    fn every_metadata_bound_grows_by_the_arena_growth() {
        use crate::{CacheType, writer};
        for t in [
            CacheType::Campaign,
            CacheType::Multiplayer,
            CacheType::MainMenu,
            CacheType::Shared,
            CacheType::SinglePlayerShared,
        ] {
            // A multiplayer map takes the campaign's bound: one arena, and
            // the pool keeps what retail's largest campaign left it.
            let retail = writer::retail_max_metadata_size(match t {
                CacheType::Multiplayer => CacheType::Campaign,
                t => t,
            })
            .unwrap();
            assert_eq!(writer::max_metadata_size(t).unwrap(), retail + GROWTH, "{t:?}");
            assert_eq!(writer::max_metadata_size_for(t, RAISED_GROWTH).unwrap(), retail + RAISED_GROWTH, "{t:?}");
        }
        assert_eq!(writer::retail_max_metadata_size(CacheType::Multiplayer).unwrap(), 0x0062_c000);
    }

    #[test]
    fn the_cursor_words_follow_the_depth_word() {
        assert_eq!(cursors::LOW_BOUND, 0x004e_6420 + 4);
        assert_eq!(cursors::HIGH_BOUND, cursors::LOW_BOUND + 4);
        assert_eq!(cursors::LOW, cursors::HIGH_BOUND + 4);
        // Five low cursors (depth 0..4), then the high ones.
        assert_eq!(cursors::HIGH, cursors::LOW + 5 * 4);
    }
}
