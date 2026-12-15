//! Interior sites where lifted code takes a hit's surface word from J's
//! result record (docs/engine/wide-geometry.md, "Ids at the guest
//! boundary"). A hit on a wide BSP leaves that word none, and each site
//! takes the hit's ids from `sim_collision::wide_level` instead
//! (`sim_bridge::sim_hit_readers::sites`). Each site, and each target a
//! site jumps to, must be an entry of the generated image, as the render
//! sites are ([`super::scene_effects`]), so both image tiers expose them.
//!
//! | Site | In | State there |
//! |---|---|---|
//! | [`ITEM_REST_WRITE`] | `0x10b850`, the item's rest record copy (`0x10bd78..0x10bdcc`) | `ebp` the item's body, J's record at `esp+0x58`, the item's handle at `esp+0x140` |
//! | [`PLACE_SECTOR`] | `0x26d100`, after J answers a hit (`0x26d1a9`) | `esi` J's record, the point at `esp+0x10` |
//! | [`GROUND_SECTOR`] | `0xdfdb0`, the instruction after `0xdfba0`'s return (`0xdfec3`) | `ebx` the body, `ebp` its ground surface word `+0x354`, J's record at `esp-0xc8`, the hit point at `esp+0x10` |
//! | [`VEHICLE_SECTOR`] | `0xf1070`, after J (`0xf11bc`) | `edi` the body, `eax` the surface word, `ecx` `+0x40`, J's record at `esp+0x24` |
use super::{Point, Sig};

const DOC: &str = "docs/engine/wide-geometry.md";

/// `or byte ptr [ebp+12Ch],20h`: the start of the copy of a structure or
/// instance hit into the item's rest record (`+0x132` instance, `+0x134`
/// surface, `+0x136` flags, `+0x137` breakable).
pub const ITEM_REST_WRITE: Point = Point::new("ITEM_REST_WRITE", 0x0010_bd78, Sig::Site, DOC);

/// `mov eax,[esi+48h]`: J answered a hit and `0x26d100` is about to pass
/// its words to the sector reader `0x1fa3a0`.
pub const PLACE_SECTOR: Point = Point::new("PLACE_SECTOR", 0x0026_d1a9, Sig::Site, DOC);
/// The return from that call (`test ebx,ebx`): `eax` the sector.
pub const PLACE_SECTOR_DONE: u32 = 0x0026_d1c1;

/// `mov dword ptr [ebx+358h],0FFFFFFFFh`: `0xdfba0` has written the ground's
/// surface, instance, object and key words, and returned its point. The
/// return lands on `0xdfebf` (`cmp dword ptr [ebp],0FFFFFFFFh`), a call's
/// continuation, where a return resumes the generated code and no hook
/// runs, so the site is the next instruction. The compare's flags are live
/// here (`jz 0xdfeed` at `0xdfecd`): a hook that continues leaves them.
pub const GROUND_SECTOR: Point = Point::new("GROUND_SECTOR", 0x000d_fec3, Sig::Site, DOC);
/// `mov eax,[ebx+358h]`: the cached sector's test.
pub const GROUND_SECTOR_DONE: u32 = 0x000d_feed;

/// `cmp eax,0FFFFFFFFh`: J answered a hit, the point is copied to `+0x3d0`
/// and `eax` holds the surface word.
pub const VEHICLE_SECTOR: Point = Point::new("VEHICLE_SECTOR", 0x000f_11bc, Sig::Site, DOC);
/// `test ebp,ebp`: past the sector's store at `+0x3c0`.
pub const VEHICLE_SECTOR_DONE: u32 = 0x000f_11f9;

/// The sites and their targets, each once.
pub fn instruction_entries() -> impl Iterator<Item = u32> {
    [
        ITEM_REST_WRITE.base,
        PLACE_SECTOR.base,
        PLACE_SECTOR_DONE,
        GROUND_SECTOR.base,
        GROUND_SECTOR_DONE,
        VEHICLE_SECTOR.base,
        VEHICLE_SECTOR_DONE,
    ]
    .into_iter()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sites_are_entries_no_other_list_has() {
        let all: Vec<u32> = instruction_entries().collect();
        let mut sorted = all.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), all.len(), "each once");
        let others: Vec<u32> = super::super::render_aspect::instruction_entries()
            .chain(super::super::scene_effects::instruction_entries())
            .chain(super::super::game_types::instruction_entries())
            .chain(super::super::skull_gates::instruction_entries())
            .chain(super::super::ai_gates::instruction_entries())
            .chain(super::super::cache_wait::instruction_entries())
            .chain(super::super::lobby_sites::instruction_entries())
            .chain([super::super::SHELL_ROOT_REQUEST.base, super::super::UNIT_MELEE_TARGET.base])
            .collect();
        assert!(all.iter().all(|e| !others.contains(e)));
    }
}
