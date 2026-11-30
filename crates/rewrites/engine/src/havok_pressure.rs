//! `0x00146bf0`, the physics memory pressure check, and its level read
//! `0x00146fd0` with the pool usage `0x0022cb90` (docs/engine/sim-rewrite-havok.md).
//!
//! Retail's check:
//!
//! | Step | Retail | Here |
//! |---|---|---|
//! | 1 | byte `[0x47f05b]` set: return | [`pressure`] returns |
//! | 2 | `0x146fd0`: the level, the largest of three | [`level`] |
//! | 3 | byte `[0x47f05b]` = 1 | the same store |
//! | 4 | level below 2: byte = 0, return | the same stores |
//! | 5 | level 2 or more: the rebuild loop `0x1c4040`, `0x1c27a0`, `0x1c2690`, `0x146b80`, `0x146da0`, `0x1c4590` | a named gap, [`LOOP_GAP`] |
//!
//! The level is 3 for a pool whose entry count (`+0x20`) is above 0 at
//! `[0x4798a0]` or `[0x47989c]`; and the heap's own, for the pool at
//! `[0x479898]`: 3 unless `[pool + 0xf0340] * [0x45dc34]` is below
//! `[0x44ae88]`, else the usage `0x22cb90` against `[0x45dc30]` (3),
//! `[0x45dc2c]` (2) and `[0x45dc28]` (1), each "below" a quiet-NaN-is-not-below
//! `comiss`. No pool at `[0x479898]` is level 0.

use guest_layout::memory::{GuestMemory, MemFault};

type R<T> = Result<T, MemFault>;

/// The re-entrancy byte: set while a check runs.
pub const ACTIVE: u32 = 0x0047_f05b;
const POOL_A: u32 = 0x0047_98a0;
const POOL_B: u32 = 0x0047_989c;
const HEAP: u32 = 0x0047_9898;
const COUNT: u32 = 0x20;
const HEAP_BYTES: u32 = 0x000f_0340;
const BYTES_SCALE: u32 = 0x0045_dc34;
const BYTES_LIMIT: u32 = 0x0044_ae88;
const USAGE_LIMITS: [u32; 3] = [0x0045_dc30, 0x0045_dc2c, 0x0045_dc28];
const USAGE_SCALE: u32 = 0x0045_dc24;

/// The text of the stop at level 2 and above.
pub const LOOP_GAP: &str = "physics.pressure: level 2 or more needs the rebuild loop 0x1c4040, 0x1c27a0, 0x1c2690, 0x146b80, 0x146da0, 0x1c4590 (0x146bf0)";

fn f(bits: u32) -> f32 {
    f32::from_bits(bits)
}

/// `0x22cb90(heap)`: the sum over 16 slots of `(used - freed) * size`, as `i32`
/// then `f32`, times `[0x45dc24]`.
fn usage(m: &dyn GuestMemory, heap: u32) -> R<f32> {
    let mut at = heap.wrapping_add(0xf0384);
    let mut sum = 0u32;
    for _ in 0..16 {
        let used = m.u32(at)?.wrapping_sub(m.u32(at.wrapping_add(0x44))?);
        let size = m.u32(at.wrapping_sub(0xf02dc))?;
        sum = sum.wrapping_add(used.wrapping_mul(size));
        at = at.wrapping_sub(4);
    }
    Ok(sum as i32 as f32 * f(m.u32(USAGE_SCALE)?))
}

/// A pool with entries is level 3, no pool is 0.
fn pool_level(m: &dyn GuestMemory, at: u32) -> R<i32> {
    let pool = m.u32(at)?;
    Ok(if pool != 0 && (m.u32(pool.wrapping_add(COUNT))? as i32) > 0 { 3 } else { 0 })
}

/// `0x146fd0`: the pressure level, 0 to 3.
pub fn level(m: &dyn GuestMemory) -> R<i32> {
    let (a, b) = (pool_level(m, POOL_A)?, pool_level(m, POOL_B)?);
    let heap = m.u32(HEAP)?;
    let own = if heap == 0 {
        0
    } else {
        // `comiss limit, value; jbe`: not below, or unordered, is the next level up.
        let bytes = m.u32(heap.wrapping_add(HEAP_BYTES))? as i32 as f32 * f(m.u32(BYTES_SCALE)?);
        if !(f(m.u32(BYTES_LIMIT)?) > bytes) {
            3
        } else {
            let used = usage(m, heap)?;
            let mut level = 3;
            for (limit, next) in USAGE_LIMITS.into_iter().zip([3, 2, 1]) {
                level = next;
                if !(f(m.u32(limit)?) > used) {
                    break;
                }
                level = next - 1;
            }
            level
        }
    };
    Ok(a.max(b).max(own))
}

/// `0x146bf0`: one check. Level 2 and above is a named gap and the check
/// carries on as if the world were relieved.
pub fn pressure(m: &mut dyn GuestMemory) -> R<()> {
    if m.u8(ACTIVE)? != 0 {
        return Ok(());
    }
    let level = level(m)?;
    m.set_u8(ACTIVE, 1)?;
    if level >= 2 {
        logging::gap!((), "{LOOP_GAP}, level {level}");
    }
    m.set_u8(ACTIVE, 0)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const HEAP_AT: u32 = 0x0060_0000;

    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        for page in [0x0047_f000, 0x0047_9000, 0x0045_d000, 0x0044_a000] {
            g.map(page, 0x1000);
        }
        g.map(HEAP_AT, 0x0010_0000);
        // Retail's constants shape: bytes scale 1, limit 100, usage limits 400, 300, 200, scale 1.
        g.put_f32(BYTES_SCALE, 1.0).put_f32(BYTES_LIMIT, 100.0).put_f32(USAGE_SCALE, 1.0);
        g.put_f32(USAGE_LIMITS[0], 400.0).put_f32(USAGE_LIMITS[1], 300.0).put_f32(USAGE_LIMITS[2], 200.0);
        g
    }

    /// Usage `n`: slot 0 (the one `0xf0384` over) holds `n` used, size 1.
    fn heap(g: &mut FakeGuest, bytes: u32, n: u32) {
        g.put_u32(HEAP, HEAP_AT).put_u32(HEAP_AT + HEAP_BYTES, bytes).put_u32(HEAP_AT + 0xf0384, n).put_u32(HEAP_AT + 0xf0384 - 0xf02dc, 1);
    }

    #[test]
    fn no_pools_is_level_zero_and_the_flag_stays_clear() {
        let mut g = guest();
        assert_eq!(level(&g).unwrap(), 0);
        pressure(&mut g).unwrap();
        assert_eq!(g.u8(ACTIVE).unwrap(), 0);
    }

    #[test]
    fn the_heap_levels_follow_its_usage() {
        let mut g = guest();
        for (bytes, used, want) in [(1000, 0, 3), (50, 500, 3), (50, 350, 2), (50, 250, 1), (50, 100, 0)] {
            heap(&mut g, bytes, used);
            assert_eq!(level(&g).unwrap(), want, "bytes {bytes} used {used}");
        }
    }

    #[test]
    fn the_largest_of_the_three_wins() {
        let mut g = guest();
        let pool = 0x0060_0000 + 0xf1000;
        g.put_u32(POOL_B, pool).put_u32(pool + COUNT, 1);
        assert_eq!(level(&g).unwrap(), 3);
        g.put_u32(pool + COUNT, 0);
        assert_eq!(level(&g).unwrap(), 0);
    }

    #[test]
    fn a_check_inside_a_check_returns_at_once() {
        let mut g = guest();
        g.put_u8(ACTIVE, 1);
        pressure(&mut g).unwrap();
        assert_eq!(g.u8(ACTIVE).unwrap(), 1);
    }

    #[test]
    #[should_panic(expected = "physics.pressure: level 2 or more")]
    fn level_two_is_a_named_stop() {
        let mut g = guest();
        heap(&mut g, 50, 350);
        let _ = pressure(&mut g);
    }
}
