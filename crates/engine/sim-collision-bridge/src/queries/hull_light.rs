//! The lighting's structure hit (`0x0014ac60`, record and hit on the stack,
//! AL the result, `ret 8`) for a live hull's hit.
//!
//! A live hull's hit is a structure hit (`+0` 1) with no leaf run: [`super::query`]
//! leaves `+0x4c` at -1. The guest indexes the structure's run table
//! (`[bsp + 0x30] + 8 * [+0x4c]`) with it and walks the triangles it reads
//! there. Here such a hit resolves nothing, as a hit on a section that is
//! not resident does: the hit's `+0x18` is cleared, AL is 0 and the call
//! returns. Any other record is declined, and the lifted `0x0014ac60` runs.
//!
//! Its callers are the decal builder's vertex shade (`0x000d47d0`, the call
//! at `0x000d4803`) and the object lighting ray (`0x0014af40`, whose port
//! `engine::sim_lightmap::object::ray` answers the same hit the same way).
//!
//! Not retail, where a structure hit always names a run. See
//! `docs/engine/sim-collision/collision-queries.md`, "Extra hulls".

use crate::preflight::CollisionMemory;
use runtime::{CpuAbi, GuestFault, TransferAbi};
use sim_collision::bsp::NONE;

/// The record's hit kind for the structure.
const STRUCTURE: u32 = 1;
/// The record's leaf run (`-1` for a live hull's hit).
const RUN: u32 = 0x4c;
/// The hit's word the guest clears before it looks for a triangle.
const HIT_SECTION: u32 = 0x18;

/// `0x0014ac60` at its entry. `Ok(None)` for any record but a structure hit
/// with no run, or a hit it cannot write: the guest runs. Otherwise the
/// hit's `+0x18` is 0, AL is 0 and the call returns, popping its two stack
/// words. Only AL and ESP change.
pub fn structure_hit_live(
    c: &mut CpuAbi,
    g: &mut impl CollisionMemory,
) -> Result<Option<TransferAbi>, GuestFault> {
    let record = g.u32(c.esp.wrapping_add(4))?;
    let (Ok(kind), Ok(run)) = (g.u32(record), g.u32(record.wrapping_add(RUN))) else {
        return Ok(None);
    };
    if kind != STRUCTURE || run != NONE {
        return Ok(None);
    }
    let hit = g.u32(c.esp.wrapping_add(8))?;
    let at = hit.wrapping_add(HIT_SECTION);
    if !g.writable(at, 4) {
        return Ok(None);
    }
    g.write_bytes(at, &0u32.to_le_bytes(), 1)?;
    c.eax &= 0xffff_ff00;
    Ok(Some(g.ret(c, 8)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtime::Guest;
    use runtime::guest::Permissions;

    const ARENA: u32 = 0x0001_0000;
    const RECORD: u32 = ARENA + 0x100;
    const HIT: u32 = ARENA + 0x200;
    const SP: u32 = ARENA + 0xf000;
    const RETURN: u32 = 0xabcd_ef00;
    const SENTINEL: u32 = 0x5a5a_5a5a;

    fn call(kind: u32, run: u32) -> (Guest, CpuAbi, Option<TransferAbi>) {
        let mut g = Guest::new();
        g.map(ARENA, 0x1_0000, 0, Permissions::RW).unwrap();
        for (k, w) in [RETURN, RECORD, HIT].into_iter().enumerate() {
            g.set_u32(SP + 4 * k as u32, w).unwrap();
        }
        g.set_u32(RECORD, kind).unwrap();
        g.set_u32(RECORD + RUN, run).unwrap();
        g.set_u32(HIT + HIT_SECTION, SENTINEL).unwrap();
        let mut c = CpuAbi {
            esp: SP,
            eax: 0x1122_33ff,
            ecx: 0x2222,
            ..CpuAbi::default()
        };
        let t = structure_hit_live(&mut c, &mut g).unwrap();
        (g, c, t)
    }

    #[test]
    fn a_live_hulls_hit_resolves_nothing_and_returns() {
        let (g, c, t) = call(STRUCTURE, NONE);
        assert_eq!(t.unwrap().target_pc, RETURN);
        assert_eq!(g.u32(HIT + HIT_SECTION).unwrap(), 0);
        // AL false, the rest of EAX and ECX as they came; both stack words popped.
        assert_eq!((c.eax, c.ecx, c.esp), (0x1122_3300, 0x2222, SP + 12));
    }

    #[test]
    fn a_hit_with_a_run_and_an_instance_hit_are_the_guests() {
        for (kind, run) in [(STRUCTURE, 7), (3, NONE), (0, NONE)] {
            let (g, c, t) = call(kind, run);
            assert!(t.is_none(), "kind {kind} run {run:#x}");
            assert_eq!(g.u32(HIT + HIT_SECTION).unwrap(), SENTINEL);
            assert_eq!((c.eax, c.esp), (0x1122_33ff, SP));
        }
    }
}
