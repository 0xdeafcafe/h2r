//! `0x001c3a40`: the Havok dispatcher's agent registrations, whole. The
//! table is the dispatcher `T`, in `esi`; the entry returns with a plain
//! `ret`.
//!
//! Its closure is in Rust here: the registrars the root calls
//! ([`GROUP_OPS`]), the debug group `0x2daf00`, and the dispatcher's
//! register (`0x2e5d50`), table fill (`0x2e5a90`), default fill
//! (`0x2e5990`), alternate type (`0x2e5e70`, `0x2e6190`) and alternate
//! mask (`0x2e5ce0`). The one guest call left is the array growth
//! ([`GROW`]).
//!
//! The dispatcher:
//!
//! | `T +` | Contents |
//! |---|---|
//! | `0x008` | the default table's word for a pair with no registration |
//! | `0x10c` | a mask word per type |
//! | `0x18c` | four 32x32 tables of function addresses, `0x1000` apart |
//! | `0x418c` | 32x32 entries of 3 bytes: the pair registered, and its alternate level |
//! | `0x4d8c` | a byte: a registration has been made |
//! | `0x4d8d` | a byte: warn when a pair is registered over, kept per record |
//! | `0x4d90` | array of alternates `(alternate, primary)`, 8 bytes |
//! | `0x4d9c` | array of registrations `(a, b, warn, functions)`, `0x1c` bytes |
//!
//! Retail's warning formats a line into a stack buffer and drops it
//! (`0x2e6220`, `0x2d8ca0`), so nothing here stands for it. `eax`, `ecx`,
//! `edx` and the flags are scratch at the return: the one caller,
//! `0x1c2d40`, loads each before reading it.

use guest_layout::entry::{Cx, EntryError, EntryFuture, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};

use crate::havok_world_build::{GROUP_OPS, GROUPS_ENTRY, Op};

pub const ENTRY: u32 = GROUPS_ENTRY;
/// The array growth: cdecl `(array, stride)`.
pub const GROW: u32 = 0x002d_91d0;
pub const GUEST_CALLS: &[u32] = &[GROW];

/// The function a pair with no registration gets.
const NONE: u32 = 0x0017_5f40;
/// The debug byte that adds the group `0x2daf00`, and what that group
/// stores besides its registrations.
const DEBUG: u32 = 0x0047_f06f;
const DEBUG_HOOK: (u32, u32) = (0x0046_1f0c, 0x002d_aec0);
const WILDCARD: u32 = u32::MAX;

const MASKS: u32 = 0x10c;
const TABLES: u32 = 0x18c;
const PAIRS: u32 = 0x418c;
const REGISTERED: u32 = 0x4d8c;
const WARN: u32 = 0x4d8d;
const ALTERNATES: u32 = 0x4d90;
const RECORDS: u32 = 0x4d9c;
const ALTERNATE_BYTES: u32 = 8;
const RECORD_BYTES: u32 = 0x1c;

/// One `0x2e5d50` call: the two types and the four functions.
type Reg = (u32, u32, [u32; 4]);
const ANY: u32 = WILDCARD;

/// The alternates `0x2e6190` adds, `(alternate, primary)`.
const STANDARD_ALTERNATES: [(u32, u32); 12] = [
    (4, 1),
    (5, 1),
    (6, 1),
    (7, 1),
    (8, 1),
    (0x17, 1),
    (0xb, 2),
    (0xa, 2),
    (0x13, 3),
    (1, 0x10),
    (0x12, 0xd),
    (0xe, 0xd),
];
const STANDARD: u32 = 0x002e_6190;

/// The debug group's registrations (`0x2daf00`).
const DEBUG_GROUP: &[Reg] = &{
    const F: [u32; 4] = [0x2dae40, 0x2ee500, 0x2ee8b0, 0x2fe830];
    [(0x17, 1, F), (1, 0x17, F), (0x17, 0x17, F)]
};

/// Each registrar of [`GROUP_OPS`] and its registrations, in order.
#[rustfmt::skip]
const REGISTRARS: &[(u32, &[Reg])] = &[
    (0x2e6cd0, &[(ANY, 0x14, [0x2e6c60, 0x2e6780, 0x2e67e0, 0x2e6a20]), (0x14, ANY, [0x2e66e0, 0x2e64a0, 0x2e6560, 0x2e6620])]),
    (0x2e7d10, &[(ANY, 0x11, [0x2e7ca0, 0x2e7850, 0x2e78b0, 0x2e7ab0]), (0x11, ANY, [0x2e6e30, 0x2e7710, 0x2e7510, 0x2e71f0])]),
    (0x2e9030, &[(ANY, 9, [0x2e8fc0, 0x2e8880, 0x2e88e0, 0x2e8940]), (9, ANY, [0x2e8e00, 0x2e86e0, 0x2e80a0, 0x2e83c0])]),
    (0x2eb540, &[(3, ANY, [0x2eb4e0, 0x2eb1d0, 0x2eb290, 0x2eb2f0]), (ANY, 3, [0x2e9620, 0x2ead90, 0x2ea940, 0x2ea640])]),
    (0x2ebbb0, &[
        (0x13, ANY, [0x2eb4e0, 0x2eb5b0, 0x2eb610, 0x2eb7d0]),
        (ANY, 0x13, [0x2e9620, 0x2ead90, 0x2ea940, 0x2eb670]),
        (0x13, 0x13, [0x2ebaf0, 0x2ead90, 0x2ea940, 0x2eb670]),
    ]),
    (0x2ecbf0, &[(ANY, 2, [0x2ecb80, 0x2ec310, 0x2ec370, 0x2ec580]), (2, ANY, [0x2ec9c0, 0x2ec200, 0x2ebe40, 0x2ec020])]),
    (0x2ed700, &[(ANY, 0x15, [0x2ed5d0, 0x2ed0b0, 0x2ed110, 0x2ed2a0]), (0x15, ANY, [0x2ed170, 0x2ecfa0, 0x2ece90, 0x2ecd80])]),
    (0x2ed9b0, &[(0x16, ANY, [0x2ed8b0, 0x2ed7d0, NONE, NONE]), (ANY, 0x16, [0x2ed8b0, 0x2ed7d0, NONE, NONE])]),
    (0x2ee240, &[(0xa, ANY, [0x2ee010, 0x2ec200, 0x2ebe40, 0x2ec020]), (ANY, 0xa, [0x2ee1d0, 0x2ec310, 0x2ec370, 0x2ec580])]),
    (0x2eee90, &[(1, 1, [0x2ee390, 0x2ee500, 0x2ee8b0, 0x2fe830])]),
    (0x2ef900, &[(6, 6, [0x2ef2f0, 0x2ef7f0, 0x2ef5d0, 0x2fe830])]),
    (0x2efe20, &[(4, 4, [0x2ef970, 0x2efd50, 0x2efb10, 0x2fe830])]),
    (0x2f0e00, &[(7, 4, [0x2f00d0, 0x2f0b80, 0x2f0c40, 0x2f0ca0]), (4, 7, [0x2f00a0, 0x2f09b0, 0x2f0700, 0x2fe830])]),
    (0x2f1ab0, &[(5, 4, [0x2f0ef0, 0x2f1830, 0x2f18f0, 0x2f1950]), (4, 5, [0x2f0e70, 0x2f1690, 0x2f13e0, 0x2fe830])]),
    (0x2f2800, &[(6, 4, [0x2f1b50, 0x2f2580, 0x2f2640, 0x2f26a0]), (4, 6, [0x2f1b20, 0x2f23c0, 0x2f2130, 0x2fe830])]),
    (0x2f42b0, &[(7, 7, [0x2f28b0, 0x2f40e0, 0x2f3d00, 0x2fe830])]),
    (0x2f7a70, &[(5, 7, [0x2f43b0, 0x2f77f0, 0x2f78b0, 0x2f7910]), (7, 5, [0x2f42f0, 0x2f6db0, 0x2f5960, 0x2fe830])]),
    (0x2f8900, &[(5, 9, [0x2f7bb0, 0x2f8680, 0x2f8740, 0x2f87a0]), (9, 5, [0x2f7b20, 0x2f84a0, 0x2f8110, 0x2fe830])]),
    (0x2f96d0, &[(1, 0xc, [0x2f9660, NONE, 0x2f8e90, 0x2f8ef0]), (0xc, 1, [0x2f93e0, NONE, 0x2f8c20, 0x2fe830])]),
    (0x2faac0, &[(1, 0x14, [0x2f9bb0, 0x2fab70, 0x2fabf0, 0x2f9790]), (0x14, 1, [0x2fa070, 0x2f98d0, 0x2f9950, 0x2f99d0])]),
    (0x2fb9d0, &[(4, 0x14, [0x2fb0f0, 0x2fab70, 0x2fabf0, 0x2f9790]), (0x14, 4, [0x2fb970, 0x2fac70, 0x2facf0, 0x2fad70])]),
];

/// Every function address the entry stores, for the lift to keep. The
/// writes and this list read the same tables.
pub fn stored_addresses() -> std::collections::BTreeSet<u32> {
    REGISTRARS
        .iter()
        .flat_map(|&(_, regs)| regs)
        .chain(DEBUG_GROUP)
        .flat_map(|reg| reg.2)
        .chain([NONE, DEBUG_HOOK.1])
        .collect()
}

/// Where a registration's four words are: a registrar's stack block, or a
/// record being replayed, which the registration moves under itself.
#[derive(Clone, Copy)]
enum Funcs {
    Words([u32; 4]),
    At(u32),
}

impl Funcs {
    fn word(self, m: &dyn GuestMemory, i: u32) -> Result<u32, MemFault> {
        match self {
            Self::Words(words) => Ok(words[i as usize]),
            Self::At(at) => m.u32(at.wrapping_add(4 * i)),
        }
    }
}

/// The entry, for `implement_async`.
pub fn entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let t = cx.entry().esi;
        for op in GROUP_OPS {
            match op {
                Op::Head => alternate(&cx, t, 0x18, 1).await?,
                Op::Flag(warn) => cx.write(|m| m.set_u8(t.wrapping_add(WARN), warn))?,
                Op::Agent(STANDARD) => {
                    for (a, b) in STANDARD_ALTERNATES {
                        alternate(&cx, t, a, b).await?;
                    }
                }
                Op::Agent(registrar) => {
                    let &(_, regs) = REGISTRARS
                        .iter()
                        .find(|(at, _)| *at == registrar)
                        .expect("every registrar has its table");
                    for &(a, b, words) in regs {
                        register(&cx, t, a, b, Funcs::Words(words)).await?;
                    }
                }
            }
        }
        let debug = cx.read(|m| m.u8(DEBUG))?;
        if debug != 0 {
            for &(a, b, words) in DEBUG_GROUP {
                register(&cx, t, a, b, Funcs::Words(words)).await?;
            }
            cx.write(|m| m.set_u32(DEBUG_HOOK.0, DEBUG_HOOK.1))?;
        }
        Ok(Ret::new(u32::from(debug), 0))
    })
}

/// Grows the array at `array` when its count has reached its capacity.
async fn make_room(cx: &Cx, array: u32, stride: u32) -> Result<(), EntryError> {
    let full = cx.read(|m| {
        Ok::<_, MemFault>(
            m.u32(array.wrapping_add(4))? == m.u32(array.wrapping_add(8))? & 0x7fff_ffff,
        )
    })?;
    if full {
        cx.call(GuestCall::new(GROW).args([array, stride])).await?;
    }
    Ok(())
}

/// The array's next element, with the count raised past it.
fn append(m: &mut dyn GuestMemory, array: u32, stride: u32) -> Result<u32, MemFault> {
    let count = m.u32(array.wrapping_add(4))?;
    let data = m.u32(array)?;
    m.set_u32(array.wrapping_add(4), count.wrapping_add(1))?;
    Ok(data.wrapping_add(count.wrapping_mul(stride)))
}

/// Removes every element of `array` whose first two words are `key`,
/// moving the later ones down a word at a time.
fn remove(
    m: &mut dyn GuestMemory,
    array: u32,
    stride: u32,
    key: (u32, u32),
) -> Result<(), MemFault> {
    let count = array.wrapping_add(4);
    let element = |m: &dyn GuestMemory, i: i32| {
        Ok::<_, MemFault>(m.u32(array)?.wrapping_add((i as u32).wrapping_mul(stride)))
    };
    let mut i = 0;
    while i < m.u32(count)? as i32 {
        let at = element(m, i)?;
        if m.u32(at)? == key.0 && m.u32(at.wrapping_add(4))? == key.1 {
            let left = m.u32(count)?.wrapping_sub(1);
            m.set_u32(count, left)?;
            let mut j = i;
            while j < m.u32(count)? as i32 {
                let to = element(m, j)?;
                for word in (0..stride).step_by(4) {
                    let v = m.u32(to.wrapping_add(stride + word))?;
                    m.set_u32(to.wrapping_add(word), v)?;
                }
                j += 1;
            }
            i -= 1;
        }
        i += 1;
    }
    Ok(())
}

/// `0x2e5d50`: records the registration, in place of one of the same
/// types, and fills the tables with it.
async fn register(cx: &Cx, t: u32, a: u32, b: u32, funcs: Funcs) -> Result<(), EntryError> {
    let records = t.wrapping_add(RECORDS);
    cx.write(|m| remove(m, records, RECORD_BYTES, (a, b)))?;
    make_room(cx, records, RECORD_BYTES).await?;
    cx.write(|m| {
        let record = append(m, records, RECORD_BYTES)?;
        m.set_u32(record, a)?;
        m.set_u32(record.wrapping_add(4), b)?;
        for i in 0..4 {
            let v = funcs.word(m, i)?;
            m.set_u32(record.wrapping_add(0xc + 4 * i), v)?;
        }
        let warn = m.u8(t.wrapping_add(WARN))?;
        m.set_u8(record.wrapping_add(8), warn)?;
        fill(m, t, funcs, (a, b), (a, b), 0)
    })?;
    Ok(())
}

/// `0x2e5a90`: the pair `(a, b)` and every pair its alternates stand for.
/// `registered` is the pair asked for, `depth` the alternates taken.
fn fill(
    m: &mut dyn GuestMemory,
    t: u32,
    funcs: Funcs,
    (a, b): (u32, u32),
    registered: (u32, u32),
    depth: u32,
) -> Result<(), MemFault> {
    m.set_u8(t.wrapping_add(REGISTERED), 1)?;
    let mut i = 0;
    while i < m.u32(t.wrapping_add(ALTERNATES + 4))? as i32 {
        let at = m
            .u32(t.wrapping_add(ALTERNATES))?
            .wrapping_add(ALTERNATE_BYTES * i as u32);
        let primary = m.u32(at.wrapping_add(4))?;
        if primary == a {
            let alternate = m.u32(at)?;
            fill(m, t, funcs, (alternate, b), registered, depth + 1)?;
        } else if primary == b {
            let alternate = m.u32(at)?;
            fill(m, t, funcs, (a, alternate), registered, depth + 1)?;
        }
        i += 1;
    }
    // A wildcard is every type from 1, one level further from the pair.
    let span = |ty: u32| {
        if ty == WILDCARD {
            (1, 32)
        } else {
            (ty as i32, (ty as i32).wrapping_add(1))
        }
    };
    let level = depth + u32::from(a == WILDCARD) + u32::from(b == WILDCARD);
    let (rows, columns) = (span(a), span(b));
    for row in rows.0..rows.1 {
        for column in columns.0..columns.1 {
            let cell = (row as u32).wrapping_mul(32).wrapping_add(column as u32);
            for k in 0..4 {
                let v = funcs.word(m, k)?;
                m.set_u32(
                    t.wrapping_add(TABLES + 0x1000 * k)
                        .wrapping_add(cell.wrapping_mul(4)),
                    v,
                )?;
            }
            let pair = t.wrapping_add(PAIRS).wrapping_add(cell.wrapping_mul(3));
            m.set_u8(pair.wrapping_add(1), registered.1 as u8)?;
            m.set_u8(pair.wrapping_add(2), level as u8)?;
            m.set_u8(pair, registered.0 as u8)?;
        }
    }
    Ok(())
}

/// `0x2e5990`: every pair back to no registration.
fn fill_defaults(m: &mut dyn GuestMemory, t: u32) -> Result<(), MemFault> {
    for cell in 0..32 * 32 {
        let first = m.u32(t.wrapping_add(8))?;
        for (k, v) in [first, NONE, NONE, NONE].into_iter().enumerate() {
            m.set_u32(t.wrapping_add(TABLES + 0x1000 * k as u32 + 4 * cell), v)?;
        }
        m.set_u8(t.wrapping_add(PAIRS + 3 * cell + 2), 0x64)?;
    }
    Ok(())
}

/// `0x2e5ce0`: `to` takes `from`'s mask, and so does every alternate of
/// `to`.
fn add_mask(m: &mut dyn GuestMemory, t: u32, to: u32, from: u32) -> Result<(), MemFault> {
    let mask = |ty: u32| t.wrapping_add(MASKS).wrapping_add(ty.wrapping_mul(4));
    let v = m.u32(mask(to))? | m.u32(mask(from))?;
    m.set_u32(mask(to), v)?;
    let mut i = 0;
    while i < m.u32(t.wrapping_add(ALTERNATES + 4))? as i32 {
        let at = m
            .u32(t.wrapping_add(ALTERNATES))?
            .wrapping_add(ALTERNATE_BYTES * i as u32);
        if m.u32(at.wrapping_add(4))? == to {
            let alternate = m.u32(at)?;
            add_mask(m, t, alternate, to)?;
        }
        i += 1;
    }
    Ok(())
}

/// `0x2e5e70`: `a` answers as `b` does. The registrations made so far are
/// replayed from cleared tables first.
async fn alternate(cx: &Cx, t: u32, a: u32, b: u32) -> Result<(), EntryError> {
    let records = t.wrapping_add(RECORDS);
    if cx.read(|m| m.u8(t.wrapping_add(REGISTERED)))? != 0 {
        let warn = cx.write(|m| {
            fill_defaults(m, t)?;
            m.u8(t.wrapping_add(WARN))
        })?;
        let mut i = 0;
        while i < cx.read(|m| m.u32(records.wrapping_add(4)))? as i32 {
            let (at, x, y) = cx.write(|m| {
                let at = m.u32(records)?.wrapping_add(RECORD_BYTES * i as u32);
                let warn = m.u8(at.wrapping_add(8))?;
                m.set_u8(t.wrapping_add(WARN), warn)?;
                Ok::<_, MemFault>((at, m.u32(at)?, m.u32(at.wrapping_add(4))?))
            })?;
            register(cx, t, x, y, Funcs::At(at.wrapping_add(0xc))).await?;
            i += 1;
        }
        cx.write(|m| m.set_u8(t.wrapping_add(WARN), warn))?;
    }
    let alternates = t.wrapping_add(ALTERNATES);
    cx.write(|m| {
        remove(m, alternates, ALTERNATE_BYTES, (a, b))?;
        add_mask(m, t, a, b)
    })?;
    make_room(cx, alternates, ALTERNATE_BYTES).await?;
    cx.write(|m| {
        let at = append(m, alternates, ALTERNATE_BYTES)?;
        m.set_u32(at, a)?;
        m.set_u32(at.wrapping_add(4), b)
    })?;
    Ok(())
}

#[cfg(test)]
mod tests;
