//! `1053e2..10554e`: the shot's damage record (docs/engine/
//! lifted-to-rust-map.md, "Weapon fire"). Outside the campaign mode 4, and
//! when the barrel record's `+98` names a damage tag, a record of `0x22`
//! dwords at `+1d4` is built from the shot (the tag, the origin and
//! direction, the unit, the record's byte `+88`), and `ba300`, `d66d0` and
//! `d6c80` apply it.
//!
//! | Slot | Holds |
//! |---|---|
//! | `+1d4` | the damage tag |
//! | `+1d8` | flags, `8` |
//! | `+1dc`, `+1e0`, `+1e4`, `+1e8`, `+1f0`, `+1f4` | none (`-1`, words `0xffff`) |
//! | `+1ec` | the unit |
//! | `+1f6` | the word `[4686c4]` |
//! | `+1f8`, `+204` | the point's x; `+1fc`, `+208` its y; `+200`, `+20c` its z |
//! | `+228`, `+22c`, `+230` | one |
//! | `+240`, `+244`, `+248` | the direction |
//! | `+250` | the word `[47d8e0]`; `+252` none; `+258` the record's `+88` and `3f` |

use guest_layout::entry::GuestCall;

use super::call;
use crate::callout::Callout;
use crate::damage::guest::{GuestMem, ONE};
use crate::weapon_fire::NONE;

/// The damage record, after the projectiles of one marker.
pub async fn run<H: Callout>(h: &mut H, s: u32, weapon: u32) {
    let at = |n: u32| s.wrapping_add(n);
    if h.mode() == 4 {
        return;
    }
    let rec = h.read_u32(at(0x1c));
    let tag = h.read_u32(rec.wrapping_add(0x98));
    if tag == NONE {
        return;
    }
    let one = h.f32_at(ONE);
    // `rep stosd`: `0x22` dwords from `+1d4`.
    for k in 0..0x22 {
        h.write_u32(at(0x1d4 + 4 * k), 0);
    }
    let surface = h.read_u16(call::NO_SURFACE);
    let (px, py, pz) = (h.read_u32(at(0x48)), h.read_u32(at(0x4c)), h.read_u32(at(0x50)));
    let (dx, dy, dz) = (h.read_u32(at(0x28)), h.read_u32(at(0x2c)), h.read_u32(at(0x30)));
    h.write_u16(at(0x250), surface);
    h.write_u32(at(0x200), pz);
    h.write_u32(at(0x20c), pz);
    h.write_u32(at(0x1fc), py);
    h.write_u32(at(0x208), py);
    h.write_u32(at(0x1d4), tag);
    let word = h.read_u16(call::DAMAGE_WORD);
    h.write_u32(at(0x240), dx);
    h.write_u32(at(0x244), dy);
    h.write_u16(at(0x1f6), word);
    let byte = h.read_u8(rec.wrapping_add(0x88)) & 0x3f;
    let flags = h.read_u32(at(0x1d8)) | 8;
    h.write_u32(at(0x1d8), flags);
    let unit = h.read_u32(at(0x3c));
    h.write_u32(at(0x1f8), px);
    h.write_u32(at(0x204), px);
    h.write_u8(at(0x258), byte);
    h.write_u32(at(0x1e0), NONE);
    h.write_u32(at(0x1dc), NONE);
    h.write_u16(at(0x1e4), 0xffff);
    h.write_u32(at(0x1e8), NONE);
    h.write_u32(at(0x1f0), NONE);
    h.write_u16(at(0x1f4), 0xffff);
    h.put_f32(at(0x22c), one);
    h.put_f32(at(0x230), one);
    h.write_u16(at(0x252), 0xffff);
    h.put_f32(at(0x228), one);
    h.write_u32(at(0x248), dz);
    h.write_u32(at(0x1ec), unit);
    let c = GuestCall::new(call::LOCATION_INIT).eax(at(0x1f0)).ecx(weapon).edx(dz).esi(NONE).edi(unit);
    h.call("barrel fire location ba300", c).await;
    if unit != NONE {
        let c = GuestCall::new(call::DAMAGE_PREPARE).edi(unit).esi(NONE).args([unit, at(0x1dc)]);
        h.call("barrel fire damage prepare d66d0", c).await;
    }
    let c = GuestCall::new(call::DAMAGE_APPLY).edi(unit).esi(NONE).args([at(0x1d4), unit]);
    h.call("barrel fire damage apply d6c80", c).await;
}
