//! Actor update (0x1e2f50). Five actors per tick receive the rotating update flag.

use guest_layout::datum::{layout, DatumArray};
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::global::ACTORS;
use guest_layout::memory::{GuestMemory, MemFault};

use super::GLOBALS;

const CURSOR: u32 = 0x368;
const SELECTED: u32 = 0x48;
const UPDATE_LEVEL: u32 = 0x84;
const CURRENT_ACTOR: u32 = 0x0046_fc80;

// The actor iterator here includes dormant actors. The array is captured at
// the start of a pass, but a callee can remove a later slot or disable AI.
pub(super) struct Actors {
    array: DatumArray,
    next_slot: i32,
}

impl Actors {
    pub(super) fn start(m: &dyn GuestMemory, globals: u32) -> Result<Self, MemFault> {
        let array = if m.u8(globals.wrapping_add(1))? != 0 { m.u32(ACTORS.base)? } else { 0 };
        Ok(Self { array: DatumArray::at(array), next_slot: 0 })
    }

    pub(super) fn next(&mut self, m: &dyn GuestMemory) -> Result<Option<(u32, u32)>, MemFault> {
        if m.u8(m.u32(GLOBALS)?.wrapping_add(1))? == 0 {
            return Ok(None);
        }
        let Some(i) = self.array.next_index(m, self.next_slot)? else {
            self.next_slot = self.array.header_field(m, layout::MAXIMUM_COUNT)?;
            return Ok(None);
        };
        self.next_slot = i.wrapping_add(1);
        let actor = self.array.element_addr(m, i)?;
        let handle = (u32::from(m.u16(actor)?) << 16) | i as u32;
        Ok((actor != 0).then_some((handle, actor)))
    }
}

fn select(m: &mut dyn GuestMemory, globals: u32) -> Result<(), MemFault> {
    let mut actors = Actors::start(m, globals)?;
    while let Some((_, actor)) = actors.next(m)? {
        m.set_u8(actor.wrapping_add(SELECTED), 0)?;
    }

    let mut left = 5;
    let mut last = u16::MAX;
    for wrap in [false, true] {
        let mut actors = Actors::start(m, globals)?;
        while let Some((id, actor)) = actors.next(m)? {
            if left == 0 {
                break;
            }
            let past_cursor = (id as i16) > (m.u16(globals.wrapping_add(CURSOR))? as i16);
            if wrap && past_cursor {
                break;
            }
            if wrap || past_cursor {
                m.set_u8(actor.wrapping_add(SELECTED), 1)?;
                left -= 1;
            }
            last = id as u16;
        }
        if left == 0 {
            break;
        }
    }
    m.set_u16(globals.wrapping_add(CURSOR), if left == 0 { last } else { u16::MAX })
}

fn begin_tick(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let g = m.u32(GLOBALS)?;
    let previous = m.u16(g.wrapping_add(8))?;
    let secondary = m.u16(g.wrapping_add(0xe))?;
    m.set_u16(g.wrapping_add(6), previous)?;
    for offset in [3, 4, 0xa, 0x10] {
        m.set_u8(g.wrapping_add(offset), 0)?;
    }
    m.set_u16(g.wrapping_add(8), 0)?;
    m.set_u16(g.wrapping_add(0xc), secondary)?;
    m.set_u16(g.wrapping_add(0xe), 0)?;
    select(m, g)
}

pub async fn run(cx: &Cx, reserve: u32) -> Result<(), EntryError> {
    let call = |target| GuestCall::new(target).reserve(reserve);
    cx.write(begin_tick)?;
    cx.call(call(0x0029_59c0)).await?;
    let pass = |m: &dyn GuestMemory| Actors::start(m, m.u32(GLOBALS)?);
    let mut actors = cx.read(pass)?;
    while let Some((id, actor)) = cx.read(|m| actors.next(m))? {
        if cx.read(|m| m.u8(actor.wrapping_add(0xd)))? != 0 {
            // This lookup uses the actor stride compiled into the guest,
            // independently of the stride used by the iterator.
            let (unit, other) = cx.read(|m| -> Result<_, MemFault> {
                let pool = m.u32(ACTORS.base)?;
                let base = m.u32(pool.wrapping_add(layout::DATA))?;
                let body = base.wrapping_add((id & 0xffff) * 0x888);
                let other = m.u32(body.wrapping_add(0x1c))?;
                Ok((m.u32(body.wrapping_add(0x18))?, other))
            })?;
            cx.call(call(0x001e_2a90).args([id])).await?;
            if unit != u32::MAX {
                cx.call(call(0x000b_8540).args([unit])).await?;
            } else if other != u32::MAX {
                cx.call(call(0x0028_e200).args([other])).await?;
            }
        } else if cx.read(|m| m.u16(actor.wrapping_add(UPDATE_LEVEL)))? as i16 > 0 {
            cx.write(|m| m.set_u32(CURRENT_ACTOR, id))?;
            if cx.call(call(0x001e_35f0).eax(id)).await?.eax as u8 != 0 {
                cx.call(call(0x001e_3b60).args([id])).await?;
            }
        }
    }
    let mut actors = cx.read(pass)?;
    while let Some((id, actor)) = cx.read(|m| actors.next(m))? {
        if cx.read(|m| m.u16(actor.wrapping_add(UPDATE_LEVEL)))? as i16 > 0 {
            cx.call(call(0x001e_34e0).eax(id)).await?;
        }
    }
    Ok(())
}
