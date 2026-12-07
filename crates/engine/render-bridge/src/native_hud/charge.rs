//! The HUD's weapon charge meter for games whose weapons charge
//! (docs/games/h3/hud.md, "The laser"): the Spartan laser's charge amount,
//! answered through the walk's seam ([`super::seam`]) from the unit's held
//! weapon ([`sim_objects::hud_aux::charge_of`]). The engine names no game: a
//! converted HUD asks for it by one input byte Halo 2's own HUD never uses.
//!
//! | Question | Widget | Answer |
//! |---|---|---|
//! | `inputs` | an input byte [`CHARGE_INPUT`] | `hud_input1` is the held weapon's charge amount, 0 to 1 |

use std::sync::{Arc, Once};

use guest_layout::memory::{GuestMemory, MemFault};

use super::grenades::unit_of;
use super::seam::{self, At, Seam};

/// The input byte of the held weapon's charge: free in Halo 2's input table
/// (`hud_kit_core::walk::inputs`), past the grenade counts (`0x28`, `0x29`).
pub const CHARGE_INPUT: u8 = 0x2a;

/// The seam's rank and name.
const RANK: u8 = 5;
const NAME: &str = "weapon-charge";

/// The four inputs of a widget whose input bytes are `bytes`, when one is
/// [`CHARGE_INPUT`]: `charge` for that byte, 0 for the others.
pub fn charge_inputs(bytes: &[u8], charge: f32) -> Option<[f32; 4]> {
    if !bytes.contains(&CHARGE_INPUT) {
        return None;
    }
    let mut out = [0.0; 4];
    for (value, &b) in out.iter_mut().zip(bytes) {
        if b == CHARGE_INPUT {
            *value = charge.clamp(0.0, 1.0);
        }
    }
    Some(out)
}

/// The charge of local user `user`'s held weapon: 0 with no player or unit.
fn charge_of(mem: &dyn GuestMemory, user: u32) -> f32 {
    let Some(unit) = unit_of(mem, user) else { return 0.0 };
    sim_bridge::frame_world::with_objects(|table| sim_objects::hud_aux::charge_of(table, unit.0))
}

struct Charge;

impl Seam for Charge {
    fn inputs(&self, mem: &dyn GuestMemory, at: &At) -> Result<Option<[f32; 4]>, MemFault> {
        let bytes = mem.bytes(at.widget.wrapping_add(4), 4)?;
        if charge_inputs(&bytes, 0.0).is_none() {
            return Ok(None);
        }
        Ok(charge_inputs(&bytes, charge_of(mem, at.player)))
    }
}

/// Registers the seam, once for the process (the walk calls it on entry).
pub fn ensure_registered() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| seam::register(RANK, NAME, Arc::new(Charge)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_charge_widget_reads_the_charge_and_others_are_left_to_the_walk() {
        assert_eq!(charge_inputs(&[0x2a, 0, 0, 0], 0.5), Some([0.5, 0.0, 0.0, 0.0]));
        assert_eq!(charge_inputs(&[0x31, 0x2a, 0, 0], 1.0), Some([0.0, 1.0, 0.0, 0.0]));
        assert_eq!(charge_inputs(&[0x31, 0, 0, 0], 0.5), None, "the heat is Halo 2's");
        assert_eq!(charge_inputs(&[0x29, 0, 0, 0], 0.5), None, "a grenade count");
        assert_eq!(charge_inputs(&[0x2a, 0, 0, 0], 1.5), Some([1.0, 0.0, 0.0, 0.0]), "clamped");
    }
}
