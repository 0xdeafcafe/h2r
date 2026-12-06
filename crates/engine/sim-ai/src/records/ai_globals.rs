//! The AI globals block (`[0x4f55d0]`, stored at `1c77d2`), one block from the sim allocator.

guest_layout::record! {
    /// The AI globals block, `0x374` bytes, no salt. Module `store`.
    pub struct AiGlobals: 0x374, storage = bytes {
        /// AI is on for this map (`1c83c0`).
        on @ 0x0: u8,
        /// The AI update is enabled (`1c83c0`).
        enabled @ 0x1: u8,
        /// The systems ran last tick; the teardown runs once after.
        ran @ 0x2: u8,
        /// Cleared at the start of each actor update (`1e2f50`).
        pending_3 @ 0x3: u8,
        /// Cleared at the start of each actor update.
        pending_4 @ 0x4: u8,
        /// Set from `+8` at the start of each actor update.
        previous_count @ 0x6: i16,
        /// Cleared at the start of each actor update.
        count @ 0x8: i16,
        /// Cleared at the start of each actor update.
        pending_a @ 0xa: u8,
        /// Set from `+0xe` at the start of each actor update.
        secondary_count @ 0xc: i16,
        /// Cleared at the start of each actor update.
        secondary_next @ 0xe: i16,
        /// Cleared at the start of each actor update.
        pending_10 @ 0x10: u8,
        /// A handle the level init sets to none (`1c8010`).
        o14 @ 0x14: u32,
        /// The age `268510` next gives the passes to, and the largest age it saw.
        o18 @ 0x18: u32,
        /// A flag the level init sets (`1c8010`).
        o20 @ 0x20: u8,
        /// Spent one a tick when positive (`1c83c0`).
        countdown @ 0x22: i16,
        /// Three pairs of handles the level init sets to none (`1c8010`).
        pairs @ 0x24: [u32; 6],
        /// The noise ring's head: the oldest entry (`1ca690`).
        noise_head @ 0x3c: i16,
        /// The noise ring's tail: the next entry to write (`1ca690`).
        noise_tail @ 0x3e: i16,
        /// The noise ring: 32 entries of `0x18` bytes (`1ca690`).
        noise_ring @ 0x40: [u8; 0x300],
        /// How many handles the list at `+0x344` holds (`1c9f30` takes a deleted object out of it).
        list_count @ 0x342: i16,
        /// The handle list `1c9f30` keeps.
        list @ 0x344: [u32; 8],
        /// Handle at `+0x364`, none after the level init.
        o364 @ 0x364: u32,
        /// Handle at `+0x36c`, none after the level init.
        o36c @ 0x36c: u32,
        /// A byte `1e2a90` tests.
        o340 @ 0x340: u8,
        /// Active actors; `1e35f0` takes one off as it deactivates an actor.
        active_actors @ 0x36a: i16,
        /// The rotating update cursor: the last selected actor slot, or -1 (`1e2f50`).
        cursor @ 0x368: i16,
        /// The tick before which `25db60` makes no room in the tracks.
        o370 @ 0x370: u32,
    }
}
