//! The net levels and their system (phase 25, `0x225730`;
//! docs/rewrites/sim-world/sim-world.md, "The phase stores"), as typed records the world
//! saves under `kind::NET`. Pure: retail's layout, the kernel's millisecond
//! clock and the local user's net index are the engine's import
//! (`engine::frame_services::net_levels`).
//!
//! Two levels fall on the clock: a float level by `one` per
//! `level_every` ms (under `level_low` it clears the player's net byte and
//! asks for a net update, which the network owns), and a count by 1 per
//! `count_every` ms. The step runs only when a local user has a player with
//! a net index.

use std::any::Any;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use crate::save::{Reader, RestoreError, Writer};
use crate::{Store, kind};

/// The section's layout version.
pub const VERSION: u16 = 1;

/// The timed levels, with the clock stamps they last fell at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Net {
    /// `0x510a0c`.
    pub level: f32,
    /// `0x502124`: the clock when the level last fell.
    pub level_at: u32,
    /// `0x510a10`.
    pub count: i32,
    /// `0x502128`: the clock when the count last fell.
    pub count_at: u32,
    /// `0x510819`: a level or the count changed.
    pub changed: bool,
    /// `0x502130`: the clock at the last step.
    pub last: u32,
}

/// What the level's fall reads outside the record.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelInputs {
    /// The kernel's tick count, in ms.
    pub now: u32,
    /// `[0x4cf74c]`: ms per fall.
    pub every: u32,
    /// `[0x4cf754]`: under this the player's net byte clears.
    pub low: f32,
    /// `[0x45dbc0]`: how far the level falls.
    pub one: f32,
}

impl Net {
    pub const VERSION: u16 = VERSION;

    /// The section's canonical bytes.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.u32(self.level.to_bits());
        w.u32(self.level_at);
        w.u32(self.count as u32);
        w.u32(self.count_at);
        w.u8(u8::from(self.changed));
        w.u32(self.last);
        w.finish()
    }

    /// A saved section, checked.
    pub fn decode(version: u16, body: &[u8]) -> Result<Self, RestoreError> {
        if version != VERSION {
            return Err(RestoreError::SectionVersion {
                kind: kind::NET,
                version,
            });
        }
        let mut r = Reader::new(body);
        let n = Self {
            level: f32::from_bits(r.u32()?),
            level_at: r.u32()?,
            count: r.u32()? as i32,
            count_at: r.u32()?,
            changed: r.u8()? != 0,
            last: r.u32()?,
        };
        r.end(kind::NET)?;
        Ok(n)
    }

    /// Step 3: the level's fall. `None` when it did not fall; `Some(true)`
    /// when it fell to under the low mark, and the caller clears the
    /// player's net byte and runs the net update (the network's, a guest
    /// call).
    pub fn step_level(&mut self, i: LevelInputs) -> Option<bool> {
        // A NaN level is not above 0 either.
        let positive = self.level > 0.0;
        if !positive {
            return None;
        }
        if i.now.wrapping_sub(self.level_at) <= i.every {
            return None;
        }
        let fell = self.level - i.one;
        let fell = if fell > 0.0 { fell } else { 0.0 };
        self.level_at = i.now;
        self.level = fell;
        self.changed = true;
        Some(i.low > fell)
    }

    /// Steps 4 and 5: the count's fall (`true` when it fell), then the
    /// step's own stamp.
    pub fn step_count(&mut self, now: u32, every: u32) -> bool {
        let fell = self.count > 0 && now.wrapping_sub(self.count_at) > every;
        if fell {
            let left = self.count - 1;
            self.count_at = now;
            self.changed = true;
            self.count = if left <= 0 { 0 } else { left };
        }
        self.last = now;
        fell
    }
}

/// The net levels shared between the world (which saves them) and the tick.
pub type Shared = Arc<Mutex<Net>>;

/// The process's net levels.
pub static NET: LazyLock<Shared> = LazyLock::new(Shared::default);

/// The levels, whatever a panicked holder left.
pub fn lock(n: &Mutex<Net>) -> MutexGuard<'_, Net> {
    n.lock().unwrap_or_else(|e| e.into_inner())
}

/// The world's net store (`World::attach`).
pub struct NetStore(pub Shared);

impl Store for NetStore {
    fn kind(&self) -> u16 {
        kind::NET
    }
    fn version(&self) -> u16 {
        VERSION
    }
    fn encode(&self) -> Vec<u8> {
        lock(&self.0).encode()
    }
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError> {
        Ok(Box::new(Net::decode(version, body)?))
    }
    fn install(&mut self, state: Box<dyn Any + Send>) {
        if let Ok(n) = state.downcast::<Net>() {
            *lock(&self.0) = *n;
        }
    }
}

#[cfg(test)]
mod tests;
