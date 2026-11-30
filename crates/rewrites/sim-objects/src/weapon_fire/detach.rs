//! The detached weapon's first tick `10d4e0` as a typed kernel
//! (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Weapon update callees"), read at
//! its address with `h2 disasm`.
//!
//! `10d4e0 (edx: object)`. While the body's word `+12e` is zero it draws a
//! random timer: the definition's `+114` and `+118` floats blended by a
//! 16-bit draw (`* 19660d + 3c6ef35f`, high half, times `[45dc50]`), the
//! definition's effect `+120` spawned on the object (`176780`, scale 0, the
//! frame's record at `esp - 0xc`: the body's `+c4` and `+c8` words and its
//! `+c2` half word), and the timer the rate times the blend (`fistp`, low
//! half) stored at `+12e`. The `x87` sequences are `f64` arithmetic under
//! the game's 53-bit control word. `eax` leaves as the last callee's.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::slot::fistp;
use super::addr;
use crate::callout::Callout;

/// The entry's locals and pushes down to the lowest local (`esp - 0x14`).
pub const FRAME: u32 = 0x14;
/// `[4e7408]`: the pointer to the random state word.
pub const RNG: u32 = 0x004e_7408;
/// `[45dc50]`: the scale of a 16-bit draw (`1 / 65536`).
pub const DRAW_SCALE: u32 = 0x0045_dc50;
/// `[510c54]`: the clock record; its word `+2` is the tick rate.
pub const CLOCK: u32 = 0x0051_0c54;

/// `10d4e0`.
pub async fn detached<H: Callout>(h: &mut H, entry_esp: u32, object: u32) {
    h.enter(entry_esp.wrapping_sub(FRAME));
    let body = h.body(Datum(object));
    if h.read_u16(body.wrapping_add(0x12e)) != 0 {
        return;
    }
    let def = h.definition(h.read_u32(body));
    let high = h.f32_at(def.wrapping_add(0x118));
    let low = h.f32_at(def.wrapping_add(0x114));
    let cell = h.read_u32(RNG);
    let state = h.read_u32(cell).wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
    h.write_u32(cell, state);
    let draw = state >> 16;
    h.write_u32(entry_esp.wrapping_sub(0x10), draw);
    let blend = f64::from(draw) * f64::from(h.f32_at(DRAW_SCALE));
    let value = (blend * (f64::from(high) - f64::from(low)) + f64::from(low)) as f32;
    let body = h.body(Datum(object));
    let record = entry_esp.wrapping_sub(0xc);
    let (x, y, z) = (h.read_u32(body.wrapping_add(0xc4)), h.read_u32(body.wrapping_add(0xc8)), h.read_u16(body.wrapping_add(0xc2)));
    h.write_u32(record.wrapping_add(4), y);
    h.write_u32(record, x);
    h.put_f32(entry_esp.wrapping_sub(0x10), value);
    h.write_u16(record.wrapping_add(8), z);
    let effect = h.read_u32(def.wrapping_add(0x120));
    h.call("detached effect spawn 176780", GuestCall::new(addr::EFFECT_SPAWN).edx(object).ebx(record).xmm0(0).args([effect, 0, 0, 0])).await;
    let rate = i32::from(h.read_u16(h.read_u32(CLOCK).wrapping_add(2)) as i16);
    h.write_u32(entry_esp.wrapping_sub(0x14), rate as u32);
    let product = (f64::from(rate) * f64::from(value)) as f32;
    h.put_f32(entry_esp.wrapping_sub(0x10), product);
    let timer = fistp(product);
    h.write_u32(entry_esp.wrapping_sub(0x14), timer);
    h.write_u16(body.wrapping_add(0x12e), timer as u16);
}
