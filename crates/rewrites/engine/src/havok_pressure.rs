//! `0x00146bf0`, the physics memory pressure check, and its level read
//! `0x00146fd0` with the pool usage `0x0022cb90` (docs/engine/sim-rewrite-havok.md).
//!
//! Retail's check:
//!
//! | Step | Retail | Here |
//! |---|---|---|
//! | 1 | byte `[0x47f05b]` set: return | [`Check`] is done at once |
//! | 2 | `0x146fd0`: the level, the largest of three | [`level`] |
//! | 3 | byte `[0x47f05b]` = 1 | the same store |
//! | 4 | level below 2: byte = 0, return | the same stores |
//! | 5 | level 2 or more: the rebuild loop (three rounds of three tiers: `0x1c4590(1)` at level 3, `0x1c4040` evictions, `0x146da0` = `0x1c27a0`, `0x1c2690`, `0x146b80`) | [`Check`], a stage machine over four callouts ([`Out`]); `0x146b80` and `0x146da0` inline |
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

/// The game-time record's pointer; the tick counter is the word at `+8`.
const TIME_RECORD: u32 = 0x0051_0c54;
/// The tick of the last rebuild, -1 for none.
const LAST: u32 = 0x0047_9884;
/// Set while the teardown's rebuild runs.
const REBUILDING: u32 = 0x0047_f05a;
/// The pool `0x146b80` rebuilds: its data pointer, ready byte and base.
const POOL_DATA: u32 = 0x0051_0c44;
const POOL_READY: u32 = 0x0051_0c48;
const POOL_BASE: u32 = 0x0047_9888;
const POOL_AT: u32 = 0x0010_5410;
const POOL_BYTES: u32 = 0x0004_52e8;
const POOL_TABLE: u32 = 0x0045_76a4;
/// Rounds over the tiers, tiers per round, and eviction attempts per tier.
const ROUNDS: u32 = 3;
const TIERS: u32 = 3;
const ATTEMPTS: u32 = 0x32;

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

/// `0x146b80`: the pool at `[0x479888] + 0x105410` is made over the data at
/// `[0x510c44]`, aligned up to 16 bytes, and becomes `[0x47989c]`.
pub fn rebuild_pool(m: &mut dyn GuestMemory) -> R<()> {
    let (mut data, mut bytes) = (m.u32(POOL_DATA)?, POOL_BYTES);
    m.set_u8(POOL_READY, 1)?;
    if data & 0xf != 0 {
        let pad = data.wrapping_neg() & 0xf;
        data = data.wrapping_add(pad);
        bytes = bytes.wrapping_sub(pad);
    }
    let pool = m.u32(POOL_BASE)?.wrapping_add(POOL_AT);
    if pool == 0 {
        return m.set_u32(POOL_B, 0);
    }
    m.set_u32(pool.wrapping_add(4), 1)?;
    for at in [0x8, 0xc, 0x10, 0x20] {
        m.set_u32(pool.wrapping_add(at), 0)?;
    }
    m.set_u32(pool.wrapping_add(0x14), u32::MAX)?;
    m.set_u32(pool.wrapping_add(0x18), data)?;
    m.set_u32(pool.wrapping_add(0x1c), bytes & 0x0fff_fffc)?;
    m.set_u32(pool, POOL_TABLE)?;
    m.set_u32(POOL_B, pool)
}

/// A guest call the loop makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    /// `0x1c4590(1)`: the level 3 report (`ret 4`).
    Report,
    /// `0x1c4040`: one eviction (thiscall, `ecx` = the round, `al` = the last tier, stack `(step, recent, -1)`, `ret 0xc`, `al` = evicted).
    /// `step` is 1 from the second tier on; `recent` is whether a rebuild ran fewer than 10 ticks ago.
    Evict { round: u32, last: bool, step: bool, recent: bool },
    /// `0x1c27a0`: the world's teardown.
    Teardown,
    /// `0x1c2690`: the world's rebuild.
    Rebuild,
}

/// What the check does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Call(Out),
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Start,
    /// The top of a round: the level test.
    Round,
    /// The level 3 report returned (or was not owed): the level is read again.
    Reported,
    /// The top of a tier.
    Tier,
    /// An eviction attempt.
    Try,
    /// The eviction returned.
    Evicted,
    /// The teardown returned.
    TornDown,
    /// The rebuild returned.
    Rebuilt,
    /// The attempt's end.
    Tail,
    NextTier,
    NextRound,
    Finished,
    Done,
}

/// Where the teardown and rebuild return to: the attempt's end after a
/// success, the next tier after a failure (`0x146da0`'s call).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Resume {
    Tail,
    Tier,
}

/// `0x146bf0`: one check, as guest calls between memory steps. [`Check::advance`]
/// takes the `eax` of the call it last asked for (the first is asked for with 0).
#[derive(Clone, Debug)]
pub struct Check {
    stage: Stage,
    resume: Resume,
    /// `edi`: the level as retail holds it.
    level: i32,
    round: u32,
    tier: u32,
    /// The successful evictions this round, and the attempts this tier.
    evicted: u32,
    tries: u32,
    recent: bool,
    /// Whether the pool `[0x47989c]` existed before the teardown.
    pool: bool,
}

impl Default for Check {
    fn default() -> Self {
        Check::new()
    }
}

impl Check {
    pub fn new() -> Self {
        Check { stage: Stage::Start, resume: Resume::Tail, level: 0, round: 0, tier: 0, evicted: 0, tries: 0, recent: false, pool: false }
    }

    /// The next call, or [`Step::Done`]. The re-entrancy byte stops a check inside a check.
    pub fn advance(&mut self, m: &mut dyn GuestMemory, eax: u32) -> R<Step> {
        loop {
            match self.stage {
                Stage::Start => {
                    if m.u8(ACTIVE)? != 0 {
                        self.stage = Stage::Done;
                        return Ok(Step::Done);
                    }
                    self.level = level(m)?;
                    m.set_u8(ACTIVE, 1)?;
                    self.stage = Stage::Round;
                }
                Stage::Round => {
                    if self.level < 2 {
                        self.stage = Stage::Finished;
                        continue;
                    }
                    self.evicted = 0;
                    self.stage = Stage::Reported;
                    if self.level >= 3 {
                        return Ok(Step::Call(Out::Report));
                    }
                }
                Stage::Reported => {
                    self.level = level(m)?;
                    self.tier = 0;
                    self.stage = Stage::Tier;
                }
                Stage::Tier => {
                    if self.level < 2 {
                        self.stage = Stage::NextRound;
                        continue;
                    }
                    self.tries = 0;
                    self.stage = Stage::Try;
                }
                Stage::Try => {
                    let last = m.u32(LAST)?;
                    self.recent = false;
                    if last != u32::MAX {
                        let time = m.u32(TIME_RECORD)?;
                        self.recent = (m.u32(time.wrapping_add(8))?.wrapping_sub(last) as i32) < 10;
                    }
                    self.stage = Stage::Evicted;
                    return Ok(Step::Call(Out::Evict { round: self.round, last: self.tier == 2, step: self.tier > 1, recent: self.recent }));
                }
                Stage::Evicted => {
                    if eax & 0xff != 0 {
                        self.level = level(m)?;
                        if self.level < 2 {
                            self.stage = Stage::NextTier;
                            continue;
                        }
                        self.evicted += 1;
                        self.tries += 1;
                        self.stage = Stage::Tail;
                        if self.evicted % 8 == 0 {
                            self.resume = Resume::Tail;
                            self.pool = m.u32(POOL_B)? != 0;
                            self.stage = Stage::TornDown;
                            return Ok(Step::Call(Out::Teardown));
                        }
                    } else if self.round != 0 || self.recent {
                        self.stage = Stage::NextTier;
                    } else {
                        // `0x146da0`.
                        self.resume = Resume::Tier;
                        self.pool = m.u32(POOL_B)? != 0;
                        self.stage = Stage::TornDown;
                        return Ok(Step::Call(Out::Teardown));
                    }
                }
                Stage::TornDown => {
                    m.set_u8(REBUILDING, 1)?;
                    self.stage = Stage::Rebuilt;
                    return Ok(Step::Call(Out::Rebuild));
                }
                Stage::Rebuilt => {
                    m.set_u8(REBUILDING, 0)?;
                    if self.pool && m.u32(POOL_B)? == 0 {
                        rebuild_pool(m)?;
                    }
                    self.level = level(m)?;
                    let time = m.u32(TIME_RECORD)?;
                    let now = m.u32(time.wrapping_add(8))?;
                    m.set_u32(LAST, now)?;
                    self.stage = if self.resume == Resume::Tail { Stage::Tail } else { Stage::NextTier };
                }
                Stage::Tail => {
                    self.stage = if self.tries <= ATTEMPTS { Stage::Try } else { Stage::NextTier };
                }
                Stage::NextTier => {
                    self.tier += 1;
                    self.stage = if self.tier < TIERS { Stage::Tier } else { Stage::NextRound };
                }
                Stage::NextRound => {
                    self.round += 1;
                    self.stage = if self.round < ROUNDS { Stage::Round } else { Stage::Finished };
                }
                Stage::Finished => {
                    m.set_u8(ACTIVE, 0)?;
                    self.stage = Stage::Done;
                    return Ok(Step::Done);
                }
                Stage::Done => return Ok(Step::Done),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const HEAP_AT: u32 = 0x0060_0000;
    const TIME_AT: u32 = 0x0070_0000;

    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        for page in [0x0047_f000, 0x0047_9000, 0x0045_d000, 0x0044_a000, 0x0051_0000, TIME_AT] {
            g.map(page, 0x1000);
        }
        g.map(HEAP_AT, 0x0010_0000);
        // Retail's constants shape: bytes scale 1, limit 100, usage limits 400, 300, 200, scale 1.
        g.put_f32(BYTES_SCALE, 1.0).put_f32(BYTES_LIMIT, 100.0).put_f32(USAGE_SCALE, 1.0);
        g.put_f32(USAGE_LIMITS[0], 400.0).put_f32(USAGE_LIMITS[1], 300.0).put_f32(USAGE_LIMITS[2], 200.0);
        g.put_u32(TIME_RECORD, TIME_AT).put_u32(TIME_AT + 8, 100).put_u32(LAST, u32::MAX);
        g
    }

    /// Usage `n`: slot 0 (the one `0xf0384` over) holds `n` used, size 1.
    fn heap(g: &mut FakeGuest, bytes: u32, n: u32) {
        g.put_u32(HEAP, HEAP_AT).put_u32(HEAP_AT + HEAP_BYTES, bytes).put_u32(HEAP_AT + 0xf0384, n).put_u32(HEAP_AT + 0xf0384 - 0xf02dc, 1);
    }

    /// Run a check, answering each call with `answer`.
    fn drive(g: &mut FakeGuest, mut answer: impl FnMut(&Out, &mut FakeGuest) -> u32) -> Vec<Out> {
        let (mut check, mut eax, mut calls) = (Check::new(), 0, Vec::new());
        loop {
            match check.advance(g, eax).unwrap() {
                Step::Done => return calls,
                Step::Call(out) => {
                    eax = answer(&out, g);
                    calls.push(out);
                }
            }
        }
    }

    #[test]
    fn no_pools_is_level_zero_and_the_flag_stays_clear() {
        let mut g = guest();
        assert_eq!(level(&g).unwrap(), 0);
        assert!(drive(&mut g, |_, _| 0).is_empty());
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
        heap(&mut g, 50, 350);
        assert!(drive(&mut g, |_, _| 0).is_empty());
        assert_eq!(g.u8(ACTIVE).unwrap(), 1);
    }

    fn evict(round: u32, last: bool, step: bool, recent: bool) -> Out {
        Out::Evict { round, last, step, recent }
    }

    #[test]
    fn level_two_with_nothing_to_evict_rebuilds_once_then_tries_each_tier() {
        let mut g = guest();
        heap(&mut g, 50, 350);
        let calls = drive(&mut g, |_, _| 0);
        // The first failed eviction of round 0 tears the world down; the rebuild stamps the tick, so the rest are recent.
        let mut want = vec![evict(0, false, false, false), Out::Teardown, Out::Rebuild, evict(0, false, false, true), evict(0, true, true, true)];
        for round in 1..3 {
            want.extend([evict(round, false, false, true), evict(round, false, false, true), evict(round, true, true, true)]);
        }
        assert_eq!(calls, want);
        assert_eq!(g.u8(ACTIVE).unwrap(), 0);
        assert_eq!(g.u8(REBUILDING).unwrap(), 0);
        assert_eq!(g.u32(LAST).unwrap(), 100);
    }

    #[test]
    fn level_three_reports_first_and_a_success_that_relieves_ends_the_tier() {
        let mut g = guest();
        let pool = HEAP_AT + 0xf1000;
        g.put_u32(POOL_A, pool).put_u32(pool + COUNT, 1);
        // The first eviction frees the pool: level 0, so every tier ends.
        let calls = drive(&mut g, |out, g| {
            if matches!(out, Out::Evict { .. }) {
                g.put_u32(pool + COUNT, 0);
                return 1;
            }
            0
        });
        assert_eq!(calls, [Out::Report, evict(0, false, false, false)]);
    }

    #[test]
    fn every_eighth_success_tears_the_world_down() {
        let mut g = guest();
        let pool = HEAP_AT + 0xf1000;
        g.put_u32(POOL_A, pool).put_u32(pool + COUNT, 1);
        // Every eviction succeeds and the level stays 3: 51 attempts a tier.
        let calls = drive(&mut g, |out, _| u32::from(matches!(out, Out::Evict { .. })));
        assert_eq!(calls[0], Out::Report);
        assert!(calls[1..9].iter().all(|c| matches!(c, Out::Evict { .. })));
        assert_eq!(calls[9..11], [Out::Teardown, Out::Rebuild]);
        // Three rounds of three tiers of 51 attempts; a round's 153 successes tear down at 8, 16, ... 152.
        assert_eq!(calls.iter().filter(|c| matches!(c, Out::Evict { .. })).count(), 3 * 3 * 51);
        assert_eq!(calls.iter().filter(|c| **c == Out::Teardown).count(), 3 * 19);
        assert_eq!(calls.iter().filter(|c| **c == Out::Report).count(), 3);
        assert_eq!(g.u8(ACTIVE).unwrap(), 0);
    }

    #[test]
    fn the_pool_the_teardown_found_is_rebuilt_when_the_rebuild_left_none() {
        let mut g = guest();
        g.put_u32(POOL_B, HEAP_AT + 0xf2000);
        heap(&mut g, 50, 350);
        let base = HEAP_AT;
        g.put_u32(POOL_BASE, base - POOL_AT).put_u32(POOL_DATA, 0x0070_0004);
        drive(&mut g, |out, g| {
            if *out == Out::Rebuild {
                g.put_u32(POOL_B, 0);
            }
            0
        });
        assert_eq!(g.u32(POOL_B).unwrap(), base);
        assert_eq!(g.u32(base).unwrap(), POOL_TABLE);
        assert_eq!(g.u32(base + 0x18).unwrap(), 0x0070_0010);
        assert_eq!(g.u32(base + 0x1c).unwrap(), (POOL_BYTES - 12) & 0x0fff_fffc);
        assert_eq!(g.u32(base + 0x14).unwrap(), u32::MAX);
        assert_eq!(g.u8(POOL_READY).unwrap(), 1);
    }
}
