//! Periodic squad updates and the staggered walk of the squad datum array.
use guest_layout::datum::{DatumArray, layout};
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

const GAME_TIME: u32 = 0x0051_0c54;
const SQUADS: u32 = 0x0051_e9d8;
const SQUAD_PASS: u32 = 0x0020_1df0;

fn enabled(m: &dyn GuestMemory) -> Result<bool, MemFault> {
    Ok(m.u8(m.u32(super::GLOBALS)?.wrapping_add(1))? != 0)
}

fn remainder(tick: i32, period: i32) -> Result<i32, EntryError> {
    tick.checked_rem(period).ok_or_else(|| {
        EntryError::IsolatedCall(format!("squad update: divide error for {tick} / {period}"))
    })
}

pub async fn run(cx: &Cx, reserve: u32) -> Result<(), EntryError> {
    let (tick, second, long, stagger) = cx.read(|m| {
        let time = m.u32(GAME_TIME)?;
        let rate = i32::from(m.u16(time.wrapping_add(2))? as i16);
        let period = |scale| -> Result<i32, MemFault> {
            Ok(crate::players_before::fistp(rate as f32 * f32::from_bits(m.u32(scale)?)))
        };
        Ok::<_, MemFault>((m.i32(time.wrapping_add(8))?, rate, period(0x45dc0c)?, period(0x45dbbc)?))
    })?;
    let call = |target| GuestCall::new(target).reserve(reserve + 0x3c);
    if remainder(tick, second)? == 0 {
        for target in [SQUAD_PASS, 0x0020_1ea0, 0x0020_2370] {
            cx.call(call(target)).await?;
        }
    }
    if remainder(tick, long)? == 10 {
        for target in [0x0020_24c0, 0x0020_2720] {
            cx.call(call(target)).await?;
        }
    }
    if cx.read(enabled)? {
        let squads = DatumArray::at(cx.read(|m| m.u32(SQUADS))?);
        let mut start = 0;
        while cx.read(enabled)? {
            let Some((index, addr)) = cx.read(|m| {
                let Some(index) = squads.next_index(m, start)? else {
                    squads.header_field(m, layout::MAXIMUM_COUNT)?;
                    return Ok::<_, MemFault>(None);
                };
                let addr = squads.element_addr(m, index)?;
                m.u16(addr)?;
                Ok(Some((index, addr)))
            })? else { break };
            if addr == 0 {
                break;
            }
            let slot = index as u16;
            if remainder(tick.wrapping_add(i32::from(slot)), stagger)? == 0
                && cx.read(|m| m.u8(addr.wrapping_add(2)))? & 0x80 != 0
            {
                cx.call(call(0x0020_3360).args([u32::from(slot)])).await?;
            }
            start = index.wrapping_add(1);
        }
    }
    cx.call(GuestCall::new(SQUAD_PASS).reserve(reserve)).await?;
    Ok(())
}
