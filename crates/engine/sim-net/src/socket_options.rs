//! The platform's numbers for the options a transport endpoint sets.

const REUSE_ADDRESS: u32 = 0x4;
const LINGER: u32 = 0x80;
const BROADCAST: u32 = 0x20;
const SEND_BUFFER: u32 = 0x1001;
const RECEIVE_BUFFER: u32 = 0x1002;
/// The console's option for traffic outside its secure transport.
const ALLOW_INSECURE: u32 = 0x4001;

/// In the order of the game's own option numbers.
const PLATFORM_OPTIONS: [u32; 6] = [
    REUSE_ADDRESS,
    LINGER,
    BROADCAST,
    SEND_BUFFER,
    RECEIVE_BUFFER,
    ALLOW_INSECURE,
];

pub fn platform_option(option: i16) -> Option<u32> {
    let index = usize::try_from(option).ok()?;
    PLATFORM_OPTIONS.get(index).copied()
}
