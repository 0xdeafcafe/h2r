//! Load structure BSP planes into the transparent-plane lookup table.

use guest_layout::memory::{GuestMemory, MemFault};

const ACTIVE_STRUCTURE: u32 = 0x004e_0348;
const PLANE_COUNT: u32 = 0x158;
const PLANES: u32 = 0x15c;
const PLANE_BYTES: u32 = 0x14;
const TABLE: u32 = 0x0051_f400;
const BUCKET_COUNT: u32 = 0x20;
const PAYLOAD_BYTES: u32 = 0x28;
const FIRST_FREE: u32 = 0x38;
const BUCKETS: u32 = 0x3c;
const ENTRY_HASH: u32 = 4;
const ENTRY_NEXT: u32 = 8;
const ENTRY_PAYLOAD: u32 = 0xc;

pub(super) fn rebuild(mem: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let structure = mem.u32(ACTIVE_STRUCTURE)?;
    let mut table = mem.u32(TABLE)?;
    if table == 0 {
        return Ok(());
    }

    let mut index = 0;
    while index < mem.i32(structure.wrapping_add(PLANE_COUNT))? {
        let planes = mem.u32(structure.wrapping_add(PLANES))?;
        let plane = planes.wrapping_add((index as u32).wrapping_mul(PLANE_BYTES));
        let free_head = table.wrapping_add(FIRST_FREE);
        let entry = mem.u32(free_head)?;
        if entry != 0 {
            insert(mem, table, free_head, entry, plane)?;
            table = mem.u32(TABLE)?;
        }
        index += 1;
    }
    Ok(())
}

fn insert(
    mem: &mut dyn GuestMemory,
    table: u32,
    free_head: u32,
    entry: u32,
    plane: u32,
) -> Result<(), MemFault> {
    let hash = plane_hash(mem, plane)?;
    // Table construction always supplies a nonzero bucket count.
    let bucket = hash % mem.u32(table.wrapping_add(BUCKET_COUNT))?;
    let next_free = mem.u32(entry.wrapping_add(ENTRY_NEXT))?;
    mem.set_u32(free_head, next_free)?;
    mem.set_u32(entry.wrapping_add(ENTRY_HASH), hash)?;
    mem.set_u32(entry, plane)?;
    let bytes = mem.u32(table.wrapping_add(PAYLOAD_BYTES))?;
    copy_payload(
        mem,
        plane.wrapping_add(4),
        entry.wrapping_add(ENTRY_PAYLOAD),
        bytes,
    )?;

    let head = table
        .wrapping_add(BUCKETS)
        .wrapping_add(bucket.wrapping_mul(4));
    let next = mem.u32(head)?;
    mem.set_u32(entry.wrapping_add(ENTRY_NEXT), next)?;
    mem.set_u32(head, entry)
}

fn plane_hash(mem: &dyn GuestMemory, plane: u32) -> Result<u32, MemFault> {
    // The transparent-plane table hashes the four signed bytes of its key.
    let mut hash = 0i32;
    for (offset, weight) in [(3, 59), (2, 53), (1, 43), (0, 17)] {
        let byte = mem.u8(plane.wrapping_add(offset))? as i8;
        hash += i32::from(byte) * weight;
    }
    Ok(hash as u32)
}

fn copy_payload(
    mem: &mut dyn GuestMemory,
    source: u32,
    target: u32,
    bytes: u32,
) -> Result<(), MemFault> {
    let words_end = bytes & !3;
    for offset in (0..words_end).step_by(4) {
        let word = mem.u32(source.wrapping_add(offset))?;
        mem.set_u32(target.wrapping_add(offset), word)?;
    }
    for offset in words_end..bytes {
        let byte = mem.u8(source.wrapping_add(offset))?;
        mem.set_u8(target.wrapping_add(offset), byte)?;
    }
    Ok(())
}
