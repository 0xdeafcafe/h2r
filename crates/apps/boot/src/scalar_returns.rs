//! Functions that only set a constant in EAX, AX or AL and return, in the
//! shapes [`crate::constant_getters`] leaves out: the XOR, INC and OR forms
//! with their flags, partial registers and `ret N`.
//! See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:scalar";
pub(crate) const NAME: &str = "Scalar return";

// Sorted. `install` checks each complete body against the image.
#[rustfmt::skip]
const ENTRIES: &[u32] = &[
    0x0843e0, 0x099810, 0x09bed0, 0x09cd90, 0x0a4090, 0x0a45d0,
    0x0a4870, 0x0a5750, 0x11ca70, 0x1473b0, 0x1a8370, 0x1adcd0, 0x1b75a0, 0x224240,
    0x2312af, 0x241510, 0x24dc40, 0x24dd60, 0x24dd90, 0x2523b7, 0x28d170, 0x2bcc80,
    0x2d1454, 0x2d1492, 0x2d5561, 0x2d6f4d, 0x301a40, 0x30c3a0, 0x325912, 0x327099,
    0x327470, 0x3274a4, 0x332136, 0x33219f, 0x333108, 0x33310b, 0x334308, 0x3876ab,
    0x4105fe,
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    ENTRIES.iter().copied()
}

/// These bodies transfer nowhere but back to their caller.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    std::iter::empty()
}

/// What a body does to EAX and the flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    /// `mov`: the bits outside `keep` become `value`. No flags.
    Mov { keep: u32, value: u32 },
    /// `xor` of the register outside `keep` with itself.
    Xor { keep: u32 },
    /// `xor eax, eax; inc eax`.
    One,
    /// `or eax, -1`.
    AllOnes,
}

/// The operation and the bytes `ret` pops, if `body` is one whole function.
fn bind(body: &[u8]) -> Option<(Op, u16)> {
    let (op, ret) = match *body {
        [0xb8, a, b, c, d, ref ret @ ..] => {
            let value = u32::from_le_bytes([a, b, c, d]);
            (Op::Mov { keep: 0, value }, ret)
        }
        [0x66, 0xb8, a, b, ref ret @ ..] => {
            let value = u32::from(u16::from_le_bytes([a, b]));
            (
                Op::Mov {
                    keep: 0xffff_0000,
                    value,
                },
                ret,
            )
        }
        [0xb0, value, ref ret @ ..] => {
            let value = u32::from(value);
            (
                Op::Mov {
                    keep: 0xffff_ff00,
                    value,
                },
                ret,
            )
        }
        [0x33, 0xc0, 0x40, ref ret @ ..] => (Op::One, ret),
        [0x33, 0xc0, ref ret @ ..] => (Op::Xor { keep: 0 }, ret),
        [0x66, 0x33, 0xc0, ref ret @ ..] => (Op::Xor { keep: 0xffff_0000 }, ret),
        [0x32, 0xc0, ref ret @ ..] => (Op::Xor { keep: 0xffff_ff00 }, ret),
        [0x83, 0xc8, 0xff, ref ret @ ..] => (Op::AllOnes, ret),
        _ => return None,
    };
    match *ret {
        [0xc3] => Some((op, 0)),
        [0xc2, lo, hi] => Some((op, u16::from_le_bytes([lo, hi]))),
        _ => None,
    }
}

fn answer(op: Op, pop: u16, cpu: &mut CpuAbi, mem: &Guest) -> Result<TransferAbi, GuestFault> {
    match op {
        Op::Mov { keep, value } => cpu.eax = cpu.eax & keep | value,
        Op::Xor { keep } => {
            cpu.eax &= keep;
            logic_flags(cpu, 0);
        }
        Op::One => {
            // INC keeps the CF the XOR cleared, so ADD 0, 1 leaves the same flags.
            cpu.eax = 1;
            add_flags(cpu, 0, 1);
        }
        Op::AllOnes => {
            cpu.eax = u32::MAX;
            logic_flags(cpu, u32::MAX);
        }
    }
    mem.ret(cpu, pop.into())
}

/// The shortest and longest bodies [`bind`] accepts.
const LENGTHS: std::ops::RangeInclusive<usize> = 3..=8;

fn body(x: &Xbe<'_>, entry: u32) -> Option<(Op, u16, usize)> {
    LENGTHS.into_iter().find_map(|len| {
        let (op, pop) = bind(x.bytes_at(entry, len).ok()?)?;
        Some((op, pop, len))
    })
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        ensure!(
            dispatch.override_name(entry).is_none(),
            "duplicate scalar return at {entry:#x}"
        );
        ensure!(
            ENTRIES.binary_search(&entry).is_ok(),
            "unknown scalar return at {entry:#x}"
        );
        let (op, pop, _) = body(x, entry)
            .ok_or_else(|| anyhow::anyhow!("unexpected scalar return at {entry:#x}"))?;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            answer(op, pop, cpu, &ctx.memory())
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
