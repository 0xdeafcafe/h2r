//! The command-script globals block (`[0x5047f4]`, stored at `1c79aa`).

guest_layout::record! {
    /// The command-script globals, `0x24` bytes. Module `command_scripts`.
    pub struct ScriptGlobals: 0x24, storage = bytes {
        /// A count `1e1a00` takes one off when a picking actor goes.
        o6 @ 0x6: i16,
        /// The mode `2959c0` steps: 0 waiting, 1 running.
        mode @ 0x0: i16,
        /// Ticks since the mode began, capped at 5000 (`2959c0`).
        ticks @ 0x2: i16,
        /// Ticks the mode's condition has held (`2959c0`).
        held @ 0x4: i16,
        /// Ticks the mode has been waiting (`2959c0`).
        waited @ 0x8: i16,
        /// The tick of the last pick, none when there has been none.
        picked_at @ 0xc: u32,
        /// A flag `2959c0` clears each tick it is set.
        flag_10 @ 0x10: u8,
        /// The three picked actors' countdowns, in ticks (`295bd0`, `2959c0`).
        countdown @ 0x12: [i16; 3],
        /// The three picked actors.
        picked @ 0x18: [u32; 3],
    }
}
