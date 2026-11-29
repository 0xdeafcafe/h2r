//! One actor datum (`[0x4f55f0]`, stored at `1dfb22`).
//!
//! Blocks: `meta` `0x000..0x090`, `stack` `..0x1c4`, `impulses` `..0x200`,
//! `state` and `target` `..0x4c0`, `look` `..0x640`, `movement` `..0x700`,
//! `firing` `..0x800`, `control` and `script` `..0x888`. Lane 1 owns `meta`
//! and `control`; each other lane adds its block's fields here.

guest_layout::record! {
    /// One actor datum, `0x888` bytes with the salt word.
    pub struct Actor: 0x888, storage = bytes, salt_bytes = 2 {
        /// The actor is active; `1e46c0` passes over a clear actor.
        active @ 0x9: u8,
        /// Set: the unit-less path of `1e2f50`.
        flag_d @ 0xd: u8,
        /// The driven unit (object handle).
        unit @ 0x18: u32,
        /// A second object handle `1e2f50` uses when `unit` is none.
        other @ 0x1c: u32,
        /// Team index.
        team @ 0x24: i16,
        /// Squad handle.
        squad @ 0x30: u32,
        /// Picked for the full update this tick.
        selected @ 0x48: u8,
        /// The character tag datum.
        character @ 0x54: u32,
        /// Positive: the actor gets the full update.
        update_level @ 0x84: i16,
    }
}
