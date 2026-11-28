//! Per-datum AI maintenance and its two tick cadences (0x268510).

use guest_layout::datum::DatumArray;
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

const TIME: u32 = 0x0051_0c54;
const POOL: u32 = 0x0050_2420;
const PERIOD_SCALE: u32 = 0x0045_dc68;

struct Entries {
    pool: DatumArray,
    next_slot: i32,
}

impl Entries {
    fn start(m: &dyn GuestMemory) -> Result<Self, MemFault> {
        let enabled = m.u8(m.u32(super::GLOBALS)?.wrapping_add(1))? != 0;
        Ok(Self {
            pool: DatumArray::at(if enabled { m.u32(POOL)? } else { 0 }),
            next_slot: 0,
        })
    }

    fn next(&mut self, m: &dyn GuestMemory) -> Result<Option<(u32, u32)>, MemFault> {
        if m.u8(m.u32(super::GLOBALS)?.wrapping_add(1))? == 0 {
            return Ok(None);
        }
        let Some(slot) = self.pool.next_index(m, self.next_slot)? else {
            self.pool.header_field(m, guest_layout::datum::layout::MAXIMUM_COUNT)?;
            return Ok(None);
        };
        let addr = self.pool.element_addr(m, slot)?;
        let handle = (u32::from(m.u16(addr)?) << 16) | slot as u32;
        self.next_slot = slot.wrapping_add(1);
        Ok((addr != 0).then_some((addr, handle)))
    }
}

fn divisible(tick: i32, period: i16) -> Result<bool, EntryError> {
    tick.checked_rem(i32::from(period)).map(|r| r == 0).ok_or_else(|| {
        EntryError::IsolatedCall("AI maintenance tick division fault at 0x268510".into())
    })
}

pub async fn run(cx: &Cx, reserve: u32) -> Result<(), EntryError> {
    let rate = cx.read(|m| m.u16(m.u32(TIME)?.wrapping_add(2)))? as i16;
    let scale = cx.read(|m| m.f32(PERIOD_SCALE))?;
    let short_period = crate::players_before::fistp(f32::from(rate) * scale) as i16;
    let call = |target| GuestCall::new(target).reserve(reserve);
    let mut entries = cx.read(Entries::start)?;
    while let Some((addr, handle)) = cx.read(|m| entries.next(m))? {
        if cx.read(|m| m.u8(addr.wrapping_add(0x1c)))? != 0 {
            cx.call(call(0x0026_8700).eax(handle)).await?;
        }
    }

    let tick = cx.read(|m| m.i32(m.u32(TIME)?.wrapping_add(8)))?;
    if divisible(tick, rate)? {
        cx.call(call(0x0026_8840)).await?;
    } else if divisible(tick, short_period)? {
        let mut entries = cx.read(Entries::start)?;
        let mut selected = false;
        let mut oldest = 0i16;
        while let Some((addr, handle)) = cx.read(|m| entries.next(m))? {
            let age_addr = addr.wrapping_add(0x1e);
            let age = if cx.read(|m| m.u8(addr.wrapping_add(0x1c)))? == 0 {
                0
            } else {
                let age = cx.read(|m| m.u16(age_addr))? as i16;
                let target = cx.read(|m| m.i32(m.u32(super::GLOBALS)?.wrapping_add(0x18)))?;
                if !selected && i32::from(age) == target {
                    cx.call(call(0x0026_9870).eax(handle)).await?;
                    cx.call(call(0x0026_a210).eax(handle)).await?;
                    cx.call(call(0x0026_b290).args([handle])).await?;
                    selected = true;
                    0
                } else {
                    let next_age = age.wrapping_add(1);
                    oldest = oldest.max(next_age);
                    next_age
                }
            };
            cx.write(|m| m.set_u16(age_addr, age as u16))?;
        }
        cx.write(|m| m.set_i32(m.u32(super::GLOBALS)?.wrapping_add(0x18), i32::from(oldest)))?;
    }
    Ok(())
}
