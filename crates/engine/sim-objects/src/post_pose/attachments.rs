//! `bef30 (object, lights, lists, recurse, keep)`; `ret 14`: the attachment
//! refresh, transcribed from
//! retail's function. `bc820` passes `(object, 1, 1, 0, 0)`.
//!
//! The frame is four saved registers (`S` is `entry - 10`), the arguments
//! at `entry + 4` on. Per object:
//!
//! 1. Being removed ends it: `b9ce0(ecx object)` when `keep` is 0, else a
//!    DELETE header (`+2` bit 4) or body `+04` bit 0.
//! 2. With body `+04` bit 4, each of the `(i16 [+11c]) >> 3` attachment
//!    records at `body + (i16 [+11e])` (8 bytes: a type byte, a light
//!    datum) whose type is 0 and datum set gets `c3220(eax light)` when
//!    `lights` and `c2d00(light)` when `lists`.
//! 3. With body `+04` bit 6, `c1720(object, lights, lists)`.
//! 4. The first child (`+10`) gets `bef30(child, lights, lists, 1, 1)`
//!    (a guest call, the hook re-entering the typed entry).
//! 5. With `recurse`, the next sibling (`+0c`), until none, by
//!    overwriting the object argument and looping.
//!
//! The child call's last word is retail's `edx` with its low byte set
//! (`setz dl`): the upper bytes are `[body+4] >> 6` as `befee` leaves
//! them, which `c1720` (when called) may have changed in retail; the
//! callee reads the byte. A negative record count (`(i16) >> 3` read
//! logically) would walk `2^29` records off the body: a gap, and no record
//! is walked.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::addr::*;
use super::{NONE, sx16};
use crate::callout::Callout;
use crate::fields::Fields;
use crate::object_core::ObjectCore;
use guest_layout::ObjectHeader;

/// Bytes of the frame below the entry's `ESP`: four saved registers.
pub const FRAME_BYTES: u32 = 0x10;

/// `bef30`. `entry_ebx` is `ebx` at entry: retail's child call passes it
/// with its low byte 0 (the "being removed" byte).
pub async fn attachments<H: Callout>(h: &mut H, entry: u32, entry_ebx: u32) {
    h.enter(entry.wrapping_sub(FRAME_BYTES));
    let arg = move |k: u32| entry.wrapping_add(4 + 4 * k);
    let ebx = entry_ebx & !0xff;
    loop {
        let object = h.read_u32(arg(0));
        let keep = h.read_u8(arg(4));
        let header = h.header(Datum(object));
        let body = h.field(header, ObjectHeader::BODY);
        if keep == 0 {
            let removing = h.call("attachments: removing b9ce0", GuestCall::new(REMOVING).ecx(object)).await.eax as u8;
            if removing != 0 {
                return;
            }
        } else if h.field(header, ObjectHeader::FLAGS) & guest_layout::object::header::DELETE != 0 || h.field(body, ObjectCore::BODY_FLAGS) as u8 & 1 != 0 {
            return;
        }
        if (h.field(body, ObjectCore::BODY_FLAGS) >> 4) & 1 != 0 {
            lights(h, arg(1), arg(2), body).await;
        }
        let flags = h.field(body, ObjectCore::BODY_FLAGS);
        if (flags >> 6) & 1 != 0 {
            let (on, lists) = (h.read_u32(arg(1)), h.read_u32(arg(2)));
            h.call("attachments: object lights c1720", GuestCall::new(OBJECT_LIGHTS).args([object, on, lists])).await;
        }
        let child = h.field(body, ObjectCore::FIRST_CHILD).0;
        if child != NONE {
            let (on, lists) = (h.read_u32(arg(1)), h.read_u32(arg(2)));
            let kept = ((flags >> 6) & !0xff) | 1;
            h.call(
                "attachments: child bef30",
                GuestCall::new(ATTACHMENTS).ebx(ebx).args([child, on, lists, 1, kept]),
            )
            .await;
        }
        if h.read_u8(arg(3)) == 0 {
            return;
        }
        let next = h.field(body, ObjectCore::NEXT_SIBLING).0;
        if next == NONE {
            return;
        }
        h.write_u32(arg(0), next);
    }
}

/// `bef8f`..`befee`: the attachment records' lights.
async fn lights<H: Callout>(h: &mut H, on_at: u32, lists_at: u32, body: u32) {
    let count = (sx16(h.field(body, ObjectCore::ATTACHMENTS_SIZE) as u16) >> 3) as i32;
    if count <= 0 {
        return;
    }
    if count > 0x0fff {
        logging::gap!((), "attachments bef30: a negative attachment count at body {body:#x}");
        return;
    }
    let records = sx16(h.field(body, ObjectCore::ATTACHMENTS_OFFSET) as u16).wrapping_add(body);
    for k in 0..count as u32 {
        let record = records.wrapping_add(8 * k);
        if h.read_u8(record) != 0 || h.read_u32(record.wrapping_add(4)) == NONE {
            continue;
        }
        if h.read_u8(on_at) != 0 {
            let light = h.read_u32(record.wrapping_add(4));
            h.call("attachments: light unlink c3220", GuestCall::new(LIGHT_UNLINK).eax(light)).await;
        }
        if h.read_u8(lists_at) != 0 {
            let light = h.read_u32(record.wrapping_add(4));
            h.call("attachments: light link c2d00", GuestCall::new(LIGHT_LINK).args([light])).await;
        }
    }
}
