//! The command-script context words (`2588f3`): `0x50240c`, `0x502410`, `0x502428`, `0x50242c`, in that order.

guest_layout::record! {
    /// The four context words, `0x10` bytes. Module `command_scripts`.
    pub struct CsContext: 0x10, storage = bytes {
    }
}
