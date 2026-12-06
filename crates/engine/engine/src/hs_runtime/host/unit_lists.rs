//! The light and prediction lists the seat exit and the attachment refresh
//! touch, as plain memory ports of retail's bodies (no guest call): the
//! light unlink `0x000c3220` with its list remove `0x001cae40`, the object
//! lights `0x000c1720`, and the prediction record `0x000b8b70` with its
//! callees `0x000b88e0`, the collision flags `0x0016b430`, the list walk
//! `0x001cadf0` and the entry update `0x002962e0`.
//!
//! The light array is `[0x004e030c]` (data at `+0x44`, `0x110` bytes an
//! element: salt `+0`, flag byte `+2`, the cluster cell `+0x10`, the parent
//! object `+0x58`). The cluster lists are the record at `0x004e0310` (`+0`
//! the head cell handle of each cluster, `+4` the element array, `+8` the
//! cell array: the cluster word at `+4`, the next cell at `+8`); the
//! prediction lists are the record at `0x004de2e0`, laid out the same way.
//! The light link `0x000c2d00` is a typed kernel that makes guest calls
//! (`sim_objects::light_link`), so it cannot run inside the segment these
//! bodies run in: [`object_lights`] and the attachment refresh answer the
//! lights it would link, in order, and the driver links them
//! (`hs_runtime::light_link`).

use guest_layout::datum::DatumArray;
use guest_layout::handle::DatumHandle;
use guest_layout::memory::{GuestMemory, MemFault};

const OBJECTS: u32 = 0x004e_0300;
const LIGHTS: u32 = 0x004e_030c;
/// The light cluster lists' record (`edi` of `0x1cae40`).
const LIGHT_LISTS: u32 = 0x004e_0310;
/// The prediction lists' record (`edi` of `0x1cadf0`).
const PREDICTION_LISTS: u32 = 0x004d_e2e0;
const NONE: u32 = u32::MAX;
/// Bytes of a prediction record (`push 14h` in `0xb8b70`).
const RECORD_BYTES: usize = 0x14;
/// Bytes of a light element (`imul 110h` in `0xc3220`).
const LIGHT_BYTES: u32 = 0x110;

/// The address of element `handle` of the datum array `header`: its data
/// (`+0x44`) plus the low word times the element size (`+0x24`).
fn element(m: &dyn GuestMemory, header: u32, handle: u32) -> Result<u32, MemFault> {
    let stride = m.u32(header.wrapping_add(0x24))?;
    let data = m.u32(header.wrapping_add(0x44))?;
    Ok((handle & 0xffff).wrapping_mul(stride).wrapping_add(data))
}

/// The slot of an object (the object array's data, twelve bytes a slot).
fn object_slot(m: &dyn GuestMemory, object: u32) -> Result<u32, MemFault> {
    let data = m.u32(m.u32(OBJECTS)?.wrapping_add(0x44))?;
    Ok(data.wrapping_add((object & 0xffff).wrapping_mul(12)))
}

/// `0x001cae40(light, cell)` over the record `lists`: free every cell of
/// the chain the cell at `cell` heads (array `[lists+8]`), and from the
/// head cell of each one's cluster (`[lists] + movsx word [cell+4] * 4`)
/// unlink and free the element (array `[lists+4]`, its `+4` word the
/// light) that names the light. The cell at `cell` ends as `-1`; one that
/// was `-1` is left alone.
fn list_remove(m: &mut dyn GuestMemory, lists: u32, light: u32, cell: u32) -> Result<(), MemFault> {
    let mut chain = m.u32(cell)?;
    if chain == NONE {
        return Ok(());
    }
    let cells = m.u32(lists.wrapping_add(8))?;
    let elements = m.u32(lists.wrapping_add(4))?;
    let heads = m.u32(lists)?;
    for _ in 0..=u16::MAX as u32 {
        let at = element(m, cells, chain)?;
        let cluster = i32::from(m.u16(at.wrapping_add(4))? as i16);
        let next = m.u32(at.wrapping_add(8))?;
        DatumArray::at(cells).delete(m, DatumHandle(chain))?;
        let mut link = heads.wrapping_add((cluster as u32).wrapping_mul(4));
        for _ in 0..=u16::MAX as u32 {
            let head = m.u32(link)?;
            if head == NONE {
                break;
            }
            let entry = element(m, elements, head)?;
            if m.u32(entry.wrapping_add(4))? == light {
                let after = m.u32(entry.wrapping_add(8))?;
                DatumArray::at(elements).delete(m, DatumHandle(head))?;
                m.set_u32(link, after)?;
                break;
            }
            link = entry.wrapping_add(8);
        }
        if next == NONE {
            break;
        }
        chain = next;
    }
    m.set_u32(cell, NONE)
}

/// `0x000c3220(light: eax)`: with bit 1 of the light's flag byte (`+2`)
/// set, [`list_remove`] over the light lists with the cell at `+0x10`,
/// then clear bit 3.
pub(super) fn unlink_light(m: &mut dyn GuestMemory, light: u32) -> Result<(), MemFault> {
    let data = m.u32(m.u32(LIGHTS)?.wrapping_add(0x44))?;
    let slot = data.wrapping_add((light & 0xffff).wrapping_mul(LIGHT_BYTES));
    if m.u8(slot.wrapping_add(2))? & 2 != 0 {
        list_remove(m, LIGHT_LISTS, light, slot.wrapping_add(0x10))?;
        let flags = m.u8(slot.wrapping_add(2))?;
        m.set_u8(slot.wrapping_add(2), flags & 0xf7)?;
    }
    Ok(())
}

/// `0x000c1720(object, unlink, link)`: for each live light (the array's
/// bitmap, below its high-water mark `+0x38`) whose parent (`+0x58`) is
/// the object: with `unlink`, [`unlink_light`]; with `link`, the light
/// handle goes on `link` for the light link `0x000c2d00`, which the driver
/// runs in order afterwards (nothing between them reads what it writes).
/// Answers how many lights matched.
pub(super) fn object_lights(
    m: &mut dyn GuestMemory,
    object: u32,
    unlink: bool,
    mut link: Option<&mut Vec<u32>>,
) -> Result<u32, MemFault> {
    let header = m.u32(LIGHTS)?;
    let array = DatumArray::at(header);
    let mut found = 0;
    let mut start = 0i32;
    while let Some(index) = array.next_index(m, start)? {
        start = index + 1;
        let at = element(m, header, index as u32)?;
        let handle = (i32::from(m.u16(at)? as i16) as u32) << 16 | index as u32;
        if m.u32(at.wrapping_add(0x58))? != object {
            continue;
        }
        if unlink {
            unlink_light(m, handle)?;
        }
        if let Some(links) = link.as_deref_mut() {
            links.push(handle);
        }
        found += 1;
    }
    Ok(found)
}

/// `0x0016b430(object)`: the collision filter flags from the slot's state
/// byte (`+2`) and the body (`+4` flags, `+0xaa` the type byte).
fn collision_flags(m: &dyn GuestMemory, object: u32) -> Result<u32, MemFault> {
    let slot = object_slot(m, object)?;
    let state = m.u8(slot.wrapping_add(2))?;
    let body = m.u32(slot.wrapping_add(8))?;
    let kind = i32::from(m.u8(body.wrapping_add(0xaa))? as i8);
    let flags = m.u32(body.wrapping_add(4))?;
    let mut out = u32::from(state & 0x10 != 0 || flags & 1 != 0);
    out |= u32::from(flags >> 0x14 & 1 != 0) << 1;
    out |= u32::from(flags >> 0x16 & 1 == 0) << 2;
    out |= u32::from(flags >> 0x1f & 1 == 0) << 3;
    if kind == 0 {
        out |= u32::from(m.u8(body.wrapping_add(0x10a))? >> 2 & 1 != 0) << 4;
        out |= u32::from(m.u8(body.wrapping_add(0x348))? >> 3 & 1 != 0) << 5;
    } else if kind == 0xb {
        out |= u32::from(m.u32(body.wrapping_add(0x12c))? >> 1 & 1 != 0) << 6;
    }
    Ok(out)
}

/// `0x000b88e0(unit)`: the `0x14`-byte prediction record: the type byte
/// (`+0xaa`, sign-extended) as a word, the collision flags as a word (zero
/// unless body `+4` bit 9), the twelve bytes at body `+0x40`, and the
/// dword at body `+0x4c`.
fn prediction_bytes(m: &dyn GuestMemory, unit: u32) -> Result<[u8; RECORD_BYTES], MemFault> {
    let body = m.u32(object_slot(m, unit)?.wrapping_add(8))?;
    let flags = if m.u32(body.wrapping_add(4))? >> 9 & 1 != 0 { collision_flags(m, unit)? } else { 0 };
    let mut out = [0u8; RECORD_BYTES];
    out[0..2].copy_from_slice(&i16::from(m.u8(body.wrapping_add(0xaa))? as i8).to_le_bytes());
    out[2..4].copy_from_slice(&(flags as u16).to_le_bytes());
    for word in 0..3usize {
        let v = m.u32(body.wrapping_add(0x40 + word as u32 * 4))?;
        out[4 + word * 4..8 + word * 4].copy_from_slice(&v.to_le_bytes());
    }
    out[0x10..0x14].copy_from_slice(&m.u32(body.wrapping_add(0x4c))?.to_le_bytes());
    Ok(out)
}

/// `0x001cadf0` with `0x002962e0`: for each cell of the chain `first`
/// (cells `[0x4de2e8]`, cluster word `+4`, next `+8`), find in the
/// cluster's list (head `[0x4de2e0] + cluster * 4`, elements `[0x4de2e4]`,
/// next `+8`) the entry whose `+4` word is the unit and overwrite its bytes
/// from `+0xc` with the record; an entry is updated once, the first match.
fn prediction_store(m: &mut dyn GuestMemory, unit: u32, first: u32, record: &[u8]) -> Result<(), MemFault> {
    let heads = m.u32(PREDICTION_LISTS)?;
    let elements = m.u32(PREDICTION_LISTS.wrapping_add(4))?;
    let cells = m.u32(PREDICTION_LISTS.wrapping_add(8))?;
    let mut cell = first;
    for _ in 0..=u16::MAX as u32 {
        if cell == NONE {
            break;
        }
        let at = element(m, cells, cell)?;
        let cluster = i32::from(m.u16(at.wrapping_add(4))? as i16);
        let mut entry = m.u32(heads.wrapping_add((cluster as u32).wrapping_mul(4)))?;
        for _ in 0..=u16::MAX as u32 {
            if entry == NONE {
                break;
            }
            let found = element(m, elements, entry)?;
            if m.u32(found.wrapping_add(4))? == unit {
                m.write(found.wrapping_add(0xc), record)?;
                break;
            }
            entry = m.u32(found.wrapping_add(8))?;
        }
        cell = m.u32(at.wrapping_add(8))?;
    }
    Ok(())
}

/// `0x000b8b70(unit: esi)`: with bit 6 of the slot's flag byte (`+2`) and
/// body `+4` bit 9, build the record and store it into the unit's entry of
/// each cluster list it is in (the chain at body `+0x60`).
pub(in crate::hs_runtime) fn record_prediction(m: &mut dyn GuestMemory, unit: u32) -> Result<(), MemFault> {
    let slot = object_slot(m, unit)?;
    let body = m.u32(slot.wrapping_add(8))?;
    if m.u8(slot.wrapping_add(2))? >> 6 & 1 != 0 && m.u32(body.wrapping_add(4))? >> 9 & 1 != 0 {
        let record = prediction_bytes(m, unit)?;
        let first = m.u32(body.wrapping_add(0x60))?;
        prediction_store(m, unit, first, &record)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
