//! Tick phase 24, `0x123430` (`object_list_update`), in Rust: the
//! resource cache's tick. With the cache on (`0x510c20` and `0x510c21`),
//! its frame counter steps (renormalising the entries' ages at
//! `0x7fffffff`, `0x13d230`), its eight age bounds reset, and up to eight
//! pending requests are started (`0x1239d0`); then the global tick
//! `0x55e720` steps.
//!
//! The guest body (`0x123430..0x123494`). `C` is `[0x4e3b54]`:
//!
//! | Step | Guest |
//! |---|---|
//! | 1 | `0x510c20` or `0x510c21` clear: return |
//! | 2 | `C+0x2c` = 0; `C+0x38` `0x7fffffff`: `0x13d230(C)`, else `C+0x38` + 1 |
//! | 3 | `C+0x44` to `C+0x60` = `0x7fffffff` |
//! | 4 | `0x1239d0`, then `[0x55e720]` + 1 |
//!
//! `0x13d230` (`eax` = `C`): `C+0x38` = `0x101`; for every live entry of
//! the datum array `[C+0x64]`, `+0x14` = 0 when `0x7fffffff - age` is over
//! `0x100` (unsigned), else `0x100 - (0x7fffffff - age)`.
//!
//! `0x1239d0`: `R` is the request array `[0x4e3b4c]`. Nothing when `R+0x29`
//! is clear or `[0x4e28f0]` is over `0x19`. `started` is `0x123970`, the
//! live entries of `[0x4e3b48]` whose byte `+4` is 0. Two passes over
//! `R`'s live entries (`0x16bc00`), each stopping when `started` reaches
//! 8: the first takes only entries whose `+4` is 1 with the cache's
//! priority 1, the second every entry with its own `+4`. With `0x510c21`
//! set, an entry whose target `[+8]` has `+0xc` other than -1 is freed
//! (`0x16ba40`) and counts; one whose target has none is placed
//! (`0x123550`, `eax` the priority, `edi` the target): placed, it is read
//! (`0x1235b0`, `eax` the placed entry, `0x7000180` and the priority on
//! the stack), freed and counted.

use guest_layout::DatumHandle;
use guest_layout::datum::DatumArray;
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

/// The phase's guest entry.
pub const ENTRY: u32 = 0x0012_3430;
/// The cache's switches.
pub const ON: u32 = 0x0051_0c20;
pub const LIVE: u32 = 0x0051_0c21;
/// The cache globals pointer.
pub const CACHE: u32 = 0x004e_3b54;
/// The request array pointer.
pub const REQUESTS: u32 = 0x004e_3b4c;
/// The placed-entry array pointer.
pub const PLACED: u32 = 0x004e_3b48;
/// The I/O queue depth `0x1239d0` stops above.
pub const QUEUE_DEPTH: u32 = 0x004e_28f0;
/// The global tick counter.
pub const TICKS: u32 = 0x0055_e720;
/// The cache's placement (its allocator and the placed array's `datum_new`).
pub const PLACE: u32 = 0x0012_3550;
/// The cache's read (the I/O request).
pub const READ: u32 = 0x0012_35b0;
/// The cache's allocator and its I/O: the resource cache's own, not the sim's.
pub const GUEST_CALLS: &[u32] = &[PLACE, READ];
/// The read's first argument.
const READ_FLAGS: u32 = 0x0700_0180;
/// At most this many started.
const MAX_STARTED: i32 = 8;
/// The stack at `0x1239d0`'s calls below the driver's reserve: the phase's
/// return slot, its `esi` and `edi`, `0x1239d0`'s return slot, its
/// `0x14`-byte frame and four pushes.
const FRAME: u32 = 4 + 8 + 4 + 0x14 + 16;

/// `0x13d230(C)`.
pub fn renormalise(m: &mut dyn GuestMemory, c: u32) -> Result<(), MemFault> {
    let entries = DatumArray::at(m.u32(c.wrapping_add(0x64))?);
    m.set_u32(c.wrapping_add(0x38), 0x101)?;
    let mut i = 0;
    while let Some(at) = entries.next_index(m, i)? {
        let size = m.i32(entries.addr.wrapping_add(0x24))?;
        let elem =
            (size.wrapping_mul(at) as u32).wrapping_add(m.u32(entries.addr.wrapping_add(0x44))?);
        if elem == 0 {
            return Ok(());
        }
        let span = 0x7fff_ffffu32.wrapping_sub(m.u32(elem.wrapping_add(0x14))?);
        m.set_u32(
            elem.wrapping_add(0x14),
            if span > 0x100 { 0 } else { 0x100 - span },
        )?;
        i = at + 1;
        if i < 0 {
            return Ok(());
        }
    }
    Ok(())
}

/// `0x123970`: live placed entries whose byte `+4` is 0.
pub fn started(m: &dyn GuestMemory) -> Result<i32, MemFault> {
    let placed = DatumArray::at(m.u32(PLACED)?);
    let mut n = 0;
    let mut i = 0;
    while let Some(at) = placed.next_index(m, i)? {
        let size = m.i32(placed.addr.wrapping_add(0x24))?;
        let elem =
            (size.wrapping_mul(at) as u32).wrapping_add(m.u32(placed.addr.wrapping_add(0x44))?);
        if elem == 0 {
            break;
        }
        if m.u8(elem.wrapping_add(4))? == 0 {
            n += 1;
        }
        i = at + 1;
        if i < 0 {
            break;
        }
    }
    Ok(n)
}

/// The steps before `0x1239d0`.
pub fn before(m: &mut dyn GuestMemory) -> Result<bool, MemFault> {
    if m.u8(ON)? == 0 || m.u8(LIVE)? == 0 {
        return Ok(false);
    }
    let c = m.u32(CACHE)?;
    m.set_u32(c.wrapping_add(0x2c), 0)?;
    let age = m.u32(c.wrapping_add(0x38))?;
    if age == 0x7fff_ffff {
        renormalise(m, c)?;
    } else {
        m.set_u32(c.wrapping_add(0x38), age.wrapping_add(1))?;
    }
    for o in (0x44..=0x60).step_by(4) {
        m.set_u32(c.wrapping_add(o), 0x7fff_ffff)?;
    }
    Ok(true)
}

/// What one live request does next.
enum Next {
    /// Done with this pass.
    Stop,
    /// Skip it.
    Skip,
    /// Free it and count it.
    Free(u32),
    /// Place it: `(handle, priority, target)`.
    Place(u32, u32, u32),
}

/// A request pass's next live entry from `from`, in array `r`.
fn next(
    m: &dyn GuestMemory,
    r: DatumArray,
    from: i32,
    count: i32,
    first: bool,
) -> Result<(Next, i32), MemFault> {
    let Some(at) = r.next_index(m, from)? else {
        return Ok((Next::Stop, -1));
    };
    let size = m.i32(r.addr.wrapping_add(0x24))?;
    let elem = (size.wrapping_mul(at) as u32).wrapping_add(m.u32(r.addr.wrapping_add(0x44))?);
    let handle = (u32::from(m.u16(elem)? as i16 as u16) << 16) | at as u32;
    if count >= MAX_STARTED {
        return Ok((Next::Stop, at));
    }
    let priority = m.u32(elem.wrapping_add(4))?;
    if first && priority != 1 {
        return Ok((Next::Skip, at));
    }
    let live = m.u8(LIVE)?;
    let target = m.u32(elem.wrapping_add(8))?;
    if live == 0 {
        return Ok((Next::Skip, at));
    }
    Ok(if m.u32(target.wrapping_add(0xc))? != u32::MAX {
        (Next::Free(handle), at)
    } else {
        (
            Next::Place(handle, if first { 1 } else { priority }, target),
            at,
        )
    })
}

fn free(m: &mut dyn GuestMemory, handle: u32) -> Result<(), MemFault> {
    let r = DatumArray::at(m.u32(REQUESTS)?);
    r.delete(m, DatumHandle::new((handle >> 16) as u16, handle & 0xffff))
        .map(|_| ())
}

/// `0x1239d0`.
async fn start(cx: &Cx, reserve: u32) -> Result<(), EntryError> {
    let r = DatumArray::at(cx.read(|m| m.u32(REQUESTS))?);
    if cx.read(|m| m.u8(r.addr.wrapping_add(0x29)))? == 0 || cx.read(|m| m.i32(QUEUE_DEPTH))? > 0x19
    {
        return Ok(());
    }
    let mut count = cx.read(|m| started(m))?;
    let below = reserve.wrapping_add(FRAME);
    for first in [true, false] {
        // The second pass reads the array pointer again.
        let r = if first {
            r
        } else {
            DatumArray::at(cx.read(|m| m.u32(REQUESTS))?)
        };
        let mut last = -1i32;
        loop {
            let (step, at) = cx.read(|m| next(m, r, last.wrapping_add(1), count, first))?;
            last = at;
            let handle = match step {
                Next::Stop => break,
                Next::Skip => continue,
                Next::Free(handle) => handle,
                Next::Place(handle, priority, target) => {
                    let placed = cx
                        .call(
                            GuestCall::new(PLACE)
                                .reserve(below)
                                .eax(priority)
                                .edi(target),
                        )
                        .await?
                        .eax;
                    if placed == 0 {
                        continue;
                    }
                    cx.call(
                        GuestCall::new(READ)
                            .reserve(below)
                            .eax(placed)
                            .args([READ_FLAGS, priority]),
                    )
                    .await?;
                    handle
                }
            };
            cx.write(|m| free(m, handle))?;
            count += 1;
        }
    }
    Ok(())
}

/// The phase in the driver.
pub async fn run(cx: &Cx, reserve: u32, _record: u32) -> Result<(), EntryError> {
    if !cx.write(|m| before(m))? {
        return Ok(());
    }
    start(cx, reserve).await?;
    cx.write(|m| {
        let n = m.u32(TICKS)?;
        m.set_u32(TICKS, n.wrapping_add(1))
    })?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::entry::{self, EntryFuture, Regs, Ret};
    use guest_layout::testing::FakeGuest;

    const STACK: u32 = 0x0030_0000;
    const C: u32 = 0x0063_a000;
    const ENTRIES: u32 = 0x0063_b000;
    const R: u32 = 0x0063_c000;
    const P: u32 = 0x0063_d000;
    const TARGETS: u32 = 0x0063_e000;

    /// The cache off.
    pub(crate) fn idle(g: &mut FakeGuest) {
        g.map(ON, 2);
    }

    /// A datum array at `at` with `n` slots of `size` bytes after its header.
    fn array(g: &mut FakeGuest, at: u32, size: u32, live: &[u32]) {
        let data = at + 0x100;
        g.map(at, 0x1000);
        g.put_u32(at + 0x24, size)
            .put_u32(at + 0x44, data)
            .put_u32(at + 0x48, at + 0x80);
        let hw = live.iter().max().map_or(0, |&i| i + 1);
        g.put_u32(at + 0x38, hw)
            .put_u32(at + 0x3c, live.len() as u32);
        for &i in live {
            let w = g.u32(at + 0x80 + 4 * (i / 32)).unwrap();
            g.put_u32(at + 0x80 + 4 * (i / 32), w | 1 << (i % 32));
            g.put_u16(data + size * i, 0x8000 + i as u16);
        }
    }

    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x8000, 0x10000)
            .map(ON, 2)
            .map(TICKS, 4)
            .map(QUEUE_DEPTH, 4)
            .map(CACHE, 0xc);
        g.put_u8(ON, 1).put_u8(LIVE, 1).put_u32(TICKS, 7);
        g.map(C, 0x100)
            .put_u32(CACHE, C)
            .put_u32(C + 0x38, 41)
            .put_u32(C + 0x2c, 9)
            .put_u32(C + 0x64, ENTRIES);
        array(&mut g, ENTRIES, 0x20, &[]);
        array(&mut g, P, 0x10, &[]);
        g.put_u32(PLACED, P);
        g.map(TARGETS, 0x1000);
        g
    }

    /// Requests `(priority, target has an entry)`.
    fn requests(g: &mut FakeGuest, of: &[(u32, bool)]) {
        let live: Vec<u32> = (0..of.len() as u32).collect();
        array(g, R, 0x10, &live);
        g.put_u8(R + 0x29, 1).put_u32(REQUESTS, R);
        for (i, &(priority, has)) in of.iter().enumerate() {
            let elem = R + 0x100 + 0x10 * i as u32;
            let target = TARGETS + 0x10 * i as u32;
            g.put_u32(elem + 4, priority).put_u32(elem + 8, target);
            g.put_u32(target + 0xc, if has { 3 } else { u32::MAX });
        }
    }

    fn tick(g: FakeGuest, placed: u32) -> entry::testing::Run {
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
                eax: if c.target == PLACE { placed } else { 0 },
                ..Default::default()
            },
        )
    }

    #[test]
    fn off_does_nothing() {
        let mut g = guest();
        g.put_u8(LIVE, 0);
        let r = tick(g, 0);
        assert_eq!(r.guest.u32(TICKS).unwrap(), 7);
        assert_eq!(r.guest.u32(C + 0x2c).unwrap(), 9);
    }

    #[test]
    fn the_frame_steps_and_the_bounds_reset() {
        let mut g = guest();
        requests(&mut g, &[]);
        let r = tick(g, 0);
        let g = &r.guest;
        assert_eq!(
            (
                g.u32(C + 0x2c).unwrap(),
                g.u32(C + 0x38).unwrap(),
                g.u32(TICKS).unwrap()
            ),
            (0, 42, 8)
        );
        for o in (0x44..=0x60).step_by(4) {
            assert_eq!(g.u32(C + o).unwrap(), 0x7fff_ffff);
        }
    }

    #[test]
    fn the_frame_wraps_by_renormalising_ages() {
        let mut g = guest();
        array(&mut g, ENTRIES, 0x20, &[0, 2]);
        g.put_u32(ENTRIES + 0x100 + 0x14, 0x7fff_fff0)
            .put_u32(ENTRIES + 0x100 + 0x40 + 0x14, 5);
        g.put_u32(C + 0x38, 0x7fff_ffff);
        renormalise(&mut g, C).unwrap();
        assert_eq!(g.u32(C + 0x38).unwrap(), 0x101);
        assert_eq!(g.u32(ENTRIES + 0x100 + 0x14).unwrap(), 0x100 - 0xf);
        assert_eq!(g.u32(ENTRIES + 0x100 + 0x40 + 0x14).unwrap(), 0);
    }

    #[test]
    fn requests_free_or_place_in_two_passes() {
        let mut g = guest();
        requests(&mut g, &[(0, true), (1, false), (2, false)]);
        let r = tick(g, 0x0063_f000);
        let calls: Vec<(u32, Option<u32>, Vec<u32>)> = r
            .calls
            .iter()
            .map(|c| (c.target, c.eax, c.args.clone()))
            .collect();
        assert_eq!(
            calls,
            [
                (PLACE, Some(1), vec![]),
                (READ, Some(0x0063_f000), vec![READ_FLAGS, 1]),
                (PLACE, Some(2), vec![]),
                (READ, Some(0x0063_f000), vec![READ_FLAGS, 2]),
            ],
            "pass one places request 1; pass two frees 0 and places 2"
        );
        assert_eq!(r.guest.u32(R + 0x80).unwrap(), 0, "all three freed");
    }

    #[test]
    fn eight_started_stop_the_passes_and_a_refused_place_keeps_the_request() {
        let mut g = guest();
        array(&mut g, P, 0x10, &(0..8).collect::<Vec<_>>());
        requests(&mut g, &[(1, false)]);
        assert!(tick(g, 0).calls.is_empty());
        let mut g = guest();
        requests(&mut g, &[(1, false)]);
        let r = tick(g, 0);
        assert_eq!(
            r.calls.iter().map(|c| c.target).collect::<Vec<_>>(),
            [PLACE, PLACE]
        );
        assert_eq!(r.guest.u32(R + 0x80).unwrap(), 1, "kept");
    }
}
