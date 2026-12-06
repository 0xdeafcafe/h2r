//! What a Halo 3 unit's grenades keep outside Halo 2's unit body
//! (docs/games/h3/weapon-sim.md, "Grenade slots", choice 5): the counts of
//! slots 2 and 3 and the slot of a throw in flight, in the world's `H3`
//! section. Slots 0 and 1, the selected byte and the wanted byte stay in the
//! unit body (`+0x112`, `+0x110`, `+0x111` of the unit part) where Halo 2's
//! code and the net capture read them.

use sim_world::{Reader, RestoreError, Writer};

/// No throw in flight.
pub const NO_THROW: i8 = -1;

/// One unit's grenade state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GrenadeState {
    /// The unit's salted handle.
    pub handle: u32,
    /// The counts of slots 2 (spike) and 3 (firebomb), signed bytes as the
    /// retail body's (`+0x28e`, `+0x28f`).
    pub high: [i8; 2],
    /// The slot whose throw started and has not released, [`NO_THROW`] for
    /// none.
    pub throwing: i8,
}

impl GrenadeState {
    /// A unit with no spike or firebomb grenades and no throw in flight.
    pub fn new(handle: u32) -> Self {
        GrenadeState { handle, high: [0; 2], throwing: NO_THROW }
    }

    pub(crate) fn write(&self, w: &mut Writer) {
        w.u32(self.handle);
        w.u8(self.high[0] as u8);
        w.u8(self.high[1] as u8);
        w.u8(self.throwing as u8);
    }

    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        let handle = r.u32()?;
        let high = [r.u8()? as i8, r.u8()? as i8];
        let throwing = r.u8()? as i8;
        if !(NO_THROW..4).contains(&throwing) {
            return Err(RestoreError::Corrupt { kind: crate::store::KIND, what: "a throw of a slot past 3" });
        }
        if high.iter().any(|&c| c < 0) {
            return Err(RestoreError::Corrupt { kind: crate::store::KIND, what: "a negative grenade count" });
        }
        Ok(GrenadeState { handle, high, throwing })
    }
}
