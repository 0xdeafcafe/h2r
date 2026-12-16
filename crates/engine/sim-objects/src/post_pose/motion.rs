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
    let mode = h.read_u32(state.wrapping_add(8));
    h.write_u32(entry.wrapping_sub(4), r.ebx);
    h.enter(entry.wrapping_sub(4));
    let ebx = r.ebx & !0xff;
    // `mov al, bl`: `bl` is 0.
    let no = |eax: u32| eax & !0xff;
    if mode != 4 && mode != 5 {
        return no(mode);
    }
    let body = h.body(Datum(object & 0xffff));
    let motion = h.read_u32(body.wrapping_add(0xd4));
    if motion == NONE {
        return no(motion);
    }
    let base = ((motion & 0x3ff) << 5).wrapping_add(h.read_u32(state.wrapping_add(4)));
    let live = h.read_u8(base.wrapping_add(0x20b2));
    let record = base.wrapping_add(0x20ac);
    if live == 0 {
        return no(record);
    }
    let class = sx16(h.read_u16(record.wrapping_add(4)));
    let this = h.read_u32(h.read_u32(CLASSES).wrapping_add(class.wrapping_mul(4)).wrapping_add(4));
    let table = h.read_u32(this);
    let out = h.read_u32(entry.wrapping_add(4));
    h.write_u32(entry.wrapping_sub(8), r.esi);
    h.enter(entry.wrapping_sub(8));
    let (first, second) = (h.read_u32(record.wrapping_add(0x18)), h.read_u32(record.wrapping_add(0x1c)));
    let target = h.read_u32(table.wrapping_add(0x88));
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
    let l = move |o: u32| s.wrapping_add(o);
    let v = [h.read_u32(l(8)), h.read_u32(l(0xc)), h.read_u32(l(0x10))];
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
    let l = move |o: u32| s.wrapping_add(o);
    let forward = [h.read_u32(l(0x20)), h.read_u32(l(0x24)), h.read_u32(l(0x28))];
    h.write_u32(r.edi, forward[0]);
    let up0 = h.read_u32(l(0x14));
    h.write_u32(r.edi.wrapping_add(4), forward[1]);
    let up1 = h.read_u32(l(0x18));
    h.write_u32(r.edi.wrapping_add(8), forward[2]);
    let up2 = h.read_u32(l(0x1c));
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
    let attached = h.read_u32(body.wrapping_add(0x14));
    h.write_u32(s, r.ebx);
    h.enter(s);
    if attached != NONE || h.read_u8(body.wrapping_add(0xd8)) & 1 == 0 {
        return Answer::No(body);
    }
    for k in 0..10 {
        h.write_u32(l(4 + 4 * k), 0);
    }
    // `push edx` (the record), the call's return address.
    h.write_u32(s.wrapping_sub(4), l(4));
    h.write_u32(s.wrapping_sub(8), after);
    let eax = query(h, s.wrapping_sub(8), r.object, Saved { ebx: 0, esi: r.esi }).await;
    h.enter(s);
    if eax as u8 == 0 || u32::from(h.read_u8(l(4))) & bit == 0 {
        return Answer::No(eax);
    }
    Answer::Record(s)
}

