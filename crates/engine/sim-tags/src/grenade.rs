//! The four grenade slots of a Halo 3 globals tag
//! (docs/games/h3/weapon-sim.md, "Grenade slots").
//!
//! Halo 2's `matg` holds two grenade types in its `grenades` block
//! (`crates/formats/tag-defs-data/defs/matg.txt`, `+0x100`). A `matg` in Halo 3's
//! format also has the engine extension past the retail root, whose
//! `h3_grenades` block lists all four slots in order (human fragmentation,
//! Covenant plasma, brute spike, firebomb); any other tag has none: the bytes
//! past a retail root are another block's, so they are never read for it
//! ([`crate::read::extended`]).
//!
//! The globals are read by hand: the typed store ([`crate::TagStore`]) holds
//! only the groups the simulation decodes at map load, and the grenade system
//! asks for the slots when a match starts. The offsets are the definitions' (a
//! test reads them from `tags::defs`).

use crate::read::{extended, i16_at, i32_at, u32_at};
use crate::{AnyGroup, Fault, TagBytes, TagRef};

/// Bytes of a `matg` root in Halo 3's format, and of a retail one.
pub const GLOBALS_SIZE: u32 = 0x2fc;
pub const GLOBALS_RETAIL: u32 = 0x284;
/// `matg +0x2f4`: the `h3_grenades` block (count, then address).
pub const GRENADES_AT: usize = 0x2f4;
/// Bytes of one `h3_grenades` element.
pub const SLOT_SIZE: u32 = 0x1c;
/// The slots Halo 3 has.
pub const SLOTS: usize = 4;

/// One grenade slot: its carried maximum and the tags it names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GrenadeSlot {
    /// `maximum_count`: the most a unit carries.
    pub maximum_count: i16,
    /// `throwing_effect` (`effe`).
    pub throwing_effect: TagRef<AnyGroup>,
    /// `equipment` (`eqip`): the pickup.
    pub equipment: TagRef<AnyGroup>,
    /// `projectile` (`proj`).
    pub projectile: TagRef<AnyGroup>,
}

impl GrenadeSlot {
    fn read(b: &[u8]) -> GrenadeSlot {
        GrenadeSlot {
            maximum_count: i16_at(b, 0x0),
            throwing_effect: TagRef::new(u32_at(b, 0x8)),
            equipment: TagRef::new(u32_at(b, 0x10)),
            projectile: TagRef::new(u32_at(b, 0x18)),
        }
    }
}

/// The grenade slots of a `matg` in Halo 3's format, in slot order; at most
/// [`SLOTS`] of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grenades {
    pub slots: Vec<GrenadeSlot>,
}

impl Grenades {
    /// Reads the slots of the globals tag whose root is at `at`: `None` for a
    /// tag that is not in Halo 3's format, whatever its bytes hold.
    pub fn read(r: &dyn TagBytes, at: u32) -> Result<Option<Grenades>, Fault> {
        if r.format_at(at) != tags::repo::TagFormat::Halo3 {
            return Ok(None);
        }
        let b = extended(r, at, GLOBALS_RETAIL, GLOBALS_SIZE)?;
        let count = i32_at(&b, GRENADES_AT);
        let address = u32_at(&b, GRENADES_AT + 4);
        if count <= 0 || address == 0 {
            return Ok(Some(Grenades { slots: Vec::new() }));
        }
        if count as usize > SLOTS {
            return Err(Fault::Count { at: address, count });
        }
        let slots = (0..count as u32)
            .map(|n| {
                let mut e = vec![0u8; SLOT_SIZE as usize];
                r.read(address.wrapping_add(n * SLOT_SIZE), &mut e)?;
                Ok(GrenadeSlot::read(&e))
            })
            .collect::<Result<Vec<_>, Fault>>()?;
        Ok(Some(Grenades { slots }))
    }

    /// The slot `index` (0 fragmentation, 1 plasma, 2 spike, 3 firebomb).
    pub fn slot(&self, index: usize) -> Option<&GrenadeSlot> {
        self.slots.get(index)
    }
}

#[cfg(test)]
#[path = "grenade_tests.rs"]
mod tests;
