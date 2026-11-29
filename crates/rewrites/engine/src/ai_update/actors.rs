//! Actor update (0x1e2f50). Five active actors per tick receive the rotating
//! update flag; an actor that is not active (byte `+9` clear) is not visited.

use guest_layout::datum::{layout, DatumArray};
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::global::ACTORS;
use guest_layout::memory::{GuestMemory, MemFault};

use super::GLOBALS;

const CURSOR: u32 = 0x368;
const SELECTED: u32 = 0x48;
const UPDATE_LEVEL: u32 = 0x84;
const CURRENT_ACTOR: u32 = 0x0046_fc80;

/// Byte `+9` of an actor: it is active. The iterator `1e46c0`, with its
/// flag (iterator `+10h`) set, passes over an actor whose byte is clear
/// (`mov al,[ecx+9]; test al,al; je 1e46e0`). Every pass of `1e2f50` and
/// the teardown `1e3240` set the flag.
const ACTIVE: u32 = 9;

// The array is captured at the start of a pass, but a callee can remove a
// later slot or disable AI.
pub(super) struct Actors {
    array: DatumArray,
    next_slot: i32,
}

impl Actors {
    pub(super) fn start(m: &dyn GuestMemory, globals: u32) -> Result<Self, MemFault> {
        let array = if m.u8(globals.wrapping_add(1))? != 0 { m.u32(ACTORS.base)? } else { 0 };
        Ok(Self { array: DatumArray::at(array), next_slot: 0 })
    }

    /// `1e46c0` with the active flag: the next active actor's handle and
    /// address. AI's enabled byte is read once a call, as the guest does.
    pub(super) fn next(&mut self, m: &dyn GuestMemory) -> Result<Option<(u32, u32)>, MemFault> {
        if m.u8(m.u32(GLOBALS)?.wrapping_add(1))? == 0 {
            return Ok(None);
        }
        loop {
            let Some(i) = self.array.next_index(m, self.next_slot)? else {
                self.next_slot = self.array.header_field(m, layout::MAXIMUM_COUNT)?;
                return Ok(None);
            };
            self.next_slot = i.wrapping_add(1);
            let actor = self.array.element_addr(m, i)?;
            let handle = (u32::from(m.u16(actor)?) << 16) | i as u32;
            if actor == 0 {
                return Ok(None);
            }
            if m.u8(actor.wrapping_add(ACTIVE))? != 0 {
                return Ok(Some((handle, actor)));
            }
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::entry::{self, EntryFuture, Regs, Ret};
    use guest_layout::testing::FakeGuest;

    const STACK: u32 = 0x0030_0000;
    const G: u32 = 0x0060_0000;
    const HEADER: u32 = 0x0061_0000;
    const BITS: u32 = 0x0061_0100;
    const DATA: u32 = 0x0062_0000;
    const COUNT: u32 = 12;

    /// Twelve occupied actors, `active` a bit per slot; each has an update
    /// level of 1 and the selected byte `5a`.
    fn guest(active: u32, cursor: i16) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x8000, 0x10000).map(G, 0x400).map(HEADER, 0x200).map(DATA, COUNT * 0x888);
        g.put_u32(GLOBALS, G).put_u32(ACTORS.base, HEADER).put_u8(G + 1, 1).put_u16(G + CURSOR, cursor as u16);
        g.put_u32(HEADER + layout::MAXIMUM_COUNT, 16).put_u32(HEADER + layout::ELEMENT_SIZE, 0x888);
        g.put_u32(HEADER + layout::HIGH_WATER, COUNT).put_u32(HEADER + layout::DATA, DATA);
        g.put_u32(HEADER + layout::BITMAP, BITS).put_u32(BITS, (1 << COUNT) - 1).put_u32(CURRENT_ACTOR, 0);
        for i in 0..COUNT {
            let actor = DATA + i * 0x888;
            g.put_u16(actor, 0x8900 + i as u16).put_u8(actor + ACTIVE, u8::from(active >> i & 1 != 0));
            g.put_u8(actor + SELECTED, 0x5a).put_u16(actor + UPDATE_LEVEL, 1);
        }
        g
    }

    fn selected(g: &FakeGuest) -> Vec<u8> {
        (0..COUNT).map(|i| g.u8(DATA + i * 0x888 + SELECTED).unwrap()).collect()
    }

    /// `1e46c0` skips an actor whose byte `+9` is clear, so the five flags of
    /// a tick go to active actors and an inactive actor's byte is not written.
    #[test]
    fn the_rotation_spends_its_five_flags_on_active_actors_only() {
        // Active: 1, 3, 4, 6, 7, 9, 10.
        let active = 0b0110_1101_1010;
        let mut g = guest(active, -1);
        begin_tick(&mut g).unwrap();
        assert_eq!(selected(&g), [0x5a, 1, 0x5a, 1, 1, 0x5a, 1, 1, 0x5a, 0, 0, 0x5a]);
        assert_eq!(g.u16(G + CURSOR).unwrap(), 7);
        // The next tick takes 9 and 10, then wraps to 1, 3 and 4.
        begin_tick(&mut g).unwrap();
        assert_eq!(selected(&g), [0x5a, 1, 0x5a, 1, 1, 0x5a, 0, 0, 0x5a, 1, 1, 0x5a]);
        assert_eq!(g.u16(G + CURSOR).unwrap(), 4);
    }

    /// Fewer than five active actors: each is flagged once and the cursor
    /// is none.
    #[test]
    fn fewer_than_five_active_actors_are_all_flagged() {
        let mut g = guest(0b1000_0000_0101, 2);
        begin_tick(&mut g).unwrap();
        assert_eq!(selected(&g), [1, 0x5a, 1, 0x5a, 0x5a, 0x5a, 0x5a, 0x5a, 0x5a, 0x5a, 0x5a, 1]);
        assert_eq!(g.u16(G + CURSOR).unwrap(), u16::MAX);
    }

    /// The update passes call the gate `1e35f0` and the late update `1e34e0`
    /// for active actors only.
    #[test]
    fn the_update_passes_visit_active_actors_only() {
        let f = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                run(&cx, 0x40).await?;
                Ok(Ret::new(0, 0))
            })
        };
        let r = entry::testing::run(&f, guest(0b0000_0010_0010, -1), Regs { esp: STACK, ..Default::default() }, |_, _| {
            Regs { eax: 1, ..Default::default() }
        });
        assert!(r.result.is_ok());
        let calls: Vec<_> = r.calls.iter().map(|c| (c.target, c.eax.or(c.args.first().copied()).unwrap_or(0))).collect();
        let (a, b) = (0x8901_0001, 0x8905_0005);
        assert_eq!(calls, [
            (0x0029_59c0, 0),
            (0x001e_35f0, a), (0x001e_3b60, a), (0x001e_35f0, b), (0x001e_3b60, b),
            (0x001e_34e0, a), (0x001e_34e0, b),
        ]);
    }
}
