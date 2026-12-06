//! The object delete `0xb8540` (`OBJECT_DELETE`, `(object: stack 0)`,
//! `ret 4`) as a typed kernel over a [`Callout`] host, transcribed from
//! `h2 disasm`: a caller that holds guest memory and can make a guest call
//! (a script builtin, a deletion's owner) deletes an object by running it.
//!
//! The order is retail's. Unless `b9ce0` (`ecx` the handle) answers yes, a
//! yes from `b9d20` (`eax`) reports the object with `bef30(handle, 1, 0,
//! 0, 0)`. Then DELETE (`0x10`) is set on the header's flags (`+2`), `b8b70`
//! runs, `10a250(handle)` for type 6, and `bf090` (`edi` the handle). The
//! body's `+a4`, `+a8` and `+ab` become none; `15b220` (`eax` the handle,
//! the sign-extended `+af` on the stack) runs when `+af` is not `0xff`;
//! `109400(handle)`, `bb950(0, none)` (`eax` the handle), `a7a60` (`eax`)
//! and `10ace0` (`edx`) end it. Every callee is one guest call; the
//! kernel keeps no state.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use crate::callout::Callout;

/// The three registers the function saves: its frame below the entry's
/// `ESP`.
pub const FRAME_BYTES: u32 = 12;

/// The guest functions.
pub mod addr {
    pub const DELETE: u32 = 0x000b_8540;
    /// `ecx` the handle; `al` yes when the object is exempt from the report.
    pub const EXEMPT: u32 = 0x000b_9ce0;
    /// `eax` the handle; `al` yes when the object is reported.
    pub const REPORTED: u32 = 0x000b_9d20;
    /// `(handle, 1, 0, 0, 0)` on the stack.
    pub const REPORT: u32 = 0x000b_ef30;
    pub const MARK: u32 = 0x000b_8b70;
    /// `(handle)` on the stack, for type 6.
    pub const TYPE6: u32 = 0x0010_a250;
    /// `edi` the handle.
    pub const BODY: u32 = 0x000b_f090;
    /// `eax` the handle, `(link)` on the stack.
    pub const LINK: u32 = 0x0015_b220;
    /// `(handle)` on the stack.
    pub const UNLINK: u32 = 0x0010_9400;
    /// `eax` the handle, `(0, none)` on the stack.
    pub const WAKE: u32 = 0x000b_b950;
    /// `eax` the handle.
    pub const CELLS: u32 = 0x000a_7a60;
    /// `edx` the handle.
    pub const TAIL: u32 = 0x0010_ace0;
}
use addr::*;

const NONE: u32 = 0xffff_ffff;

/// Every guest function the delete calls.
pub const GUEST_CALLS: &[u32] = &[EXEMPT, REPORTED, REPORT, MARK, TYPE6, BODY, LINK, UNLINK, WAKE, CELLS, TAIL];

/// `0xb8540`; `entry` is the callee's `ESP` at its first instruction.
pub async fn delete<H: Callout>(h: &mut H, entry: u32, object: u32) {
    h.enter(entry.wrapping_sub(FRAME_BYTES));
    let header = h.header(Datum(object));
    let body = h.read_u32(header.wrapping_add(8));

    let exempt = h.call("delete exempt b9ce0", GuestCall::new(EXEMPT).ecx(object)).await;
    let mut report = exempt.eax & 0xff == 0;
    if report {
        let reported = h.call("delete reported b9d20", GuestCall::new(REPORTED).eax(object)).await;
        report = reported.eax & 0xff != 0;
    }
    if report {
        h.call("delete report bef30", GuestCall::new(REPORT).args([object, 1, 0, 0, 0])).await;
    }
    let flags = h.read_u8(header.wrapping_add(2));
    h.write_u8(header.wrapping_add(2), flags | 0x10);
    h.call("delete mark b8b70", GuestCall::new(MARK).esi(object)).await;
    // `shl eax, cl` with `cl` the type: `test al, 40h` is type 6.
    let kind = h.read_u8(header.wrapping_add(3));
    if (1u32 << (kind & 31)) & 0x40 != 0 {
        h.call("delete type 6 10a250", GuestCall::new(TYPE6).args([object])).await;
    }
    h.call("delete body bf090", GuestCall::new(BODY).edi(object)).await;
    h.write_u8(body.wrapping_add(0xab), 0xff);
    h.write_u16(body.wrapping_add(0xa8), 0xffff);
    h.write_u32(body.wrapping_add(0xa4), NONE);
    let link = h.read_u8(body.wrapping_add(0xaf));
    if link != 0xff {
        // Retail's `movsx` (`0x000b85cd`); the release reads the low byte
        // back as the entry, so entries past 127 come back whole
        // (`engine::game_shared::netgame::release`).
        h.call("delete link 15b220", GuestCall::new(LINK).eax(object).args([link as i8 as i32 as u32])).await;
    }
    h.call("delete unlink 109400", GuestCall::new(UNLINK).args([object])).await;
    h.call("delete wake bb950", GuestCall::new(WAKE).eax(object).args([0, NONE])).await;
    h.call("delete cells a7a60", GuestCall::new(CELLS).eax(object)).await;
    h.call("delete tail 10ace0", GuestCall::new(TAIL).edx(object)).await;
}
