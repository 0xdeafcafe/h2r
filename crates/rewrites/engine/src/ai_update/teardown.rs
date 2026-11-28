//! Stop the active actors when AI turns off (0x001e3240).
use guest_layout::{
    datum::layout,
    entry::{Cx, EntryError, GuestCall},
    global::ACTORS,
    memory::MemFault,
};

use super::actors::Actors;

pub async fn run(cx: &Cx, reserve: u32) -> Result<(), EntryError> {
    let mut actors = cx.read(|m| Actors::start(m, m.u32(super::GLOBALS)?))?;
    while let Some((handle, entry)) = cx.read(|m| actors.next(m))? {
        if cx.read(|m| m.u8(entry.wrapping_add(9)))? == 0 {
            continue;
        }
        let index = handle & 0xffff;
        let (actor, call) = cx.read(|m| -> Result<_, MemFault> {
            let header = m.u32(ACTORS.base)?;
            let data = m.u32(header.wrapping_add(layout::DATA))?;
            let actor = data.wrapping_add(index * 0x888);
            if m.u8(actor.wrapping_add(7))? != 0 {
                let link = m.u32(actor.wrapping_add(0x1c))?;
                if link != u32::MAX {
                    return Ok((actor, GuestCall::new(0x0029_0040).eax(link)));
                }
            }
            let unit = m.u32(actor.wrapping_add(0x18))?;
            Ok((actor, GuestCall::new(0x001e_31b0).edi(unit)))
        })?;
        cx.call(call.reserve(reserve)).await?;
        cx.write(|m| m.set_u8(actor.wrapping_add(8), 1))?;
    }
    Ok(())
}
