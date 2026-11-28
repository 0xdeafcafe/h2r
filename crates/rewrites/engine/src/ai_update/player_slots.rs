//! Per-player AI target expiry and vehicle dialogue (0x1c81c0).
use crate::players_phases::{OBJECTS, PLAYERS, PLAYER_SIZE, UNIT};
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use x87::{Cmp, F80, Mode};

const SLOTS: u32 = 0x004f_55cc;
const NONE: u32 = u32::MAX;

fn update_target(m: &mut dyn GuestMemory, slot: u32, unit: u32, headers: u32) -> Result<(), MemFault> {
    let ticks = m.u16(slot.wrapping_add(10))? as i16;
    if ticks > 0 {
        let target = m.u32(slot.wrapping_add(4))?;
        if target != NONE {
            let object = m.u32(headers.wrapping_add(12 * (target & 0xffff) + 8))?;
            let mode = Mode::from_cw(0x037f);
            let read = |addr| m.u32(addr).map(F80::from_f32_bits);
            let mut squared = F80::ZERO;
            for offset in [0x30, 0x34, 0x38] {
                let delta = x87::sub(read(object.wrapping_add(offset))?, read(unit.wrapping_add(offset))?, mode).0;
                squared = x87::add(squared, x87::mul(delta, delta, mode).0, mode).0;
            }
            let distance = x87::sub(x87::sqrt(squared, mode).0, read(object.wrapping_add(0x3c))?, mode).0;
            if x87::compare(read(0x0045_dbd4)?, distance, true).0 == Cmp::Greater {
                return Ok(());
            }
            if ticks > 1 {
                return m.set_u16(slot.wrapping_add(10), (ticks - 1) as u16);
            }
            m.set_u32(slot.wrapping_add(4), NONE)?;
            m.set_u16(slot.wrapping_add(8), u16::MAX)?;
        }
    }
    m.set_u16(slot.wrapping_add(10), 0)
}

pub async fn run(cx: &Cx, reserve: u32) -> Result<(), EntryError> {
    let below = reserve.wrapping_add(0x34);
    let frame = cx.entry().esp.wrapping_sub(below);
    for offset in [0, 0x1c] {
        let slot = cx.read(|m| m.u32(SLOTS))?.wrapping_add(offset);
        let index = cx.read(|m| m.u32(slot))?;
        if index == NONE {
            continue;
        }
        let players = cx.read(|m| m.u32(m.u32(PLAYERS)?.wrapping_add(0x44)))?;
        let player_unit = players.wrapping_add(PLAYER_SIZE * (index & 0xffff) + UNIT);
        let handle = cx.read(|m| m.u32(player_unit))?;
        if handle == NONE {
            continue;
        }
        let headers = cx.read(|m| m.u32(m.u32(OBJECTS)?.wrapping_add(0x44)))?;
        let unit = cx.read(|m| m.u32(headers.wrapping_add(12 * (handle & 0xffff) + 8)))?;
        cx.write(|m| update_target(m, slot, unit, headers))?;
        let vehicle = cx.read(|m| -> Result<_, MemFault> {
            if m.u16(unit.wrapping_add(0x1fc))? == u16::MAX {
                return Ok(None);
            }
            let parent = m.u32(unit.wrapping_add(0x14))?;
            let headers = m.u32(m.u32(OBJECTS)?.wrapping_add(0x44))?;
            let header = headers.wrapping_add(12 * (parent & 0xffff));
            if m.u8(header.wrapping_add(3))? != 1 {
                return Ok(None);
            }
            Ok(Some((parent, m.u32(header.wrapping_add(8))?)))
        })?;
        let Some((parent, vehicle)) = vehicle else {
            cx.write(|m| m.set_u16(slot.wrapping_add(0x18), 0))?;
            continue;
        };
        cx.call(GuestCall::new(points::OBJECT_WORLD_BASIS.base).reserve(below)
            .eax(parent).esi(frame.wrapping_add(0x28)).edi(frame.wrapping_add(0x1c))).await?;
        let speaker = cx.read(|m| m.u32(player_unit))?;
        if cx.read(|m| m.u32(vehicle.wrapping_add(0x248)))? == speaker {
            let up = cx.read(|m| m.f32(frame.wrapping_add(0x24)))?;
            let airborne = cx.read(|m| m.u8(vehicle.wrapping_add(0x34f)))? != 0;
            let landed = airborne && cx.read(|m| -> Result<bool, MemFault> {
                let previous = m.u8(slot.wrapping_add(0x18))? as i8 as i16;
                let threshold = m.u16(m.u32(0x0051_0c54)?.wrapping_add(2))? as i16;
                Ok(previous > threshold && up > m.f32(0x0045_e22c)?)
            })?;
            let event = if landed {
                Some(0x55)
            } else if up < 0.0 && cx.read(|m| m.u8(slot.wrapping_add(0x19)))? == 0 {
                Some(0x57)
            } else {
                None
            };
            if let Some(event) = event {
                let reply = cx.call(GuestCall::new(points::AI_DIALOGUE_STIMULUS.base).reserve(below)
                    .args([event, speaker, NONE, NONE, NONE, 0])).await?;
                if event == 0x57 {
                    cx.write(|m| m.set_u8(slot.wrapping_add(0x19), reply.eax as u8))?;
                }
            }
        }
        cx.write(|m| {
            let current = m.u8(vehicle.wrapping_add(0x34c))?;
            m.set_u8(slot.wrapping_add(0x18), current)
        })?;
    }
    Ok(())
}
