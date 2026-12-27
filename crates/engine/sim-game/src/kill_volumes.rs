//! The kill trigger volumes' state for the loaded map: a bit per disabled
//! volume and whether the volumes are live.

/// Words of the disabled-volume bitmap.
pub const DISABLED_WORDS: u32 = 8;
/// Byte offset of the live flag, after the bitmap.
pub const LIVE: u32 = DISABLED_WORDS * 4;

/// The state's storage.
pub trait KillVolumes {
    type Error;

    /// Stores one word of the disabled bitmap.
    fn set_disabled_word(&mut self, index: u32, bits: u32) -> Result<(), Self::Error>;

    fn set_live(&mut self, live: bool) -> Result<(), Self::Error>;
}

/// A new map: every volume enabled, then the volumes go live.
pub fn start_map<K: KillVolumes>(volumes: &mut K) -> Result<(), K::Error> {
    for index in 0..DISABLED_WORDS {
        volumes.set_disabled_word(index, 0)?;
    }
    volumes.set_live(true)
}

/// The map is going away. The bitmap is left for the next start to clear.
pub fn end_map<K: KillVolumes>(volumes: &mut K) -> Result<(), K::Error> {
    volumes.set_live(false)
}
