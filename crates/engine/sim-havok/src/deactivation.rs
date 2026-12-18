//! The deactivation test `0x00316b30` (docs/engine/sim-havok/havok-integrate.md):
//! thiscall on the island, two stack arguments (the out byte, the step),
//! `ret 8`. It returns the out pointer in eax, and `0x0030fef0` reads the
//! byte: 1 deactivates the island.
//!
//! [`test`] runs the entry on a [`Journal`]: both timers, the two period
//! compares, and on the period that fired each entity's deactivator
//! through `entity+0x54`, slot `+0x14` for the first period and `+0x18`
//! for the second. The deactivators are the functions the image installs
//! ([`Deactivator`]); any other slot target declines. Every float
//! operation is one guest instruction: x87 under the control word, packed
//! and scalar SSE under the MXCSR, with every exception masked: an
//! infinity or a NaN loads, computes and compares as on the machine (a
//! compare with a NaN is unordered, so no period fires and no entity
//! rests). The reference centres a deactivator starts with are
//! `FLT_MAX` (`0x00314710`), so its first check squares to an infinite
//! distance and moves the references to the motion. On a [`Fallback`]
//! the journal is discarded and nothing has been written.
use crate::fp::{Arith, Exact};
use crate::jacobian::{above, below, lane, put_vector, shuf, vector, Fpu, Fx, Sse};
use crate::mem::Journal;
use crate::solver::load;
use std::sync::atomic::{AtomicU64, Ordering};
use x87::Mode;

/// The island's words the entry reads.
pub const ISLAND_WORLD: u32 = 0x20;
/// A signed byte: how many first-period checks in a row found every
/// entity at rest, up to [`COUNTER_LIMIT`].
pub const ISLAND_COUNTER: u32 = 0x2c;
pub const ISLAND_TIMER_A: u32 = 0x34;
pub const ISLAND_TIMER_B: u32 = 0x38;
pub const ISLAND_ENTITIES: u32 = 0x3c;
pub const ISLAND_ENTITY_COUNT: u32 = 0x40;
/// The world's two check periods.
pub const WORLD_PERIOD_A: u32 = 0x30;
pub const WORLD_PERIOD_B: u32 = 0x34;
pub const ENTITY_MOTION: u32 = 0x3c;
pub const ENTITY_DEACTIVATOR: u32 = 0x54;
/// The deactivator's slots for the two periods.
pub const SLOT_A: u32 = 0x14;
pub const SLOT_B: u32 = 0x18;
/// The counter's value at which a first-period pass deactivates.
pub const COUNTER_LIMIT: i8 = 5;
/// The motion's orientation and centre the deactivators compare with.
pub const MOTION_ORIENTATION: u32 = 0x30;
pub const MOTION_CENTER: u32 = 0xb0;

/// More entities than this decline before the loop.
pub const MAX_ENTITIES: u32 = 1 << 16;

/// Halo's object tables (`0x001d1910`): the header array, the object
/// definitions, the tag instances.
pub const OBJECT_HEADERS: u32 = 0x004e_0300;
pub const OBJECT_DEFINITIONS: u32 = 0x0051_e9b8;
pub const TAG_INSTANCES: u32 = 0x004e_3b44;
/// The Halo helper `0x000e5240` tail-calls when its object's flag is 1
/// ([`object_check`]).
pub const OBJECT_CHECK: u32 = 0x000e_4050;
/// The pointer to the game-time record whose half-word `+2` is the count
/// the check's age limit scales (`0x000e407f`).
pub const GAME_TIME: u32 = 0x0051_0c54;
/// The `mulss` constant that turns that count into the age limit.
pub const AGE_SCALE: u32 = 0x0045_df20;

/// Which of the two references a deactivator compares with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period {
    A,
    B,
}

impl Period {
    /// Reference centre, reference orientation, radius, angle.
    fn fields(self) -> [u32; 4] {
        match self {
            Self::A => [0x10, 0x20, 0x50, 0x54],
            Self::B => [0x30, 0x40, 0x58, 0x5c],
        }
    }
}

/// The scale on the orientation distance, both periods.
pub const DEACTIVATOR_SCALE: u32 = 0x08;

/// The deactivator functions the image installs, by slot target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deactivator {
    /// `0x003192a0`, both slots of the always-active vtable `0x00415100`:
    /// the entity is never at rest.
    Never,
    /// `0x003144b0` and `0x00314580`, the entity deactivator `0x00414abc`.
    Havok(Period),
    /// `0x001d1870` and `0x001d18c0`, Halo's subclass `0x00455950`: Halo's
    /// object check `0x001d1910`, then the Havok test.
    Halo(Period),
}

impl Deactivator {
    pub const NEVER: u32 = 0x0031_92a0;
    pub const HAVOK_A: u32 = 0x0031_44b0;
    pub const HAVOK_B: u32 = 0x0031_4580;
    pub const HALO_A: u32 = 0x001d_1870;
    pub const HALO_B: u32 = 0x001d_18c0;

    pub fn of(function: u32) -> Option<Self> {
        Some(match function {
            Self::NEVER => Self::Never,
            Self::HAVOK_A => Self::Havok(Period::A),
            Self::HAVOK_B => Self::Havok(Period::B),
            Self::HALO_A => Self::Halo(Period::A),
            Self::HALO_B => Self::Halo(Period::B),
            _ => return None,
        })
    }
}

/// Why a deactivation test runs the guest. Each is counted ([`fallbacks`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// A word the model needs is unmapped or unaligned, or a store the
    /// answer needs is not plain writable memory.
    Memory,
    /// A deactivator slot whose target is not a [`Deactivator`].
    Deactivator,
    /// Reserved: Halo's object check `0x000e4050` is ported
    /// ([`object_check`]) and no longer declines, so this stays at zero.
    Object,
    /// An unmasked float exception or an x87 stack not empty at the entry.
    /// A non-finite operand does not decline: under masked exceptions
    /// retail's answer is defined and the kernel computes it.
    Float,
    /// The monitor stream is on.
    Monitor,
    /// The guest answered an audited call whose return could not be
    /// observed, so it went uncompared.
    Unobserved,
}

impl Fallback {
    pub const ALL: [Fallback; 6] = [Self::Memory, Self::Deactivator, Self::Object, Self::Float, Self::Monitor, Self::Unobserved];

    pub fn name(self) -> &'static str {
        match self {
            Self::Memory => "memory",
            Self::Deactivator => "deactivator",
            Self::Object => "object",
            Self::Float => "float",
            Self::Monitor => "monitor",
            Self::Unobserved => "unobserved",
        }
    }
}

static FALLBACKS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

/// Count a call sent to the guest.
pub fn count(reason: Fallback) {
    FALLBACKS[reason as usize].fetch_add(1, Ordering::Relaxed);
}

/// The test's declines since start, by reason, in [`Fallback::ALL`] order.
pub fn fallbacks() -> [(&'static str, u64); 6] {
    Fallback::ALL.map(|f| (f.name(), FALLBACKS[f as usize].load(Ordering::Relaxed)))
}

struct Unit {
    mxcsr: u32,
    x: Fx,
}

impl Unit {
    fn new(fpu: Fpu) -> Self {
        Self { mxcsr: fpu.mxcsr, x: Fx { mode: Mode::from_cw(fpu.control) } }
    }
}

fn word(j: &Journal, at: u32) -> Result<u32, Fallback> {
    j.get(at).ok_or(Fallback::Memory)
}

fn byte(j: &Journal, at: u32) -> Result<u8, Fallback> {
    j.byte(at).ok_or(Fallback::Memory)
}

/// Store one byte: the word around it, with that byte replaced.
pub fn put_byte(j: &mut Journal, at: u32, value: u8) -> Option<()> {
    let aligned = at & !3;
    let shift = 8 * (at & 3);
    let old = j.get(aligned)?;
    j.put(aligned, (old & !(0xff << shift)) | u32::from(value) << shift)
}

/// The whole entry for `island` and the step `{dt, 1/dt}` at `step`. The
/// out byte is stored at `out` when given; the integrate phase's model
/// passes none, since the byte lands in its own dead frame. Returns the
/// out byte: whether the island deactivates.
pub fn test(j: &mut Journal, island: u32, out: Option<u32>, step: u32, fpu: Fpu) -> Result<bool, Fallback> {
    if !fpu.masked() {
        return Err(Fallback::Float);
    }
    let u = Unit::new(fpu);
    let at = |off: u32| island.wrapping_add(off);
    // 0x00316b30: both timers advance by dt.
    let dt = word(j, step)?;
    let timer_a = word(j, at(ISLAND_TIMER_A))?;
    let world = word(j, at(ISLAND_WORLD))?;
    let a = u.x.st(u.x.add(load(dt), load(timer_a)));
    j.put(at(ISLAND_TIMER_A), a).ok_or(Fallback::Memory)?;
    let timer_b = word(j, at(ISLAND_TIMER_B))?;
    let b = u.x.st(u.x.add(load(timer_b), load(dt)));
    j.put(at(ISLAND_TIMER_B), b).ok_or(Fallback::Memory)?;
    // 0x00316b51: each period fires when its timer is above it, ordered.
    let a = word(j, at(ISLAND_TIMER_A))?;
    let period_a = word(j, world.wrapping_add(WORLD_PERIOD_A))?;
    let fires_a = above(load(a), load(period_a));
    let period_b = word(j, world.wrapping_add(WORLD_PERIOD_B))?;
    let fires_b = above(load(b), load(period_b));
    let deactivate = if fires_a {
        let a = word(j, at(ISLAND_TIMER_A))?;
        let period = word(j, world.wrapping_add(WORLD_PERIOD_A))?;
        j.put(at(ISLAND_TIMER_A), u.x.st(u.x.sub(load(a), load(period)))).ok_or(Fallback::Memory)?;
        if at_rest(j, &u, island, SLOT_A)? {
            // 0x00316bc6: deactivate on the sixth pass in a row.
            let counter = byte(j, at(ISLAND_COUNTER))? as i8;
            let (next, out) = if counter < COUNTER_LIMIT { (counter.wrapping_add(1), false) } else { (0, true) };
            put_byte(j, at(ISLAND_COUNTER), next as u8).ok_or(Fallback::Memory)?;
            out
        } else {
            false
        }
    } else if fires_b {
        let period = word(j, world.wrapping_add(WORLD_PERIOD_B))?;
        j.put(at(ISLAND_TIMER_B), u.x.st(u.x.sub(load(b), load(period)))).ok_or(Fallback::Memory)?;
        at_rest(j, &u, island, SLOT_B)?
    } else {
        false
    };
    if let Some(out) = out {
        put_byte(j, out, u8::from(deactivate)).ok_or(Fallback::Memory)?;
    }
    Ok(deactivate)
}

/// `0x00316b88`: every entity's deactivator through `slot`, in array
/// order, none skipped. True when the island has no entity.
fn at_rest(j: &mut Journal, u: &Unit, island: u32, slot: u32) -> Result<bool, Fallback> {
    let count = word(j, island.wrapping_add(ISLAND_ENTITY_COUNT))? as i32;
    if count <= 0 {
        return Ok(true);
    }
    let mut all = true;
    let mut i: u32 = 0;
    loop {
        if i >= MAX_ENTITIES {
            return Err(Fallback::Memory);
        }
        let entities = word(j, island.wrapping_add(ISLAND_ENTITIES))?;
        let entity = word(j, entities.wrapping_add(4 * i))?;
        let deactivator = word(j, entity.wrapping_add(ENTITY_DEACTIVATOR))?;
        if deactivator == 0 {
            all = false;
        } else {
            let vt = word(j, deactivator)?;
            let function = word(j, vt.wrapping_add(slot))?;
            let class = Deactivator::of(function).ok_or(Fallback::Deactivator)?;
            if !run(j, u, class, deactivator, entity)? {
                all = false;
            }
        }
        i += 1;
        // The count is read again after every call.
        if (i as i32) >= word(j, island.wrapping_add(ISLAND_ENTITY_COUNT))? as i32 {
            return Ok(all);
        }
    }
}

/// One deactivator call: its out byte.
fn run(j: &mut Journal, u: &Unit, class: Deactivator, this: u32, entity: u32) -> Result<bool, Fallback> {
    match class {
        Deactivator::Never => Ok(false),
        Deactivator::Havok(period) => havok(j, u, period, this, entity),
        Deactivator::Halo(period) => {
            if halo_awake(j, u, this)? {
                Ok(false)
            } else {
                havok(j, u, period, this, entity)
            }
        }
    }
}

/// `0x003144b0` / `0x00314580`: at rest when the centre moved less than
/// the radius and the orientation less than the angle since the reference;
/// otherwise the reference moves to the motion's state.
fn havok(j: &mut Journal, u: &Unit, period: Period, this: u32, entity: u32) -> Result<bool, Fallback> {
    let [center, orientation, radius, angle] = period.fields();
    let mut sse = Sse { e: Exact::new(u.mxcsr) };
    let field = |off: u32| this.wrapping_add(off);
    let motion = word(j, entity.wrapping_add(ENTITY_MOTION))?;
    let r = word(j, field(radius))?;
    let r2 = u.x.mul(load(r), load(r));
    let vec = |j: &Journal, at: u32| vector(j, at).ok_or(Fallback::Memory);
    let moved = sse.sub(vec(j, field(center))?, vec(j, motion.wrapping_add(MOTION_CENTER))?);
    let moved = sse.mul(moved, moved);
    let distance = sse.hsum(moved);
    let q = vec(j, motion.wrapping_add(MOTION_ORIENTATION))?;
    let turned = sse.sub(vec(j, field(orientation))?, q);
    let turned = sse.mul(turned, turned);
    let pairs = sse.add(shuf(turned, 0x4e), turned);
    let turn = lane(sse.add(pairs, shuf(pairs, 0xb1)), 0);
    if sse.e.trapped {
        return Err(Fallback::Float);
    }
    // 0x00314528: `test ah,5; jp` continues only when strictly below, so an
    // infinite or NaN distance (a fresh deactivator's `FLT_MAX` centre,
    // `0x00314710`) is not at rest and moves the references below.
    if below(load(distance), r2) {
        let a = word(j, field(angle))?;
        let k = word(j, field(DEACTIVATOR_SCALE))?;
        let scaled = u.x.mul(load(turn), load(k));
        let a2 = u.x.mul(load(a), load(a));
        if above(a2, scaled) {
            return Ok(true);
        }
    }
    // 0x00314555: the orientation first, then the centre, read again.
    put_vector(j, field(orientation), q).ok_or(Fallback::Memory)?;
    let motion = word(j, entity.wrapping_add(ENTITY_MOTION))?;
    let c = vec(j, motion.wrapping_add(MOTION_CENTER))?;
    put_vector(j, field(center), c).ok_or(Fallback::Memory)?;
    Ok(false)
}

/// `0x001d1910`: Halo's object keeps the entity awake. Reads only.
fn halo_awake(j: &Journal, u: &Unit, this: u32) -> Result<bool, Fallback> {
    let headers = word(j, word(j, OBJECT_HEADERS)?.wrapping_add(0x44))?;
    let handle = word(j, this.wrapping_add(0x60))?;
    let header = headers.wrapping_add((handle & 0xffff).wrapping_mul(12));
    let object = word(j, header.wrapping_add(8))?;
    let definition = word(j, object.wrapping_add(0xb4))? & 0xffff;
    let definitions = word(j, word(j, OBJECT_DEFINITIONS)?.wrapping_add(0x44))?;
    let nodes = word(j, definitions.wrapping_add(definition.wrapping_mul(0xa0)).wrapping_add(0x70))?;
    let node = word(j, this.wrapping_add(0x64))?;
    let pinned = byte(j, nodes.wrapping_add(node.wrapping_mul(0x60)).wrapping_add(0x44))? == 1;
    match byte(j, header.wrapping_add(3))? {
        0 => {
            if byte(j, object.wrapping_add(0x34b))? == 1 {
                Ok(false)
            } else if pinned {
                Ok(true)
            } else {
                // 0x000e5240: flag 1 tail-calls 0x000e4050 with the handle.
                if byte(j, object.wrapping_add(0x3dc))? == 1 { object_check(j, u, handle) } else { Ok(false) }
            }
        }
        1 => Ok(pinned || moving(j, object)?),
        _ => Ok(pinned),
    }
}

/// `0x000e4050`, the object handle in eax: true when bit 0 of the object's
/// byte `+0xc1` is clear, bit 0 of its byte `+0x348` is set, its signed byte
/// `+0x399` (an age) is not below the game-time half-word times
/// [`AGE_SCALE`] (`cvtsi2ss`, `mulss` under the MXCSR, then `fld; fistp`
/// under the control word), its byte `+0x3dc` is 1 or 3 and its word `+0x14`
/// is `-1`. Reads only.
fn object_check(j: &Journal, u: &Unit, handle: u32) -> Result<bool, Fallback> {
    let headers = word(j, word(j, OBJECT_HEADERS)?.wrapping_add(0x44))?;
    let object = word(j, headers.wrapping_add((handle & 0xffff).wrapping_mul(12)).wrapping_add(8))?;
    if byte(j, object.wrapping_add(0xc1))? & 1 != 0 || byte(j, object.wrapping_add(0x348))? & 1 == 0 {
        return Ok(false);
    }
    // 0x000e407f: `movsx` of the half-word at `+2` (a half-word within one word).
    let at = word(j, GAME_TIME)?.wrapping_add(2);
    if at & 1 != 0 {
        return Err(Fallback::Memory);
    }
    let ticks = (word(j, at & !3)? >> (8 * (at & 2))) as u16 as i16;
    let mut e = Exact::new(u.mxcsr);
    let scaled = e.mul(f32::from(ticks).to_bits(), word(j, AGE_SCALE)?);
    if e.trapped {
        return Err(Fallback::Float);
    }
    // A non-finite product converts to the integer indefinite, `i32::MIN`.
    let (limit, _) = load(scaled).to_i32(u.x.mode, false);
    // 0x000e40a1: `movsx ecx, byte [obj+0x399]`, signed against the limit.
    let age = i32::from(byte(j, object.wrapping_add(0x399))? as i8);
    if age < limit {
        return Ok(false);
    }
    let kind = byte(j, object.wrapping_add(0x3dc))?;
    Ok((kind == 1 || kind == 3) && word(j, object.wrapping_add(0x14))? == u32::MAX)
}

/// `0x000efb60`: any of the object's tag-flagged speeds is not zero
/// (`ucomiss` against zero, unordered counting as not zero).
fn moving(j: &Journal, object: u32) -> Result<bool, Fallback> {
    let tag = word(j, object)? & 0xffff;
    let data = word(j, word(j, TAG_INSTANCES)?.wrapping_add(tag << 4).wrapping_add(8))?;
    let nonzero = |at: u32| -> Result<bool, Fallback> {
        // The Pentium III has no DAZ: a denormal is not zero.
        let bits = word(j, object.wrapping_add(at))?;
        Ok(f32::from_bits(bits) != 0.0)
    };
    if byte(j, data.wrapping_add(0x1ec))? & 1 != 0 && (nonzero(0x354)? || byte(j, object.wrapping_add(0x38b))? != 0xff) {
        return Ok(true);
    }
    let flags = word(j, data.wrapping_add(0x1ec))?;
    for (bit, at) in [(1, 0x35c), (2, 0x25c), (3, 0x260), (5, 0x358)] {
        if flags >> bit & 1 != 0 && nonzero(at)? {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::Words;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Heap(HashMap<u32, u32>);

    impl Words for Heap {
        fn get(&self, addr: u32) -> Option<u32> {
            self.0.get(&addr).copied().or(Some(0))
        }
    }

    const ISLAND: u32 = 0x2000;
    const WORLD: u32 = 0x9000;
    const STEP: u32 = 0x8000;
    const OUT: u32 = 0x7ff0;
    const FPU: Fpu = Fpu { mxcsr: 0x1f80, control: 0x027f };

    fn f(v: f32) -> u32 {
        v.to_bits()
    }

    /// An island of `n` entities with always-active deactivators.
    fn heap(n: u32, a: f32, b: f32) -> Heap {
        let mut h = Heap::default();
        let vt = 0x5000;
        h.0.insert(vt + SLOT_A, Deactivator::NEVER);
        h.0.insert(vt + SLOT_B, Deactivator::NEVER);
        for (at, v) in [
            (STEP, f(0.25)),
            (ISLAND + ISLAND_WORLD, WORLD),
            (ISLAND + ISLAND_TIMER_A, f(a)),
            (ISLAND + ISLAND_TIMER_B, f(b)),
            (ISLAND + ISLAND_ENTITIES, 0x3000),
            (ISLAND + ISLAND_ENTITY_COUNT, n),
            (WORLD + WORLD_PERIOD_A, f(1.0)),
            (WORLD + WORLD_PERIOD_B, f(4.0)),
        ] {
            h.0.insert(at, v);
        }
        for i in 0..n {
            let (entity, d) = (0x6000 + 0x100 * i, 0x7000 + 0x100 * i);
            h.0.insert(0x3000 + 4 * i, entity);
            h.0.insert(entity + ENTITY_DEACTIVATOR, d);
            h.0.insert(d, vt);
        }
        h
    }

    #[test]
    fn the_timers_advance_and_the_first_period_counts_passes() {
        // No entity: every pass is at rest, so the counter climbs to five,
        // then the sixth pass deactivates and clears it.
        let h = heap(0, 0.9, 0.0);
        for (counter, deactivates, next) in [(0u8, false, 1u8), (4, false, 5), (5, true, 0)] {
            let mut j = Journal::new(&h);
            put_byte(&mut j, ISLAND + ISLAND_COUNTER, counter).unwrap();
            assert_eq!(test(&mut j, ISLAND, Some(OUT), STEP, FPU), Ok(deactivates));
            assert_eq!(j.byte(ISLAND + ISLAND_COUNTER), Some(next));
            assert_eq!(j.byte(OUT), Some(u8::from(deactivates)));
            assert_eq!(j.get(ISLAND + ISLAND_TIMER_A), Some(f(0.9f32 + 0.25 - 1.0)));
            assert_eq!(j.get(ISLAND + ISLAND_TIMER_B), Some(f(0.25)));
        }
    }

    #[test]
    fn an_awake_entity_or_no_deactivator_keeps_the_island() {
        let mut h = heap(2, 0.9, 0.0);
        let mut j = Journal::new(&h);
        assert_eq!(test(&mut j, ISLAND, Some(OUT), STEP, FPU), Ok(false));
        assert_eq!(j.byte(ISLAND + ISLAND_COUNTER), Some(0), "the counter is left");
        h.0.insert(0x6000 + ENTITY_DEACTIVATOR, 0);
        assert_eq!(test(&mut Journal::new(&h), ISLAND, None, STEP, FPU), Ok(false));
    }

    #[test]
    fn the_second_period_deactivates_at_once() {
        let h = heap(0, 0.0, 3.9);
        let mut j = Journal::new(&h);
        assert_eq!(test(&mut j, ISLAND, Some(OUT), STEP, FPU), Ok(true));
        assert_eq!(j.get(ISLAND + ISLAND_TIMER_B), Some(f(3.9f32 + 0.25 - 4.0)));
        assert_eq!(j.byte(ISLAND + ISLAND_COUNTER), Some(0));
    }

    #[test]
    fn unknown_deactivators_and_unmasked_floats_decline() {
        let mut h = heap(1, 0.9, 0.0);
        h.0.insert(0x5000 + SLOT_A, 0x0012_3456);
        assert_eq!(test(&mut Journal::new(&h), ISLAND, None, STEP, FPU), Err(Fallback::Deactivator));
        let h = heap(1, 0.9, 0.0);
        let unmasked = Fpu { mxcsr: 0x1f00, control: 0x027f };
        assert_eq!(test(&mut Journal::new(&h), ISLAND, None, STEP, unmasked), Err(Fallback::Float));
    }

    const MOTION: u32 = 0x4000;
    const DEACTIVATOR: u32 = 0x7000;

    /// One entity whose deactivator is Havok's, in the state its
    /// constructor `0x00314710` leaves: both reference centres `FLT_MAX`
    /// in every lane, both orientations `(0, 0, 0, 1)`, Havok's radii and
    /// angles. The motion rests at `(1, 2, 3)` with the identity rotation.
    fn fresh(a: f32) -> Heap {
        let mut h = heap(1, a, 0.0);
        let (entity, d, vt) = (0x6000, DEACTIVATOR, 0x5100);
        h.0.insert(vt + SLOT_A, Deactivator::HAVOK_A);
        h.0.insert(vt + SLOT_B, Deactivator::HAVOK_B);
        h.0.insert(d, vt);
        h.0.insert(entity + ENTITY_MOTION, MOTION);
        for lane in 0..4 {
            h.0.insert(d + 0x10 + 4 * lane, f32::MAX.to_bits());
            h.0.insert(d + 0x30 + 4 * lane, f32::MAX.to_bits());
        }
        for (off, v) in [(0x2c, 1.0), (0x4c, 1.0), (0x50, 0.01), (0x54, 0.005), (0x58, 0.1), (0x5c, 0.2), (DEACTIVATOR_SCALE, 1.0)] {
            h.0.insert(d + off, f(v));
        }
        for (lane, v) in [1.0f32, 2.0, 3.0, 0.0].into_iter().enumerate() {
            h.0.insert(MOTION + MOTION_CENTER + 4 * lane as u32, f(v));
        }
        h.0.insert(MOTION + MOTION_ORIENTATION + 12, f(1.0));
        h
    }

    #[test]
    fn a_fresh_deactivator_is_awake_once_then_rests() {
        // The first check squares `FLT_MAX - 1` to infinity (the overflow is
        // masked): not below the radius, so the entity is awake and its
        // references move to the motion. Nothing declines.
        let mut h = fresh(0.9);
        let mut j = Journal::new(&h);
        assert_eq!(test(&mut j, ISLAND, Some(OUT), STEP, FPU), Ok(false));
        assert_eq!(j.byte(ISLAND + ISLAND_COUNTER), Some(0), "an awake entity leaves the counter");
        for (lane, v) in [1.0f32, 2.0, 3.0, 0.0].into_iter().enumerate() {
            assert_eq!(j.get(DEACTIVATOR + 0x10 + 4 * lane as u32), Some(f(v)), "reference centre lane {lane}");
        }
        assert_eq!(j.get(DEACTIVATOR + 0x2c), Some(f(1.0)), "reference orientation w");
        assert_eq!(j.get(DEACTIVATOR + 0x30), Some(f32::MAX.to_bits()), "the second period's reference is left");
        h.0.extend(j.finish());
        // The next first-period check finds the motion where it was: at
        // rest, so the counter climbs, and the sixth pass in a row deactivates.
        for (counter, deactivates, next) in [(0u8, false, 1u8), (5, true, 0)] {
            h.0.insert(ISLAND + ISLAND_TIMER_A, f(0.9));
            let mut j = Journal::new(&h);
            put_byte(&mut j, ISLAND + ISLAND_COUNTER, counter).unwrap();
            assert_eq!(test(&mut j, ISLAND, Some(OUT), STEP, FPU), Ok(deactivates));
            assert_eq!(j.byte(ISLAND + ISLAND_COUNTER), Some(next));
        }
    }

    #[test]
    fn a_nan_distance_is_awake_and_moves_the_references() {
        // `inf - inf` in the subtraction gives the default NaN, unordered
        // against the radius: not at rest, and the references move.
        let mut h = fresh(0.9);
        h.0.insert(MOTION + MOTION_CENTER, f(f32::INFINITY));
        h.0.insert(DEACTIVATOR + 0x10, f(f32::INFINITY));
        let mut j = Journal::new(&h);
        assert_eq!(test(&mut j, ISLAND, None, STEP, FPU), Ok(false));
        assert_eq!(j.get(DEACTIVATOR + 0x10), Some(f(f32::INFINITY)));
        assert_eq!(j.get(DEACTIVATOR + 0x14), Some(f(2.0)));
    }

    #[test]
    fn non_finite_timers_compare_as_the_x87_does() {
        // A NaN timer is unordered against its period: neither fires, and
        // the sum is stored back as the x87 rounds it (still a NaN).
        let h = heap(0, f32::NAN, 0.0);
        let mut j = Journal::new(&h);
        assert_eq!(test(&mut j, ISLAND, Some(OUT), STEP, FPU), Ok(false));
        assert!(f32::from_bits(j.get(ISLAND + ISLAND_TIMER_A).unwrap()).is_nan());
        assert_eq!(j.byte(ISLAND + ISLAND_COUNTER), Some(0));
        // An infinite timer is above its period: the first period fires,
        // the timer stays infinite and the empty island counts a pass.
        let h = heap(0, f32::INFINITY, 0.0);
        let mut j = Journal::new(&h);
        assert_eq!(test(&mut j, ISLAND, Some(OUT), STEP, FPU), Ok(false));
        assert_eq!(j.get(ISLAND + ISLAND_TIMER_A), Some(f(f32::INFINITY)));
        assert_eq!(j.byte(ISLAND + ISLAND_COUNTER), Some(1));
    }

    #[test]
    fn declines_are_counted_by_reason_in_order() {
        let names = fallbacks().map(|(n, _)| n);
        assert_eq!(names, ["memory", "deactivator", "object", "float", "monitor", "unobserved"]);
        let before = fallbacks()[2].1;
        count(Fallback::Object);
        assert!(fallbacks()[2].1 > before);
    }
}
