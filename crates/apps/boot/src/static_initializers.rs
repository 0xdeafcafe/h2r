//! The retail CRT calls each static initializer separately. Bind the two
//! word-copy families when loading a pruned module. The source remains a
//! live guest read at the original call, including after a snapshot restore.
//! See docs/recompiler/emit/lift-pruning.md, "Static initializers".

use anyhow::{Result, ensure};
use emit::pruned::Root;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:statics";
pub(crate) const NAME: &str = "CRT static word copy";

// The second initializer walk at 0x2d1cee skips null and -1 slots.
#[cfg(test)]
pub(crate) const CRT_SLOTS: std::ops::Range<u32> = 0x461190..0x461810;

// Runs of individual CRT entries (first, count, spacing). Some adjacent
// MOVSS functions have no alignment padding. Gaps contain other operations
// such as arithmetic, calls and immediate stores and keep their own bodies.
const RUNS: &[(u32, u32, u32)] = &[
    (0x376310, 3, 32),
    (0x376390, 4, 32),
    (0x376460, 2, 32),
    (0x3764c0, 1, 32),
    (0x3764f0, 5, 32),
    (0x3765b0, 6, 32),
    (0x376690, 3, 32),
    (0x376710, 6, 32),
    (0x376920, 2, 32),
    (0x376980, 2, 32),
    (0x376c30, 13, 32),
    (0x376ea0, 3, 32),
    (0x376f50, 4, 32),
    (0x376ff0, 10, 32),
    (0x377150, 2, 32),
    (0x3771b0, 4, 32),
    (0x377221, 3, 17),
    (0x377270, 3, 32),
    (0x377300, 9, 32),
    (0x377510, 3, 32),
    (0x377561, 2, 17),
    (0x377590, 5, 32),
    (0x377650, 19, 32),
    (0x3778d0, 6, 32),
    (0x377990, 71, 16),
    (0x377e00, 6, 32),
    (0x377ed0, 1, 32),
    (0x377f10, 19, 32),
    (0x378180, 3, 32),
    (0x378200, 24, 32),
    (0x378560, 7, 16),
    (0x3785d0, 1, 32),
    (0x378620, 10, 32),
    (0x378780, 6, 32),
    (0x378860, 1, 32),
    (0x378890, 5, 32),
    (0x378a80, 1, 32),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    RUNS.iter()
        .flat_map(|&(first, count, stride)| (0..count).map(move |n| first + n * stride))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CopyWord {
    source: u32,
    destination: u32,
    through_xmm: bool,
}

impl CopyWord {
    // Bind only a complete absolute load, store and plain return. Extract
    // addresses from the image so no private data table ships with the host.
    fn bind(bytes: &[u8]) -> Option<Self> {
        let (source, destination, through_xmm) = match bytes {
            [0xa1, _, _, _, _, 0xa3, _, _, _, _, 0xc3, ..] => (1, 6, false),
            [0xf3, 0x0f, 0x10, 5, ..]
                if bytes.get(16) == Some(&0xc3) && bytes[8..12] == [0xf3, 0x0f, 0x11, 5] =>
            {
                (4, 12, true)
            }
            _ => return None,
        };
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        Some(Self {
            source: word(source),
            destination: word(destination),
            through_xmm,
        })
    }

    fn run(self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
        let value = mem.u32(self.source)?;
        if self.through_xmm {
            // MOVSS from memory clears the other three lanes.
            cpu.xmm[0] = u128::from(value).to_le_bytes();
        } else {
            cpu.eax = value;
        }
        mem.set_u32(self.destination, value)?;
        mem.ret(cpu, 0)
    }
}

/// Full images retain the originals. Check all cut entries before changing
/// dispatch so a different executable or a conflicting override fails boot.
pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    let mut copies = Vec::new();
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        ensure!(
            dispatch.override_name(entry).is_none(),
            "duplicate static initializer at {entry:#x}"
        );
        let copy = CopyWord::bind(x.bytes_at(entry, 17)?)
            .ok_or_else(|| anyhow::anyhow!("unexpected static initializer at {entry:#x}"))?;
        copies.push((entry, copy));
    }
    for (entry, copy) in copies {
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            copy.run(cpu, &mut ctx.memory())
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
