//! What a unit's equipment slot keeps (docs/games/h3/equipment.md,
//! "The slot"), in the world's `H3` section beside the unit's grenade
//! slots 2 and 3: the equipment's definition and the charges left.

use sim_objects::equipment_steps::Held;
use sim_world::{Reader, RestoreError, Writer};

/// One unit's slot. A unit with no equipment has no entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    /// The unit's salted handle.
    pub unit: u32,
    /// The equipment's definition datum.
    pub definition: u32,
    /// Charges left, above 0 while the entry exists.
    pub charges: i16,
}

impl Slot {
    pub fn held(&self) -> Held {
        Held { definition: self.definition, charges: self.charges }
    }

    pub(crate) fn write(&self, w: &mut Writer) {
        w.u32(self.unit);
        w.u32(self.definition);
        w.u16(self.charges as u16);
    }

    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        let (unit, definition, charges) = (r.u32()?, r.u32()?, r.u16()? as i16);
        if charges <= 0 {
            return Err(RestoreError::Corrupt { kind: crate::store::KIND, what: "an equipment slot with no charge" });
        }
        Ok(Slot { unit, definition, charges })
    }
}
