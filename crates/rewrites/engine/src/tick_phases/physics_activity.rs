//! Tick phase 14, `0x2268e0` (`game_save_update` in the driver's table),
//! in Rust: the physics activity pool `[0x51ebfc]`. Each of its `0xa0`-byte
//! entries stands for a physics component (`[0x51e9b8]`, `0xa0` bytes,
//! entry `+0x24`); the phase updates the entries whose component is awake,
//! counts idle time on the rest and releases those idle long enough, keeps
//! each entry's squared distance to the nearest player, and ranks the live
//! entries by it.
//!
//! The guest body (`0x2268e0..0x226a5f`, then a tail jump to `0x227280`).
//! `P` is `[0x51ebfc]`, read once; `e` the entry, `h` its handle (salt
//! `<< 16 | index`), `c` its component; "linked" is any of `e+0x30`,
//! `+0x34`, `+0x38`, `+0x3c` not `-1`:
//!
//! | Step | Guest | Calls |
//! |---|---|---|
//! | 1 | the pool refresh | `226ce0` |
//! | 2 | each live entry of `P`, in index order: | |
//! | 2a | `(u16) e+8` set and `c` awake (`1d1c10`): `e+0xa` = 0, the update, then the distance | `228770(h)`, `edi` = `e` |
//! | 2b | else `(i8) e+0xa` gains 1, at most `0x7e`; unlinked with `e+0x94` = -1: release | `2266a0(h)` |
//! | 2c | unlinked: `[T+8] - e+0x94` over `fistp((f32)(i16)[T+2] * [0x45dc5c])` ticks: release | `2266a0(h)` |
//! | 2d | else `(f32)(i8) e+0xa * [T+4]` (`T` the game time) under `[0x45dc5c]` or unordered: the distance; over: release | `2266a0(h)` |
//! | 2e | the distance: `e+4` = the nearest player's squared distance to `e+0x68` (`22a560(kind (i8) e+0xc)`), times `[0x43ff08]` when linked | |
//! | 3 | the merge pass | `226f80` |
//! | 4 | `227280`: the live handles into `0x50213c` in index order; more than one: sorted, nearest first (`13de30` with `227350`); each entry's `+3` = its rank; `[0x502138]` = count - 1, or -1 | |
//!
//! `1d1c10` (`esi` = component): any of its `[c+0x74]` `0x60`-byte rows at
//! `[c+0x70]` whose body (`+0x40`) has a record (`+0x44`) with byte `+0x29`
//! set (`30bc40`). `22a560(kind)` (`ebx` = point): the least squared
//! distance, from `[0x44a36c]`, over the live players (`[0x4e8c24]`) with a
//! view (`(u16) +0x28` not `0xffff`): the view's position is
//! `0x4e9bd4 + 0x358 * view + 0xb8`, or address 0 when `(u16) [0x4686c4]`
//! is `0xffff`. Its kind indexes a four-entry jump table whose entries are
//! the same code; a kind past it is a named panic.
//!
//! The four callees that build Havok records on their frames (`226ce0`,
//! `226f80`) or take entries in and out of the world (`228770`, `2266a0`)
//! stay guest calls ([`GUEST_CALLS`]). The SSE arithmetic is the `simd`
//! crate's, under a masked MXCSR; its sticky flags are not written back.

use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

use super::fpu::fistp_f32;

/// The phase's guest entry.
pub const ENTRY: u32 = 0x0022_68e0;
/// The activity pool's pointer.
pub const POOL: u32 = 0x0051_ebfc;
/// The physics components' pointer.
pub const COMPONENTS: u32 = guest_layout::points::PHYSICS_COMPONENTS.base;
/// The players' pointer.
pub const PLAYERS: u32 = 0x004e_8c24;
/// The game time pointer: `+2` ticks a second (`i16`), `+4` the tick
/// length, `+8` the tick count.
pub const TIME: u32 = guest_layout::points::GAME_TIME.base;
/// The rank list and its last index.
pub const ORDER: u32 = 0x0050_213c;
pub const ORDER_LAST: u32 = 0x0050_2138;
/// The distance's start.
pub const FAR: u32 = 0x0044_a36c;
/// The distance's scale for a linked entry.
pub const LINKED_SCALE: u32 = 0x0043_ff08;
/// Seconds idle before an entry is released.
pub const IDLE: u32 = 0x0045_dc5c;
/// `(u16) 0xffff` here: the players' views sit at address 0.
pub const VIEW_GATE: u32 = 0x0046_86c4;
/// The players' views: `0x358` bytes each, the position at `+0xb8`.
pub const VIEWS: u32 = 0x004e_9bd4;

/// The pool refresh.
pub const REFRESH: u32 = 0x0022_6ce0;
/// An entry's update (`edi` = entry, the handle on the stack, `ret 4`).
pub const UPDATE: u32 = 0x0022_8770;
/// An entry's release (the handle on the stack, `ret 4`).
pub const RELEASE: u32 = 0x0022_66a0;
/// The merge pass.
pub const MERGE: u32 = 0x0022_6f80;
/// Every function the phase calls as a guest call.
pub const GUEST_CALLS: &[u32] = &[REFRESH, UPDATE, RELEASE, MERGE];

/// The guest's frame under its return address (`sub esp, 0x18`, four
/// pushes) and the return address's own slot.
const FRAME: u32 = 0x2c;
/// An entry's and a component's size.
const ENTRY_SIZE: u32 = 0xa0;
/// The masked MXCSR the game thread runs at.
const MXCSR: u32 = 0x1f80;

fn ss(op: fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>, a: u32, b: u32) -> u32 {
    let mut m = MXCSR;
    op(&mut m, u128::from(a), b).expect("masked SSE") as u32
}

fn add(a: u32, b: u32) -> u32 {
    ss(simd::addss, a, b)
}
fn sub(a: u32, b: u32) -> u32 {
    ss(simd::subss, a, b)
}
fn mul(a: u32, b: u32) -> u32 {
    ss(simd::mulss, a, b)
}
fn int_to_float(i: i32) -> u32 {
    let mut m = MXCSR;
    simd::cvtsi2ss(&mut m, 0, i as u32).expect("masked SSE") as u32
}
/// `comiss a, b` then `ja`: ordered and greater.
fn above(a: u32, b: u32) -> bool {
    let mut m = MXCSR;
    simd::comiss(&mut m, a, b).expect("masked SSE") & 0x41 == 0
}
/// `comiss a, b` then `jb`: less, or unordered.
fn below(a: u32, b: u32) -> bool {
    let mut m = MXCSR;
    simd::comiss(&mut m, a, b).expect("masked SSE") & 1 != 0
}

/// The scan every walk here makes: the next live index of the data array
/// `pool` after `from`.
fn next_live(m: &dyn GuestMemory, pool: u32, from: i32) -> Result<Option<i32>, MemFault> {
    let mut i = from.wrapping_add(1);
    if i < 0 {
        return Ok(None);
    }
    let count = m.i32(pool.wrapping_add(0x38))?;
    if i >= count {
        return Ok(None);
    }
    let bits = m.u32(pool.wrapping_add(0x48))?;
    loop {
        if m.u32(bits.wrapping_add(4 * (i >> 5) as u32))? & (1 << (i & 31)) != 0 {
            return Ok(Some(i));
        }
        i += 1;
        if i >= count {
            return Ok(None);
        }
    }
}

/// Element `i` of the data array `pool`.
fn element(m: &dyn GuestMemory, pool: u32, i: i32) -> Result<u32, MemFault> {
    let size = m.u32(pool.wrapping_add(0x24))?;
    Ok(size
        .wrapping_mul(i as u32)
        .wrapping_add(m.u32(pool.wrapping_add(0x44))?))
}

/// An element's handle: its salt over its index.
fn handle(m: &dyn GuestMemory, element: u32, i: i32) -> Result<u32, MemFault> {
    Ok((u32::from(m.u16(element)?) << 16) | i as u32)
}

/// `0x1d1c10`: whether component `c` has an awake body.
pub fn awake(m: &dyn GuestMemory, c: u32) -> Result<bool, MemFault> {
    if m.i32(c.wrapping_add(0x74))? <= 0 {
        return Ok(false);
    }
    let mut i = 0i32;
    let mut row = 0u32;
    loop {
        let rows = m.u32(c.wrapping_add(0x70))?;
        let body = m.u32(rows.wrapping_add(row).wrapping_add(0x40))?;
        // `0x30bc40`: the record's byte `+0x29`, 0 without a record.
        let record = m.u32(body.wrapping_add(0x44))?;
        if record != 0 && m.u8(record.wrapping_add(0x29))? != 0 {
            return Ok(true);
        }
        i += 1;
        row = row.wrapping_add(0x60);
        if i >= m.i32(c.wrapping_add(0x74))? {
            return Ok(false);
        }
    }
}

/// `0x22a560(kind)`, `ebx` = `point`: the nearest player's squared
/// distance, as `f32` bits.
pub fn nearest(m: &dyn GuestMemory, point: u32, kind: u32) -> Result<u32, MemFault> {
    if kind > 3 {
        panic!(
            "tick phase 14 (0x2268e0): 0x22a560 kind {kind:#x} is past its four-entry jump table"
        );
    }
    let mut least = m.u32(FAR)?;
    let players = m.u32(PLAYERS)?;
    let mut i = -1;
    while let Some(p) = next_live(m, players, i)? {
        i = p;
        let player = element(m, players, p)?;
        if player == 0 {
            break;
        }
        let view = m.u16(player.wrapping_add(0x28))?;
        if view == 0xffff {
            continue;
        }
        let view = view as i16 as i32;
        let at = if view != -1 && m.u16(VIEW_GATE)? != 0xffff {
            VIEWS
                .wrapping_add((view as u32).wrapping_mul(0x358))
                .wrapping_add(0xb8)
        } else {
            0
        };
        let (x, y, z) = (
            m.u32(at)?,
            m.u32(at.wrapping_add(4))?,
            m.u32(at.wrapping_add(8))?,
        );
        let dx = sub(x, m.u32(point)?);
        let dy = sub(y, m.u32(point.wrapping_add(4))?);
        let dz = sub(z, m.u32(point.wrapping_add(8))?);
        let xx = mul(dx, dx);
        let d = add(mul(dz, dz), xx);
        let d = add(d, mul(dy, dy));
        if !above(d, least) {
            least = d;
        }
    }
    Ok(least)
}

/// Whether entry `e` is linked: any of `+0x30..+0x3c` not -1.
fn linked(m: &dyn GuestMemory, e: u32) -> Result<bool, MemFault> {
    for o in [0x30, 0x34, 0x38, 0x3c] {
        if m.u32(e.wrapping_add(o))? != u32::MAX {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Step 2e: entry `e`'s distance.
pub fn distance(m: &mut dyn GuestMemory, e: u32) -> Result<(), MemFault> {
    let kind = m.u8(e.wrapping_add(0xc))? as i8 as i32 as u32;
    let d = nearest(m, e.wrapping_add(0x68), kind)?;
    let linked = linked(m, e)?;
    m.set_u32(e.wrapping_add(4), d)?;
    if linked {
        let scale = m.u32(LINKED_SCALE)?;
        m.set_u32(e.wrapping_add(4), mul(d, scale))?;
    }
    Ok(())
}

/// What step 2 does with one entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// No live entry is left.
    Done,
    /// Step 2a: `e+0xa` is cleared; the update, then the distance.
    Update {
        index: i32,
        entry: u32,
        handle: u32,
        component: u32,
    },
    /// Step 2d: the distance.
    Distance { index: i32, entry: u32 },
    /// The release.
    Release { index: i32, entry: u32, handle: u32 },
}

/// Step 2 for the next live entry of `pool` after `from`, up to its guest
/// call.
pub fn step(m: &mut dyn GuestMemory, pool: u32, from: i32) -> Result<Step, MemFault> {
    let Some(index) = next_live(m, pool, from)? else {
        return Ok(Step::Done);
    };
    let entry = element(m, pool, index)?;
    let handle = handle(m, entry, index)?;
    let components = m.u32(m.u32(COMPONENTS)?.wrapping_add(0x44))?;
    let component =
        components.wrapping_add((m.u32(entry.wrapping_add(0x24))? & 0xffff) * ENTRY_SIZE);
    if m.u16(entry.wrapping_add(8))? != 0 && awake(m, component)? {
        m.set_u8(entry.wrapping_add(0xa), 0)?;
        return Ok(Step::Update {
            index,
            entry,
            handle,
            component,
        });
    }
    let idle = (m.u8(entry.wrapping_add(0xa))? as i8 as i32 + 1).min(0x7e);
    m.set_u8(entry.wrapping_add(0xa), idle as u8)?;
    let release = Step::Release {
        index,
        entry,
        handle,
    };
    let time = if linked(m, entry)? {
        m.u32(TIME)?
    } else {
        let since = m.u32(entry.wrapping_add(0x94))?;
        if since == u32::MAX {
            return Ok(release);
        }
        let time = m.u32(TIME)?;
        let rate = m.u16(time.wrapping_add(2))? as i16 as i32;
        let now = m.u32(time.wrapping_add(8))?;
        let limit = fistp_f32(f32::from_bits(mul(int_to_float(rate), m.u32(IDLE)?)));
        if (now.wrapping_sub(m.u32(entry.wrapping_add(0x94))?) as i32) > limit {
            return Ok(release);
        }
        time
    };
    let idle = m.u8(entry.wrapping_add(0xa))? as i8 as i32;
    let seconds = mul(int_to_float(idle), m.u32(time.wrapping_add(4))?);
    if below(seconds, m.u32(IDLE)?) {
        Ok(Step::Distance { index, entry })
    } else {
        Ok(release)
    }
}

/// `0x227350(a, b)`: entry `a`'s distance over entry `b`'s.
fn farther(m: &dyn GuestMemory, a: u32, b: u32) -> Result<bool, MemFault> {
    let data = m.u32(m.u32(POOL)?.wrapping_add(0x44))?;
    let at = |h: u32| data.wrapping_add((h & 0xffff) * ENTRY_SIZE).wrapping_add(4);
    Ok(above(m.u32(at(a))?, m.u32(at(b))?))
}

/// `0x13e0e0`: the selection sort `0x13de30` uses for eight or fewer.
fn short_sort(
    a: &mut [u32],
    lo: usize,
    mut hi: usize,
    gt: &mut dyn FnMut(u32, u32) -> Result<bool, MemFault>,
) -> Result<(), MemFault> {
    while hi > lo {
        let mut max = lo;
        for p in lo + 1..=hi {
            if gt(a[p], a[max])? {
                max = p;
            }
        }
        a.swap(max, hi);
        hi -= 1;
    }
    Ok(())
}

/// `0x13de30`: the engine's quicksort (the CRT's, over a "greater"
/// predicate), its median the middle element, its stack explicit.
pub fn sort(
    a: &mut [u32],
    gt: &mut dyn FnMut(u32, u32) -> Result<bool, MemFault>,
) -> Result<(), MemFault> {
    if a.len() < 2 {
        return Ok(());
    }
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let (mut lo, mut hi) = (0usize, a.len() - 1);
    loop {
        let size = hi - lo + 1;
        let mut next = None;
        if size <= 8 {
            short_sort(a, lo, hi, gt)?;
        } else {
            a.swap(lo + size / 2, lo);
            let mut up = lo;
            let mut down = hi + 1;
            loop {
                loop {
                    up += 1;
                    if up > hi || gt(a[up], a[lo])? {
                        break;
                    }
                }
                loop {
                    down -= 1;
                    if down <= lo || gt(a[lo], a[down])? {
                        break;
                    }
                }
                if down < up {
                    break;
                }
                a.swap(up, down);
            }
            a.swap(lo, down);
            let left = down as isize - 1 - lo as isize;
            let right = hi as isize - up as isize;
            if left >= right {
                if lo + 1 < down {
                    stack.push((lo, down - 1));
                }
                if up < hi {
                    next = Some((up, hi));
                }
            } else {
                if up < hi {
                    stack.push((up, hi));
                }
                if lo + 1 < down {
                    next = Some((lo, down - 1));
                }
            }
        }
        match next.or_else(|| stack.pop()) {
            Some((l, h)) => (lo, hi) = (l, h),
            None => return Ok(()),
        }
    }
}

/// Step 4, `0x227280`: the ranks.
pub fn rank(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let pool = m.u32(POOL)?;
    let mut order = Vec::new();
    let mut i = -1;
    while let Some(p) = next_live(m, pool, i)? {
        i = p;
        let h = handle(m, element(m, pool, p)?, p)?;
        m.set_u32(ORDER.wrapping_add(4 * order.len() as u32), h)?;
        order.push(h);
    }
    if order.len() > 1 {
        let r: &dyn GuestMemory = &*m;
        let mut gt = |a: u32, b: u32| farther(r, a, b);
        sort(&mut order, &mut gt)?;
        for (k, h) in order.iter().enumerate() {
            m.set_u32(ORDER.wrapping_add(4 * k as u32), *h)?;
        }
    }
    let pool = m.u32(POOL)?;
    for k in 0..order.len() as u32 {
        let h = m.u32(ORDER.wrapping_add(4 * k))?;
        let data = m.u32(pool.wrapping_add(0x44))?;
        m.set_u8(
            (h & 0xffff)
                .wrapping_mul(ENTRY_SIZE)
                .wrapping_add(data)
                .wrapping_add(3),
            k as u8,
        )?;
    }
    m.set_u32(ORDER_LAST, (order.len() as u32).wrapping_sub(1))
}

/// The phase in the driver. `reserve` is the stack the driver keeps below
/// its entry; `EBX` (the record) is not read.
pub async fn run(cx: &Cx, reserve: u32, _record: u32) -> Result<(), EntryError> {
    let call = |target: u32| GuestCall::new(target).reserve(reserve.wrapping_add(FRAME));
    cx.call(call(REFRESH)).await?;
    let pool = cx.read(|m| m.u32(POOL))?;
    let mut from = -1;
    loop {
        match cx.write(|m| step(m, pool, from))? {
            Step::Done => break,
            Step::Update {
                index,
                entry,
                handle,
                component,
            } => {
                from = index;
                cx.call(
                    call(UPDATE)
                        .ebx(handle)
                        .esi(component)
                        .edi(entry)
                        .args([handle]),
                )
                .await?;
                cx.write(|m| distance(m, entry))?;
            }
            Step::Distance { index, entry } => {
                from = index;
                cx.write(|m| distance(m, entry))?;
            }
            Step::Release {
                index,
                entry,
                handle,
            } => {
                from = index;
                cx.call(
                    call(RELEASE)
                        .ebx(handle)
                        .esi(u32::MAX)
                        .edi(entry)
                        .args([handle]),
                )
                .await?;
            }
        }
    }
    cx.call(call(MERGE)).await?;
    cx.write(|m| rank(m))?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const P: u32 = 0x006c_0000;
    const BITS: u32 = 0x006c_0100;
    const DATA: u32 = 0x006c_1000;
    const C: u32 = 0x006c_8000;
    const CDATA: u32 = 0x006c_9000;
    const T: u32 = 0x006d_0000;
    const PL: u32 = 0x006d_1000;
    const PLDATA: u32 = 0x006d_2000;

    /// An empty pool: the refresh and the merge are the only calls, and
    /// the rank list is empty.
    pub(crate) fn idle(g: &mut FakeGuest) {
        g.put_u32(POOL, P)
            .put_u32(P + 0x24, ENTRY_SIZE)
            .put_u32(P + 0x44, DATA)
            .put_u32(P + 0x48, BITS);
        g.put_u32(ORDER_LAST, 0);
    }

    fn put_entry(g: &mut FakeGuest, i: u32, salt: u16) -> u32 {
        let e = DATA + i * ENTRY_SIZE;
        g.put_u16(e, salt);
        for o in [0x30, 0x34, 0x38, 0x3c, 0x94] {
            g.put_u32(e + o, u32::MAX);
        }
        let bits = g.u32(BITS).unwrap();
        g.put_u32(BITS, bits | (1 << i));
        g.put_u32(P + 0x38, (i + 1).max(g.u32(P + 0x38).unwrap()));
        e
    }

    /// A pool, a component array, a 30 Hz clock (idle 2 s), one player at
    /// view 0, the views gated on.
    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        idle(&mut g);
        g.map(DATA, 0x1000).map(CDATA, 0x1000).map(BITS, 4);
        g.put_u32(COMPONENTS, C).put_u32(C + 0x44, CDATA);
        g.put_u32(TIME, T)
            .put_u16(T + 2, 30)
            .put_f32(T + 4, 1.0 / 30.0)
            .put_u32(T + 8, 1000);
        g.put_f32(IDLE, 2.0)
            .put_f32(FAR, 1.0e9)
            .put_f32(LINKED_SCALE, 0.25);
        g.put_u32(PLAYERS, PL)
            .put_u32(PL + 0x24, 0x40)
            .put_u32(PL + 0x44, PLDATA)
            .put_u32(PL + 0x48, PL + 0x100);
        g.put_u32(PL + 0x38, 1)
            .put_u32(PL + 0x100, 1)
            .put_u16(PLDATA + 0x28, 0);
        g.put_u16(VIEW_GATE, 0);
        let view = VIEWS + 0xb8;
        g.put_f32(view, 1.0)
            .put_f32(view + 4, 2.0)
            .put_f32(view + 8, 3.0);
        g
    }

    #[test]
    fn the_sort_is_ascending_and_a_permutation() {
        for n in [0usize, 1, 2, 7, 8, 9, 30, 100] {
            let keys: Vec<u32> = (0..n as u32)
                .map(|k| k.wrapping_mul(2_654_435_761) % 17)
                .collect();
            let mut a: Vec<u32> = (0..n as u32).collect();
            let mut gt = |x: u32, y: u32| Ok::<bool, MemFault>(keys[x as usize] > keys[y as usize]);
            sort(&mut a, &mut gt).unwrap();
            let sorted: Vec<u32> = a.iter().map(|&i| keys[i as usize]).collect();
            assert!(sorted.windows(2).all(|w| w[0] <= w[1]), "{n}: {sorted:?}");
            let mut seen = a.clone();
            seen.sort();
            assert_eq!(seen, (0..n as u32).collect::<Vec<_>>());
        }
    }

    #[test]
    fn awake_reads_each_body_record() {
        let mut g = guest();
        let rows = 0x006e_0000;
        g.put_u32(C + 0x70, rows).put_u32(C + 0x74, 2);
        let (b0, b1, r1) = (0x006e_1000, 0x006e_1100, 0x006e_1200);
        g.put_u32(rows + 0x40, b0).put_u32(rows + 0x60 + 0x40, b1);
        g.put_u32(b0 + 0x44, 0)
            .put_u32(b1 + 0x44, r1)
            .put_u8(r1 + 0x29, 0);
        assert!(!awake(&g, C).unwrap());
        g.put_u8(r1 + 0x29, 1);
        assert!(awake(&g, C).unwrap());
        g.put_u32(C + 0x74, 1);
        assert!(!awake(&g, C).unwrap(), "only the first row counts");
        g.put_u32(C + 0x74, (-1i32) as u32);
        assert!(!awake(&g, C).unwrap());
    }

    #[test]
    fn nearest_is_the_least_squared_distance() {
        let mut g = guest();
        let pt = 0x006e_2000;
        g.put_f32(pt, 1.0).put_f32(pt + 4, 0.0).put_f32(pt + 8, 7.0);
        assert_eq!(
            f32::from_bits(nearest(&g, pt, 0).unwrap()),
            0.0 + 4.0 + 16.0
        );
        g.put_u16(PLDATA + 0x28, 0xffff);
        assert_eq!(
            f32::from_bits(nearest(&g, pt, 3).unwrap()),
            1.0e9,
            "no view: the start"
        );
    }

    #[test]
    #[should_panic(expected = "0x22a560 kind 0x4")]
    fn a_kind_past_the_table_is_named() {
        let _ = nearest(&guest(), 0, 4);
    }

    #[test]
    fn an_unlinked_entry_never_seen_is_released() {
        let mut g = guest();
        let e = put_entry(&mut g, 0, 0x1234);
        assert_eq!(
            step(&mut g, P, -1).unwrap(),
            Step::Release {
                index: 0,
                entry: e,
                handle: 0x1234_0000
            }
        );
        assert_eq!(g.u8(e + 0xa).unwrap(), 1, "the idle count still gains");
        assert_eq!(step(&mut g, P, 0).unwrap(), Step::Done);
    }

    #[test]
    fn idle_time_releases_after_two_seconds() {
        let mut g = guest();
        let e = put_entry(&mut g, 2, 7);
        g.put_u32(e + 0x30, 5);
        g.put_u8(e + 0xa, 58);
        assert_eq!(
            step(&mut g, P, -1).unwrap(),
            Step::Distance { index: 2, entry: e },
            "59 ticks"
        );
        assert_eq!(
            step(&mut g, P, -1).unwrap(),
            Step::Release {
                index: 2,
                entry: e,
                handle: (7 << 16) | 2
            },
            "60 ticks"
        );
        g.put_u8(e + 0xa, 0x7e);
        step(&mut g, P, -1).unwrap();
        assert_eq!(g.u8(e + 0xa).unwrap(), 0x7e, "the count stops at 0x7e");
    }

    #[test]
    fn an_unlinked_entry_waits_from_its_last_tick() {
        let mut g = guest();
        let e = put_entry(&mut g, 0, 1);
        g.put_u32(e + 0x94, 940);
        assert_eq!(
            step(&mut g, P, -1).unwrap(),
            Step::Distance { index: 0, entry: e },
            "60 ticks is not over 60"
        );
        g.put_u32(e + 0x94, 939);
        g.put_u8(e + 0xa, 0);
        assert!(matches!(step(&mut g, P, -1).unwrap(), Step::Release { .. }));
    }

    #[test]
    fn a_held_awake_entry_updates() {
        let mut g = guest();
        let e = put_entry(&mut g, 1, 9);
        g.put_u16(e + 8, 1).put_u8(e + 0xa, 30).put_u32(e + 0x24, 3);
        let c = CDATA + 3 * ENTRY_SIZE;
        let (rows, body, rec) = (0x006e_0000, 0x006e_1000, 0x006e_1100);
        g.put_u32(c + 0x70, rows)
            .put_u32(c + 0x74, 1)
            .put_u32(rows + 0x40, body)
            .put_u32(body + 0x44, rec);
        g.put_u8(rec + 0x29, 1);
        assert_eq!(
            step(&mut g, P, -1).unwrap(),
            Step::Update {
                index: 1,
                entry: e,
                handle: (9 << 16) | 1,
                component: c
            }
        );
        assert_eq!(g.u8(e + 0xa).unwrap(), 0);
    }

    #[test]
    fn a_linked_distance_is_scaled() {
        let mut g = guest();
        let e = put_entry(&mut g, 0, 1);
        g.put_f32(e + 0x68, 1.0)
            .put_f32(e + 0x6c, 2.0)
            .put_f32(e + 0x70, 5.0);
        distance(&mut g, e).unwrap();
        assert_eq!(g.f32(e + 4).unwrap(), 4.0);
        g.put_u32(e + 0x3c, 0);
        distance(&mut g, e).unwrap();
        assert_eq!(g.f32(e + 4).unwrap(), 1.0);
    }

    #[test]
    fn the_ranks_are_nearest_first() {
        let mut g = guest();
        for (i, d) in [(0u32, 1.0f32), (1, 9.0), (3, 4.0)] {
            let e = put_entry(&mut g, i, 0x10 + i as u16);
            g.put_f32(e + 4, d);
        }
        rank(&mut g).unwrap();
        let order: Vec<u32> = (0..3).map(|k| g.u32(ORDER + 4 * k).unwrap()).collect();
        assert_eq!(order, [0x10 << 16, (0x13 << 16) | 3, (0x11 << 16) | 1]);
        let ranks: Vec<u8> = [0, 1, 3]
            .iter()
            .map(|i| g.u8(DATA + i * ENTRY_SIZE + 3).unwrap())
            .collect();
        assert_eq!(ranks, [0, 2, 1]);
        assert_eq!(g.u32(ORDER_LAST).unwrap(), 2);
    }

    #[test]
    fn an_empty_pool_ranks_nothing() {
        let mut g = FakeGuest::new();
        idle(&mut g);
        rank(&mut g).unwrap();
        assert_eq!(g.u32(ORDER_LAST).unwrap(), u32::MAX);
    }
}
