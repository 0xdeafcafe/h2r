//! The retail CRT calls each static initializer separately. Bind the
//! word-copy and immediate stores when loading a pruned module. A copy uses a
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

// The four DirectSound CRT callbacks store constant addresses without
// touching a scratch register. Their addresses are in the DSOUND section.
pub(crate) const DIRECT_SOUND: [u32; 4] = [0x37daca, 0x37dad5, 0x3808a8, 0x3808b3];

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
enum Via {
    Eax,
    Xmm,
    Immediate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CopyWord {
    source: u32,
    destination: u32,
    via: Via,
}

impl CopyWord {
    // Bind only a complete word assignment and plain return. Extract
    // addresses from the image so no private data table ships with the host.
    fn bind(bytes: &[u8]) -> Option<Self> {
        let (source, destination, via) = match bytes {
            [0xa1, _, _, _, _, 0xa3, _, _, _, _, 0xc3, ..] => (1, 6, Via::Eax),
            [0xc7, 5, _, _, _, _, _, _, _, _, 0xc3, ..] => (6, 2, Via::Immediate),
            [0xf3, 0x0f, 0x10, 5, ..]
                if bytes.get(16) == Some(&0xc3) && bytes[8..12] == [0xf3, 0x0f, 0x11, 5] =>
            {
                (4, 12, Via::Xmm)
            }
            _ => return None,
        };
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        Some(Self {
            source: word(source),
            destination: word(destination),
            via,
        })
    }

    fn run(self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
        let value = match self.via {
            Via::Immediate => self.source,
            Via::Eax => {
                cpu.eax = mem.u32(self.source)?;
                cpu.eax
            }
            Via::Xmm => {
                // MOVSS from memory clears the other three lanes.
                let value = mem.u32(self.source)?;
                cpu.xmm[0] = u128::from(value).to_le_bytes();
                value
            }
        };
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
