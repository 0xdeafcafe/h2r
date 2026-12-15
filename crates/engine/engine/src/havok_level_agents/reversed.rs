//! The three reversed level agents' process calls (`vt[+0x10]`): the
//! BV-tree agent's `0x2eb990` (tables `0x412adc`, `0x412b28`), the welding
//! agent's `0x2faa60` (`0x412f7c`) and the sphere welding agent's
//! `0x2fb910` (`0x412fd0`). Each is one 95-byte body
//! (docs/engine/sim-havok/havok-level-agents.md, "Reversed agents"):
//!
//! | # | Retail | Here |
//! |---|---|---|
//! | 1 | `esi = [[collector] + 4]`, the point count before the call | [`count`] |
//! | 2 | the direct process call (`0x2ea410`, `0x2fa2f0`, `0x2fb150`), ecx the agent, with A and B swapped: `(B, A, input, collector)` | a guest call; the direct call's own entry answers it |
//! | 3 | each point appended, `i` from `esi` while `i < [[collector] + 4]` (signed, the count read again each pass): the normal at `[collector] + 0x30 i + 0x10` `xorps` the mask at `0x4124a0` | [`flip`] |
//! | 4 | `ret 0x10`, eax the last `[collector]` read | [`Ret`] |
//!
//! The pair pass (`havok_passes::collide`) runs the same steps inline for
//! the agents it reaches; these entries answer the lifted callers.
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};

/// The BV-tree agent's direct and reversed process calls.
pub const TREE: u32 = 0x002e_a410;
pub const TREE_REVERSED: u32 = 0x002e_b990;
/// The welding agent's.
pub const WELD: u32 = 0x002f_a2f0;
pub const WELD_REVERSED: u32 = 0x002f_aa60;
/// The sphere welding agent's.
pub const SPHERE_WELD: u32 = 0x002f_b150;
pub const SPHERE_WELD_REVERSED: u32 = 0x002f_b910;
/// The sign mask the normals are `xorps`ed with.
pub const SIGNS: u32 = 0x0041_24a0;
/// A contact point's stride in the collector's array, and its normal.
pub const POINT_BYTES: u32 = 0x30;
pub const POINT_NORMAL: u32 = 0x10;
/// The bytes the body keeps below its entry esp before the call (`push ebp`,
/// the 16-byte alignment, `sub esp, 8`, `push esi`, `push edi`): at most
/// 0x20.
const FRAME: u32 = 0x20;

/// The direct calls the three make that stay lifted: kept in the lift for
/// them. The BV-tree agent's `0x2ea410` and the sphere welding agent's
/// `0x2fb150` are typed entries (`tree`, `sphere_weld`).
pub const GUEST_CALLS: &[u32] = &[WELD];

/// The point count of the collector's array: `[[collector] + 4]`.
pub fn count(m: &dyn GuestMemory, collector: u32) -> Result<u32, MemFault> {
    m.u32(m.u32(collector)?.wrapping_add(4))
}

/// Step 3: the normals of the points from `first` on, sign-flipped in
/// every lane as `xorps` flips them (NaN payloads kept). Returns the array
/// pointer the loop read last (eax at the return).
pub fn flip(m: &mut dyn GuestMemory, collector: u32, first: u32) -> Result<u32, MemFault> {
    let mut mask = [0u8; 16];
    m.read(SIGNS, &mut mask)?;
    let mut i = first;
    loop {
        let array = m.u32(collector)?;
        let end = m.u32(array.wrapping_add(4))?;
        if (i as i32) >= (end as i32) {
            return Ok(array);
        }
        let points = m.u32(array)?;
        let normal = points.wrapping_add(i.wrapping_mul(POINT_BYTES)).wrapping_add(POINT_NORMAL);
        let mut bits = [0u8; 16];
        m.read(normal, &mut bits)?;
        for (b, k) in bits.iter_mut().zip(mask) {
            *b ^= k;
        }
        m.write(normal, &bits)?;
        i = i.wrapping_add(1);
    }
}

async fn reversed(cx: Cx, direct: u32) -> EntryResult {
    let e = cx.entry();
    let (a, b, input, collector) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?, cx.arg(3)?);
    let first = cx.read(|m| count(m, collector))?;
    cx.call_as("the reversed agent's direct process call", GuestCall::new(direct).ecx(e.ecx).args([b, a, input, collector]).reserve(FRAME)).await?;
    let eax = cx.write(|m| flip(m, collector, first))?;
    Ok(Ret::new(eax, 0x10))
}

/// `0x2eb990`.
pub fn tree_entry(cx: Cx) -> EntryFuture {
    Box::pin(reversed(cx, TREE))
}

/// `0x2faa60`.
pub fn weld_entry(cx: Cx) -> EntryFuture {
    Box::pin(reversed(cx, WELD))
}

/// `0x2fb910`.
pub fn sphere_weld_entry(cx: Cx) -> EntryFuture {
    Box::pin(reversed(cx, SPHERE_WELD))
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::entry::{self, Regs};
    use guest_layout::testing::FakeGuest;

    const STACK: u32 = 0x8800;
    const COLLECTOR: u32 = 0x9000;
    const ARRAY: u32 = 0x9100;
    const POINTS: u32 = 0xa000;

    /// One point before the call, the callee appends two: only those two
    /// normals flip, every lane, and the swapped call is made.
    #[test]
    fn the_appended_normals_flip_and_a_and_b_swap() {
        for (f, direct) in [(tree_entry as fn(Cx) -> EntryFuture, TREE), (weld_entry, WELD), (sphere_weld_entry, SPHERE_WELD)] {
            let mut g = FakeGuest::new();
            g.map(0x8000, 0x4000).map(SIGNS & !0xfff, 0x1000);
            for k in 0..4 {
                g.put_u32(SIGNS + 4 * k, 0x8000_0000);
            }
            g.put_u32(COLLECTOR, ARRAY).put_u32(ARRAY, POINTS).put_u32(ARRAY + 4, 1);
            for i in 0..3u32 {
                for k in 0..4 {
                    g.put_u32(POINTS + POINT_BYTES * i + POINT_NORMAL + 4 * k, 0x3f80_0000 + k);
                }
            }
            for (i, v) in [0x1234_5678, 0xa, 0xb, 0xc, COLLECTOR].into_iter().enumerate() {
                g.put_u32(STACK + 4 * i as u32, v);
            }
            let regs = Regs { ecx: 0x7000, esp: STACK, ..Default::default() };
            let run = entry::testing::run(&f, g, regs, |call, m| {
                assert_eq!((call.target, call.ecx, call.args.clone()), (direct, Some(0x7000), vec![0xb, 0xa, 0xc, COLLECTOR]));
                m.set_u32(ARRAY + 4, 3).unwrap();
                Regs::default()
            });
            assert_eq!(run.result, Ok(Ret::new(ARRAY, 0x10)));
            let lane = |i: u32, k: u32| run.guest.u32(POINTS + POINT_BYTES * i + POINT_NORMAL + 4 * k).unwrap();
            assert_eq!((0..4).map(|k| lane(0, k)).collect::<Vec<_>>(), [0x3f80_0000, 0x3f80_0001, 0x3f80_0002, 0x3f80_0003]);
            for i in 1..3 {
                assert_eq!((0..4).map(|k| lane(i, k)).collect::<Vec<_>>(), [0xbf80_0000, 0xbf80_0001, 0xbf80_0002, 0xbf80_0003]);
            }
        }
    }
}
