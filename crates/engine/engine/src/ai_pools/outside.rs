//! The arrays outside the game-state block and their own copies (docs/engine/sim-ai/ai-pools.md,
//! "Outside the block").
//!
//! A checkpoint copies the block into one of two slots and a revert copies a slot back
//! (`0x123e20`, `0x123f60`). The arrays outside it are copied beside it: [`Carry::on_save`] keeps
//! them with the slot the save writes, and [`Carry::on_revert`] puts that slot's copy back when
//! the revert runs the state callbacks (`0x199540`, from `0x124094`), before any callback reads
//! them. A full restore from a file, and the load of a saved image (`0x1240b0`), replace the block
//! from bytes that hold no outside arrays: the copies are dropped and the feature names the gap.
//!
//! A co-op join sends the block ([`join_copy`] and [`join_restore`] are the outside arrays'
//! share of it, for a join path that carries them).

use guest_layout::memory::{GuestMemory, MemFault};

/// The checkpoint slot the guest last wrote, a `u16`: `u16::MAX` before the first save, then 0
/// and 1 in turn (`sim_bridge::sim_ext::CHECKPOINT_SLOT`).
pub const CHECKPOINT_SLOT: u32 = 0x004e_3b64;

/// The return address of the state callbacks' call (`0x199540`) in the revert (`0x124094`).
pub const AFTER_REVERT_CALLBACKS: u32 = 0x0012_4099;
/// ... in the full restore from a file (`0x12445a`), whose AL then holds the read's result.
pub const AFTER_RESTORE_CALLBACKS: u32 = 0x0012_445f;
/// ... in the load of a saved image (`0x124172`, in `0x1240b0`).
pub const AFTER_LOAD_CALLBACKS: u32 = 0x0012_4177;

/// The slot a save writes after `last`: the other one, and slot 0 first.
pub fn next_slot(last: u16) -> u16 {
    if last == 0 { 1 } else { 0 }
}

/// The bytes of `spans`, in order.
pub fn capture(m: &dyn GuestMemory, spans: &[(u32, u32)]) -> Result<Vec<u8>, MemFault> {
    let mut out = Vec::with_capacity(spans.iter().map(|&(_, len)| len as usize).sum());
    for &(at, len) in spans {
        out.extend_from_slice(&m.bytes(at, len as usize)?);
    }
    Ok(out)
}

/// Writes `bytes`, as [`capture`] made them, back over `spans`.
pub fn put_back(m: &mut dyn GuestMemory, spans: &[(u32, u32)], bytes: &[u8]) -> Result<(), String> {
    let total: usize = spans.iter().map(|&(_, len)| len as usize).sum();
    if bytes.len() != total {
        return Err(format!("the copy is {:#x} bytes, the arrays {total:#x}", bytes.len()));
    }
    let mut from = 0;
    for &(at, len) in spans {
        let len = len as usize;
        m.write(at, &bytes[from..from + len]).map_err(|f| format!("writing {:#x}: {f:?}", f.addr))?;
        from += len;
    }
    Ok(())
}

/// The outside arrays' checkpoint copies, one per slot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Carry {
    spans: Vec<(u32, u32)>,
    slots: [Option<Vec<u8>>; 2],
}

impl Carry {
    pub fn new(spans: Vec<(u32, u32)>) -> Self {
        Self { spans, slots: [None, None] }
    }

    pub fn spans(&self) -> &[(u32, u32)] {
        &self.spans
    }

    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    /// A checkpoint save is starting: copy the arrays into the slot it writes. Returns the slot.
    pub fn on_save(&mut self, m: &dyn GuestMemory) -> Result<u16, String> {
        let last = m.u16(CHECKPOINT_SLOT).map_err(|_| "the checkpoint slot index is unreadable")?;
        let slot = next_slot(last);
        let copy = capture(m, &self.spans).map_err(|f| format!("reading {:#x}: {f:?}", f.addr))?;
        self.slots[usize::from(slot)] = Some(copy);
        Ok(slot)
    }

    /// A revert has copied slot `[CHECKPOINT_SLOT]` back into the block: copy the arrays saved
    /// with it back. Returns the slot.
    pub fn on_revert(&mut self, m: &mut dyn GuestMemory) -> Result<u16, String> {
        let slot = m.u16(CHECKPOINT_SLOT).map_err(|_| "the checkpoint slot index is unreadable")?;
        let copy = self
            .slots
            .get(usize::from(slot))
            .and_then(Option::as_ref)
            .ok_or_else(|| format!("no copy of the arrays outside the block was kept with slot {slot}"))?;
        put_back(m, &self.spans, copy)?;
        Ok(slot)
    }

    /// The block was replaced from bytes that hold no outside arrays: drop the copies, which
    /// belong to the world it replaced. Returns how many were dropped.
    pub fn on_full_restore(&mut self) -> usize {
        self.slots.iter_mut().filter_map(Option::take).count()
    }

    /// The copies, for a machine snapshot: per slot a presence byte, then the length and bytes.
    pub fn save_section(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for slot in &self.slots {
            match slot {
                Some(copy) => {
                    out.push(1);
                    out.extend_from_slice(&(copy.len() as u32).to_le_bytes());
                    out.extend_from_slice(copy);
                }
                None => out.push(0),
            }
        }
        out
    }

    /// The copies [`Self::save_section`] wrote.
    pub fn load_section(&mut self, mut bytes: &[u8]) -> Result<(), String> {
        let total: usize = self.spans.iter().map(|&(_, len)| len as usize).sum();
        let mut slots = [None, None];
        for slot in &mut slots {
            let (&present, rest) = bytes.split_first().ok_or("the section ends early")?;
            bytes = rest;
            if present == 0 {
                continue;
            }
            let len = bytes.get(..4).ok_or("the section ends early")?;
            let len = u32::from_le_bytes(len.try_into().expect("four bytes")) as usize;
            if len != total {
                return Err(format!("a slot's copy is {len:#x} bytes, the arrays {total:#x}"));
            }
            let copy = bytes.get(4..4 + len).ok_or("the section ends early")?;
            *slot = Some(copy.to_vec());
            bytes = &bytes[4 + len..];
        }
        if !bytes.is_empty() {
            return Err("the section has bytes past its slots".into());
        }
        self.slots = slots;
        Ok(())
    }
}

const JOIN_MAGIC: [u8; 4] = *b"AIPL";

/// The outside arrays as a joining machine needs them beside the block: a header naming each
/// span (address and bytes), then the bytes.
pub fn join_copy(m: &dyn GuestMemory, spans: &[(u32, u32)]) -> Result<Vec<u8>, MemFault> {
    let mut out = JOIN_MAGIC.to_vec();
    out.extend_from_slice(&(spans.len() as u32).to_le_bytes());
    for &(at, len) in spans {
        out.extend_from_slice(&at.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
    }
    out.extend_from_slice(&capture(m, spans)?);
    Ok(out)
}

/// Writes a [`join_copy`] into this machine's outside arrays. Refused, with nothing written,
/// unless its spans are this machine's: the same addresses and sizes, which the same plan makes.
pub fn join_restore(m: &mut dyn GuestMemory, spans: &[(u32, u32)], copy: &[u8]) -> Result<(), String> {
    let word = |at: usize| -> Result<u32, String> {
        copy.get(at..at + 4)
            .map(|b| u32::from_le_bytes(b.try_into().expect("four bytes")))
            .ok_or_else(|| "the join copy ends early".to_string())
    };
    if copy.get(..4) != Some(&JOIN_MAGIC[..]) {
        return Err("not a join copy of the AI pools".into());
    }
    let n = word(4)? as usize;
    let theirs = (0..n)
        .map(|k| -> Result<(u32, u32), String> { Ok((word(8 + k * 8)?, word(12 + k * 8)?)) })
        .collect::<Result<Vec<_>, String>>()?;
    if theirs != spans {
        return Err(format!("the host's arrays outside the block are {theirs:x?}, this machine's {spans:x?}"));
    }
    put_back(m, spans, &copy[8 + n * 8..])
}

#[cfg(test)]
mod tests;
