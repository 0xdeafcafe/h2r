//! The pane break `0x00184060` (`PANE_BREAK`) on a wide map
//! (docs/engine/wide-geometry.md, "Glass").
//!
//! `0x00184060 (instance: eax, breakable, packet, seed; ret 0xc)` returns
//! at once while glass is off (`[[0x4ed280]]` zero), the packet names no
//! damage (`[packet]` none) or the pane is already broken (`0x00184000`).
//! Past those it reads the seed surface's material through the guest's
//! collision header (`[surfaces + 8 * seed + 6]`), and on a break floods
//! the guest's surfaces from the seed (`0x00184440`). A wide map's guest
//! collision is empty (every block field zero) and a wide hit's seed is
//! none, so that read would fault: on a wide map the break is refused
//! here, a gap logged once, and the pane stays whole. A retail map runs
//! the lifted body ([`pane_break`] answers none).

use crate::glue::{Memory, ret};
use crate::mopp::ray::callbacks::breakable_intact;
use crate::mopp::wide_keys;
use runtime::{CpuAbi, GuestFault, TransferAbi};
use sim_collision::wide_level::PANE_BITS;

/// `0x00184060` on a wide map: the break refused, as a gap when retail's
/// checks would have let it read the seed, and `ret 0xc` with every
/// register the body keeps kept. None on a retail map.
pub fn pane_break(c: &mut CpuAbi, g: &impl Memory) -> Result<Option<TransferAbi>, GuestFault> {
    answer(c, g, wide_keys::active().is_some())
}

/// [`pane_break`] on a wide map (`wide`) or a retail one.
fn answer(c: &mut CpuAbi, g: &impl Memory, wide: bool) -> Result<Option<TransferAbi>, GuestFault> {
    if !wide {
        return Ok(None);
    }
    let arg = |n: u32| g.u32(c.esp.wrapping_add(4 + 4 * n)).ok();
    let (breakable, packet, seed) = (arg(0), arg(1), arg(2));
    if reaches(g, c.eax, breakable, packet).unwrap_or(true) {
        logging::gap!(
            (),
            "glass: breaking a pane on a wide map is not built (0x184060 reads its seed through the guest's empty collision, 0x184440 floods it); instance {:#x}, breakable {:?}, seed {:?}: the pane stays whole",
            c.eax,
            breakable,
            seed
        );
    }
    ret(g, c, 12).map(Some)
}

/// Whether `0x00184060` gets past its three checks: glass on, a damage
/// packet, the pane whole. None when a word it reads does not read.
fn reaches(g: &impl Memory, instance: u32, breakable: Option<u32>, packet: Option<u32>) -> Option<bool> {
    let table = g.u32(PANE_BITS).ok()?;
    if g.u8(table).ok()? == 0 || g.u32(packet?).ok()? == u32::MAX {
        return Some(false);
    }
    breakable_intact(g, breakable?, instance).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mopp::ray::callbacks::data;
    use crate::mopp::wide_keys::tests::{ARENA, guest};
    use runtime::Guest;

    const RETURN: u32 = 0x0012_3456;
    const PACKET: u32 = ARENA + 0x3000;
    const TABLE: u32 = ARENA + 0x2000;
    const ESP: u32 = ARENA + 0x8000;

    /// The call as the projectile makes it: instance none, breakable 3,
    /// the packet, a wide hit's seed (none); glass on, pane 3 whole.
    fn call() -> (CpuAbi, Guest) {
        let mut g = guest();
        g.set_u32(data::BREAKABLE_BITS, TABLE).unwrap();
        g.set_u16(data::BREAKABLE_INDEX, 0).unwrap();
        g.set_u8(TABLE, 1).unwrap();
        g.set_u32(TABLE + 1, 1 << 3).unwrap();
        g.set_u32(PACKET, 7).unwrap();
        let c = CpuAbi { esp: ESP, eax: u32::MAX, ..CpuAbi::default() };
        for (i, w) in [RETURN, 3, PACKET, u32::MAX].into_iter().enumerate() {
            g.set_u32(ESP + 4 * i as u32, w).unwrap();
        }
        (c, g)
    }

    #[test]
    fn the_checks_retail_makes_first_decide_whether_a_break_is_reached() {
        let (_, mut g) = call();
        assert_eq!(reaches(&g, u32::MAX, Some(3), Some(PACKET)), Some(true));
        // A broken pane, no damage, glass off: retail returns before the seed.
        assert_eq!(reaches(&g, u32::MAX, Some(4), Some(PACKET)), Some(false));
        g.set_u32(PACKET, u32::MAX).unwrap();
        assert_eq!(reaches(&g, u32::MAX, Some(3), Some(PACKET)), Some(false));
        g.set_u32(PACKET, 7).unwrap();
        g.set_u8(TABLE, 0).unwrap();
        assert_eq!(reaches(&g, u32::MAX, Some(3), Some(PACKET)), Some(false));
        // A packet that does not read.
        g.set_u8(TABLE, 1).unwrap();
        assert_eq!(reaches(&g, u32::MAX, Some(3), Some(0x8000_0000)), None);
    }

    #[test]
    fn on_a_retail_map_the_lifted_break_runs() {
        let (mut c, g) = call();
        assert!(answer(&mut c, &g, false).unwrap().is_none());
        assert_eq!(c.esp, ESP);
    }

    #[test]
    fn on_a_wide_map_a_call_that_breaks_nothing_returns_as_retail_does() {
        // Pane 3 already broken: retail returns at `0x184000`, no gap.
        let (mut c, mut g) = call();
        g.set_u32(TABLE + 1, 0).unwrap();
        assert_eq!(answer(&mut c, &g, true).unwrap(), Some(TransferAbi::ret(RETURN)));
        assert_eq!((c.esp, c.eax), (ESP + 16, u32::MAX));
    }

    #[test]
    #[should_panic(expected = "breaking a pane on a wide map is not built")]
    fn on_a_wide_map_a_break_is_refused_as_a_gap() {
        let (mut c, g) = call();
        let _ = answer(&mut c, &g, true);
    }
}
