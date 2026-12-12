//! What a deployed Halo 3 equipment item keeps (docs/games/h3/equipment.md),
//! in the world's `H3` section: its kind and owner, its age in ticks, a
//! mine's countdown to its blast, and whether its one-shot (a flare's flash,
//! the cover's spawn) has gone.

use sim_world::{Reader, RestoreError, Writer};

use super::params::Kind;

/// No countdown running.
pub const NO_TRIGGER: i32 = -1;

/// No spawned object.
pub const NO_CHILD: u32 = u32::MAX;

/// One deployed item's state, started by `EquipmentStep::deployed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemState {
    /// The item object's salted handle.
    pub handle: u32,
    pub kind: Kind,
    /// The unit that deployed it.
    pub owner: u32,
    /// Ticks since it deployed.
    pub age: u32,
    /// A mine's ticks to its blast once tripped, [`NO_TRIGGER`] before.
    pub trigger: i32,
    /// A flare has flashed or the cover has spawned.
    pub fired: bool,
    /// The object the item spawned (its dome, mine body or cover), deleted
    /// with it; [`NO_CHILD`] for none.
    pub child: u32,
}

impl ItemState {
    /// An item that has just deployed.
    pub fn new(handle: u32, kind: Kind, owner: u32) -> Self {
        ItemState { handle, kind, owner, age: 0, trigger: NO_TRIGGER, fired: false, child: NO_CHILD }
    }

    pub(crate) fn write(&self, w: &mut Writer) {
        w.u32(self.handle);
        w.u8(self.kind as u8);
        w.u32(self.owner);
        w.u32(self.age);
        w.u32(self.trigger as u32);
        w.u8(u8::from(self.fired));
        w.u32(self.child);
    }

    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        let handle = r.u32()?;
        let kind = Kind::from_code(u16::from(r.u8()?))
            .ok_or(RestoreError::Corrupt { kind: crate::store::KIND, what: "an equipment item of no kind" })?;
        let owner = r.u32()?;
        let age = r.u32()?;
        let trigger = r.u32()? as i32;
        let fired = match r.u8()? {
            0 => false,
            1 => true,
            _ => return Err(RestoreError::Corrupt { kind: crate::store::KIND, what: "an equipment flag past 1" }),
        };
        let child = r.u32()?;
        if trigger < NO_TRIGGER {
            return Err(RestoreError::Corrupt { kind: crate::store::KIND, what: "an equipment countdown below none" });
        }
        Ok(ItemState { handle, kind, owner, age, trigger, fired, child })
    }
}
