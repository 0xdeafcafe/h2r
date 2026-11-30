//! Tick phase 14, `0x2268e0` (`game_save_update` in the driver's table):
//! the physics activity pool `[0x51ebfc]`. The system is
//! [`sim_havok::activity`] (docs/rewrites/sim-world/sim-world.md, "The activity
//! store"): the pool as a `Pool<Entry>`, its idle counts, distances and
//! ranks. This module is its import, scatter and seams.
//!
//! The guest body (`0x2268e0..0x226a5f`, then a tail jump to `0x227280`).
//! `P` is `[0x51ebfc]`, `e` an entry, `h` its handle (salt `<< 16 |
//! index`), `c` its component (`[0x51e9b8]`, `0xa0` bytes, entry `+0x24`):
//!
//! | Step | Here | Guest call |
//! |---|---|---|
//! | 1 | the pool refresh | `226ce0` |
//! | 2 | each live entry in index order, the pool imported again after each guest call: [`Activity::step`] (the awake test `1d1c10` is an input read, [`awake`]); the idle count and the distance are scattered | `228770(h)` (update), `2266a0(h)` (release) |
//! | 3 | the merge pass | `226f80` |
//! | 4 | the pool imported again; [`Activity::rank`]; the rank list `0x50213c`, its last index `0x502138` and each entry's `+3` are scattered | |
//!
//! `22a560(kind)`'s players are an input read ([`players`]): the live
//! players (`[0x4e8c24]`) with a view, each at `0x4e9bd4 + 0x358 * view +
//! 0xb8`, or address 0 when `(u16) [0x4686c4]` is `0xffff`.
//!
//! The four callees that build Havok records on their frames (`226ce0`,
//! `226f80`) or take entries in and out of the world (`228770`, `2266a0`)
//! stay guest calls ([`GUEST_CALLS`]); they own the rest of each entry's
//! bytes, which are not state here.

use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_havok::activity::{self, ACTIVITY, Activity, Clock, Entry, Env, Position, Step};
use sim_world::Pool;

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

/// The pool header's fields (`guest_layout::datum_array::DatumArray`).
const HEADER_CAPACITY: u32 = 0x20;
const HEADER_SIZE: u32 = 0x24;
const HEADER_SCAN: u32 = 0x34;
const HEADER_HIGH: u32 = 0x38;
const HEADER_SALT: u32 = 0x40;
const HEADER_DATA: u32 = 0x44;
const HEADER_BITS: u32 = 0x48;

/// The scan every guest datum array walk here makes: the next live index
/// of the array `pool` after `from`.
fn next_live(m: &dyn GuestMemory, pool: u32, from: i32) -> Result<Option<i32>, MemFault> {
    let mut i = from.wrapping_add(1);
    if i < 0 {
        return Ok(None);
    }
    let count = m.i32(pool.wrapping_add(HEADER_HIGH))?;
    if i >= count {
        return Ok(None);
    }
    let bits = m.u32(pool.wrapping_add(HEADER_BITS))?;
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

/// Element `i` of the array `pool`.
fn element(m: &dyn GuestMemory, pool: u32, i: i32) -> Result<u32, MemFault> {
    let size = m.u32(pool.wrapping_add(HEADER_SIZE))?;
    Ok(size
        .wrapping_mul(i as u32)
        .wrapping_add(m.u32(pool.wrapping_add(HEADER_DATA))?))
}

/// `0x1d1c10`: whether component `c` has an awake body (an input read).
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

/// The address of component `index`.
fn component_at(m: &dyn GuestMemory, index: u32) -> Result<u32, MemFault> {
    let components = m.u32(m.u32(COMPONENTS)?.wrapping_add(0x44))?;
    Ok(components.wrapping_add(index * ENTRY_SIZE))
}

/// `0x22a560`'s inputs: each live player with a view, as the position the
/// view sits at (an input read).
pub fn players(m: &dyn GuestMemory) -> Result<Vec<Position>, MemFault> {
    let players = m.u32(PLAYERS)?;
    let mut out = Vec::new();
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
        out.push([
            m.u32(at)?,
            m.u32(at.wrapping_add(4))?,
            m.u32(at.wrapping_add(8))?,
        ]);
    }
    Ok(out)
}

/// The clock and constants the systems read (inputs).
pub fn env(m: &dyn GuestMemory) -> Result<Env, MemFault> {
    let time = m.u32(TIME)?;
    Ok(Env {
        clock: Clock {
            rate: m.u16(time.wrapping_add(2))? as i16,
            length: m.u32(time.wrapping_add(4))?,
            tick: m.u32(time.wrapping_add(8))?,
        },
        idle: m.u32(IDLE)?,
        far: m.u32(FAR)?,
        linked_scale: m.u32(LINKED_SCALE)?,
    })
}

/// The import: the pool at `array` as typed entries, with its salts and
/// allocation state. A pool that disagrees with itself is a bug in
/// whatever wrote it.
pub fn import(m: &dyn GuestMemory, array: u32) -> Result<Pool<Entry>, MemFault> {
    let capacity = m.i32(array.wrapping_add(HEADER_CAPACITY))?.max(0) as u32;
    let high = m.i32(array.wrapping_add(HEADER_HIGH))?.max(0) as u32;
    if high == 0 {
        return Ok(Pool::new(capacity, 0));
    }
    let scan = m.i32(array.wrapping_add(HEADER_SCAN))?.max(0) as u32;
    let next_salt = m.u16(array.wrapping_add(HEADER_SALT))?;
    let bits = m.u32(array.wrapping_add(HEADER_BITS))?;
    let mut parts = Vec::with_capacity(high as usize);
    for slot in 0..high as i32 {
        let at = element(m, array, slot)?;
        let word = m.u32(bits.wrapping_add(4 * (slot >> 5) as u32))?;
        let salt = m.u16(at)?;
        if salt == 0 || word & (1 << (slot & 31)) == 0 {
            parts.push((0, None));
            continue;
        }
        let mut links = [0; 4];
        for (k, l) in links.iter_mut().enumerate() {
            *l = m.u32(at.wrapping_add(0x30 + 4 * k as u32))?;
        }
        let mut point = [0; 3];
        for (k, p) in point.iter_mut().enumerate() {
            *p = m.u32(at.wrapping_add(0x68 + 4 * k as u32))?;
        }
        parts.push((
            salt,
            Some(Entry {
                rank: m.u8(at.wrapping_add(3))?,
                distance: m.u32(at.wrapping_add(4))?,
                held: m.u16(at.wrapping_add(8))?,
                idle: m.u8(at.wrapping_add(0xa))? as i8,
                kind: m.u8(at.wrapping_add(0xc))? as i8,
                component: m.u32(at.wrapping_add(0x24))?,
                links,
                point,
                since: m.u32(at.wrapping_add(0x94))?,
            }),
        ));
    }
    while parts.last().is_some_and(|(salt, _)| *salt == 0) {
        parts.pop();
    }
    let first_free = parts
        .iter()
        .position(|(salt, _)| *salt == 0)
        .unwrap_or(parts.len()) as u32;
    let pool = Pool::from_parts(
        capacity.max(parts.len() as u32),
        next_salt,
        scan.min(first_free),
        parts,
    );
    Ok(pool.unwrap_or_else(|e| {
        panic!(
            "tick phase 14 (0x2268e0): the activity pool at {array:#x} disagrees with itself: {e}"
        )
    }))
}

/// The scatter of one entry's owned fields: its rank, distance and idle
/// count. The rest of the entry is the guest's.
pub fn scatter_entry(
    m: &mut dyn GuestMemory,
    array: u32,
    index: u16,
    e: &Entry,
) -> Result<(), MemFault> {
    let at = element(m, array, i32::from(index))?;
    m.set_u8(at.wrapping_add(3), e.rank)?;
    m.set_u32(at.wrapping_add(4), e.distance)?;
    m.set_u8(at.wrapping_add(0xa), e.idle as u8)
}

/// The scatter of the rank list, its last index and every live entry's
/// rank.
pub fn scatter_ranks(m: &mut dyn GuestMemory, array: u32, a: &Activity) -> Result<(), MemFault> {
    for (k, h) in a.order.iter().enumerate() {
        m.set_u32(ORDER.wrapping_add(4 * k as u32), *h)?;
    }
    for (h, e) in a.pool.iter() {
        let at = element(m, array, i32::from(h.index()))?;
        m.set_u8(at.wrapping_add(3), e.rank)?;
    }
    m.set_u32(ORDER_LAST, a.last())
}

/// The phase in the driver. `reserve` is the stack the driver keeps below
/// its entry; `EBX` (the record) is not read.
pub async fn run(cx: &Cx, reserve: u32, _record: u32) -> Result<(), EntryError> {
    let mut a = std::mem::take(&mut *activity::lock(&ACTIVITY));
    let r = drive(cx, reserve, &mut a).await;
    *activity::lock(&ACTIVITY) = a;
    r
}

async fn drive(cx: &Cx, reserve: u32, a: &mut Activity) -> Result<(), EntryError> {
    let call = |target: u32| GuestCall::new(target).reserve(reserve.wrapping_add(FRAME));
    cx.call(call(REFRESH)).await?;
    let array = cx.read(|m| m.u32(POOL))?;
    let env = cx.read(|m| env(m))?;
    a.pool = cx.read(|m| import(m, array))?;
    let mut from = -1;
    while let Some((index, held, component)) = a
        .next_live(from)
        .map(|(i, e)| (i, e.held, e.component_index()))
    {
        from = i32::from(index);
        let awake = held != 0 && cx.read(|m| awake(m, component_at(m, component)?))?;
        match a.step(index, &env, awake) {
            Step::Update { index, handle } => {
                cx.write(|m| {
                    scatter_entry(m, array, index, a.pool.get(handle).expect("stepped entry"))
                })?;
                let (entry, comp) = cx.read(|m| {
                    Ok::<_, MemFault>((
                        element(m, array, i32::from(index))?,
                        component_at(m, component)?,
                    ))
                })?;
                cx.call(
                    call(UPDATE)
                        .ebx(handle.raw())
                        .esi(comp)
                        .edi(entry)
                        .args([handle.raw()]),
                )
                .await?;
                a.pool = cx.read(|m| import(m, array))?;
                let players = cx.read(|m| players(m))?;
                a.distance(index, &env, &players);
                if let Some(e) = a.pool.handle_at(index).and_then(|h| a.pool.get(h)) {
                    cx.write(|m| scatter_entry(m, array, index, e))?;
                }
            }
            Step::Distance { index } => {
                let players = cx.read(|m| players(m))?;
                a.distance(index, &env, &players);
                if let Some(e) = a.pool.handle_at(index).and_then(|h| a.pool.get(h)) {
                    cx.write(|m| scatter_entry(m, array, index, e))?;
                }
            }
            Step::Release { index, handle } => {
                cx.write(|m| {
                    scatter_entry(m, array, index, a.pool.get(handle).expect("stepped entry"))
                })?;
                let entry = cx.read(|m| element(m, array, i32::from(index)))?;
                cx.call(
                    call(RELEASE)
                        .ebx(handle.raw())
                        .esi(u32::MAX)
                        .edi(entry)
                        .args([handle.raw()]),
                )
                .await?;
                a.pool = cx.read(|m| import(m, array))?;
            }
        }
    }
    cx.call(call(MERGE)).await?;
    a.pool = cx.read(|m| import(m, array))?;
    a.rank();
    cx.write(|m| scatter_ranks(m, array, a))?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::entry::{self, EntryFuture, Regs, Ret};
    use guest_layout::testing::FakeGuest;

    const P: u32 = 0x006c_0000;
    const BITS: u32 = 0x006c_0100;
    const DATA: u32 = 0x006c_1000;
    const C: u32 = 0x006c_8000;
    const CDATA: u32 = 0x006c_9000;
    const T: u32 = 0x006d_0000;
    const PL: u32 = 0x006d_1000;
    const PLDATA: u32 = 0x006d_2000;
    const STACK: u32 = 0x006f_8000;

    /// An empty pool: the refresh and the merge are the only calls, and
    /// the rank list is empty.
    pub(crate) fn idle(g: &mut FakeGuest) {
        // The phase reads the distance constant (`env`) even for an empty pool.
        g.map(FAR & !0xfff, 0x1000);
        g.put_u32(POOL, P)
            .put_u32(P + HEADER_SIZE, ENTRY_SIZE)
            .put_u32(P + HEADER_DATA, DATA)
            .put_u32(P + HEADER_BITS, BITS);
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
        g.put_u32(
            P + HEADER_HIGH,
            (i + 1).max(g.u32(P + HEADER_HIGH).unwrap()),
        );
        g.put_u16(P + HEADER_SALT, 0x9000)
            .put_u32(P + HEADER_CAPACITY, 64);
        e
    }

    /// A pool, a component array, a 30 Hz clock (idle 2 s), one player at
    /// view 0, the views gated on.
    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        idle(&mut g);
        g.map(DATA, 0x1000)
            .map(CDATA, 0x1000)
            .map(BITS, 4)
            .map(STACK - 0x1000, 0x2000);
        g.put_u32(COMPONENTS, C).put_u32(C + 0x44, CDATA);
        g.put_u32(TIME, T)
            .put_u16(T + 2, 30)
            .put_f32(T + 4, 1.0 / 30.0)
            .put_u32(T + 8, 1000);
        g.put_f32(IDLE, 2.0)
            .put_f32(FAR, 1.0e9)
            .put_f32(LINKED_SCALE, 0.25);
        g.put_u32(PLAYERS, PL)
            .put_u32(PL + HEADER_SIZE, 0x40)
            .put_u32(PL + HEADER_DATA, PLDATA)
            .put_u32(PL + HEADER_BITS, PL + 0x100);
        g.put_u32(PL + HEADER_HIGH, 1)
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
    fn the_players_are_their_views_positions() {
        let mut g = guest();
        assert_eq!(
            players(&g).unwrap(),
            [[1.0f32.to_bits(), 2.0f32.to_bits(), 3.0f32.to_bits()]]
        );
        g.put_u16(PLDATA + 0x28, 0xffff);
        assert_eq!(
            players(&g).unwrap(),
            Vec::<Position>::new(),
            "no view: not a player here"
        );
    }

    #[test]
    fn the_pool_imports_its_fields_and_salts() {
        let mut g = guest();
        let e = put_entry(&mut g, 2, 7);
        g.put_u16(e + 8, 1)
            .put_u8(e + 0xa, 9)
            .put_u8(e + 0xc, 2)
            .put_u32(e + 0x24, 3)
            .put_u32(e + 0x94, 940);
        g.put_f32(e + 0x68, 1.0)
            .put_f32(e + 0x6c, 2.0)
            .put_f32(e + 0x70, 5.0)
            .put_u32(e + 0x30, 4);
        let pool = import(&g, P).unwrap();
        let h = pool.handle_at(2).unwrap();
        assert_eq!(h.raw(), (7 << 16) | 2);
        assert_eq!(pool.handle_at(0), None, "a free slot below stays free");
        let got = pool.get(h).unwrap();
        assert_eq!(
            (got.held, got.idle, got.kind, got.component, got.since),
            (1, 9, 2, 3, 940)
        );
        assert_eq!(got.links, [4, u32::MAX, u32::MAX, u32::MAX]);
        assert_eq!(
            got.point,
            [1.0f32.to_bits(), 2.0f32.to_bits(), 5.0f32.to_bits()]
        );
        assert!(pool.get(h).unwrap().linked());
    }

    #[test]
    fn an_empty_pool_imports_empty() {
        let mut g = FakeGuest::new();
        idle(&mut g);
        assert!(import(&g, P).unwrap().is_empty());
    }

    #[test]
    fn the_scatter_writes_the_owned_fields_only() {
        let mut g = guest();
        let e = put_entry(&mut g, 0, 1);
        g.put_u32(e + 0x94, 55);
        let mut a = Activity {
            pool: import(&g, P).unwrap(),
            order: Vec::new(),
        };
        let h = a.pool.handle_at(0).unwrap();
        a.pool.get_mut(h).unwrap().idle = 5;
        a.pool.get_mut(h).unwrap().distance = 9.0f32.to_bits();
        a.rank();
        scatter_entry(&mut g, P, 0, a.pool.get(h).unwrap()).unwrap();
        scatter_ranks(&mut g, P, &a).unwrap();
        assert_eq!(
            (
                g.u8(e + 0xa).unwrap(),
                g.f32(e + 4).unwrap(),
                g.u8(e + 3).unwrap()
            ),
            (5, 9.0, 0)
        );
        assert_eq!(
            g.u32(e + 0x94).unwrap(),
            55,
            "the guest's fields are untouched"
        );
        assert_eq!(
            (g.u32(ORDER).unwrap(), g.u32(ORDER_LAST).unwrap()),
            (1 << 16, 0)
        );
    }

    #[test]
    fn an_empty_pool_ranks_nothing() {
        let mut g = FakeGuest::new();
        idle(&mut g);
        let a = Activity::default();
        scatter_ranks(&mut g, P, &a).unwrap();
        assert_eq!(g.u32(ORDER_LAST).unwrap(), u32::MAX);
    }

    /// The phase over a pool of one unlinked entry never seen: the refresh,
    /// the release, the merge, in that order, with the idle count written
    /// before the release.
    #[test]
    fn the_phase_calls_refresh_release_merge_in_order() {
        let mut g = guest();
        let e = put_entry(&mut g, 0, 0x1234);
        let f = |cx: guest_layout::entry::Cx| -> EntryFuture {
            Box::pin(async move { run(&cx, 0, 0).await.map(|_| Ret::new(0, 0)) })
        };
        let regs = Regs {
            esp: STACK,
            ..Default::default()
        };
        let seen = std::cell::Cell::new(0u8);
        let r = entry::testing::run(&f, g, regs, |c, m| {
            if c.target == RELEASE {
                seen.set(m.u8(e + 0xa).unwrap());
            }
            Regs::default()
        });
        assert_eq!(r.result, Ok(Ret::new(0, 0)));
        let targets: Vec<u32> = r.calls.iter().map(|c| c.target).collect();
        assert_eq!(targets, [REFRESH, RELEASE, MERGE]);
        assert_eq!(r.calls[1].args, [0x1234_0000]);
        assert_eq!(seen.get(), 1, "the idle count is written before the call");
        assert_eq!(
            r.guest.u32(ORDER_LAST).unwrap(),
            0,
            "the entry the guest left is ranked"
        );
    }
}
