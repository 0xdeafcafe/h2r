//! The object delete group as typed kernels over a [`Callout`] host,
//! transcribed from `h2 disasm` (docs/engine/sim-objects/object-update.md,
//! "Walk callouts"):
//!
//! | Kernel | Function | ABI | Frame |
//! |---|---|---|---|
//! | [`delete`] | `0xb8540` `OBJECT_DELETE` | `(object: stack 0)`; `ret 4` | 12 bytes |
//! | [`delete_tree`] | `0xb83b0` `OBJECT_DELETE_TREE` | `(object: stack 0, top: stack 1)`; `ret 8` | 12 bytes |
//! | [`free_tree`] | `0xb8460` `OBJECT_FREE_TREE` | `(object: stack 0, top: stack 1)`; `ret 8` | 16 bytes |
//!
//! **The delete.** Unless `b9ce0` (`ecx` the handle) answers yes, a yes
//! from `b9d20` (`eax`) reports the object with `bef30(handle, 1, 0, 0,
//! 0)`. Then DELETE (`0x10`) is set on the header's flags (`+2`), `b8b70`
//! runs, `10a250(handle)` for type 6, and `bf090` (`edi` the handle). The
//! body's `+a4`, `+a8` and `+ab` become none; `15b220` (`eax` the handle,
//! the sign-extended `+af` on the stack) runs when `+af` is not `0xff`;
//! `109400(handle)`, `bb950(0, none)` (`eax` the handle), `a7a60` (`eax`)
//! and the script variable clear end it.
//!
//! **The delete tree.** [`delete`] on the object, then the eight delete
//! callbacks of the table at `0x468664` (`(object)`, `ret 4`), then each
//! child from body `+10` along `+0c`: in network mode 4 (`[game globals]
//! +0c`) a child with an owner (`+d4` not none) is kept, through `cc590`
//! (`eax` the child) for a biped or vehicle (type bits 3 of body `+aa`)
//! and `b9a90` (`ebx` the child) for the rest when it is attached (`+14`
//! not none), and left as it is when not; every other child is deleted by
//! the tree again. `top` is never read. `eax` is none at the end.
//!
//! **The free tree.** With `top` (the argument's low byte): `b9890` (`eax`)
//! when attached, `b7300` (`edx`), and `b87b0(handle)` when body `+4` bit 8
//! is set. Then widget deletion, `bee60` (`ebx`), each child from `+10`
//! along `+0c` by the free tree with `top` 0, `146bf0` around `1c37f0`
//! (`eax`) and `278f00` when the body's `+c0` bit 6 is set (read after
//! the children), `108bf0` (`ebx`) and `bc300(handle)`, whose `eax` the
//! free tree returns.
//!
//! Each remaining guest call runs at the original stack depth.
//! The kernels [`GuestMem::enter`] their frame before every call, so a
//! host whose `enter` sets the frame (rather than lowering it) calls each
//! callee exactly where retail does. The two trees call [`delete`] and
//! themselves directly, as Rust, at the `ESP` retail's `call` gives the
//! callee; the recursion is a stack of levels, not async recursion. The
//! kernels keep no state.

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, DatumHandle, GuestMemory, MemFault, ObjectHeader, Off, points};

use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::fields::Fields;
use crate::object_callouts::{CLIENT, GameGlobals};
use crate::object_core::ObjectCore;

pub mod function_variables;

/// Borrow the live data arrays for a synchronous operation. No borrow
/// spans a callout or a recursive tree walk.
pub trait DeleteHost: Callout {
    fn with_memory<T>(&mut self, f: impl FnOnce(&mut dyn GuestMemory) -> Result<T, MemFault>) -> T;
}

/// Release the widget payloads and list nodes in chain order. A liquid
/// pool can be absent or invalid during map disposal. Antenna and cloth
/// payloads always belong to their corresponding live pools.
fn widgets_delete(h: &mut impl DeleteHost, object: Datum) {
    use crate::object_storage::{OBJECT_STATE, STATE_ARRAYS};
    use guest_layout::datum::{DatumArray, layout};

    const FIRST_WIDGET: Off<Datum> = Off::new(0xdc);
    const LIQUID: usize = 2;

    let body = h.body(object);
    let mut widget = h.field(body, FIRST_WIDGET);
    if !widget.is_none() {
        h.with_memory(|m| {
            let mut list = DatumArray::at(m.u32(OBJECT_STATE.global)?);
            while !widget.is_none() {
                let data = m.u32(list.addr.wrapping_add(layout::DATA))?;
                let node = data.wrapping_add(u32::from(widget.index()) * OBJECT_STATE.array.element);
                // Both deletes may poison the released records.
                let next = Datum(m.u32(node.wrapping_add(8))?);
                let payload = DatumHandle(m.u32(node.wrapping_add(4))?);
                if !payload.is_none() {
                    let kind = usize::from(m.u16(node.wrapping_add(2))?);
                    let pool = m.u32(STATE_ARRAYS[kind].global)?;
                    if kind != LIQUID || (pool != 0 && m.u8(pool.wrapping_add(layout::VALID))? != 0) {
                        DatumArray::at(pool).delete(m, payload)?;
                    }
                    list = DatumArray::at(m.u32(OBJECT_STATE.global)?);
                }
                list.delete(m, DatumHandle(widget.raw()))?;
                widget = next;
            }
            Ok(())
        });
    }
    h.set_field(body, FIRST_WIDGET, Datum::NONE);
}

/// The three registers the delete saves: its frame below the entry's
/// `ESP`.
pub const FRAME_BYTES: u32 = 12;
/// The delete tree's frame: `ebx`, `esi`, `edi`.
pub const TREE_FRAME_BYTES: u32 = 12;
/// The free tree's frame: `ebx`, `ebp`, `esi`, `edi`.
pub const FREE_FRAME_BYTES: u32 = 16;

/// The guest functions.
pub mod callee {
    use guest_layout::points;

    pub const DELETE: u32 = points::OBJECT_DELETE.base;
    pub const DELETE_TREE: u32 = points::OBJECT_DELETE_TREE.base;
    pub const FREE_TREE: u32 = points::OBJECT_FREE_TREE.base;
    /// `ecx` the handle; `al` yes when the object is exempt from the report.
    pub const EXEMPT: u32 = 0x000b_9ce0;
    /// `eax` the handle; `al` yes when the object is reported.
    pub const REPORTED: u32 = 0x000b_9d20;
    /// `(handle, 1, 0, 0, 0)` on the stack, with the delete caller's `ebx`.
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

    /// `eax` the kept child: a biped or vehicle in network mode 4.
    pub const KEEP_UNIT: u32 = points::OBJECT_DELETE_KEEP_UNIT.base;
    /// `ebx` the kept child: any other attached one in network mode 4.
    pub const KEEP_ATTACHED: u32 = 0x000b_9a90;

    /// `eax` the handle, when attached.
    pub const DETACH: u32 = points::OBJECT_DETACH.base;
    /// `edx` the handle.
    pub const DEACTIVATE: u32 = points::OBJECT_DEACTIVATE.base;
    /// `(handle)` on the stack, when body `+4` bit 8 is set.
    pub const WORLD_OUT: u32 = 0x000b_87b0;
    /// `ebx` the handle: the object's effects end and its lights go.
    pub const EFFECTS: u32 = 0x000b_ee60;
    /// No arguments: the Havok pressure check.
    pub const PRESSURE: u32 = 0x0014_6bf0;
    /// `eax` the handle.
    pub const PHYSICS: u32 = 0x001c_37f0;
    /// No arguments: the Havok overflow handling.
    pub const OVERFLOW: u32 = 0x0027_8f00;
    /// `ebx` the handle.
    pub const TYPE_FREE: u32 = 0x0010_8bf0;
    /// `(handle)` on the stack.
    pub const BODY_FREE: u32 = points::OBJECT_BODY_FREE.base;
}
/// The guest globals.
pub mod global {
    /// The table of the eight delete callbacks, `(object)`, `ret 4`.
    pub const CALLBACK_TABLE: u32 = 0x0046_8664;
    /// What the table holds in the base image, in its order.
    pub const CALLBACKS: [u32; 8] =
        [0x000b_b880, 0x000c_1670, 0x001c_9f30, 0x0015_2cf0, 0x0016_651c, 0x0015_e7a0, 0x0020_95e0, 0x0017_b3c0];
}
use callee::*;
use global::*;

const NONE: u32 = 0xffff_ffff;
/// The header flag bit the delete sets.
const HEADER_DELETE: u8 = 0x10;

/// Every guest function the delete calls.
pub const GUEST_CALLS: &[u32] = &[EXEMPT, REPORTED, REPORT, MARK, TYPE6, BODY, LINK, UNLINK, WAKE, CELLS];

/// Every guest function the delete tree calls besides [`GUEST_CALLS`]: the
/// table's callbacks and the two network keeps.
pub const TREE_GUEST_CALLS: &[u32] = &[
    CALLBACKS[0],
    CALLBACKS[1],
    CALLBACKS[2],
    CALLBACKS[3],
    CALLBACKS[4],
    CALLBACKS[5],
    CALLBACKS[6],
    CALLBACKS[7],
    KEEP_UNIT,
    KEEP_ATTACHED,
];

/// Every guest function the free tree calls.
pub const FREE_GUEST_CALLS: &[u32] =
    &[DETACH, DEACTIVATE, WORLD_OUT, EFFECTS, PRESSURE, PHYSICS, OVERFLOW, TYPE_FREE, BODY_FREE];

fn body<H: GuestMem>(h: &H, object: u32) -> u32 {
    h.field(h.header(Datum(object)), ObjectHeader::BODY)
}

/// `entry` and `ebx` are the register values on entry to `0xb8540` (`esp` and
/// `ebx`). The report at `0xb8580` receives `ebx` unchanged. The result is
/// the final script variable scan result.
pub async fn delete<H: DeleteHost>(h: &mut H, entry: u32, object: u32, ebx: u32) -> u32 {
    h.enter(entry.wrapping_sub(FRAME_BYTES));
    let header = h.header(Datum(object));
    let body = h.field(header, ObjectHeader::BODY);

    let exempt = h.call("delete exempt b9ce0", GuestCall::new(EXEMPT).ecx(object)).await;
    let mut report = exempt.eax & 0xff == 0;
    if report {
        let reported = h.call("delete reported b9d20", GuestCall::new(REPORTED).eax(object)).await;
        report = reported.eax & 0xff != 0;
    }
    if report {
        let call = GuestCall::new(REPORT).ebx(ebx).args([object, 1, 0, 0, 0]);
        h.call("delete report bef30", call).await;
    }
    let flags = h.field(header, ObjectHeader::FLAGS);
    h.set_field(header, ObjectHeader::FLAGS, flags | HEADER_DELETE);
    h.call("delete mark b8b70", GuestCall::new(MARK).esi(object)).await;
    // `shl eax, cl` with `cl` the type: `test al, 40h` is type 6.
    let kind = h.field(header, ObjectHeader::KIND);
    if (1u32 << (kind & 31)) & 0x40 != 0 {
        h.call("delete type 6 10a250", GuestCall::new(TYPE6).args([object])).await;
    }
    h.call("delete body bf090", GuestCall::new(BODY).edi(object)).await;
    h.set_field(body, ObjectCore::SLOT_AB, 0xff);
    h.set_field(body, ObjectCore::SLOT_A8, 0xffff);
    h.set_field(body, ObjectCore::SLOT_A4, NONE);
    let link = h.field(body, ObjectCore::NETGAME_EQUIPMENT);
    if link != 0xff {
        // Retail's `movsx` (`0x000b85cd`); the release reads the low byte
        // back as the entry, so entries past 127 come back whole
        // (`engine::game_shared::netgame::release`).
        h.call("delete link 15b220", GuestCall::new(LINK).eax(object).args([link as i8 as i32 as u32])).await;
    }
    h.call("delete unlink 109400", GuestCall::new(UNLINK).args([object])).await;
    h.call("delete wake bb950", GuestCall::new(WAKE).eax(object).args([0, NONE])).await;
    let cells = h.call("delete cells a7a60", GuestCall::new(CELLS).eax(object)).await.eax;
    function_variables::clear_all(h, Datum(object)).unwrap_or(cells)
}

/// One caller of the trees waiting on its children: its frame, its object
/// (the free tree's tail reads it) and the next child it reads after the
/// current one returns (retail's `esi`).
struct Level {
    frame: u32,
    object: u32,
    next: u32,
}

/// `0xb83b0`; `entry` is the callee's `ESP` at its first instruction.
/// Always none (`eax` at its `ret`). A table callback outside
/// [`CALLBACKS`] is still called, as retail does, and named a gap.
pub async fn delete_tree<H: DeleteHost>(h: &mut H, entry: u32, object: u32) -> u32 {
    let mut levels: Vec<Level> = Vec::new();
    let (mut entry, mut object) = (entry, object);
    'enter: loop {
        let frame = entry.wrapping_sub(TREE_FRAME_BYTES);
        // `ebx`: the body, read before the delete.
        let parent = body(&*h, object);
        // `push edi; call b8540`.
        delete(h, frame.wrapping_sub(8), object, parent).await;
        for i in 0..8 {
            let target = h.read_u32(CALLBACK_TABLE + 4 * i);
            if !CALLBACKS.contains(&target) {
                logging::gap!((), "object delete tree b83b0: callback {i} is {target:#x}, not the base image's");
            }
            h.enter(frame);
            h.call("delete tree callback 468664", GuestCall::new(target).args([object])).await;
        }
        let mut level = Level { frame, object, next: h.field(parent, ObjectCore::FIRST_CHILD).0 };
        loop {
            while level.next != NONE {
                let child = level.next;
                let cbody = body(&*h, child);
                let globals = h.read_u32(points::GAME_GLOBALS.base);
                let mode = h.field(globals, GameGlobals::ROLE);
                level.next = h.field(cbody, ObjectCore::NEXT_SIBLING).0;
                if mode == CLIENT && h.field(cbody, ObjectCore::ENTITY) != NONE {
                    if h.field(cbody, ObjectCore::PARENT).0 != NONE {
                        let kind = h.field(cbody, ObjectCore::BODY_KIND);
                        h.enter(level.frame);
                        if (1u32 << (kind & 31)) & 3 != 0 {
                            h.call("delete tree keep unit cc590", GuestCall::new(KEEP_UNIT).eax(child)).await;
                        } else {
                            h.call("delete tree keep b9a90", GuestCall::new(KEEP_ATTACHED).ebx(child)).await;
                        }
                    }
                    continue;
                }
                // `push 0; push eax; call b83b0`.
                entry = level.frame.wrapping_sub(12);
                object = child;
                levels.push(level);
                continue 'enter;
            }
            match levels.pop() {
                Some(up) => level = up,
                None => return NONE,
            }
        }
    }
}

/// `0xb8460`; `entry` is the callee's `ESP` at its first instruction, `top`
/// the low byte of its second argument. The `eax` `bc300` leaves.
pub async fn free_tree<H: DeleteHost>(h: &mut H, entry: u32, object: u32, top: bool) -> u32 {
    let mut levels: Vec<Level> = Vec::new();
    let (mut entry, mut object, mut top) = (entry, object, top);
    'enter: loop {
        let frame = entry.wrapping_sub(FREE_FRAME_BYTES);
        // `esi`: the body, read once.
        let own = body(&*h, object);
        h.enter(frame);
        if top {
            if h.field(own, ObjectCore::PARENT).0 != NONE {
                h.call("free tree detach b9890", GuestCall::new(DETACH).eax(object)).await;
            }
            h.call("free tree deactivate b7300", GuestCall::new(DEACTIVATE).edx(object)).await;
            if (h.field(own, ObjectCore::BODY_FLAGS) >> 8) & 1 != 0 {
                h.call("free tree world out b87b0", GuestCall::new(WORLD_OUT).args([object])).await;
            }
        }
        widgets_delete(h, Datum(object));
        h.call("free tree effects bee60", GuestCall::new(EFFECTS).ebx(object)).await;
        let mut level = Level { frame, object, next: h.field(own, ObjectCore::FIRST_CHILD).0 };
        loop {
            if level.next != NONE {
                let child = level.next;
                level.next = h.field(body(&*h, child), ObjectCore::NEXT_SIBLING).0;
                // `push 0; push ecx; call b8460`.
                entry = level.frame.wrapping_sub(12);
                object = child;
                top = false;
                levels.push(level);
                continue 'enter;
            }
            let ret = free_tail(h, level.frame, level.object).await;
            match levels.pop() {
                Some(up) => level = up,
                None => return ret,
            }
        }
    }
}

/// `b84ed` to the `ret`: the body re-read through the header, its `+c0`
/// bit 6 kept across `1c37f0` (`bl`).
async fn free_tail<H: DeleteHost>(h: &mut H, frame: u32, object: u32) -> u32 {
    let held = (h.field(body(&*h, object), ObjectCore::PHYSICS_FLAGS) >> 6) & 1 != 0;
    // `ebx` is the handle (`0xb84b5`) with the bit in `bl`; `146bf0` saves it
    // and writes `bl` before it reads it, and the live-in table lists it.
    let bl = (object & !0xff) | 1;
    h.enter(frame);
    if held {
        h.call("free tree pressure 146bf0", GuestCall::new(PRESSURE).ebx(bl)).await;
    }
    h.call("free tree physics 1c37f0", GuestCall::new(PHYSICS).eax(object)).await;
    if held {
        h.call("free tree overflow 278f00", GuestCall::new(OVERFLOW)).await;
        h.call("free tree pressure 146bf0", GuestCall::new(PRESSURE).ebx(bl)).await;
    }
    h.call("free tree type free 108bf0", GuestCall::new(TYPE_FREE).ebx(object)).await;
    h.call("free tree body free bc300", GuestCall::new(BODY_FREE).args([object])).await.eax
}
