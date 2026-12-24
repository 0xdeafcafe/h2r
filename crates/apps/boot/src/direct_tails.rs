//! Five-byte functions that only jump to another function. The jump leaves
//! the registers, flags and stack as they are, so the destination inherits
//! the caller's return address and arguments.
//! See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use runtime::{Dispatch, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:direct-tail";
pub(crate) const NAME: &str = "Direct tail";

const JMP_REL32: u8 = 0xe9;
const LEN: usize = 5;

// `(entry, destination)`, sorted by entry. The lift retains every
// destination, and `install` checks each against the image.
// 0x2c02e0 has the same shape but stays a named hook point
// (`TERRITORIES_TRAIT_QUERY`).
#[rustfmt::skip]
const TAILS: &[(u32, u32)] = &[
    (0x04efa0, 0x04ede0), (0x0b6180, 0x0b5e40), (0x106780, 0x106680), (0x10a240, 0x10a250),
    (0x147640, 0x14750b), (0x17d5e0, 0x23aad0), (0x19b9a7, 0x19b70b), (0x1a4742, 0x1a47fd),
    (0x1a4747, 0x1a4826), (0x1c3440, 0x1c3450), (0x22f4c8, 0x2300ea), (0x230f31, 0x24c024),
    (0x232d43, 0x22ec73), (0x237bff, 0x22e391), (0x243380, 0x2447f0), (0x2b1f5a, 0x24bd61),
    (0x2b5575, 0x24bb9c), (0x2d64bb, 0x2d6f8a), (0x2d6fb0, 0x1edf40), (0x2d8c90, 0x321980),
    (0x2d8da0, 0x321fa0), (0x2d8dd0, 0x320890), (0x2d9df0, 0x2d9ce0), (0x2decc0, 0x2fc4e0),
    (0x32173b, 0x3216e3), (0x332d8f, 0x33275e), (0x3425b3, 0x3476eb), (0x348120, 0x34a0c0),
    (0x373365, 0x37377d), (0x3736aa, 0x327e6f), (0x373704, 0x327e6f),
];

pub(crate) fn targets() -> impl Iterator<Item = u32> {
    TAILS.iter().map(|&(_, target)| target)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    TAILS.iter().map(|&(entry, _)| entry)
}

/// The destination of the near jump that `bytes`, read at `entry`, starts with.
fn destination(entry: u32, bytes: &[u8]) -> Option<u32> {
    let &[JMP_REL32, a, b, c, d] = bytes.get(..LEN)? else {
        return None;
    };
    Some(
        entry
            .wrapping_add(LEN as u32)
            .wrapping_add(u32::from_le_bytes([a, b, c, d])),
    )
}

fn bind(entry: u32, bytes: &[u8]) -> Option<u32> {
    let at = TAILS
        .binary_search_by_key(&entry, |&(entry, _)| entry)
        .ok()?;
    let target = TAILS[at].1;
    (destination(entry, bytes)? == target).then_some(target)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        ensure!(
            dispatch.override_name(entry).is_none(),
            "duplicate direct tail at {entry:#x}"
        );
        let target = bind(entry, x.bytes_at(entry, LEN)?)
            .ok_or_else(|| anyhow::anyhow!("unexpected direct tail at {entry:#x}"))?;
        dispatch.register_override(entry, NAME, move |_, _, _| Ok(TransferAbi::jump(target)));
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
