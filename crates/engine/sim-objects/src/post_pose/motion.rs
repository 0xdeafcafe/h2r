//! The live motion `bd090` reads for an object with replicated motion,
//! transcribed from the retail functions:
//!
//! | Function | In | Out |
//! |---|---|---|
//! | `a9820` the query ([`query`]) | `ecx` object; stack: record; `ret 4` | `al` |
//! | `a98b0` the position ([`position`]) | `ecx` object, `esi` out; `ret` | `al` |
//! | `a9940` the basis ([`basis`]) | `ecx` object, `esi` up out, `edi` forward out; `ret` | `al` |
//!
//! The query answers only in the simulation modes 4 and 5 (`[[4cf77c] +
//! 8]`), for an object whose body names a motion record (`+d4`, not -1)
//! that is live (`[[4cf77c] + 4] + 20 * (index & 3ff)`, byte `+20b2`):
//! then the record's class (`[[4cf784] + 4 + 4 * i16 [+20b0]]`) fills the
//! caller's record through its `+88` virtual call (`thiscall`, stack: the
//! record's words `+20c4` and `+20c8`, the out record; `ret c`), and `al` is
//! 1 when the call answers non-zero. Else `al` is 0.
//!
//! The position and the basis are false at once for an attached object
//! (body `+14` set) or one without motion (`+d8` bit 0 clear). Else they
//! zero a ten-word record in their frame (`sub esp, 28; push ebx`: `S` the
//! `ESP` after, the record at `S+4`) and query it; when the query answers
//! and the record's flags (`+0`) have bit 0 (the position) or bit 1 (the
//! basis) set, they copy its words `+4` (position) or `+10` (up) and `+1c`
//! (forward) out.
//!
//! The one guest call is the class's virtual call, made at retail's `ESP`
//! with retail's registers; the class belongs to the simulation's entity
//! types, not to this subsystem.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::{NONE, sx16};
use crate::callout::Callout;
use crate::fields::Fields;
use crate::object_core::ObjectCore;

guest_layout::layout! {
    /// The motion state at [`STATE`].
    pub struct State: 0xc {
        /// The records.
        RECORDS records @ 0x04: u32,
        /// The simulation mode.
        MODE mode @ 0x08: u32,
    }
}

guest_layout::layout! {
    /// A motion record, `20` bytes from `RECORDS + (index << 5) + 20ac`.
    pub struct Record: 0x20 {
        /// The flag bits: position, basis.
        FLAGS flags @ 0x00: u8,
        /// The record class, an index into [`CLASSES`].
        CLASS class @ 0x04: u16,
        FIRST first @ 0x18: u32,
        SECOND second @ 0x1c: u32,
    }
}

guest_layout::layout! {
    /// A record class's virtual table.
    pub struct ClassTable: 0x8c {
        /// The query, `ret 8` of `a9820`.
        QUERY query @ 0x88: u32,
    }
}

guest_layout::layout! {
    /// The position query's frame at `S` (the record is `S+4`, ten words).
    pub struct Frame: 0x2c {
        /// The saved `ebx`.
        SAVED saved @ 0x00: u32,
        /// The record.
        RECORD record @ 0x04: [u32; 10],
        POSITION position @ 0x08: [u32; 3],
        UP up @ 0x14: [u32; 3],
        FORWARD forward @ 0x20: [u32; 3],
    }
}

/// The motion state: `+4` the records, `+8` the simulation mode.
pub const STATE: u32 = 0x004c_f77c;
/// The motion record classes, one word per class from `+4`.
pub const CLASSES: u32 = 0x004c_f784;
/// The return addresses of the position's and the basis' query calls.
pub const AFTER_POSITION_QUERY: u32 = 0x000a_9912;
pub const AFTER_BASIS_QUERY: u32 = 0x000a_99a2;
/// The record's flag bits.
const POSITION: u32 = 1;
const BASIS: u32 = 2;

/// The registers the query saves: `ebx` (pushed, `bl` cleared) and `esi`
/// (pushed around the virtual call).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Saved {
    pub ebx: u32,
    pub esi: u32,
}

/// `a9820`, entered at `entry` (the return address) with `ecx` `object`:
/// `eax` at its `ret 4`.
pub async fn query<H: Callout>(h: &mut H, entry: u32, object: u32, r: Saved) -> u32 {
    let state = h.read_u32(STATE);
    let mode = h.field(state, State::MODE);
    h.write_u32(entry.wrapping_sub(4), r.ebx);
    h.enter(entry.wrapping_sub(4));
    let ebx = r.ebx & !0xff;
    // `mov al, bl`: `bl` is 0.
    let no = |eax: u32| eax & !0xff;
    if mode != 4 && mode != 5 {
        return no(mode);
    }
    let body = h.body(Datum(object & 0xffff));
    let motion = h.field(body, ObjectCore::ENTITY);
    if motion == NONE {
        return no(motion);
    }
    let base = ((motion & 0x3ff) << 5).wrapping_add(h.field(state, State::RECORDS));
    let live = h.read_u8(base.wrapping_add(0x20b2));
    let record = base.wrapping_add(0x20ac);
    if live == 0 {
        return no(record);
    }
    let class = sx16(h.field(record, Record::CLASS));
    let this = h.read_u32(h.read_u32(CLASSES).wrapping_add(class.wrapping_mul(4)).wrapping_add(4));
    let table = h.read_u32(this);
    let out = h.read_u32(entry.wrapping_add(4));
    h.write_u32(entry.wrapping_sub(8), r.esi);
    h.enter(entry.wrapping_sub(8));
    let (first, second) = (h.field(record, Record::FIRST), h.field(record, Record::SECOND));
    let target = h.field(table, ClassTable::QUERY);
    let c = GuestCall::new(target).eax(first).ecx(this).edx(table).ebx(ebx).esi(second).args([first, second, out]);
    let eax = h.call("motion query: the record class's +88 (a9820)", c).await.eax;
    if eax as u8 != 0 { (eax & !0xff) | 1 } else { no(eax) }
}

/// The registers the position and the basis read or save.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct In {
    pub object: u32,
    pub ebx: u32,
    /// The out (the position, or the basis' up).
    pub esi: u32,
    /// The basis' forward out.
    pub edi: u32,
}

/// `S`, `ESP` after `sub esp, 28; push ebx`, for the entry `ESP` `entry`.
pub fn frame(entry: u32) -> u32 {
    entry.wrapping_sub(0x2c)
}

/// `a98b0`, entered at `entry`: `eax` at its `ret`.
pub async fn position<H: Callout>(h: &mut H, entry: u32, r: In) -> u32 {
    let s = match queried(h, entry, r, POSITION, AFTER_POSITION_QUERY).await {
        Answer::Record(s) => s,
        Answer::No(eax) => return eax & !0xff,
    };
        let v = h.field(s, Frame::POSITION);
    for (k, &w) in v.iter().enumerate() {
        h.write_u32(r.esi.wrapping_add(4 * k as u32), w);
    }
    (v[0] & !0xff) | 1
}

/// `a9940`, entered at `entry`: `eax` at its `ret`.
pub async fn basis<H: Callout>(h: &mut H, entry: u32, r: In) -> u32 {
    let s = match queried(h, entry, r, BASIS, AFTER_BASIS_QUERY).await {
        Answer::Record(s) => s,
        Answer::No(eax) => return eax & !0xff,
    };
        let forward = h.field(s, Frame::FORWARD);
    h.write_u32(r.edi, forward[0]);
    let up0 = h.element(s, Frame::UP, 0);
    h.write_u32(r.edi.wrapping_add(4), forward[1]);
    let up1 = h.element(s, Frame::UP, 1);
    h.write_u32(r.edi.wrapping_add(8), forward[2]);
    let up2 = h.element(s, Frame::UP, 2);
    h.write_u32(r.esi, up0);
    h.write_u32(r.esi.wrapping_add(4), up1);
    h.write_u32(r.esi.wrapping_add(8), up2);
    (up0 & !0xff) | 1
}

/// How far a position or basis call got.
enum Answer {
    /// False, with `eax` as retail leaves it before `mov al, bl` (`bl`
    /// 0).
    No(u32),
    /// The query answered and the record has the bit: the frame `S`.
    Record(u32),
}

/// The shared head of `a98b0` and `a9940`, up to the record's bit test.
async fn queried<H: Callout>(h: &mut H, entry: u32, r: In, bit: u32, after: u32) -> Answer {
    let s = frame(entry);
    let l = move |o: u32| s.wrapping_add(o);
    let body = h.body(Datum(r.object & 0xffff));
    let attached = h.field(body, ObjectCore::PARENT).0;
    h.set_field(s, Frame::SAVED, r.ebx);
    h.enter(s);
    if attached != NONE || h.field(body, ObjectCore::REPLICATION) & 1 == 0 {
        return Answer::No(body);
    }
    for k in 0..10 {
        h.set_element(s, Frame::RECORD, k, 0);
    }
    // `push edx` (the record), the call's return address.
    h.write_u32(s.wrapping_sub(4), l(Frame::RECORD.offset));
    h.write_u32(s.wrapping_sub(8), after);
    let eax = query(h, s.wrapping_sub(8), r.object, Saved { ebx: 0, esi: r.esi }).await;
    h.enter(s);
    if eax as u8 == 0 || u32::from(h.field(l(Frame::RECORD.offset), Record::FLAGS)) & bit == 0 {
        return Answer::No(eax);
    }
    Answer::Record(s)
}

