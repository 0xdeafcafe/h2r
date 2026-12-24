//! The looping sounds' per-frame scheduling, run natively: the game sound
//! update, the potentially audible loop and its source. Each keeps retail's
//! registers, flags, SSE state and stack bytes, and every call retail makes
//! stays a guest call resumed where retail returns. The listener test
//! (`0x18d670`) and the cluster union (`0x18cb10`) are `methods`' ports.
//! A faulting access sees the CPU and memory the lifted body has there.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::sim_sound::callback_abi::{self, Port};
use runtime::Dispatch;

mod audible;
mod cpu;
mod source;
#[cfg(test)]
mod tests;
mod update;

pub const FEATURE: &str = "host:sound_game_loop";
pub const NAME: &str = "Sound game loop";

#[rustfmt::skip]
const PORTS: &[Port] = &[
    Port {
        entry: audible::ENTRY, len: 945, hash: 0x702c_5e23, body: audible::run,
        resumes: &[
            0x0018_a82b, 0x0018_a83f, 0x0018_a90f, 0x0018_a976, 0x0018_aa0f, 0x0018_aa40, 0x0018_aa4d,
            0x0018_aa7b, 0x0018_aab3, 0x0018_aac0, 0x0018_aac7, 0x0018_aae7, 0x0018_aaf5, 0x0018_ab09,
            0x0018_ab50,
        ],
        calls: &[
            0x000b_ab40, source::ENTRY, 0x0018_d670, 0x0021_a250, 0x0018_d1c0, 0x0016_ba40, 0x000b_9dd0,
            0x000b_9fc0, 0x0018_8dd0, 0x000b_a1d0, 0x0021_9c30, 0x0018_d6e0,
        ],
    },
    Port {
        entry: update::ENTRY, len: 486, hash: 0xdd55_47f1, body: update::run,
        resumes: &[
            0x0018_c084, 0x0018_c08d, 0x0018_c097, 0x0018_c09d, 0x0018_c0a2, 0x0018_c0d5, 0x0018_c12a,
            0x0018_c18b, 0x0018_c1a6, 0x0018_c1b3, 0x0018_c1c0, 0x0018_c1e5, 0x0018_c1f4, 0x0018_c207,
            0x0018_c232,
        ],
        calls: &[
            0x0012_7400, 0x0018_cb10, 0x0018_bb80, 0x0022_5b60, 0x0018_bf90, 0x0012_72c0, 0x0021_d390,
            audible::ENTRY, 0x000b_adc0, 0x0018_d1c0, 0x0016_ba40, 0x000b_9d20, 0x000b_a300,
        ],
    },
    Port {
        entry: source::ENTRY, len: 1029, hash: 0x74f6_1ea9, body: source::run,
        resumes: &[
            0x0018_cc5a, 0x0018_cc6f, 0x0018_ccaa, 0x0018_cced, 0x0018_ccf7, 0x0018_cd41, 0x0018_ce5b,
            0x0018_ce7f, 0x0018_ceb2, 0x0018_cec5, 0x0018_ceef, 0x0018_cf01, 0x0018_cf2a, 0x0018_cf48,
            0x0018_cf5d, 0x0018_cf7b,
        ],
        calls: &[
            0x0017_b2d0, 0x0018_8dd0, 0x0011_bed0, 0x0022_a110, 0x0018_8790, 0x000b_ab40, 0x000b_8c40,
            0x000b_8d30, 0x000b_a1d0, 0x000b_a300, 0x0018_d4f0,
        ],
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
    callback_abi::install(PORTS, "sound game loop", NAME, dispatch, bytes, roots)
}
