//! The pause menu's answer to "save and exit the campaign".

/// Ask for the campaign to be saved and left. The same answer serves the
/// save offered after a failed Live sign-in. True: the dialog is handled.
pub fn confirm_save_and_exit(requested: &mut bool) -> bool {
    *requested = true;
    true
}
