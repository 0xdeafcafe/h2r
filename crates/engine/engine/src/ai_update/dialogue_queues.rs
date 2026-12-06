//! Dispatch the two AI dialogue queues at tick time (0x20fb30).

use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

const NONE: u32 = u32::MAX;

fn dialogue(m: &dyn GuestMemory) -> Result<u32, MemFault> {
    let scenario = m.u32(0x004e_034c)?;
    if scenario == 0 || m.i32(scenario.wrapping_add(0xc8))? <= 0 {
        return Ok(0);
    }
    let settings = m.u32(scenario.wrapping_add(0xcc))?;
    let index = m.u32(settings.wrapping_add(0x64))?;
    if index == NONE {
        return Ok(0);
    }
    let tags = m.u32(0x004e_3b44)?;
    m.u32(tags.wrapping_add((index & 0xffff) * 16 + 8))
}

fn can_interrupt(m: &dyn GuestMemory, unit: u32, priority: i16) -> Result<bool, MemFault> {
    let headers = m.u32(m.u32(0x004e_0300)?.wrapping_add(0x44))?;
    let object = m.u32(headers.wrapping_add((unit & 0xffff) * 12 + 8))?;
    let offset = m.u16(object.wrapping_add(0x342))? as i16;
    let state = object.wrapping_add_signed(i32::from(offset));
    if m.u8(object.wrapping_add(0x10a))? & 4 != 0 && priority != 15 {
        return Ok(false);
    }
    let current = m.u16(state.wrapping_add(0xc))? as i16;
    Ok(match priority {
        _ if current == 0 => true,
        13 | 14 => priority >= current,
        12 if current >= 10 && m.u8(state.wrapping_add(0x49))? == 0 => false,
        _ => priority > current,
    })
}

fn prepare(m: &mut dyn GuestMemory, out: u32, definition: u32, item: u32, id: u32) -> Result<(), MemFault> {
    let kind = m.u16(definition.wrapping_add(10))?;
    let index = m.u16(item.wrapping_add(2))?;
    let reference = m.u32(item.wrapping_add(8))?;
    let variants = m.u32(item.wrapping_add(0x18))?;
    let detail = m.u16(item.wrapping_add(0x20))?;
    let mut payload = [0; 28];
    m.read(item.wrapping_add(0x24), &mut payload)?;
    m.set_u16(out, kind)?;
    m.set_u16(out.wrapping_add(2), index)?;
    m.set_u32(out.wrapping_add(4), reference)?;
    m.set_u32(out.wrapping_add(8), variants)?;
    m.set_u16(out.wrapping_add(12), detail)?;
    m.set_u32(out.wrapping_add(16), id)?;
    m.write(out.wrapping_add(20), &payload)
}

pub async fn run(cx: &Cx, reserve: u32) -> Result<(), EntryError> {
    let dialogue = cx.read(dialogue)?;
    let tick = cx.read(|m| m.i32(m.u32(0x0051_0c54)?.wrapping_add(8)))?;
    // The eligibility helper writes a byte through its stack argument;
    // the playback helper reads a 48-byte record through EBX.
    let reserve = reserve.wrapping_add(0x60);
    let frame = cx.entry().esp.wrapping_sub(reserve);
    let retry = frame.wrapping_add(0x13);
    let record = frame.wrapping_add(0x2c);
    let call = |target| GuestCall::new(target).reserve(reserve);
    for offset in [0, 0x7dc] {
        let queue = cx.read(|m| m.u32(0x004f_939c))?.wrapping_add(offset);
        let mut id = cx.read(|m| m.u32(queue.wrapping_add(0x7d0)))?;
        while id != NONE {
            let item = cx.read(|m| m.u32(m.u32(0x004f_9398)?.wrapping_add(0x44)))?
                .wrapping_add((id & 0xffff) * 0x54);
            if cx.read(|m| m.u8(item.wrapping_add(0x48)))? == 0 {
                if cx.read(|m| m.i32(item.wrapping_add(0x14)))? >= tick {
                    break;
                }
                if cx.read(|m| m.u8(item.wrapping_add(0x40)))? == 0 {
                    let index = cx.read(|m| m.u16(item.wrapping_add(2)))? as i16;
                    let definition = cx.read(|m| m.u32(dialogue.wrapping_add(4)))?
                        .wrapping_add_signed(i32::from(index) * 0x60);
                    cx.write(|m| m.set_u8(retry, 0))?;
                    let ready = cx.call(call(0x0020_f960).eax(id).edx(dialogue).args([retry])).await?;
                    if ready.eax != 0 {
                        let unit = cx.read(|m| m.u32(item.wrapping_add(4)))?;
                        let priority = cx.read(|m| m.u16(item.wrapping_add(0x22)))? as i16;
                        if cx.read(|m| can_interrupt(m, unit, priority))? {
                            cx.write(|m| prepare(m, record, definition, item, id))?;
                            cx.call(call(0x0011_4680).eax(unit).ebx(record)).await?;
                            cx.write(|m| m.set_u8(item.wrapping_add(0x40), 1))?;
                        }
                    } else {
                        if cx.read(|m| m.u8(retry))? != 0 {
                            let unit = cx.read(|m| m.u32(item.wrapping_add(4)))?;
                            cx.call(call(0x0020_d570).eax(NONE).edx(NONE).args([unit, item.wrapping_add(0x24)])).await?;
                        }
                        cx.call(call(0x0020_fda0).eax(id)).await?;
                    }
                }
            }
            id = cx.read(|m| m.u32(item.wrapping_add(0x50)))?;
        }
        cx.call(call(0x0020_fe20).args([queue])).await?;
    }
    Ok(())
}
