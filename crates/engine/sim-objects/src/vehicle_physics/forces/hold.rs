//! The component's holds in the contact forces `206090` (`207658` to
//! `20789b`; [`super`] has the frame and the callees).
//!
//! The physics component's `+20` names a hold list (`[51ec00]`, `40h`
//! bytes each: a count at `+2`, hold handles from `+4`); each live hold
//! (`[51ebfc]`, `a0h` bytes, its `+e` byte set) is either ended
//! (`22a4b0`), when this tick fed it (its handle is in the frame's list
//! `a + 15c`) and another live record of the list has its `+2c`/`+2e`
//! words, or run once per count left in its `+8` word: a hold whose count
//! is 1 and `+10` byte is 1 looks its material up (`227990`), restarts
//! (`+11`, `+18`) when it is new, its `+14` grew past `+18`, or it is older
//! than `45dc5c` seconds (`+94` the tick it started) and grew past
//! `45dff0` times `+98`, and runs (`2294a0`).

use guest_layout::entry::GuestCall;

use super::Frame;
use super::addr::*;
use crate::callout::Callout;
use crate::projectile_hit::fpu::Fpu;
use crate::sse::Sse;

/// `207658` to `20789b`.
#[allow(clippy::too_many_lines)]
pub async fn run<H: Callout>(h: &mut H, fr: &Frame) {
    let l = |o: u32| fr.l(o);
    let mut s = Sse::new();
    let mut f = Fpu::new();
    let mut j = 0u32;
    loop {
        let component = h.read_u32(l(0xcc));
        let list = h.read_u32(component.wrapping_add(0x20));
        h.write_u32(l(0x38), j);
        h.write_u32(l(0x30), list);
        let count = if list == u32::MAX {
            0
        } else {
            let lists = h.read_u32(h.read_u32(HOLD_LISTS).wrapping_add(0x44));
            i32::from(h.read_u16(((list & 0xffff) << 6).wrapping_add(lists).wrapping_add(2)) as i16)
        };
        if j as i32 >= count {
            return;
        }
        let lists = h.read_u32(h.read_u32(HOLD_LISTS).wrapping_add(0x44));
        let slot = list & 0xffff;
        let handle = h.read_u32(lists.wrapping_add(((slot << 4).wrapping_add(j)).wrapping_mul(4)).wrapping_add(4));
        let holds = h.read_u32(h.read_u32(HOLDS).wrapping_add(0x44));
        let offset = (handle & 0xffff).wrapping_mul(0xa0);
        let live = h.read_u8(offset.wrapping_add(holds).wrapping_add(0xe));
        let hold = offset.wrapping_add(holds);
        h.write_u32(l(0x98), lists);
        h.write_u32(l(0x40), handle);
        if live != 0 {
            let fed = h.read_u32(l(0x2c));
            h.write_u8(l(0x13), 0);
            h.write_u32(l(0x3c), 0);
            if fed as i32 > 0 {
                continued(h, fr, list, slot, holds, hold, lists, handle);
            }
            if h.read_u8(l(0x13)) == 0 || fed as i32 <= 0 {
                step(h, &mut s, &mut f, fr, hold).await;
            } else {
                h.call("contact forces hold end 22a4b0", GuestCall::new(HOLD_END).edi(hold)).await;
            }
        }
        j = h.read_u32(l(0x38)).wrapping_add(1);
    }
}

/// `2077f0` to `207880`: for each handle this tick fed (`a + 15c`, `[a +
/// 3c]` the index) that is this hold's, whether another live record of the
/// list (`+d` not `ffh`, `+e` clear) has its `+2c` and `+2e` words; found
/// sets `a + 13`.
#[allow(clippy::too_many_arguments)]
fn continued<H: Callout>(h: &mut H, fr: &Frame, list: u32, slot: u32, holds: u32, hold: u32, lists: u32, handle: u32) {
    let l = |o: u32| fr.l(o);
    // `eax`, `edx` and `ecx` as each search starts.
    let (mut eax, mut edx, mut ecx) = (lists, handle, list);
    let mut k = 0u32;
    loop {
        if h.read_u32(l(0x15c).wrapping_add(k.wrapping_mul(4))) == edx {
            let base = eax.wrapping_add(slot << 6);
            h.write_u32(l(0x28), base);
            let mut at = base.wrapping_add(4);
            let mut m = 0u32;
            eax = base;
            loop {
                let count = if ecx == u32::MAX { 0 } else { i32::from(h.read_u16(eax.wrapping_add(2)) as i16) };
                if m as i32 >= count {
                    break;
                }
                let other = (h.read_u32(at) & 0xffff).wrapping_mul(0xa0).wrapping_add(holds);
                let same = h.read_u8(other.wrapping_add(0xd)) != 0xff
                    && h.read_u8(other.wrapping_add(0xe)) == 0
                    && h.read_u16(other.wrapping_add(0x2c)) == h.read_u16(hold.wrapping_add(0x2c))
                    && h.read_u16(other.wrapping_add(0x2e)) == h.read_u16(hold.wrapping_add(0x2e));
                if same {
                    ecx = h.read_u32(l(0x30));
                    h.write_u8(l(0x13), 1);
                    break;
                }
                eax = h.read_u32(l(0x28));
                ecx = h.read_u32(l(0x30));
                m = m.wrapping_add(1);
                at = at.wrapping_add(4);
            }
        }
        k = h.read_u32(l(0x3c)).wrapping_add(1);
        let fed = h.read_u32(l(0x2c));
        h.write_u32(l(0x3c), k);
        if k as i32 >= fed as i32 {
            return;
        }
        eax = h.read_u32(l(0x98));
        edx = h.read_u32(l(0x40));
    }
}

/// `2076f5` to `2077d3`: the hold run once per count left in its `+8`
/// word, `[a + 40]` its handle.
async fn step<H: Callout>(h: &mut H, s: &mut Sse, f: &mut Fpu, fr: &Frame, hold: u32) {
    let l = |o: u32| fr.l(o);
    if h.read_u16(hold.wrapping_add(8)) as i16 <= 0 {
        return;
    }
    loop {
        if h.read_u16(hold.wrapping_add(8)) == 1 && h.read_u8(hold.wrapping_add(0x10)) as i8 == 1 {
            let handle = h.read_u32(l(0x40));
            h.call(
                "contact forces hold lookup 227990",
                GuestCall::new(HOLD_LOOKUP).args([hold, handle, l(0x24), l(0x50)]),
            )
            .await;
            let on = h.read_u8(hold.wrapping_add(0x11));
            let size = h.f32_at(hold.wrapping_add(0x14));
            let restart = if on != 0 && !s.above(size, h.f32_at(hold.wrapping_add(0x18))) {
                false
            } else if h.read_u32(hold.wrapping_add(0x94)) == u32::MAX {
                true
            } else {
                let clock = h.read_u32(CLOCK);
                let now = h.read_u32(clock.wrapping_add(8));
                let rate = h.read_u16(clock.wrapping_add(2)) as i16;
                let ticks = s.mul(f32::from(rate), h.f32_at(K_HOLD_SECONDS));
                h.put_f32(l(0x94), ticks);
                f.ld(h.read_u32(l(0x94)));
                h.write_u32(l(0x14), f.store_i32(true));
                let started = h.read_u32(hold.wrapping_add(0x94));
                let limit = h.read_u32(l(0x14));
                if now.wrapping_sub(started) as i32 > limit as i32 {
                    true
                } else {
                    let grown = s.mul(h.f32_at(hold.wrapping_add(0x98)), h.f32_at(K_HOLD_GROWTH));
                    s.above(size, grown)
                }
            };
            if restart {
                h.write_u8(hold.wrapping_add(0x11), 1);
                h.put_f32(hold.wrapping_add(0x18), size);
            }
            let (body, row) = (h.read_u32(l(0x50)), h.read_u32(l(0x24)));
            h.call("contact forces hold run 2294a0", GuestCall::new(HOLD_RUN).ebx(hold).args([handle, row, body]))
                .await;
        }
        let left = h.read_u16(hold.wrapping_add(8)).wrapping_sub(1);
        h.write_u16(hold.wrapping_add(8), left);
        if h.read_u16(hold.wrapping_add(8)) as i16 <= 0 {
            return;
        }
    }
}
