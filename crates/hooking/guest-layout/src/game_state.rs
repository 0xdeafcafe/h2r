//! The game-state block's allocator and size checksum, as Rust over guest
//! memory: the pieces `data_new`'s callers reach through guest calls
//! (docs/hooking/guest-layout/game-state.md).
//!
//! The block is the one `[0x4e6080]` names (base), `[0x4e6084]` (bytes used)
//! and `[0x4e6088]` (bytes taken from the top); its checksum register is
//! `[0x4e608c]`, apart from the sound arena's own at `0x510808`. Each piece
//! mirrors one retail function, store for store:
//!
//! | Function | Retail | Here |
//! |---|---|---|
//! | `0x163ba0` | the size checksum: the CRC table built on first use, then a reflected CRC-32 of `edi` bytes at `eax` onto the register at `[esp+4]` | [`crc_update`], [`crc_bytes`] |
//! | `0x124700` | the game-state allocator, slot 0 of the vtable `[0x510c2c]` points at (`ret 4`) | [`allocate`] |
//! | `0x123dd0` | `game_state_pool_new`: a pool header over a bump of the block | [`pool_new`] |
//! | inline bump, then `0x163ba0` | the record makers' take of exactly `bytes`, the size left in a stack slot | [`allocate_record`] |
//! | `0x16b570` | `data_new`: the allocator's virtual `[[edi]]`, then the contiguous array | [`data_new`] |
//! | `0x296270` | `data_new_named`: the name `"%s reference"` formatted on the stack, then `data_new` | [`data_new_named`] |
//! | `0x11c9c0` | `string_format`: `_vsnprintf(buffer, capacity - 1)`, the last byte NUL | [`string_format`] |
//! | `0x1cabc0` | `cluster_partition_new`: the heads, then the `"cluster %s"` and `"%s cluster"` lists | [`cluster::partition_new`] |
//!
//! A caller whose allocator is not the game-state one (its vtable slot 0 is
//! not [`ALLOCATE_ENTRY`]), or whose format has a conversion other than
//! `%s`, gets `Ok(None)` from the function that would otherwise dispatch,
//! before any write: it makes the guest call itself, so a genuinely
//! different allocator keeps its own code.

use crate::datum::{DatumArray, allocation_size, flags};
use crate::global;
use crate::memory::{GuestMemory, MemFault, strncpy};

pub mod cluster;

type R<T> = Result<T, MemFault>;

/// `0x124700`: the game-state allocator, slot 0 of the vtable `0x453498`
/// that the object at `[0x510c2c]` carries.
pub const ALLOCATE_ENTRY: u32 = 0x0012_4700;
/// `[0x55e788]`: the CRC table, 256 dwords, which `0x163ba0` builds the
/// first time it runs.
pub const CRC_TABLE: u32 = 0x0055_e788;
/// `[0x55e755]`: the byte that says the table is built.
pub const CRC_TABLE_READY: u32 = 0x0055_e755;
const CRC_POLYNOMIAL: u32 = 0xedb8_8320;

/// `0x45a8e8`: `"%s reference"`, the format `data_new_named` names its
/// array by.
pub const REFERENCE_FORMAT: u32 = 0x0045_a8e8;
/// `0x296270`'s name buffer, `0x100` bytes.
pub const NAME_CAPACITY: u32 = 0x100;

/// The pool header's signature (`"looP"`, `0x18e250`), its size and the
/// fields `game_state_pool_new` writes.
const POOL_SIGNATURE: u32 = 0x706f_6f6c;
const POOL_HEADER_BYTES: u32 = 0x40;
const POOL_NAME_BYTES: u32 = 0x20;

/// The longest format string read. A longer one is the guest's to format.
const FORMAT_MAX: u32 = 0x400;
/// The largest buffer [`string_format`] fills; a larger one is the guest's.
pub const FORMAT_CAPACITY_MAX: i32 = 0x1000;

/// Entry `i` of the CRC table: eight shifts of `i` by the reflected
/// polynomial (`0x163c00`).
pub fn crc_table_entry(i: u32) -> u32 {
    (0..8).fold(i, |c, _| if c & 1 != 0 { (c >> 1) ^ CRC_POLYNOMIAL } else { c >> 1 })
}

/// The table's first-use build (`0x163bb1`): the 256 entries stored and
/// the ready byte set, unless it is set.
pub fn ensure_crc_table(m: &mut dyn GuestMemory) -> R<()> {
    if m.u8(CRC_TABLE_READY)? != 0 {
        return Ok(());
    }
    for i in 0..256 {
        m.set_u32(CRC_TABLE + 4 * i, crc_table_entry(i))?;
    }
    m.set_u8(CRC_TABLE_READY, 1)
}

/// `0x163ba0 (eax: data, edi: len; register)`: `len` bytes at `data`
/// folded into the checksum at `register` through the guest's table, which
/// is built first if need be. A `len` of 0 or less folds nothing and stores
/// the register back. Answers the new register.
pub fn crc_update(m: &mut dyn GuestMemory, register: u32, data: u32, len: i32) -> R<u32> {
    fold(m, register, len, |m, k| m.u8(data.wrapping_add(k)))
}

/// [`crc_update`] over bytes the caller holds: the size words the
/// allocators keep on their own stack frame.
pub fn crc_bytes(m: &mut dyn GuestMemory, register: u32, bytes: &[u8]) -> R<u32> {
    fold(m, register, bytes.len() as i32, |_, k| Ok(bytes[k as usize]))
}

fn fold(m: &mut dyn GuestMemory, register: u32, len: i32, mut byte: impl FnMut(&mut dyn GuestMemory, u32) -> R<u8>) -> R<u32> {
    ensure_crc_table(m)?;
    let mut crc = m.u32(register)?;
    for k in 0..len.max(0) as u32 {
        let b = byte(m, k)?;
        let entry = m.u32(CRC_TABLE + 4 * ((u32::from(b) ^ crc) & 0xff))?;
        crc = (crc >> 8) ^ entry;
    }
    m.set_u32(register, crc)?;
    Ok(crc)
}

/// `0x163ba0` as the game-state allocators call it: the block's register
/// `[0x4e608c]` over the little-endian `size` word.
pub fn size_crc(m: &mut dyn GuestMemory, size: u32) -> R<u32> {
    crc_bytes(m, global::GAME_STATE_CRC.base, &size.to_le_bytes())
}

/// The block's cursor taken `bytes` on: its address where the cursor was,
/// the cursor moved. No alignment: retail's `0x124700` and `0x123dd0`
/// round the size, not the start.
fn bump(m: &mut dyn GuestMemory, bytes: u32) -> R<u32> {
    let used = m.u32(global::GAME_STATE_USED.base)?;
    let base = m.u32(global::GAME_STATE_BASE.base)?;
    m.set_u32(global::GAME_STATE_USED.base, used.wrapping_add(bytes))?;
    Ok(base.wrapping_add(used))
}

/// The inline allocation the record makers carry (`b67c0`'s phase state and
/// handle table, `0x157450`'s globals): `bytes` taken from the block
/// exactly, with no rounding, the cursor moved first. Then the size is
/// stored at `slot` (the caller's stack word, which stays as retail leaves
/// it) and its four bytes folded into the block's checksum
/// ([`crc_update`], the table built on first use). Answers where the
/// record starts.
///
/// A fault leaves what retail's would: the cursor has moved when the store
/// to `slot` faults, and nothing else has; the table is built and the
/// register read only after the store.
pub fn allocate_record(m: &mut dyn GuestMemory, bytes: u32, slot: u32) -> R<u32> {
    let at = bump(m, bytes)?;
    m.set_u32(slot, bytes)?;
    crc_update(m, global::GAME_STATE_CRC.base, slot, 4)?;
    Ok(at)
}

/// `0x124700 (size)`: `size` rounded up to a word taken from the block and
/// fed to the checksum. Nothing is cleared.
pub fn allocate(m: &mut dyn GuestMemory, size: u32) -> R<u32> {
    let taken = size.wrapping_add(3) & !3;
    let at = bump(m, taken)?;
    size_crc(m, taken)?;
    Ok(at)
}

/// `0x123dd0 (eax: bytes, name)`: `game_state_pool_new`. `bytes + 0x53`
/// rounded down to a word is taken from the block and fed to the checksum,
/// then the pool header at its start is built as `0x18e250` builds it: a
/// cleared `0x40` bytes, the signature, `name` (32 bytes, NUL forced), the
/// heap start (16-aligned past the header) and `bytes` twice.
pub fn pool_new(m: &mut dyn GuestMemory, bytes: u32, name: u32) -> R<u32> {
    let taken = bytes.wrapping_add(0x53) & !3;
    let at = bump(m, taken)?;
    size_crc(m, taken)?;
    m.fill(at, POOL_HEADER_BYTES, 0)?;
    m.set_u32(at, POOL_SIGNATURE)?;
    strncpy(m, at.wrapping_add(4), name, POOL_NAME_BYTES)?;
    m.set_u8(at.wrapping_add(4 + POOL_NAME_BYTES - 1), 0)?;
    m.set_u32(at.wrapping_add(0x24), 0)?;
    m.set_u32(at.wrapping_add(0x28), at.wrapping_add(0x4f) & !0xf)?;
    m.set_u32(at.wrapping_add(0x2c), bytes)?;
    m.set_u32(at.wrapping_add(0x30), bytes)?;
    m.set_u32(at.wrapping_add(0x34), 0)?;
    m.set_u32(at.wrapping_add(0x38), 0)?;
    for flag in [0x3c, 0x3d, 0x3f] {
        m.set_u8(at.wrapping_add(flag), 0)?;
    }
    Ok(at)
}

/// Whether `allocator`'s virtual slot 0 is the game-state allocator
/// (`mov eax,[edi]`, `call [eax]` at `0x16b573`).
pub fn is_game_state_allocator(m: &dyn GuestMemory, allocator: u32) -> R<bool> {
    Ok(m.u32(m.u32(allocator)?)? == ALLOCATE_ENTRY)
}

/// `0x16b570 (eax: count, edi: allocator; name, size, flags)`: `data_new`
/// over the game-state allocator. The bytes are [`allocation_size`], the
/// array is laid out contiguously at the block the allocator answers
/// ([`allocate`]) and marked contiguous. Its elements are not touched, and
/// it is not made valid. Answers the header.
///
/// `Ok(None)`, with nothing written, when `allocator`'s slot 0 is any other
/// function: the caller calls `0x16b570` in the guest.
pub fn data_new(m: &mut dyn GuestMemory, count: i32, allocator: u32, name: u32, size: i32, alignment: u8) -> R<Option<u32>> {
    if !is_game_state_allocator(m, allocator)? {
        return Ok(None);
    }
    let at = allocate(m, allocation_size(count, size, alignment))?;
    if at == 0 {
        return Ok(Some(0));
    }
    let array = DatumArray::at(at);
    array.initialize_contiguous(m, name, count, size, alignment, allocator)?;
    let fl = m.u8(at.wrapping_add(crate::datum::layout::FLAGS))?;
    m.set_u8(at.wrapping_add(crate::datum::layout::FLAGS), fl | flags::CONTIGUOUS)?;
    Ok(Some(at))
}

/// The first `limit + 1` bytes (at most) of the text a format produces over
/// `%s` arguments (`args[i]` the guest address of the `i`th string): all of
/// it when it is `limit` bytes or fewer. Nothing is read past what the cut
/// keeps, so the guest's strings bound neither the memory nor the work. `None`
/// for a conversion this does not model (anything but `%s` and `%%`, more
/// `%s` than `args`) or a format longer than [`FORMAT_MAX`].
pub fn format_text(m: &dyn GuestMemory, format: u32, args: &[u32], limit: u32) -> R<Option<Vec<u8>>> {
    let keep = limit as usize + 1;
    let (mut out, mut args) = (Vec::with_capacity(keep.min(0x100)), args.iter());
    let mut at = format;
    let mut read = 0;
    while let Some(b) = next_byte(m, &mut at)? {
        read += 1;
        if read > FORMAT_MAX || out.len() >= keep {
            return Ok((read <= FORMAT_MAX).then_some(out));
        }
        if b != b'%' {
            out.push(b);
            continue;
        }
        read += 1;
        match next_byte(m, &mut at)? {
            Some(b'%') => out.push(b'%'),
            Some(b's') => {
                let Some(&arg) = args.next() else { return Ok(None) };
                // The CRT prints a null string as "(null)".
                if arg == 0 {
                    out.extend(b"(null)".iter().take(keep - out.len()));
                    continue;
                }
                let mut s = arg;
                while out.len() < keep {
                    let Some(c) = next_byte(m, &mut s)? else { break };
                    out.push(c);
                }
            }
            _ => return Ok(None),
        }
    }
    Ok(Some(out))
}

/// The byte at `*at` and the cursor moved on, or `None` at the NUL.
fn next_byte(m: &dyn GuestMemory, at: &mut u32) -> R<Option<u8>> {
    let b = m.u8(*at)?;
    *at = at.wrapping_add(1);
    Ok((b != 0).then_some(b))
}

/// `0x11c9c0 (esi: buffer, edi: capacity, format, ...)`: `_vsnprintf` of at
/// most `capacity - 1` characters (a longer text is cut, with no NUL after
/// it), then the buffer's last byte NUL. Answers the buffer, as `eax`.
///
/// `Ok(None)`, with nothing written, for a format [`format_text`] does not
/// model, or a capacity outside `1..=`[`FORMAT_CAPACITY_MAX`]: the caller calls `0x11c9c0` in the guest.
pub fn string_format(m: &mut dyn GuestMemory, buffer: u32, capacity: i32, format: u32, args: &[u32]) -> R<Option<u32>> {
    if !(1..=FORMAT_CAPACITY_MAX).contains(&capacity) {
        return Ok(None);
    }
    let Some(text) = format_text(m, format, args, capacity as u32 - 1)? else { return Ok(None) };
    write_formatted(m, buffer, capacity as u32, &text)?;
    Ok(Some(buffer))
}

fn write_formatted(m: &mut dyn GuestMemory, buffer: u32, capacity: u32, text: &[u8]) -> R<()> {
    let limit = (capacity - 1) as usize;
    let written = text.len().min(limit);
    m.write(buffer, &text[..written])?;
    if text.len() < limit {
        m.set_u8(buffer.wrapping_add(written as u32), 0)?;
    }
    m.set_u8(buffer.wrapping_add(capacity - 1), 0)
}

/// The bytes [`data_new`] takes from the block: [`allocation_size`], rounded
/// to a word as [`allocate`] rounds it.
pub fn data_new_bytes(count: i32, size: i32, alignment: u8) -> u32 {
    allocation_size(count, size, alignment).wrapping_add(3) & !3
}

/// `0x296270`'s array shape for the `element` argument: the record is `0xc`
/// larger, and its alignment is 5 when that is `0x20`, else 0.
pub fn named_array_shape(element: i32) -> (i32, u8) {
    let size = element.wrapping_add(0xc);
    (size, if size == 0x20 { 5 } else { 0 })
}

/// The bytes `0x296270` takes from the block for `count` elements of
/// `element`: [`allocation_size`] of its [`named_array_shape`], rounded to a
/// word as [`allocate`] rounds it.
pub fn named_array_bytes(count: i32, element: i32) -> u32 {
    let (size, alignment) = named_array_shape(element);
    data_new_bytes(count, size, alignment)
}

/// `0x296270 (eax: name, ebx: count; element)`: `data_new_named`. The
/// array is named `"<name> reference"` through a `0x100`-byte buffer at
/// `scratch` (retail's, on the callee's own frame), has `count` elements of
/// `element + 0xc` bytes, and takes its alignment from that size: 5 for
/// `0x20`, else 0. Its allocator is the object at `[0x510c2c]`. Answers
/// the header.
///
/// `Ok(None)`, with nothing written, for another allocator or a format
/// [`string_format`] does not model.
pub fn data_new_named(m: &mut dyn GuestMemory, scratch: u32, name: u32, count: i32, element: i32) -> R<Option<u32>> {
    let allocator = m.u32(global::GAME_STATE_ALLOCATOR.base)?;
    if !is_game_state_allocator(m, allocator)? {
        return Ok(None);
    }
    if string_format(m, scratch, NAME_CAPACITY as i32, REFERENCE_FORMAT, &[name])?.is_none() {
        return Ok(None);
    }
    let (size, alignment) = named_array_shape(element);
    data_new(m, count, allocator, scratch, size, alignment)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::datum::{SIGNATURE, layout};
    use crate::testing::FakeGuest;

    const BLOCK: u32 = 0x0100_0000;
    const ALLOCATOR: u32 = 0x0051_0000;
    const VTABLE: u32 = 0x0045_3498;
    const SCRATCH: u32 = 0x0200_0000;
    const NAMES: u32 = 0x0045_0000;

    fn guest(used: u32) -> FakeGuest {
        let mut g = FakeGuest::new();
        for (page, len) in [(BLOCK, 0x2_0000), (0x004e_6000, 0x1000), (0x0055_e000, 0x1000), (ALLOCATOR, 0x1000), (VTABLE & !0xfff, 0x1000), (SCRATCH, 0x1000), (NAMES, 0x1000)] {
            g.map(page, len);
        }
        g.put_u32(global::GAME_STATE_BASE.base, BLOCK).put_u32(global::GAME_STATE_USED.base, used).put_u32(global::GAME_STATE_CRC.base, 0x1234_5678);
        g.put_u32(global::GAME_STATE_ALLOCATOR.base, ALLOCATOR).put_u32(ALLOCATOR, VTABLE).put_u32(VTABLE, ALLOCATE_ENTRY);
        g.put(NAMES, b"object\0").put(NAMES + 0x10, b"cluster %s\0").put(NAMES + 0x30, b"collideable\0").put(NAMES + 0x50, b"%s reference\0");
        g.map(REFERENCE_FORMAT & !0xfff, 0x1000).put(REFERENCE_FORMAT, b"%s reference\0");
        g
    }

    /// `0x163ba0`'s register: the reflected CRC-32 with no inversion, over
    /// the guest's own table.
    fn reference_crc(mut crc: u32, bytes: &[u8]) -> u32 {
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ CRC_POLYNOMIAL } else { crc >> 1 };
            }
        }
        crc
    }

    #[test]
    fn the_crc_table_is_built_on_first_use_and_only_then() {
        let mut g = guest(0);
        assert_eq!(g.u8(CRC_TABLE_READY).unwrap(), 0);
        size_crc(&mut g, 0x84).unwrap();
        assert_eq!(g.u8(CRC_TABLE_READY).unwrap(), 1);
        assert_eq!((g.u32(CRC_TABLE).unwrap(), g.u32(CRC_TABLE + 4).unwrap(), g.u32(CRC_TABLE + 4 * 255).unwrap()), (0, 0x7707_3096, 0x2d02_ef8d));
        // A table the guest already built is read, not rebuilt: with the register at 0 the
        // first index is the size byte itself.
        g.put_u32(global::GAME_STATE_CRC.base, 0).put_u32(CRC_TABLE + 4 * 0x84, 0x1111_1111);
        size_crc(&mut g, 0x84).unwrap();
        assert_ne!(g.u32(global::GAME_STATE_CRC.base).unwrap(), reference_crc(0, &0x84u32.to_le_bytes()));
        assert_eq!(g.u32(CRC_TABLE + 4 * 0x84).unwrap(), 0x1111_1111);
    }

    #[test]
    fn the_size_checksum_is_the_reflected_crc_over_the_size_word() {
        let mut g = guest(0);
        let crc = size_crc(&mut g, 0xa00).unwrap();
        assert_eq!(crc, reference_crc(0x1234_5678, &0xa00u32.to_le_bytes()));
        assert_eq!(g.u32(global::GAME_STATE_CRC.base).unwrap(), crc);
    }

    #[test]
    fn a_length_of_nothing_stores_the_register_back() {
        let mut g = guest(0);
        for len in [0, -4] {
            assert_eq!(crc_update(&mut g, global::GAME_STATE_CRC.base, NAMES, len).unwrap(), 0x1234_5678);
        }
    }

    #[test]
    fn the_allocator_rounds_the_size_and_leaves_the_start() {
        let mut g = guest(2);
        assert_eq!(allocate(&mut g, 5).unwrap(), BLOCK + 2, "the start is the cursor, unaligned");
        assert_eq!(g.u32(global::GAME_STATE_USED.base).unwrap(), 2 + 8);
        assert_eq!(g.u32(global::GAME_STATE_CRC.base).unwrap(), reference_crc(0x1234_5678, &8u32.to_le_bytes()));
    }

    #[test]
    fn a_record_takes_exactly_its_bytes_and_leaves_its_size_in_the_slot() {
        let mut g = guest(0x102);
        let at = allocate_record(&mut g, 0xa01, SCRATCH).unwrap();
        assert_eq!(at, BLOCK + 0x102, "no alignment and no rounding");
        assert_eq!(g.u32(global::GAME_STATE_USED.base).unwrap(), 0x102 + 0xa01);
        assert_eq!(g.u32(SCRATCH).unwrap(), 0xa01);
        assert_eq!(g.u32(global::GAME_STATE_CRC.base).unwrap(), reference_crc(0x1234_5678, &0xa01u32.to_le_bytes()));
        assert_eq!(g.u8(CRC_TABLE_READY).unwrap(), 1);
    }

    /// The cursor moves before the slot is stored: a slot that faults leaves the cursor moved and
    /// the register, the table and its flag as they were.
    #[test]
    fn a_record_whose_slot_faults_has_moved_the_cursor_and_nothing_else() {
        let mut g = guest(0x100);
        assert!(allocate_record(&mut g, 0x84, 0x0900_0000).is_err());
        assert_eq!(g.u32(global::GAME_STATE_USED.base).unwrap(), 0x100 + 0x84);
        assert_eq!(g.u32(global::GAME_STATE_CRC.base).unwrap(), 0x1234_5678);
        assert_eq!((g.u8(CRC_TABLE_READY).unwrap(), g.u32(CRC_TABLE + 4).unwrap()), (0, 0));
    }

    #[test]
    fn a_pool_takes_its_bytes_and_builds_its_header() {
        let mut g = guest(0x100);
        let at = pool_new(&mut g, 0x10_0000 - 0xf_0000, NAMES).unwrap();
        let bytes = 0x1_0000;
        assert_eq!(at, BLOCK + 0x100);
        assert_eq!(g.u32(global::GAME_STATE_USED.base).unwrap(), 0x100 + ((bytes + 0x53) & !3));
        assert_eq!(g.u32(global::GAME_STATE_CRC.base).unwrap(), reference_crc(0x1234_5678, &((bytes + 0x53) & !3).to_le_bytes()));
        assert_eq!(g.u32(at).unwrap(), 0x706f_6f6c);
        assert_eq!(g.bytes(at + 4, 7).unwrap(), b"object\0");
        assert_eq!(g.u8(at + 0x23).unwrap(), 0);
        assert_eq!((g.u32(at + 0x24).unwrap(), g.u32(at + 0x28).unwrap()), (0, (at + 0x4f) & !0xf));
        assert_eq!((g.u32(at + 0x2c).unwrap(), g.u32(at + 0x30).unwrap(), g.u32(at + 0x34).unwrap(), g.u32(at + 0x38).unwrap()), (bytes, bytes, 0, 0));
    }

    #[test]
    fn data_new_lays_out_a_contiguous_array_through_the_game_state_allocator() {
        let mut g = guest(0);
        let at = data_new(&mut g, 0x800, ALLOCATOR, NAMES, 0xc, 0).unwrap().unwrap();
        assert_eq!(at, BLOCK);
        let want = (0x800 * 0xc + 4 * 0x40 + 1 + 0x4b + 3) & !3;
        assert_eq!(g.u32(global::GAME_STATE_USED.base).unwrap(), want);
        assert_eq!(g.bytes(at, 7).unwrap(), b"object\0");
        assert_eq!((g.u32(at + layout::MAXIMUM_COUNT).unwrap(), g.u32(at + layout::ELEMENT_SIZE).unwrap()), (0x800, 0xc));
        assert_eq!((g.u32(at + layout::SIGNATURE).unwrap(), g.u32(at + layout::ALLOCATOR).unwrap()), (SIGNATURE, ALLOCATOR));
        assert_eq!((g.u32(at + layout::DATA).unwrap(), g.u32(at + layout::BITMAP).unwrap()), (at + 0x4c, at + 0x4c + 0x800 * 0xc));
        assert_eq!(g.u8(at + layout::FLAGS).unwrap(), flags::CONTIGUOUS);
        assert_eq!(g.u8(at + layout::VALID).unwrap(), 0);
    }

    #[test]
    fn data_new_leaves_another_allocator_to_the_guest() {
        let mut g = guest(0);
        g.put_u32(VTABLE, 0x0012_4750);
        assert_eq!(data_new(&mut g, 4, ALLOCATOR, NAMES, 4, 0).unwrap(), None);
        assert_eq!(g.u32(global::GAME_STATE_USED.base).unwrap(), 0, "nothing was taken");
        assert_eq!(g.u8(CRC_TABLE_READY).unwrap(), 0);
        assert_eq!(data_new_named(&mut g, SCRATCH, NAMES, 4, 0).unwrap(), None);
    }

    #[test]
    fn string_format_cuts_at_the_capacity_and_ends_with_a_nul() {
        let mut g = guest(0);
        g.put(SCRATCH, &[0xaa; 0x20]);
        assert_eq!(string_format(&mut g, SCRATCH, 0x20, NAMES + 0x10, &[NAMES + 0x30]).unwrap(), Some(SCRATCH));
        assert_eq!(g.bytes(SCRATCH, 0x1a).unwrap(), b"cluster collideable\0\xaa\xaa\xaa\xaa\xaa\xaa");
        assert_eq!(g.u8(SCRATCH + 0x1f).unwrap(), 0);
        string_format(&mut g, SCRATCH, 8, NAMES + 0x10, &[NAMES + 0x30]).unwrap();
        assert_eq!(g.bytes(SCRATCH, 8).unwrap(), b"cluster\0", "seven characters and the NUL");
        // `%d` is not modelled, and writes nothing.
        g.put(NAMES + 0x70, b"%d\0");
        assert_eq!(string_format(&mut g, SCRATCH + 0x100, 0x20, NAMES + 0x70, &[1]).unwrap(), None);
        assert_eq!(g.u8(SCRATCH + 0x100).unwrap(), 0);
    }

    /// A string with no NUL before its page ends is read only as far as the buffer keeps: the
    /// cut stops the read, so it neither faults nor grows.
    #[test]
    fn string_format_reads_only_what_the_buffer_keeps() {
        let mut g = guest(0);
        let end = NAMES + 0x1000 - 4;
        g.put(end, b"abcd").put(NAMES + 0x80, b"%s\0");
        assert_eq!(string_format(&mut g, SCRATCH, 4, NAMES + 0x80, &[end]).unwrap(), Some(SCRATCH));
        assert_eq!(g.bytes(SCRATCH, 4).unwrap(), b"abc\0");
        // Asked for more than the page holds, the same read runs off it.
        assert!(string_format(&mut g, SCRATCH, 8, NAMES + 0x80, &[end]).is_err());
        assert_eq!(string_format(&mut g, SCRATCH, FORMAT_CAPACITY_MAX + 1, NAMES + 0x80, &[end]).unwrap(), None);
        // A null string is "(null)", cut like any other.
        string_format(&mut g, SCRATCH, 5, NAMES + 0x80, &[0]).unwrap();
        assert_eq!(g.bytes(SCRATCH, 5).unwrap(), b"(nul\0");
    }

    #[test]
    fn a_named_array_is_named_after_its_name_and_sized_by_its_element() {
        let mut g = guest(0);
        let at = data_new_named(&mut g, SCRATCH, NAMES + 0x30, 0x800, 0x14).unwrap().unwrap();
        assert_eq!(g.bytes(at, 0x1b).unwrap(), b"collideable reference\0\0\0\0\0\0");
        assert_eq!(g.u32(at + layout::ELEMENT_SIZE).unwrap(), 0x20);
        assert_eq!(g.u8(at + layout::ALIGNMENT_BITS).unwrap(), 5, "a 0x20-byte element takes 32-byte alignment");
        assert_eq!(g.u32(at + layout::DATA).unwrap() % 0x20, 0);
        assert_eq!(g.bytes(SCRATCH, 22).unwrap(), b"collideable reference\0");
        let other = data_new_named(&mut g, SCRATCH, NAMES + 0x30, 0x800, 0).unwrap().unwrap();
        assert_eq!((g.u32(other + layout::ELEMENT_SIZE).unwrap(), g.u8(other + layout::ALIGNMENT_BITS).unwrap()), (0xc, 0));
    }

    /// The sizes callers lay a block out with are the bytes the callees take.
    #[test]
    fn the_size_functions_are_what_data_new_and_data_new_named_take() {
        let used = || global::GAME_STATE_USED.base;
        let mut g = guest(0);
        data_new(&mut g, 0x41, ALLOCATOR, NAMES, 0xc, 0).unwrap().unwrap();
        assert_eq!(g.u32(used()).unwrap(), data_new_bytes(0x41, 0xc, 0));
        let before = g.u32(used()).unwrap();
        for element in [0x14, 0] {
            data_new_named(&mut g, SCRATCH, NAMES + 0x30, 0x800, element).unwrap().unwrap();
        }
        assert_eq!(g.u32(used()).unwrap() - before, named_array_bytes(0x800, 0x14) + named_array_bytes(0x800, 0));
        assert_eq!(named_array_shape(0x14), (0x20, 5));
        assert_eq!(named_array_shape(0), (0xc, 0));
    }
}
