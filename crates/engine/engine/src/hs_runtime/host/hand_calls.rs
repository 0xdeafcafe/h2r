use super::{BODY_UNIT_SEAT, GuestEngine};
use guest_layout::handle::DatumHandle;
use guest_layout::memory::{GuestMemory, MemFault};

const FIRST_CHILD: u32 = 0x10;
const NEXT_SIBLING: u32 = 0x0c;
const OBJECT_TYPE: u32 = 0xaa;
const UNIT_TYPES: u32 = 3;

pub(super) fn unit_scripting_unit_riders(
    m: &mut dyn GuestMemory,
    unit: DatumHandle,
) -> Result<DatumHandle, MemFault> {
    if unit.is_none() {
        return Ok(DatumHandle::NONE);
    }
    let unit_body = super::unchecked_body(m, unit.raw())?;
    let list = DatumHandle(GuestEngine::new_list(m)?);
    if list.is_none() {
        return Ok(list);
    }
    let mut child = DatumHandle(m.u32(unit_body.wrapping_add(FIRST_CHILD))?);
    while !child.is_none() {
        let child_body = super::unchecked_body(m, child.raw())?;
        let kind = m.u8(child_body.wrapping_add(OBJECT_TYPE))?;
        if 1u32.wrapping_shl(u32::from(kind)) & UNIT_TYPES != 0
            && m.u16(child_body.wrapping_add(BODY_UNIT_SEAT))? != u16::MAX
        {
            GuestEngine::append(m, list.raw(), child.raw())?;
        }
        child = DatumHandle(m.u32(child_body.wrapping_add(NEXT_SIBLING))?);
    }
    Ok(list)
}

const SHADOW_ROWS: u32 = 0x004b_a074;
const SHADOW_COUNT: u32 = 0x004b_a134;
const SHADOW_CAPACITY: u32 = 16;
const SHADOW_ROW_BYTES: u32 = 12;

fn shadow_row(index: u32) -> u32 {
    SHADOW_ROWS.wrapping_add(index.wrapping_mul(SHADOW_ROW_BYTES))
}

pub(super) fn render_light_set_cinematic_shadow(
    m: &mut dyn GuestMemory,
    enabled: bool,
    object: DatumHandle,
    marker: u32,
    scale: f32,
) -> Result<(), MemFault> {
    if object.is_none() {
        return Ok(());
    }

    let count = m.i32(SHADOW_COUNT)?;
    for index in 0..count {
        let row = shadow_row(index as u32);
        if m.u32(row)? != object.raw() {
            continue;
        }
        if enabled {
            m.set_u32(row.wrapping_add(4), marker)?;
            return m.set_u32(row.wrapping_add(8), scale.to_bits());
        }

        // Closing the slot moves the last row over it and leaves the old
        // last row's bytes in place.
        let last = count - 1;
        m.set_i32(SHADOW_COUNT, last)?;
        if index < last {
            let from = shadow_row(last as u32);
            for offset in [0, 4, 8] {
                let value = m.u32(from.wrapping_add(offset))?;
                m.set_u32(row.wrapping_add(offset), value)?;
            }
        }
        return Ok(());
    }

    if enabled && (count as u32) < SHADOW_CAPACITY {
        let row = shadow_row(count as u32);
        m.set_i32(SHADOW_COUNT, count + 1)?;
        m.set_u32(row, object.raw())?;
        m.set_u32(row.wrapping_add(4), marker)?;
        m.set_u32(row.wrapping_add(8), scale.to_bits())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
