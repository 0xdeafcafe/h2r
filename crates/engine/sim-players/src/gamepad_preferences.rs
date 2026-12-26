//! Input abstraction state shared by the four controller ports.

/// The button and stick choices applied alongside the profile's look rates.
pub struct Preferences {
    pub buttons: [u8; 16],
    pub stick_layout: u16,
    pub invert: bool,
    pub aircraft_invert: bool,
}

pub fn default_preferences() -> Preferences {
    Preferences {
        buttons: [0, 4, 2, 3, 1, 5, 6, 7, 12, 13, 14, 15, 10, 11, 0, 1],
        stick_layout: 0,
        invert: false,
        aircraft_invert: false,
    }
}

/// Disposal clears the complete input block, including pad history and latches.
pub fn cleared_input_state() -> [u32; 111] {
    [0; 111]
}
