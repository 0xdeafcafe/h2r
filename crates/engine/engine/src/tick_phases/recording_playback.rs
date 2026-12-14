//! Tick phase 4, `0x1fb510` (`pool_walk_4f5724` in the driver's table): the
//! glue between retail's layout and the playbacks store. The system is
//! [`sim_players::screen::Playbacks`] over the typed pool
//! (docs/engine/sim-world/sim-world.md, "The phase stores"); this module is the
//! import (the datum array `[0x4f5724]` to the typed pool, allocation
//! state kept), the scatter (typed pool to the array) and the named
//! seams: the recording readers, the unit's control and end steps and
//! the objects pool lookup, which belong to the object update.
//!
//! The guest body, whole (`0x1fb510..0x1fb6e4`). `P` is the pool, read
//! at entry; an entry `r` is `0xa0` bytes:
//!
//! | Step | System | Seam |
//! |---|---|---|
//! | 1 | `next_live`: each live slot in index order | |
//! | 2 | `plan` | the unit `[r+4]` looked up in the objects pool `[0x4e0300]` (bound `+0x38`, salt): none, `1 << type` not in `3`, or no address `+8`: gone |
//! | 3 | `begin_frame`, `count_read`, `end_frame` | `al` = `[[0x46fd5c + 4 * (i16) r+0x9c] + 4](r+0x90, r+0x14, r+0xc, r+0x10)`, which writes the entry, so the entry is scattered before it and imported after; `UNIT_APPLY_CONTROL` `0xc6de0` (`eax` the unit, `ecx` `r+0x14`) |
//! | 4 | `unit_flag`, `deletes_unit`, `hovers_unit` | the unit's `+0x134` bit 0 = the flag, bit 22 cleared; `0xcbf60(unit, 0)`; `0xbeb30(unit)` 0 then `OBJECT_DELETE` `0xb8540(unit)`; `VEHICLE_HOVER` `0xf0fd0` (`eax` the unit, `cl` 1) |
//! | 5 | `free` | |

use guest_layout::datum::DatumArray;
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_players::screen::{Plan, Playback, Playbacks, SCREEN, lock};
use sim_world::{Handle, Pool};

/// The phase's guest entry.
pub const ENTRY: u32 = 0x001f_b510;
/// The playback pool pointer.
pub const POOL: u32 = 0x004f_5724;
/// The objects pool pointer.
pub const OBJECTS: u32 = 0x004e_0300;
/// The recording readers, one pointer per version; `+4` decodes a frame.
pub const READERS: u32 = 0x0046_fd5c;
/// `UNIT_APPLY_CONTROL`.
pub const APPLY_CONTROL: u32 = 0x000c_6de0;
/// The done entry's unit step, `(unit, 0)`, `ret 8`.
pub const UNIT_RESET: u32 = 0x000c_bf60;
/// The test before the delete, `(unit)`, `ret 4`.
pub const DELETE_TEST: u32 = 0x000b_eb30;
/// `OBJECT_DELETE`, `(unit)`, `ret 4`.
pub const OBJECT_DELETE: u32 = 0x000b_8540;
/// `VEHICLE_HOVER`, `eax` the unit, `cl` on.
pub const VEHICLE_HOVER: u32 = 0x000f_0fd0;
/// The object functions the phase calls in the guest (owned by the
/// object update); the reader `[READERS + 4 * version] + 4` is a guest
/// call to the address it holds.
pub const GUEST_CALLS: &[u32] = &[
    APPLY_CONTROL,
    UNIT_RESET,
    DELETE_TEST,
    OBJECT_DELETE,
    VEHICLE_HOVER,
];

/// The guest's frame under its return address: `sub esp, 0x14`, four
/// pushes, the return address.
const FRAME: u32 = 0x28;

// The datum array's header fields.
const MAXIMUM: u32 = 0x20;
const ELEMENT_SIZE: u32 = 0x24;
const FREE_SCAN: u32 = 0x34;
const HIGH_WATER: u32 = 0x38;
const ACTIVE: u32 = 0x3c;
const NEXT_SALT: u32 = 0x40;
const DATA: u32 = 0x44;
const BITMAP: u32 = 0x48;

// An entry's fields.
const UNIT: u32 = 4;
const FRAMES: u32 = 8;
const FLAGS: u32 = 0xa;
const READ: u32 = 0xc;
const STATE_B: u32 = 0x10;
const CONTROL: u32 = 0x14;
const STATE_A: u32 = 0x90;
const VERSION: u32 = 0x9c;
const SIZE: u32 = 0xa0;

/// The pool's first salt when the guest's has not been seeded.
const SALT_FLOOR: u16 = 0x8000;

/// `recording_kill` (`0x2a2e30..0x2a2e3e`). The lookup at `0x1fb760`
/// scans the occupancy bitmap in index order and compares the full unit
/// datum. Only mark the first match. The next playback tick owns cleanup.
pub fn kill(m: &mut dyn GuestMemory, unit: u32) -> Result<(), MemFault> {
    let pool = m.u32(POOL)?;
    if pool == 0 {
        return Ok(());
    }
    let array = DatumArray::at(pool);
    let mut start = 0;
    while let Some(index) = array.next_index(m, start)? {
        let row = array.element_addr(m, index)?;
        if m.u32(row.wrapping_add(UNIT))? == unit {
            let flags = row.wrapping_add(FLAGS);
            return m.set_u8(flags, m.u8(flags)? | 3);
        }
        start = index + 1;
    }
    Ok(())
}

/// The typed pool the guest's datum array holds now: allocation state
/// (`next_salt`, `free_scan_start`) and every live entry. A slot is live
/// when its bitmap bit and its salt agree. No pool (`[POOL]` null) is an
/// empty one.
pub fn import(m: &dyn GuestMemory) -> Result<Playbacks, MemFault> {
    let pool = m.u32(POOL)?;
    if pool == 0 {
        return Ok(Playbacks::default());
    }
    let capacity = m.i32(pool.wrapping_add(MAXIMUM))?.max(0) as u32;
    let high = m.i32(pool.wrapping_add(HIGH_WATER))?.max(0) as u32;
    let scan = m.i32(pool.wrapping_add(FREE_SCAN))?.max(0) as u32;
    let salt = m.u16(pool.wrapping_add(NEXT_SALT))?;
    let next_salt = if salt < SALT_FLOOR || salt == 0xffff {
        SALT_FLOOR
    } else {
        salt
    };
    let mut parts = Vec::with_capacity(high as usize);
    if high > 0 {
        let size = m.u32(pool.wrapping_add(ELEMENT_SIZE))?;
        assert_eq!(
            size, SIZE,
            "pool_walk_4f5724: a playback entry is {SIZE:#x} bytes, the guest's pool says {size:#x}"
        );
        let (data, bits) = (
            m.u32(pool.wrapping_add(DATA))?,
            m.u32(pool.wrapping_add(BITMAP))?,
        );
        for i in 0..high {
            let at = data.wrapping_add(i * SIZE);
            let word = m.u32(bits.wrapping_add((i >> 5) * 4))?;
            let salt = m.u16(at)?;
            if salt == 0 || word & (1 << (i & 31)) == 0 {
                parts.push((0, None));
            } else {
                parts.push((salt, Some(read_entry(m, at)?)));
            }
        }
    }
    let pool = Pool::from_parts(capacity, next_salt, scan, parts)
        .unwrap_or_else(|e| panic!("pool_walk_4f5724: the guest's playback pool is corrupt: {e}"));
    Ok(Playbacks { pool })
}

fn read_entry(m: &dyn GuestMemory, at: u32) -> Result<Playback, MemFault> {
    let mut e = Playback::default();
    e.head.copy_from_slice(&m.bytes(at.wrapping_add(2), 2)?);
    e.unit = m.u32(at.wrapping_add(UNIT))?;
    e.frames = m.u16(at.wrapping_add(FRAMES))?;
    e.flags = m.u16(at.wrapping_add(FLAGS))?;
    e.read = m.u32(at.wrapping_add(READ))?;
    e.state_b = m.u32(at.wrapping_add(STATE_B))?;
    e.control
        .copy_from_slice(&m.bytes(at.wrapping_add(CONTROL), 0x7c)?);
    e.state_a
        .copy_from_slice(&m.bytes(at.wrapping_add(STATE_A), 12)?);
    e.version = m.u16(at.wrapping_add(VERSION))? as i16;
    e.tail.copy_from_slice(&m.bytes(at.wrapping_add(0x9e), 2)?);
    Ok(e)
}

fn write_entry(m: &mut dyn GuestMemory, at: u32, e: &Playback) -> Result<(), MemFault> {
    m.write(at.wrapping_add(2), &e.head)?;
    m.set_u32(at.wrapping_add(UNIT), e.unit)?;
    m.set_u16(at.wrapping_add(FRAMES), e.frames)?;
    m.set_u16(at.wrapping_add(FLAGS), e.flags)?;
    m.set_u32(at.wrapping_add(READ), e.read)?;
    m.set_u32(at.wrapping_add(STATE_B), e.state_b)?;
    m.write(at.wrapping_add(CONTROL), &e.control[..])?;
    m.write(at.wrapping_add(STATE_A), &e.state_a)?;
    m.set_u16(at.wrapping_add(VERSION), e.version as u16)?;
    m.write(at.wrapping_add(0x9e), &e.tail)
}

/// The typed pool back to the datum array: the allocation state a delete
/// moves (scan start, high water, live count), every live entry with its
/// salt and bit, and a freed slot's salt and bit cleared (as
/// `datum_delete` leaves the entry's body).
pub fn scatter(m: &mut dyn GuestMemory, pb: &Playbacks) -> Result<(), MemFault> {
    let pool = m.u32(POOL)?;
    if pool == 0 {
        return Ok(());
    }
    let old_high = m.i32(pool.wrapping_add(HIGH_WATER))?.max(0) as u32;
    let high = pb.pool.high_water();
    let span = old_high.max(high);
    if span > 0 {
        let (data, bits) = (
            m.u32(pool.wrapping_add(DATA))?,
            m.u32(pool.wrapping_add(BITMAP))?,
        );
        for i in 0..span {
            let at = data.wrapping_add(i * SIZE);
            let word_at = bits.wrapping_add((i >> 5) * 4);
            let word = m.u32(word_at)?;
            let bit = 1u32 << (i & 31);
            match pb
                .pool
                .handle_at(i as u16)
                .and_then(|h| pb.pool.get(h).map(|e| (h, e)))
            {
                Some((h, e)) => {
                    m.set_u16(at, h.salt())?;
                    write_entry(m, at, e)?;
                    m.set_u32(word_at, word | bit)?;
                }
                None => {
                    m.set_u16(at, 0)?;
                    m.set_u32(word_at, word & !bit)?;
                }
            }
        }
    }
    m.set_u32(pool.wrapping_add(FREE_SCAN), pb.pool.free_scan_start())?;
    m.set_u32(pool.wrapping_add(HIGH_WATER), high)?;
    m.set_u32(pool.wrapping_add(ACTIVE), pb.pool.len())?;
    Ok(())
}

/// The guest address of the entry `h` names.
fn entry_addr(m: &dyn GuestMemory, h: Handle) -> Result<u32, MemFault> {
    let pool = m.u32(POOL)?;
    Ok(m.u32(pool.wrapping_add(DATA))?
        .wrapping_add(u32::from(h.index()) * SIZE))
}

/// The object `handle` names in the objects pool (bound and salt
/// checked), or 0.
pub fn object_datum(m: &dyn GuestMemory, handle: u32) -> Result<u32, MemFault> {
    if handle == u32::MAX {
        return Ok(0);
    }
    let d = m.u32(OBJECTS)?;
    let index = handle & 0xffff;
    if index as i32 >= m.i32(d.wrapping_add(HIGH_WATER))? {
        return Ok(0);
    }
    let elem = m
        .u32(d.wrapping_add(ELEMENT_SIZE))?
        .wrapping_mul(index)
        .wrapping_add(m.u32(d.wrapping_add(DATA))?);
    let salt = m.u16(elem)?;
    if salt == 0 || i32::from(salt as i16) != (handle as i32) >> 16 {
        return Ok(0);
    }
    Ok(elem)
}

/// Step 2's seam read: the unit is a live object of type 0 or 1 with an
/// address.
pub fn unit_present(m: &dyn GuestMemory, unit: u32) -> Result<bool, MemFault> {
    let p = object_datum(m, unit)?;
    Ok(!(p == 0
        || (1u32.wrapping_shl(u32::from(m.u8(p.wrapping_add(3))?)) & 3) == 0
        || m.u32(p.wrapping_add(8))? == 0))
}

/// Step 4's seam write on the unit: its `+0x134` bit 0 takes `flag`, and
/// bit 22 clears. The address is the objects pool's row, unchecked
/// (`[[D+0x44] + 12 * index + 8]`).
pub fn restore_unit_flags(m: &mut dyn GuestMemory, unit: u32, flag: bool) -> Result<(), MemFault> {
    let d = m.u32(OBJECTS)?;
    let rows = m.u32(d.wrapping_add(DATA))?;
    let at = m
        .u32(
            rows.wrapping_add((unit & 0xffff).wrapping_mul(12))
                .wrapping_add(8),
        )?
        .wrapping_add(0x134);
    let v = m.u32(at)?;
    m.set_u32(at, (if flag { v | 1 } else { v & !1 }) & 0xffbf_ffff)
}

/// The phase in the driver: each live entry in slot order, with the
/// typed pool imported before each stage a guest call may change.
pub async fn run(cx: &Cx, reserve: u32, _record: u32) -> Result<(), EntryError> {
    let below = reserve.wrapping_add(FRAME);
    let call = |target: u32| GuestCall::new(target).reserve(below);
    let mut pb = cx.read(|m| import(m))?;
    let mut slot = -1;
    while let Some(h) = pb.next_live(slot) {
        slot = i32::from(h.index());
        let Some(unit) = pb.pool.get(h).map(|e| e.unit) else {
            continue;
        };
        let present = cx.read(|m| unit_present(m, unit))?;
        match pb.plan(h, present).expect("a live entry has a plan") {
            Plan::Playing => {
                let version = pb.begin_frame(h).expect("a live entry");
                cx.write(|m| scatter(m, &pb))?;
                let (r, reader) = cx.read(|m| -> Result<(u32, u32), MemFault> {
                    let table =
                        m.u32(READERS.wrapping_add((i32::from(version) as u32).wrapping_mul(4)))?;
                    Ok((entry_addr(m, h)?, m.u32(table.wrapping_add(4))?))
                })?;
                let args = [
                    r.wrapping_add(STATE_A),
                    r.wrapping_add(CONTROL),
                    r.wrapping_add(READ),
                    r.wrapping_add(STATE_B),
                ];
                let decoded = cx.call(call(reader).args(args)).await?.eax as u8;
                // The reader wrote the entry's control, decoder state and count.
                pb = cx.read(|m| import(m))?;
                pb.count_read(h);
                cx.write(|m| scatter(m, &pb))?;
                cx.call(call(APPLY_CONTROL).eax(unit).ecx(r.wrapping_add(CONTROL)))
                    .await?;
                pb = cx.read(|m| import(m))?;
                pb.end_frame(h, decoded);
                cx.write(|m| scatter(m, &pb))?;
                continue;
            }
            Plan::Done => {
                let flag = pb.unit_flag(h);
                cx.write(|m| restore_unit_flags(m, unit, flag))?;
                cx.call(call(UNIT_RESET).args([unit, 0])).await?;
                pb = cx.read(|m| import(m))?;
                if pb.deletes_unit(h)
                    && unit != u32::MAX
                    && cx.call(call(DELETE_TEST).args([unit])).await?.eax as u8 == 0
                {
                    cx.call(call(OBJECT_DELETE).args([unit])).await?;
                }
                pb = cx.read(|m| import(m))?;
                if pb.hovers_unit(h) {
                    cx.call(call(VEHICLE_HOVER).eax(unit).ecx(1)).await?;
                }
                pb = cx.read(|m| import(m))?;
            }
            Plan::Gone => {}
        }
        pb.free(h);
        cx.write(|m| scatter(m, &pb))?;
    }
    lock(&SCREEN).playbacks = pb;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::entry::{self, EntryFuture, Regs, Ret};
    use guest_layout::testing::FakeGuest;

    const STACK: u32 = 0x0030_0000;
    const P: u32 = 0x006a_0000;
    const PBITS: u32 = 0x006a_0100;
    const PDATA: u32 = 0x006a_1000;
    const D: u32 = 0x0066_0000;
    const DDATA: u32 = 0x0066_1000;
    const OBJ: u32 = 0x0067_0000;
    const READERS_AT: u32 = 0x0068_0000;
    const READER: u32 = 0x0030_9000;

    /// An empty playback pool.
    pub(crate) fn idle(g: &mut FakeGuest) {
        g.put_u32(POOL, P)
            .put_u32(P + HIGH_WATER, 0)
            .put_u32(P + BITMAP, PBITS)
            .put_u32(PBITS, 0);
    }

    /// Entries 0 and 2 live (high water 3, 3 alive), both on unit
    /// `0xe001_0001` (an object of type 0 at `OBJ`), entry 2 with `flags`.
    fn guest(flags: u16) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x8000, 0x10000);
        idle(&mut g);
        g.put_u32(P + MAXIMUM, 8)
            .put_u32(P + ELEMENT_SIZE, SIZE)
            .put_u32(P + DATA, PDATA)
            .put_u32(P + HIGH_WATER, 3)
            .put_u32(P + ACTIVE, 2)
            .put_u16(P + NEXT_SALT, 0x8003);
        g.put_u32(PBITS, 0b101);
        for i in [0u32, 2] {
            let r = PDATA + SIZE * i;
            g.put_u16(r, 0x4000 + i as u16)
                .put_u32(r + UNIT, 0xe001_0001)
                .put_u16(r + FRAMES, 5)
                .put_u16(r + VERSION, 1);
        }
        g.put_u16(PDATA + SIZE * 2 + FLAGS, flags);
        g.map(PDATA, SIZE * 3);
        g.put_u32(OBJECTS, D)
            .put_u32(D + ELEMENT_SIZE, 12)
            .put_u32(D + DATA, DDATA)
            .put_u32(D + HIGH_WATER, 2);
        g.put_u16(DDATA + 12, 0xe001)
            .put_u8(DDATA + 12 + 3, 0)
            .put_u32(DDATA + 12 + 8, OBJ);
        g.put_u32(OBJ + 0x134, 0x0040_0000);
        g.put_u32(READERS + 4, READERS_AT)
            .put_u32(READERS_AT + 4, READER);
        g
    }

    fn walk(g: FakeGuest, decoded: u32) -> entry::testing::Run {
        let f = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                run(&cx, 0x40, 0).await?;
                Ok(Ret::new(0, 0))
            })
        };
        entry::testing::run(
            &f,
            g,
            Regs {
                esp: STACK,
                ..Default::default()
            },
            move |c, _| Regs {
                eax: if c.target == READER { decoded } else { 0 },
                ..Default::default()
            },
        )
    }

    fn targets(r: &entry::testing::Run) -> Vec<u32> {
        r.calls.iter().map(|c| c.target).collect()
    }

    #[test]
    fn recording_kill_marks_only_the_first_live_match_and_defers_cleanup() {
        let mut g = guest(0x10);
        g.put_u16(PDATA + FLAGS, 0xab1c);
        for _ in 0..2 {
            kill(&mut g, 0xe001_0001).unwrap();
        }
        assert_eq!(g.u16(PDATA + FLAGS).unwrap(), 0xab1f);
        assert_eq!(g.u16(PDATA + SIZE * 2 + FLAGS).unwrap(), 0x10);
        assert_eq!(g.u16(PDATA + FRAMES).unwrap(), 5);
        assert_eq!(g.u32(PBITS).unwrap(), 0b101);
        let r = walk(g, 1);
        assert!(r.result.is_ok());
        assert_eq!(
            targets(&r),
            [
                UNIT_RESET,
                DELETE_TEST,
                OBJECT_DELETE,
                VEHICLE_HOVER,
                READER,
                APPLY_CONTROL
            ]
        );
        assert_eq!(r.guest.u32(PBITS).unwrap(), 0b100);
    }

    #[test]
    fn recording_kill_skips_holes_and_same_index_with_a_different_salt() {
        let mut g = guest(0x80);
        g.put_u32(PDATA + UNIT, 0xe002_0001)
            .put_u32(PDATA + SIZE + UNIT, 0xe001_0001);
        let before = g.bytes(PDATA, (SIZE * 3) as usize).unwrap();
        kill(&mut g, 0xe003_0001).unwrap();
        assert_eq!(g.bytes(PDATA, before.len()).unwrap(), before);
        kill(&mut g, 0xe001_0001).unwrap();
        assert_eq!(g.u8(PDATA + FLAGS).unwrap(), 0);
        assert_eq!(g.u8(PDATA + SIZE + FLAGS).unwrap(), 0);
        assert_eq!(g.u8(PDATA + SIZE * 2 + FLAGS).unwrap(), 0x83);
        g.put_u32(POOL, 0);
        kill(&mut g, 0xe001_0001).unwrap();
    }

    #[test]
    fn an_empty_pool_does_nothing() {
        let mut g = FakeGuest::new();
        idle(&mut g);
        let r = walk(g, 0);
        assert!(r.result.is_ok() && r.calls.is_empty());
    }

    #[test]
    fn import_reads_the_array_and_scatter_writes_it_back() {
        let g = guest(0);
        let pb = import(&g).unwrap();
        assert_eq!(
            (pb.pool.high_water(), pb.pool.len(), pb.pool.capacity()),
            (3, 2, 8)
        );
        assert_eq!(
            pb.pool
                .get(Handle::new(0x4002, 2))
                .map(|e| (e.unit, e.frames, e.version)),
            Some((0xe001_0001, 5, 1))
        );
        let mut back = g.clone();
        back.put_u16(PDATA, 0).put_u32(PBITS, 0);
        scatter(&mut back, &pb).unwrap();
        assert_eq!(
            back.bytes(PDATA, (SIZE * 3) as usize).unwrap(),
            g.bytes(PDATA, (SIZE * 3) as usize).unwrap()
        );
        assert_eq!(back.bytes(P, 0x4c).unwrap(), g.bytes(P, 0x4c).unwrap());
        assert_eq!(back.u32(PBITS).unwrap(), 0b101);
    }

    #[test]
    fn playing_entries_decode_and_apply() {
        let r = walk(guest(0), 1);
        assert!(r.result.is_ok());
        assert_eq!(targets(&r), [READER, APPLY_CONTROL, READER, APPLY_CONTROL]);
        let e = PDATA + SIZE * 2;
        assert_eq!(
            r.calls[2].args,
            [e + STATE_A, e + CONTROL, e + READ, e + STATE_B]
        );
        assert_eq!(
            (r.calls[3].eax, r.calls[3].ecx),
            (Some(0xe001_0001), Some(e + CONTROL))
        );
        assert_eq!(r.guest.u16(e + FRAMES).unwrap(), 4);
        assert_eq!(r.guest.u32(e + READ).unwrap(), 1);
        assert_eq!(
            r.guest.u8(e + FLAGS).unwrap() & 1,
            0,
            "a decoded frame keeps it playing"
        );
        let r = walk(guest(0), 0);
        assert_eq!(r.guest.u8(e + FLAGS).unwrap() & 1, 1, "no frame: done");
    }

    #[test]
    fn a_done_entry_runs_its_end_and_is_freed() {
        let r = walk(guest(1 | 4 | 8 | 0x10), 1);
        assert!(r.result.is_ok());
        assert_eq!(
            targets(&r),
            [
                READER,
                APPLY_CONTROL,
                UNIT_RESET,
                DELETE_TEST,
                OBJECT_DELETE,
                VEHICLE_HOVER
            ]
        );
        assert_eq!(r.calls[2].args, [0xe001_0001, 0]);
        assert_eq!(
            (r.calls[5].eax, r.calls[5].ecx),
            (Some(0xe001_0001), Some(1))
        );
        assert_eq!(
            r.guest.u32(OBJ + 0x134).unwrap(),
            1,
            "bit 0 from flags bit 2, bit 22 cleared"
        );
        assert_eq!(r.guest.u32(PBITS).unwrap(), 0b001, "entry 2 freed");
        assert_eq!(r.guest.u16(PDATA + SIZE * 2).unwrap(), 0);
        assert_eq!(
            r.guest.u32(P + HIGH_WATER).unwrap(),
            1,
            "the high water falls past the free slot 1"
        );
        assert_eq!(r.guest.u32(P + ACTIVE).unwrap(), 1);
    }

    #[test]
    fn a_gone_unit_frees_without_calls() {
        let mut g = guest(0);
        g.put_u16(DDATA + 12, 0xe002);
        let r = walk(g, 1);
        assert!(r.result.is_ok() && r.calls.is_empty());
        assert_eq!(r.guest.u32(PBITS).unwrap(), 0);
        let mut g = guest(0);
        g.put_u8(DDATA + 12 + 3, 2);
        assert!(walk(g, 1).calls.is_empty(), "a type outside 0 and 1");
    }
}
