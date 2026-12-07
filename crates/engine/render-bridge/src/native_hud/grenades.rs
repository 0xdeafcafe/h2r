//! The HUD's grenade slots past Halo 2's two (docs/games/h3/weapon-sim.md,
//! "HUD"; docs/games/h3/hud.md, "What the plan draws"): the counts of
//! slots 2 and 3 and the highlight of the selected slot, answered through
//! the walk's seam ([`super::seam`]) from the unit's grenades
//! ([`sim_objects::hud_aux`]). The engine names no game: a converted HUD
//! asks for them by two input bytes and two state bits Halo 2's own HUD
//! never uses.
//!
//! | Question | Widget | Answer |
//! |---|---|---|
//! | `inputs` | an input byte [`COUNT_INPUT`] (slot 2) or one past it (slot 3) | `hud_input1` is that slot's count, the number a text widget shows |
//! | `gate` | state word A's show bit [`SELECTED_BIT`] (slot 2) or the next (slot 3) | shown while that slot is the unit's selected one |
//!
//! Slots 0 and 1 stay Halo 2's (inputs 20 and 21, state bits `0x04` and
//! `0x08`), read from the HUD record the guest keeps.

use std::sync::{Arc, Once};

use guest_layout::memory::{GuestMemory, MemFault};
use sim_objects::hud_aux::{self, UnitGrenades};

use super::seam::{self, At, Seam};

/// The input byte of slot 2's count; slot 3's is the next. Free in Halo 2's
/// input table (`hud_kit_core::walk::inputs`).
pub const COUNT_INPUT: u8 = 0x28;
/// The state word A bit that shows a widget while slot 2 is selected; slot
/// 3's is the next. Halo 2's word A uses bits up to `0x2000`.
pub const SELECTED_BIT: u16 = 0x4000;
/// The slots these answer for: 2 and 3.
const HIGH: usize = 2;

/// The seam's rank and name.
const RANK: u8 = 4;
const NAME: &str = "grenade-slots";

/// Which high slot (0 or 1, for slots 2 and 3) a state word A's show bits
/// name, if any.
pub fn selected_slot(show_a: u16) -> Option<usize> {
    (0..HIGH).find(|k| show_a & (SELECTED_BIT << k) != 0)
}

/// Whether a widget gated on high slot `k` shows with `grenades`: that slot
/// is the selected one and holds a count.
pub fn shows(k: usize, grenades: Option<UnitGrenades>) -> bool {
    grenades.is_some_and(|g| g.selected == (HIGH + k) as i8 && g.counts[HIGH + k] > 0)
}

/// The four inputs of a widget whose input bytes are `bytes`, when one
/// names a high slot's count: that count for the byte, 0 for the others.
pub fn count_inputs(bytes: &[u8], grenades: Option<UnitGrenades>) -> Option<[f32; 4]> {
    let slot = |b: u8| usize::from(b).checked_sub(usize::from(COUNT_INPUT)).filter(|&k| k < HIGH);
    if !bytes.iter().any(|&b| slot(b).is_some()) {
        return None;
    }
    let mut out = [0.0; 4];
    for (value, &b) in out.iter_mut().zip(bytes) {
        if let Some(k) = slot(b) {
            *value = grenades.map_or(0.0, |g| f32::from(g.counts[HIGH + k]));
        }
    }
    Some(out)
}

/// The raw handle of local user `user`'s unit (its player record's unit
/// datum). `None` with no player or no unit.
pub(super) fn unit_of(mem: &dyn GuestMemory, user: u32) -> Option<guest_layout::Datum> {
    crate::sim_view::with_sim_owned(mem, |m| {
        let addr = scene_extract::hud::player_record(m, user)??;
        guest_layout::Player::at(addr).unit(m).ok()
    })
}

/// The grenades of local user `user`'s unit, as the frame's tables show
/// them. `None` with no player, no unit or a unit that is not live.
fn grenades_of(mem: &dyn GuestMemory, user: u32) -> Option<UnitGrenades> {
    let unit = unit_of(mem, user)?;
    sim_bridge::frame_world::with_objects(|table| hud_aux::grenades_of(table, unit.0))
}

struct Slots;

impl Seam for Slots {
    fn gate(&self, mem: &dyn GuestMemory, at: &At) -> Result<Option<bool>, MemFault> {
        let Some(k) = selected_slot(mem.u16(at.widget.wrapping_add(8))?) else { return Ok(None) };
        Ok(Some(shows(k, grenades_of(mem, at.player))))
    }

    fn inputs(&self, mem: &dyn GuestMemory, at: &At) -> Result<Option<[f32; 4]>, MemFault> {
        let bytes = mem.bytes(at.widget.wrapping_add(4), 4)?;
        if count_inputs(&bytes, None).is_none() {
            return Ok(None);
        }
        Ok(count_inputs(&bytes, grenades_of(mem, at.player)))
    }
}

/// Registers the seam, once for the process (the walk calls it on entry).
pub fn ensure_registered() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| seam::register(RANK, NAME, Arc::new(Slots)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grenades(selected: i8, counts: [u8; 4]) -> Option<UnitGrenades> {
        Some(UnitGrenades { selected, counts })
    }

    #[test]
    fn the_show_bits_name_slots_two_and_three_and_halo_2s_bits_name_none() {
        assert_eq!(selected_slot(0x4000), Some(0));
        assert_eq!(selected_slot(0x8000), Some(1));
        assert_eq!(selected_slot(0x0004), None, "frag selected is Halo 2's");
        assert_eq!(selected_slot(0x2001), None);
    }

    #[test]
    fn a_highlight_shows_while_its_slot_is_selected_with_a_count() {
        assert!(shows(0, grenades(2, [0, 0, 1, 0])));
        assert!(!shows(0, grenades(3, [0, 0, 1, 1])), "the other slot is selected");
        assert!(shows(1, grenades(3, [0, 0, 0, 2])));
        assert!(!shows(1, grenades(3, [0, 0, 0, 0])), "no count");
        assert!(!shows(0, None), "no unit");
    }

    #[test]
    fn a_count_widget_reads_its_slots_count_and_others_are_left_to_the_walk() {
        let g = grenades(0, [2, 1, 3, 4]);
        assert_eq!(count_inputs(&[0x28, 0, 0, 0], g), Some([3.0, 0.0, 0.0, 0.0]));
        assert_eq!(count_inputs(&[0x29, 0, 0, 0], g), Some([4.0, 0.0, 0.0, 0.0]));
        assert_eq!(count_inputs(&[0x28, 0x29, 0, 0], g), Some([3.0, 4.0, 0.0, 0.0]));
        assert_eq!(count_inputs(&[20, 0, 0, 0], g), None, "Halo 2's frag count");
        assert_eq!(count_inputs(&[0x2a, 0, 0, 0], g), None, "past slot 3");
        assert_eq!(count_inputs(&[0x28, 0, 0, 0], None), Some([0.0; 4]), "no unit: zero");
    }
}
