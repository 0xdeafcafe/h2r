//! A datum array's header: the pools objects, players and most game
//! state live in (docs/hooking/guest-layout/datum_new.md; `guest_layout::datum` is the ported
//! allocator and keeps the full header there).

crate::layout! {
    /// The header a datum array global points at (`0x4c` bytes). Slot `i`
    /// is at `data + i * element_size`, live when bit `i` of the bitmap
    /// is set.
    pub struct DatumArray: 0x4c {
        /// Element capacity.
        MAXIMUM_COUNT maximum_count @ 0x20: i32,
        /// Bytes per element.
        ELEMENT_SIZE element_size @ 0x24: i32,
        /// One past the highest slot in use: iteration stops here.
        HIGH_WATER high_water @ 0x38: i32,
        /// Live elements.
        ACTIVE_COUNT active_count @ 0x3c: i32,
        /// Element storage.
        DATA data @ 0x44: u32,
        /// Occupancy bitmap, one bit per slot, in 32-bit words.
        BITMAP bitmap @ 0x48: u32,
    }
}

/// Each slot below `high` of the datum array whose elements of `N` bytes
/// start at `data` and whose occupancy words start at `bitmap`, in slot
/// order: `f(slot, salt, element)`, the element given when the slot is live
/// (its salt is not 0 and its bit is set).
///
/// The reads are the ones an import makes one field at a time, slot by
/// slot: the slot's bitmap word, its salt, then the whole element when it
/// is live, the first fault returned. When the memory promises a plain
/// read ([`crate::Mem::read_plain`]), the bitmap is one read and each
/// element one read (its salt taken from it); otherwise those reads are
/// made one at a time as above (docs/hooking/guest-layout/guest-layout.md,
/// "Span accesses").
pub fn each_slot<M: crate::Mem + ?Sized, const N: usize>(
    m: &M,
    data: u32,
    bitmap: u32,
    high: u32,
    mut f: impl FnMut(u32, u16, Option<&[u8; N]>),
) -> Result<(), crate::Fault> {
    let mut words = vec![0u8; (high.div_ceil(32) * 4) as usize];
    let words_plain = high > 0 && m.read_plain(bitmap, &mut words);
    let mut element = [0u8; N];
    for slot in 0..high {
        let at = data.wrapping_add(slot.wrapping_mul(N as u32));
        let word = if words_plain {
            let w = (slot >> 5) as usize * 4;
            u32::from_le_bytes([words[w], words[w + 1], words[w + 2], words[w + 3]])
        } else {
            crate::Off::<u32>::new(0).read(m, bitmap.wrapping_add((slot >> 5) * 4))?
        };
        let plain = m.read_plain(at, &mut element);
        let salt = if plain { u16::from_le_bytes([element[0], element[1]]) } else { crate::Off::<u16>::new(0).read(m, at)? };
        if salt == 0 || word & (1 << (slot & 31)) == 0 {
            f(slot, salt, None);
            continue;
        }
        if !plain {
            m.read_bytes(at, &mut element)?;
        }
        f(slot, salt, Some(&element));
    }
    Ok(())
}
