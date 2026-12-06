//! Control state for one local user. The entry adapter gathers the frame's
//! button state and writes the surviving suppressions back to the seat.

/// The device's sixteen selection buttons after binding and remapping.
pub type SelectionButtons = [u8; 16];

/// The seat's two button masks. A released button clears its suppression
/// only if both masks were holding it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionMasks {
    pub suppressed: u16,
    pub latched: u16,
}

impl SelectionMasks {
    pub fn release(&mut self, buttons: SelectionButtons) {
        let held = buttons
            .iter()
            .enumerate()
            .fold(0, |mask, (i, &button)| mask | (u16::from(button != 0) << i));
        let released = self.suppressed & self.latched & !held;
        self.suppressed &= !released;
        self.latched &= !released;
    }
}
