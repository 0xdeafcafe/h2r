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

use super::callee::*;
use super::global::*;
use super::{Frame, Locals};
use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::fields::Fields;
use crate::projectile_hit::fpu::Fpu;
use crate::sse::Sse;
use crate::vehicle_gather::PhysicsComponent;

/// Where the hold tables' data pointers sit in the tables.
const TABLE_DATA: u32 = 0x44;

guest_layout::layout! {
    /// A hold list in the table at [`HOLD_LISTS`].
    pub struct HoldList: 0x40 {
        /// How many handles the list holds.
        COUNT count @ 0x02: i16,
        /// The hold handles.
        HANDLES handles @ 0x04: [u32; 15],
    }
}

guest_layout::layout! {
    /// A hold in the table at [`HOLDS`].
    pub struct Hold: 0xa0 {
        /// How many times the hold runs this tick.
        COUNT count @ 0x08: u16,
        /// A byte that is `ff` for no link.
        LINK link @ 0x0d: u8,
        /// Nonzero while the hold is live.
        LIVE live @ 0x0e: u8,
        /// One for a hold that looks its material up.
        LOOKS_UP looks_up @ 0x10: u8,
        /// One once the hold has restarted.
        RESTARTED restarted @ 0x11: u8,
        /// How big the hold has grown.
        GROWN grown @ 0x14: f32,
        /// The size it restarted at.
        RESTART_SIZE restart_size @ 0x18: f32,
        /// A word that, with [`Self::WORD_B`], names the surface.
        WORD_A word_a @ 0x2c: u16,
        WORD_B word_b @ 0x2e: u16,
        /// The tick it started, all ones for none.
        STARTED started @ 0x94: u32,
        /// The size it grew from.
        GROWTH_BASE growth_base @ 0x98: f32,
    }
}

/// The hold lists' data.
fn hold_lists<H: GuestMem + ?Sized>(h: &H) -> u32 {
    h.read_u32(h.read_u32(HOLD_LISTS).wrapping_add(TABLE_DATA))
}

/// `207658` to `20789b`.
#[allow(clippy::too_many_lines)]
pub async fn run<H: Callout>(h: &mut H, fr: &Frame) {
    let a = fr.a;
    let mut s = Sse::new();
    let mut f = Fpu::new();
    let mut j = 0u32;
    loop {
        let component = h.field(a, Locals::COMPONENT);
        let list = h.field(component, PhysicsComponent::HOLD_LIST);
        h.set_field(a, Locals::HOLD_INDEX, j);
        h.set_field(a, Locals::LIST, list);
        let count = if list == u32::MAX {
            0
        } else {
            let lists = hold_lists(h);
            i32::from(h.field(((list & 0xffff) << 6).wrapping_add(lists), HoldList::COUNT))
        };
        if j as i32 >= count {
            return;
        }
        let lists = hold_lists(h);
        let slot = list & 0xffff;
        let handle = h.read_u32(lists.wrapping_add(((slot << 4).wrapping_add(j)).wrapping_mul(4)).wrapping_add(4));
        let holds = h.read_u32(h.read_u32(HOLDS).wrapping_add(TABLE_DATA));
        let offset = (handle & 0xffff).wrapping_mul(Hold::SIZE);
        let hold = offset.wrapping_add(holds);
        let live = h.field(hold, Hold::LIVE);
        h.set_field(a, Locals::LISTS, lists);
        h.set_field(a, Locals::HANDLE, handle);
        if live != 0 {
            let fed = h.field(a, Locals::FED);
            h.set_field(a, Locals::FOUND, 0);
            h.set_field(a, Locals::FED_INDEX, 0);
            if fed as i32 > 0 {
                continued(h, fr, list, slot, holds, hold, lists, handle);
            }
            if h.field(a, Locals::FOUND) == 0 || fed as i32 <= 0 {
                step(h, &mut s, &mut f, fr, hold).await;
            } else {
                h.call("contact forces hold end 22a4b0", GuestCall::new(HOLD_END).edi(hold)).await;
            }
        }
        j = h.field(a, Locals::HOLD_INDEX).wrapping_add(1);
    }
}

/// `2077f0` to `207880`: for each handle this tick fed (`HELD`, `FED_INDEX`
/// the index) that is this hold's, whether another live record of the
/// list (`LINK` not `ffh`, `LIVE` clear) has its `WORD_A` and `WORD_B`;
/// found sets `FOUND`.
#[allow(clippy::too_many_arguments)]
fn continued<H: Callout>(h: &mut H, fr: &Frame, list: u32, slot: u32, holds: u32, hold: u32, lists: u32, handle: u32) {
    let a = fr.a;
    // `eax`, `edx` and `ecx` as each search starts.
    let (mut eax, mut edx, mut ecx) = (lists, handle, list);
    let mut k = 0u32;
    loop {
        if h.element(a, Locals::HELD, k) == edx {
            let base = eax.wrapping_add(slot << 6);
            h.set_field(a, Locals::LIST_BASE, base);
            let mut m = 0u32;
            eax = base;
            loop {
                let count = if ecx == u32::MAX { 0 } else { i32::from(h.field(eax, HoldList::COUNT)) };
                if m as i32 >= count {
                    break;
                }
                let other = (h.element(base, HoldList::HANDLES, m) & 0xffff).wrapping_mul(Hold::SIZE).wrapping_add(holds);
                let same = h.field(other, Hold::LINK) != 0xff
                    && h.field(other, Hold::LIVE) == 0
                    && h.field(other, Hold::WORD_A) == h.field(hold, Hold::WORD_A)
                    && h.field(other, Hold::WORD_B) == h.field(hold, Hold::WORD_B);
                if same {
                    ecx = h.field(a, Locals::LIST);
                    h.set_field(a, Locals::FOUND, 1);
                    break;
                }
                eax = h.field(a, Locals::LIST_BASE);
                ecx = h.field(a, Locals::LIST);
                m = m.wrapping_add(1);
            }
        }
        k = h.field(a, Locals::FED_INDEX).wrapping_add(1);
        let fed = h.field(a, Locals::FED);
        h.set_field(a, Locals::FED_INDEX, k);
        if k as i32 >= fed as i32 {
            return;
        }
        eax = h.field(a, Locals::LISTS);
        edx = h.field(a, Locals::HANDLE);
    }
}

/// `2076f5` to `2077d3`: the hold run once per count left in its `COUNT`
/// word, `HANDLE` its handle.
async fn step<H: Callout>(h: &mut H, s: &mut Sse, f: &mut Fpu, fr: &Frame, hold: u32) {
    let a = fr.a;
    if h.field(hold, Hold::COUNT) as i16 <= 0 {
        return;
    }
    loop {
        if h.field(hold, Hold::COUNT) == 1 && h.field(hold, Hold::LOOKS_UP) as i8 == 1 {
            let handle = h.field(a, Locals::HANDLE);
            h.call(
                "contact forces hold lookup 227990",
                GuestCall::new(HOLD_LOOKUP).args([hold, handle, Locals::LOOKUP_ROW.at(a), Locals::LOOKUP_BODY.at(a)]),
            )
            .await;
            let on = h.field(hold, Hold::RESTARTED);
            let size = h.field(hold, Hold::GROWN);
            let restart = if on != 0 && !s.above(size, h.field(hold, Hold::RESTART_SIZE)) {
                false
            } else if h.field(hold, Hold::STARTED) == u32::MAX {
                true
            } else {
                let clock = h.read_u32(CLOCK);
                let now = h.read_u32(clock.wrapping_add(8));
                let rate = h.read_u16(clock.wrapping_add(2)) as i16;
                let ticks = s.mul(f32::from(rate), h.f32_at(HOLD_SECONDS));
                h.set_field(a, Locals::TICKS, ticks);
                f.ld(h.field(a, Locals::TICKS).to_bits());
                h.set_field(a, Locals::PHASE, f.store_i32(true));
                let started = h.field(hold, Hold::STARTED);
                let limit = h.field(a, Locals::PHASE);
                if now.wrapping_sub(started) as i32 > limit as i32 {
                    true
                } else {
                    let grown = s.mul(h.field(hold, Hold::GROWTH_BASE), h.f32_at(HOLD_GROWTH));
                    s.above(size, grown)
                }
            };
            if restart {
                h.set_field(hold, Hold::RESTARTED, 1);
                h.set_field(hold, Hold::RESTART_SIZE, size);
            }
            let (body, row) = (h.field(a, Locals::LOOKUP_BODY), h.field(a, Locals::LOOKUP_ROW));
            h.call("contact forces hold run 2294a0", GuestCall::new(HOLD_RUN).ebx(hold).args([handle, row, body]))
                .await;
        }
        let left = h.field(hold, Hold::COUNT).wrapping_sub(1);
        h.set_field(hold, Hold::COUNT, left);
        if h.field(hold, Hold::COUNT) as i16 <= 0 {
            return;
        }
    }
}
