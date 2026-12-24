//! The game sound's azimuth image and the platform's effect voice allocation,
//! oscillator buffer and codec setup, run natively. Each keeps retail's registers, flags,
//! SSE and x87 state and stack bytes, and every call retail makes stays a
//! guest call resumed where retail returns. A faulting access sees the CPU
//! and memory the lifted body has there.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::sim_sound::callback_abi::{self, Port, cpu};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};

mod azimuth;
#[cfg(test)]
mod tests;
mod voices;
mod x87;

pub const FEATURE: &str = "host:sound_spatial_method";
pub const NAME: &str = "Sound spatial method";

/// Why a body left early: a faulting access, or an instruction's exception as
/// the transfer the installer reports.
enum Stop {
    Fault(GuestFault),
    Transfer(TransferAbi),
}

impl From<GuestFault> for Stop {
    fn from(fault: GuestFault) -> Self {
        Self::Fault(fault)
    }
}

fn settle(run: Result<TransferAbi, Stop>) -> Result<TransferAbi, GuestFault> {
    match run {
        Ok(transfer) | Err(Stop::Transfer(transfer)) => Ok(transfer),
        Err(Stop::Fault(fault)) => Err(fault),
    }
}

/// A scalar SSE operation at `pc` into `register`.
fn sse(
    c: &mut CpuAbi,
    pc: u32,
    op: fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>,
    register: usize,
    source: u32,
) -> Result<(), Stop> {
    if cpu::sse(c, pc, op, register, source) {
        Ok(())
    } else {
        Err(Stop::Transfer(TransferAbi::fault(0)))
    }
}

/// `comiss a, b` at `pc`, and whether `ja` is taken.
fn above(c: &mut CpuAbi, pc: u32, a: u32, b: u32) -> Result<bool, Stop> {
    cpu::comiss(c, pc, a, b).ok_or(Stop::Transfer(TransferAbi::fault(0)))
}

/// A `movss` from `at`.
fn load(c: &mut CpuAbi, m: &Guest, register: usize, at: u32) -> Result<(), GuestFault> {
    let bits = m.u32(at)?;
    cpu::load_ss(c, register, bits);
    Ok(())
}

/// A `movss` to `at`.
fn store(c: &CpuAbi, m: &mut Guest, register: usize, at: u32) -> Result<(), GuestFault> {
    m.set_u32(at, cpu::bits(c, register))
}

#[rustfmt::skip]
const PORTS: &[Port] = &[
    Port {
        entry: azimuth::AZIMUTH, len: 736, hash: 0x9d79_c582,
        body: |c, m, pc| settle(azimuth::run(c, m, pc)),
        resumes: &[0x0018_abc1, 0x0018_ad0b],
        calls: &[0x0014_b240, 0x0032_2bd8],
    },
    Port {
        entry: voices::EFFECT_VOICE, len: 618, hash: 0xc951_309a,
        body: |c, m, pc| settle(voices::effect_voice(c, m, pc)),
        resumes: &[
            0x0022_0c26, 0x0022_0c37, 0x0022_0caa, 0x0022_0cb5, 0x0022_0d22, 0x0022_0d83, 0x0022_0d9b,
            0x0022_0daa, 0x0022_0db9,
        ],
        calls: &[
            0x0037_d4be, 0x0037_b66f, 0x0037_c5e4, 0x0037_b6df, 0x0037_c620, 0x0037_c644,
        ],
    },
    Port {
        entry: voices::OSCILLATOR, len: 317, hash: 0xa41f_d403,
        body: |c, m, pc| settle(voices::oscillator(c, m, pc)),
        resumes: &[0x0022_153e, 0x0022_1577, 0x0022_1592, 0x0022_159d, 0x0022_15ac, 0x0022_15b9],
        calls: &[0x0037_d7de, 0x0016_3ba0, 0x0037_cc4a, 0x0037_b6a7, 0x0037_b66f, 0x0037_b6df],
    },
    Port {
        entry: voices::CODEC_INITIALIZE, len: 22, hash: 0xee60_d9b7,
        body: |c, m, pc| settle(voices::codec_initialize(c, m, pc)),
        resumes: &[0x0021_ebd2],
        calls: &[0x002a_e1d0],
    },
    Port {
        entry: voices::CODEC_DISPOSE, len: 20, hash: 0xc790_03f0,
        body: |c, m, pc| settle(voices::codec_dispose(c, m, pc)),
        resumes: &[],
        calls: &[],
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
    callback_abi::install(PORTS, "sound spatial method", NAME, dispatch, bytes, roots)
}
