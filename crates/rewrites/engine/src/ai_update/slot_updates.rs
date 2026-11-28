//! The final AI system visits each occupied slot of the array at 0x51ecb4.
use guest_layout::datum::DatumArray;
use guest_layout::entry::{Cx, EntryError, GuestCall};

pub const ARRAY: u32 = 0x0051_ecb4;
pub const UPDATE_SLOT: u32 = 0x0029_3b30;

pub async fn run(cx: &Cx, reserve: u32) -> Result<(), EntryError> {
    let enabled = || cx.read(|m| m.u8(m.u32(super::GLOBALS)?.wrapping_add(1)));
    if enabled()? == 0 {
        return Ok(());
    }
    let array = DatumArray::at(cx.read(|m| m.u32(ARRAY))?);
    let mut start = 0;
    while enabled()? != 0 {
        let Some(slot) = cx.read(|m| array.next_index(m, start))? else {
            break;
        };
        let salt = cx.read(|m| array.salt_at(m, slot))?;
        let handle = (u32::from(salt) << 16) | slot as u32;
        cx.call(GuestCall::new(UPDATE_SLOT).ebx(handle).reserve(reserve + 0x24)).await?;
        start = slot.wrapping_add(1);
    }
    Ok(())
}
