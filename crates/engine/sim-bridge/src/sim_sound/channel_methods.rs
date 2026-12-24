//! The sound device's voice and effect methods and the game sound's impulse
//! submission and restore, run natively. Each keeps retail's
//! registers, flags, SSE state and stack bytes, and every call retail makes,
//! DirectSound's included, stays a guest call resumed where retail returns.
//! A faulting access sees the CPU and memory the lifted body has there.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::sim_sound::callback_abi::{self, Port};
use runtime::Dispatch;

mod device;
mod submit;
#[cfg(test)]
mod tests;

pub const FEATURE: &str = "host:sound_channel_method";
pub const NAME: &str = "Sound channel method";

#[rustfmt::skip]
const PORTS: &[Port] = &[
    Port {
        entry: submit::IMPULSE, len: 179, hash: 0xafc8_7b62, body: submit::impulse,
        resumes: &[0x0018_9364, 0x0018_93be, 0x0018_93e0],
        calls: &[0x0018_d4f0, 0x0018_9fe0],
    },
    Port {
        entry: submit::UNSPATIALIZED, len: 83, hash: 0x968c_86bd, body: submit::unspatialized,
        resumes: &[0x0018_9791, 0x0018_97ae],
        calls: &[0x0018_d5b0, 0x0018_9fe0],
    },
    Port {
        entry: submit::RESTORE, len: 518, hash: 0xa5e4_4c10, body: submit::restore,
        resumes: &[
            0x0018_8ae2, 0x0018_8b43, 0x0018_8b7d, 0x0018_8b8e, 0x0018_8c0c, 0x0018_8c53, 0x0018_8c69,
            0x0018_8c7e, 0x0018_8ca1,
        ],
        calls: &[
            0x0016_bc00, 0x0018_d360, 0x0018_d290, 0x0016_ba40, 0x0012_2c70, 0x0022_0fd0, 0x0022_5ab0,
            0x0018_bb80,
        ],
    },
    Port {
        entry: device::MIXBIN_CONFIG, len: 85, hash: 0x7aea_5000, body: device::mixbin_config,
        resumes: &[0x0021_e3c6, 0x0021_e3ea, 0x0021_e404],
        calls: &[],
    },
    Port {
        entry: device::HEADROOM, len: 78, hash: 0x14ff_7365, body: device::headroom,
        resumes: &[0x0021_f4bf, 0x0021_f4dd],
        calls: &[0x0037_b637],
    },
    Port {
        entry: device::WAVEFORMAT, len: 155, hash: 0x0f7f_1ffd, body: device::waveformat,
        resumes: &[0x0021_e443],
        calls: &[0x0032_2b0c],
    },
    Port {
        entry: device::SOURCE, len: 139, hash: 0x2f02_03d2, body: device::source,
        resumes: &[0x0021_f52e, 0x0021_f562],
        calls: &[device::WAVEFORMAT, 0x002a_e660],
    },
    Port {
        entry: device::CALLBACK, len: 88, hash: 0x0951_6106, body: device::callback,
        resumes: &[0x0022_0771, 0x0022_0782],
        calls: &[0x002a_e820],
    },
    Port {
        entry: device::EFFECT_DATA, len: 286, hash: 0x2f06_cef0, body: device::effect_data,
        resumes: &[0x0021_fa0c, 0x0021_fa79],
        calls: &[0x0037_ba6f, 0x0037_b60d],
    },
    Port {
        entry: device::LOW_FREQUENCY, len: 381, hash: 0xa71c_db9a, body: device::low_frequency,
        resumes: &[0x0021_f79a, 0x0021_f7b7, 0x0021_f7ed, 0x0021_f874, 0x0021_f88c, 0x0021_f894],
        calls: &[0x0037_b73f, 0x0037_b7b3, 0x0013_b390, 0x0037_b797, 0x0037_b66f],
    },
];

pub fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.entry)
}

/// The functions the lift must keep for the retained calls.
pub fn targets() -> impl Iterator<Item = u32> {
    PORTS.iter().flat_map(|port| port.calls.iter().copied())
}

/// Install the ports named by `roots`. `bytes` reads the image; a body that
/// is not retail's is refused.
pub fn install<'a>(
    dispatch: &mut Dispatch,
    bytes: impl Fn(u32, usize) -> Option<&'a [u8]>,
    roots: impl IntoIterator<Item = u32>,
) -> Result<(), String> {
    callback_abi::install(PORTS, "sound channel method", NAME, dispatch, bytes, roots)
}
