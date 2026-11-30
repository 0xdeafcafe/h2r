//! The trigger input state machine `1027b0` as a typed kernel
//! (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Weapon update callees"), read at
//! its address with `h2 disasm`.
//!
//! `1027b0 (eax: trigger, ecx: object; stack: first, second, third byte
//! pointers)`; `ret 0c`. The three bytes (`first`, `second`, `third`) start
//! at zero. The body's bytes `+170` (the held input), `+171` (the last
//! one), `+172` (the count mark), `+173` (the edge: 0 none, 1 down, 255
//! up) and `+174` (the hold counter) step by the comparison of `+170` with
//! `+171`: an edge that lasted more than 20 ticks sets `first` (down) or
//! `third` (up); a held input counts up and, once the counter reaches the
//! trigger record's `+10` rate delay, sets `first` (or `second` when the
//! gap reaches the `+14` times `[45dc38]` truncated, or `+170` is 250 or
//! more). The trigger's body record (`+20c`, 12 bytes) flags `+4` bits 3 and
//! 4 (the down and held marks) clear `first` and `second` as the trigger's
//! definition flags `+0` bit 0 allows. The held input moves to `+171` and
//! `+170` clears. `eax` leaves as the last register retail used, which no
//! caller reads.

use guest_layout::Datum;

use super::fp::ftol;
use super::slot::fistp;
use crate::damage::guest::GuestMem;

/// `[45dc38]`: the scale of the trigger record's `+14`.
pub const GAP_SCALE: u32 = 0x0045_dc38;
/// `[510c54]`: the clock record; its word `+2` is the tick rate.
pub const CLOCK: u32 = 0x0051_0c54;

fn sext8(v: u8) -> i32 {
    i32::from(v as i8)
}

/// `1027b0`.
pub fn inputs<H: GuestMem + ?Sized>(h: &mut H, trigger: u32, object: u32, out: [u32; 3]) {
    let [first, second, third] = out;
    let body = h.body(Datum(object));
    let record = body.wrapping_add(trigger.wrapping_mul(12)).wrapping_add(0x20c);
    let def = h.definition(h.read_u32(body));
    let t = h.read_u32(def.wrapping_add(0x2cc)).wrapping_add(trigger << 6);
    let rate = f32::from(h.read_u16(h.read_u32(CLOCK).wrapping_add(2)) as i16);
    let ticks = fistp(rate * h.f32_at(t.wrapping_add(0x10))) as i32;
    let gap = ftol(f64::from(h.f32_at(t.wrapping_add(0x14))) * f64::from(h.f32_at(GAP_SCALE))) as u8;
    h.write_u8(first, 0);
    h.write_u8(second, 0);
    h.write_u8(third, 0);
    let (a, c) = (h.read_u8(body.wrapping_add(0x170)), h.read_u8(body.wrapping_add(0x171)));
    let edge = h.read_u8(body.wrapping_add(0x173));
    // `8a3`: the hold counter steps and the held input is compared with the mark.
    let hold = |h: &mut H| {
        let since = i32::from(a) - i32::from(h.read_u8(body.wrapping_add(0x172)));
        let counter = (sext8(h.read_u8(body.wrapping_add(0x174))) + 1).min(0xff) as u8;
        h.write_u8(body.wrapping_add(0x174), counter);
        if sext8(counter) < ticks {
            return;
        }
        if since >= i32::from(gap) || a >= 0xfa {
            h.write_u8(second, 1);
        } else {
            h.write_u8(first, 1);
        }
    };
    if a < c {
        if edge == 1 {
            if i32::from(c) - i32::from(h.read_u8(body.wrapping_add(0x172))) > 0x14 {
                h.write_u8(first, 1);
            }
            h.write_u8(body.wrapping_add(0x172), h.read_u8(body.wrapping_add(0x171)));
            h.write_u8(body.wrapping_add(0x173), 0xff);
            h.write_u8(body.wrapping_add(0x174), 0);
        }
    } else if a == c {
        if edge == 1 {
            hold(h);
        }
    } else if edge == 0xff {
        if i32::from(h.read_u8(body.wrapping_add(0x172))) - i32::from(c) > 0x14 {
            h.write_u8(third, 1);
        }
        h.write_u8(body.wrapping_add(0x172), h.read_u8(body.wrapping_add(0x171)));
        h.write_u8(body.wrapping_add(0x173), 1);
        h.write_u8(body.wrapping_add(0x174), 0);
    } else if edge == 0 {
        h.write_u8(body.wrapping_add(0x172), 0);
        h.write_u8(body.wrapping_add(0x173), 1);
        h.write_u8(body.wrapping_add(0x174), 0);
    } else {
        hold(h);
    }
    // `949`.
    let held = h.read_u8(body.wrapping_add(0x170));
    if held == 0 && h.read_u8(first) == 0 && h.read_u8(second) == 0 {
        h.write_u8(third, 1);
    } else if h.read_u8(third) == 0 {
        if h.read_u8(first) != 0 && h.read_u8(record.wrapping_add(4)) & 0x18 != 0 {
            h.write_u8(first, 0);
        }
        if h.read_u8(second) != 0 {
            let flags = h.read_u32(record.wrapping_add(4));
            if flags & 0x10 != 0 || (h.read_u8(t) & 1 != 0 && flags & 8 != 0) {
                h.write_u8(second, 0);
            }
        }
    }
    h.write_u8(body.wrapping_add(0x171), held);
    h.write_u8(body.wrapping_add(0x170), 0);
}
