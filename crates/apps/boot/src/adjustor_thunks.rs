//! C++ this-adjustor thunks from retail vtables: `sub ecx, imm8` and a tail
//! jump to the shared method. The method inherits the caller's return
//! address and arguments. See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use runtime::{CpuAbi, Dispatch, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:adjustor";
pub(crate) const NAME: &str = "C++ adjustor thunk";

// Grouped by destination so the lift retains every method we jump to.
// Havok's scalar deleting destructors, all reached through data pointers.
#[rustfmt::skip]
const GROUPS: &[(u32, &[u32])] = &[
    (0x1c3410, &[0x1c58d0, 0x1c58e0]),
    (0x2789b0, &[0x278b30]),
    (0x2dad80, &[0x2dace0]),
    (0x2dfbc0, &[0x2dfba0, 0x2dfbb0]),
    (0x30d250, &[0x30d230, 0x30d240]),
    (0x3142c0, &[0x314f90]),
    (0x3156d0, &[0x315610]),
    (0x317fe0, &[0x317270]),
    (0x31bba0, &[0x31bab0]),
    (0x31c0d0, &[0x31c0c0]),
];

pub(crate) fn targets() -> impl Iterator<Item = u32> {
    GROUPS.iter().map(|&(target, _)| target)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    GROUPS
        .iter()
        .flat_map(|&(_, entries)| entries.iter().copied())
}

// sub ecx, imm8 (83 e9 ib), jmp rel32 (e9 cd).
const LEN: usize = 8;

/// The sign-extended amount the thunk at `entry` takes off ECX, if `bytes`
/// is that thunk and it jumps to `target`.
fn bind(entry: u32, target: u32, bytes: &[u8]) -> Option<u32> {
    let [0x83, 0xe9, imm, 0xe9, a, b, c, d] = *bytes else {
        return None;
    };
    let disp = u32::from_le_bytes([a, b, c, d]);
    (entry.wrapping_add(LEN as u32).wrapping_add(disp) == target).then_some(imm as i8 as u32)
}

fn jump(adjust: u32, cpu: &mut CpuAbi, target: u32) -> TransferAbi {
    engine::sim_native::sub_flags(cpu, cpu.ecx, adjust, 32);
    cpu.ecx = cpu.ecx.wrapping_sub(adjust);
    TransferAbi::jump(target)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        ensure!(
            dispatch.override_name(entry).is_none(),
            "duplicate adjustor thunk at {entry:#x}"
        );
        let &(target, _) = GROUPS
            .iter()
            .find(|(_, entries)| entries.contains(&entry))
            .ok_or_else(|| anyhow::anyhow!("unknown adjustor thunk at {entry:#x}"))?;
        let adjust = bind(entry, target, x.bytes_at(entry, LEN)?)
            .ok_or_else(|| anyhow::anyhow!("unexpected adjustor thunk at {entry:#x}"))?;
        dispatch.register_override(entry, NAME, move |cpu, _, _| Ok(jump(adjust, cpu, target)));
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
