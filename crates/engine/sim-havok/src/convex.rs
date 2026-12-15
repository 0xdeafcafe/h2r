//! The convex agent's process call `0x002eeb40` (docs/engine/sim-havok/havok-convex.md):
//! thiscall on the agent, four stack arguments (collidable A, collidable
//! B, the collision input, the result collector), `ret 0x10`. The convex
//! agent `0x00412c48` (its `vt[+0x10]`) and the biped wrapper's agent
//! `0x00412290` (`0x002db5e0`) call it.
//!
//! [`process`] runs its separated-pair path on a [`Journal`]: with a
//! positive separation bound, the bound is projected along the cached
//! axis by both bodies' motion and, when it stays positive, stored, and
//! the agent drops its manifold. Every float operation is one guest
//! instruction: x87 under the control word, packed and scalar SSE under
//! the MXCSR. The closest-feature query (`0x003048a0`, `0x003032c0`), the
//! manifold update (`0x00302c70`, `0x00302eb0`) and a manifold with points
//! to remove through the contact manager stay the guest's
//! ([`Fallback::Closest`], [`Fallback::Points`]). On a [`Fallback`] the
//! journal is discarded and nothing has been written.
use crate::fp::Exact;
use crate::closest;
use crate::gjk::{self, shuf1, shuf2};
use crate::jacobian::{above, below, put_vector, splat, vector, Fpu, Fx, Sse};
use crate::manifold::{self, PointArgs, PointCalls};
use crate::mem::Journal;
use crate::solver::{finite, load};
use std::sync::atomic::{AtomicU64, Ordering};
use x87::Mode;

/// The process call's entry, the convex agent's `vt[+0x10]`.
pub const PROCESS: u32 = 0x002e_eb40;

/// The agent's fields, by byte offset.
pub mod field {
    /// The contact manager the manifold's points belong to.
    pub const MANAGER: u32 = 0x08;
    /// The four support vertex IDs and the two counts (bytes `+0x14`, `+0x15`).
    pub const FEATURES: u32 = 0x0c;
    /// The manifold's point count; the slots are at [`SLOTS`] + `0x30 i`.
    pub const POINTS: u32 = 0x18;
    /// The cached separating axis (`xyzw`, 16-byte aligned).
    pub const AXIS: u32 = 0x20;
    /// The cached separation bound; not positive runs the closest-feature query.
    pub const BOUND: u32 = 0x2c;
    pub const SLOTS: u32 = 0x30;
}

/// The collidable's shape and motion words. The motion holds two
/// positions at `+0x00` and `+0x10`, and the word at `+0x0c` (the first
/// position's `w`) is the motion's allowance added to the bound's
/// projection (**S**: the step's start and end; a rotation allowance).
pub const COLLIDABLE_SHAPE: u32 = 0x00;
pub const COLLIDABLE_MOTION: u32 = 0x08;
pub const MOTION_FROM: u32 = 0x00;
pub const MOTION_ALLOWANCE: u32 = 0x0c;
pub const MOTION_TO: u32 = 0x10;
/// The `0.0` both bound tests compare with.
pub const ZERO: u32 = 0x0045_dbd8;

/// The call's arguments: the agent in ecx, then the two collidables. The
/// input and the collector are not read on the separated path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Args {
    pub agent: u32,
    pub a: u32,
    pub b: u32,
}

/// The separated path's result: the bound stored, the manager word the
/// removal call reads, and eax and edx at the return: the point count's
/// address and the manager word when the manifold held no points, else the
/// last point removal's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Separated {
    pub bound: u32,
    pub manager: u32,
    pub eax: u32,
    pub edx: u32,
}

/// Why a process call runs the guest. Each is counted ([`fallbacks`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// A word the path reads is unmapped or unaligned, a vector is not
    /// 16-byte aligned, or a store is not plain writable memory.
    Memory,
    /// The bound is not positive before or after the projection: the
    /// closest-feature query and the manifold update run.
    Closest,
    /// The pair is separated but its manifold holds points, which the
    /// contact manager removes (`0x003029d0`, the manager's `vt[+0x08]`).
    Points,
    /// An unmasked float exception, an x87 stack not empty at the entry,
    /// or a non-finite float the x87 code would load.
    Float,
    /// The monitor stream is on.
    Monitor,
    /// The guest answered an audited call whose return could not be
    /// observed, so it went uncompared.
    Unobserved,
}

impl Fallback {
    pub const ALL: [Fallback; 6] = [Self::Memory, Self::Closest, Self::Points, Self::Float, Self::Monitor, Self::Unobserved];

    pub fn name(self) -> &'static str {
        match self {
            Self::Memory => "memory",
            Self::Closest => "closest",
            Self::Points => "points",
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

/// The process call's declines since start, by reason, in [`Fallback::ALL`] order.
pub fn fallbacks() -> [(&'static str, u64); 6] {
    Fallback::ALL.map(|f| (f.name(), FALLBACKS[f as usize].load(Ordering::Relaxed)))
}

fn word(j: &Journal, at: u32) -> Result<u32, Fallback> {
    j.get(at).ok_or(Fallback::Memory)
}

/// A float the x87 code loads: finite, or the call declines.
fn x87_word(j: &Journal, at: u32) -> Result<u32, Fallback> {
    let v = word(j, at)?;
    if finite(v) { Ok(v) } else { Err(Fallback::Float) }
}

fn vec(j: &Journal, at: u32) -> Result<u128, Fallback> {
    vector(j, at).ok_or(Fallback::Memory)
}

/// The whole call when the pair stays separated: the bound's store, and
/// the manifold's point count found zero.
pub fn process(j: &mut Journal, a: &Args, fpu: Fpu) -> Result<Separated, Fallback> {
    process_with(j, a, fpu, None)
}

/// [`process`] with the manager's removal (`vt[+0x08]`) answered by `points`
/// at a dead stack address `esp`: a manifold with points has each removed
/// (`0x003029d0`, last slot first) and the call returns with the last
/// removal's eax and edx. Without it, a manifold with points is
/// [`Fallback::Points`].
pub fn process_with(j: &mut Journal, a: &Args, fpu: Fpu, points: Option<(&mut dyn PointCalls, u32)>) -> Result<Separated, Fallback> {
    let Some((stored, separated)) = projection(j, a, fpu)? else {
        return Err(Fallback::Closest);
    };
    j.put(a.agent.wrapping_add(field::BOUND), stored).ok_or(Fallback::Memory)?;
    if !separated {
        return Err(Fallback::Closest);
    }
    remove_points(j, a, stored, points)
}

/// The pair pass owns a convex pair while its cached axis proves the
/// shapes apart and no contact needs retiring. A spent bound belongs
/// to the closest-feature path, which needs the original bound.
pub fn cached_separation(j: &Journal, a: &Args, fpu: Fpu) -> Result<Option<u32>, Fallback> {
    let Some((bound, true)) = projection(j, a, fpu)? else { return Ok(None) };
    let count = word(j, a.agent.wrapping_add(field::POINTS))?;
    Ok((count == 0).then_some(bound))
}

/// The projected value to store and whether the x87 register (before
/// the binary32 store) is still positive at 0x2eec1e.
fn projection(j: &Journal, a: &Args, fpu: Fpu) -> Result<Option<(u32, bool)>, Fallback> {
    if !fpu.masked() {
        return Err(Fallback::Float);
    }
    let x = Fx { mode: Mode::from_cw(fpu.control) };
    let at = |off: u32| a.agent.wrapping_add(off);
    // 0x002eeb7c: both shapes are read before the bound test.
    word(j, a.b.wrapping_add(COLLIDABLE_SHAPE))?;
    word(j, a.a.wrapping_add(COLLIDABLE_SHAPE))?;
    let zero = x87_word(j, ZERO)?;
    let bound = x87_word(j, at(field::BOUND))?;
    // `test ah,0x41; jne`: only an ordered, strictly positive bound.
    if !above(load(bound), load(zero)) {
        return Ok(None);
    }
    // 0x002eebc6: the motions' displacement along the axis, packed.
    let motion_a = word(j, a.a.wrapping_add(COLLIDABLE_MOTION))?;
    let motion_b = word(j, a.b.wrapping_add(COLLIDABLE_MOTION))?;
    let allowance_b = x87_word(j, motion_b.wrapping_add(MOTION_ALLOWANCE))?;
    let allowance_a = x87_word(j, motion_a.wrapping_add(MOTION_ALLOWANCE))?;
    let mut sse = Sse { e: Exact::new(fpu.mxcsr) };
    let moved_a = sse.sub(vec(j, motion_a.wrapping_add(MOTION_TO))?, vec(j, motion_a.wrapping_add(MOTION_FROM))?);
    let moved_b = sse.sub(vec(j, motion_b.wrapping_add(MOTION_TO))?, vec(j, motion_b.wrapping_add(MOTION_FROM))?);
    let relative = sse.sub(moved_b, moved_a);
    let along = sse.mul(relative, vec(j, at(field::AXIS))?);
    let t = sse.hsum(along);
    if sse.e.trapped {
        return Err(Fallback::Float);
    }
    if !finite(t) {
        return Err(Fallback::Float);
    }
    // 0x002eec14: bound - ((allowance B + allowance A) + t), rounded at the store.
    let reach = x.add(x.add(load(allowance_b), load(allowance_a)), load(t));
    let bound = x87_word(j, at(field::BOUND))?;
    let next = x.sub(load(bound), reach);
    let stored = x.st(next);
    Ok(Some((stored, above(next, load(zero)))))
}

/// The closest-feature path's slack under the refresh's floor (`0x0045dc70`).
const FLOOR_SLACK: u32 = 0x0045_dc70;

/// The whole call's arguments for [`process_full`]. `esp` is the stack
/// pointer at the entry (at the return address), which fixes the frame's
/// addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Full {
    pub agent: u32,
    pub a: u32,
    pub b: u32,
    pub input: u32,
    pub collector: u32,
    pub esp: u32,
}

/// The calls the closest-feature path makes out: the manager's add and
/// removal, and the collector array's growth.
pub trait ClosestCalls: PointCalls + manifold::Calls {}
impl<T: PointCalls + manifold::Calls> ClosestCalls for T {}

/// The whole process call `0x002eeb40`: the separated-pair path of
/// [`process_with`], and a pair whose bound is spent (before or after the
/// projection) answered by [`closest_path`]. The call's frame lies below
/// `esp` and is dead at the return: the caller drops its stores.
pub fn process_full<C: ClosestCalls>(j: &mut Journal, f: &Full, fpu: Fpu, calls: &mut C) -> Result<Separated, Fallback> {
    let a = Args { agent: f.agent, a: f.a, b: f.b };
    // `push ebp; and esp,-16; sub esp,0x224`, then three pushes.
    let frame = (f.esp.wrapping_sub(4) & !15).wrapping_sub(0x224).wrapping_sub(12);
    let dead = frame.wrapping_sub(0x100);
    let points: &mut dyn PointCalls = &mut *calls;
    match process_with(j, &a, fpu, Some((points, dead))) {
        Err(Fallback::Closest) => closest_path(j, f, fpu, calls, frame),
        done => done,
    }
}

/// A query decline as the call's.
fn query_decline(f: closest::Fallback) -> Fallback {
    match f {
        closest::Fallback::Memory => Fallback::Memory,
        closest::Fallback::Shape => Fallback::Closest,
        closest::Fallback::Float => Fallback::Float,
        closest::Fallback::Monitor => Fallback::Monitor,
        closest::Fallback::Unobserved => Fallback::Unobserved,
    }
}

fn put(j: &mut Journal, at: u32, v: u128) -> Result<(), Fallback> {
    if at & 15 != 0 {
        return Err(Fallback::Memory);
    }
    put_vector(j, at, v).ok_or(Fallback::Memory)
}

/// `0x002eec35` on: the pair is not known apart. B's transform is taken
/// into A's frame (`0x002da4d0`) and the closest-feature query runs
/// (`0x003048a0`); a query that found the shapes apart (eax 0) gives the
/// contact (`0x003032c0`) and the separating direction in the world
/// (`0x002da6e0`), and `d` is the distance less both shapes' radii. A `d`
/// under the input's keep distance adds the point to the manifold
/// (`0x00302c70`) and refreshes it (`0x00302eb0`), which ends the call;
/// otherwise, with no points and the tolerances' byte set, the axis and
/// bound are cached from it. Every other ending, and the query's
/// not-apart ones, run the removal call. `frame` is the guest's esp after
/// the prologue: the locals are at the offsets the code uses.
fn closest_path<C: ClosestCalls>(j: &mut Journal, f: &Full, fpu: Fpu, calls: &mut C, frame: u32) -> Result<Separated, Fallback> {
    let a = Args { agent: f.agent, a: f.a, b: f.b };
    let x = Fx { mode: Mode::from_cw(fpu.control) };
    let at = |off: u32| f.agent.wrapping_add(off);
    let local = |off: u32| frame.wrapping_add(off);
    let shape_a = word(j, f.a.wrapping_add(COLLIDABLE_SHAPE))?;
    let shape_b = word(j, f.b.wrapping_add(COLLIDABLE_SHAPE))?;
    let motion_a = word(j, f.a.wrapping_add(COLLIDABLE_MOTION))?;
    let motion_b = word(j, f.b.wrapping_add(COLLIDABLE_MOTION))?;
    let (transform_a, transform_b) = (motion_a.wrapping_add(manifold::MOTION_TRANSFORM), motion_b.wrapping_add(manifold::MOTION_TRANSFORM));
    // 0x002eec6e: B's transform in A's frame, at `F+0x80`.
    let relative = local(0x80);
    gjk::relative(j, relative, transform_a, transform_b, fpu)?;
    // 0x002eec95: the query's state at `F+0xc0` with its `+0x0c` byte
    // cleared, its output at `F+0x70`; its entry esp is `F-24`.
    let state = local(0xc0);
    let settle = word(j, state.wrapping_add(gjk::state::SETTLE))?;
    j.put(state.wrapping_add(gjk::state::SETTLE), settle & !0xff).ok_or(Fallback::Memory)?;
    let separation = local(0x70);
    let query_args = gjk::Args { a: shape_a, b: shape_b, transform: relative, cache: at(field::FEATURES), out: separation };
    let query = closest::query(j, state, local(0).wrapping_sub(24), query_args, fpu).map_err(query_decline)?;
    if query.eax != 0 {
        let bound = word(j, at(field::BOUND))?;
        return remove_points(j, &a, bound, Some((calls as &mut dyn PointCalls, local(0).wrapping_sub(0x100))));
    }
    // 0x002eecaa: the contact at `F+0x20`, the direction in the world at `F+0x60`.
    let contact = local(0x20);
    gjk::contact(j, state, separation, contact, fpu)?;
    let world_normal = local(0x60);
    gjk::rotate(j, world_normal, transform_a, contact, fpu)?;
    // 0x002eecd9: `d = distance - radius A - radius B`, rounded to binary32
    // at the store and read back.
    let distance = x87_word(j, contact.wrapping_add(gjk::contact_field::DISTANCE))?;
    let radius_a = x87_word(j, shape_a.wrapping_add(0x0c))?;
    let radius_b = x87_word(j, shape_b.wrapping_add(0x0c))?;
    let d = x.st(x.sub(x.sub(load(distance), load(radius_a)), load(radius_b)));
    if !finite(d) {
        return Err(Fallback::Float);
    }
    j.put(contact.wrapping_add(gjk::contact_field::DISTANCE), d).ok_or(Fallback::Memory)?;
    let keep = x87_word(j, f.input.wrapping_add(manifold::INPUT_KEEP))?;
    // `fcomp` then `test ah,5; jp`: only an ordered `d < keep` adds the point.
    if below(load(d), load(keep)) {
        let mut sse = Sse { e: Exact::new(fpu.mxcsr) };
        let n = vec(j, contact)?;
        let t = vec(j, relative.wrapping_add(0x30))?;
        let (c0, c1, c2) = (vec(j, relative)?, vec(j, relative.wrapping_add(0x10))?, vec(j, relative.wrapping_add(0x20))?);
        let neg_radius = radius_a ^ 0x8000_0000;
        let neg_d = d ^ 0x8000_0000;
        let point = vec(j, contact.wrapping_add(gjk::contact_field::POINT))?;
        let on_a = sse.mul(splat(neg_radius), n);
        let on_a = sse.add(point, on_a);
        put(j, contact.wrapping_add(gjk::contact_field::POINT), on_a)?;
        let along = sse.mul(splat(neg_d), n);
        let beyond = sse.add(on_a, along);
        let moved = sse.sub(beyond, t);
        // 0x002eed7b: the point taken into B's frame by the relative
        // transform's columns, `(c0 x + c1 y) + c2 z` in shuffled halves.
        let low2 = shuf1(c2, 0x44);
        let high2 = shuf1(c2, 0xee);
        let low01 = shuf2(c0, c1, 0x44);
        let high01 = shuf2(c0, c1, 0xee);
        let ys = sse.mul(shuf2(low01, low2, 0xdd), shuf1(moved, 0x55));
        let xs = sse.mul(shuf2(low01, low2, 0x88), shuf1(moved, 0x00));
        let zs = sse.mul(shuf2(high01, high2, 0x88), shuf1(moved, 0xaa));
        let xy = sse.add(xs, ys);
        let local_b = sse.add(xy, zs);
        if sse.e.trapped {
            return Err(Fallback::Float);
        }
        put(j, local(0x50), local_b)?;
        let manager = word(j, at(field::MANAGER))?;
        let args = PointArgs {
            a: f.a,
            b: f.b,
            input: f.input,
            point: contact,
            manager,
            slots: at(field::SLOTS),
            count: at(field::POINTS),
            esp: local(0).wrapping_sub(32),
        };
        // The add's registers are not read: every ending is the same call.
            manifold::add_point(j, &args, fpu, calls as &mut dyn PointCalls)?;
        // 0x002eede9: the refresh's floor, `d` less the slack, rounded at the store.
        let d = x87_word(j, contact.wrapping_add(gjk::contact_field::DISTANCE))?;
        let slack = x87_word(j, FLOOR_SLACK)?;
        let floor = x.st(x.sub(load(d), load(slack)));
        let args = manifold::Args {
            a: f.a,
            b: f.b,
            input: f.input,
            floor,
            slots: at(field::SLOTS),
            count: at(field::POINTS),
            collector: f.collector,
            manager,
            esp: local(0).wrapping_sub(36),
        };
        let exit = manifold::refresh(j, &args, fpu, calls)?;
        let bound = word(j, at(field::BOUND))?;
        return Ok(Separated { bound, manager, eax: exit.eax, edx: exit.edx });
    }
    // 0x002eee1c: no points and the tolerances' byte set: the world
    // direction is the axis, and `d - keep * margin` the bound.
    if word(j, at(field::POINTS))? == 0 {
        let tolerances = word(j, f.input.wrapping_add(manifold::INPUT_TOLERANCES))?;
        if word(j, tolerances)? & 0xff != 0 {
            let axis = vec(j, world_normal)?;
            put(j, at(field::AXIS), axis)?;
            let margin = x87_word(j, gjk::MARGIN)?;
            let bound = x.st(x.sub(load(d), x.mul(load(keep), load(margin))));
            j.put(at(field::BOUND), bound).ok_or(Fallback::Memory)?;
        }
    }
    let bound = word(j, at(field::BOUND))?;
    remove_points(j, &a, bound, Some((calls as &mut dyn PointCalls, local(0).wrapping_sub(0x100))))
}

/// 0x002eee44: the removal call (`0x003029d0`, cdecl `(slots, count,
/// manager)`) takes the points from the last slot down, the manager's
/// `vt[+0x08]` for each. `bound` is the bound the call has stored.
fn remove_points(j: &mut Journal, a: &Args, bound: u32, points: Option<(&mut dyn PointCalls, u32)>) -> Result<Separated, Fallback> {
    let at = |off: u32| a.agent.wrapping_add(off);
    let manager = word(j, at(field::MANAGER))?;
    let count = at(field::POINTS);
    let mut out = Separated { bound, manager, eax: count, edx: manager };
    if word(j, count)? == 0 {
        return Ok(out);
    }
    let Some((calls, esp)) = points else {
        return Err(Fallback::Points);
    };
    for _ in 0..1 << 12 {
        let last = word(j, count)?.wrapping_sub(1);
        j.put(count, last).ok_or(Fallback::Memory)?;
        let id = word(j, at(field::SLOTS).wrapping_add(last.wrapping_mul(0x30)).wrapping_add(0x1c))? & 0xffff;
        (out.eax, out.edx) = calls.remove_regs(j, manager, id, esp)?;
        if word(j, count)? == 0 {
            return Ok(out);
        }
    }
    Err(Fallback::Memory)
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

    const AGENT: u32 = 0x1000;
    const A: u32 = 0x2000;
    const B: u32 = 0x2100;
    const MOTION_A: u32 = 0x3000;
    const MOTION_B: u32 = 0x3100;
    const ARGS: Args = Args { agent: AGENT, a: A, b: B };
    const FPU: Fpu = Fpu { mxcsr: 0x1f80, control: 0x027f };

    fn f(v: f32) -> u32 {
        v.to_bits()
    }

    fn put4(h: &mut Heap, at: u32, v: [f32; 4]) {
        for (i, x) in v.into_iter().enumerate() {
            h.0.insert(at + 4 * i as u32, f(x));
        }
    }

    /// A moves by +1 in x, B stays; the axis is +x; allowances 0.25 and 0.5.
    fn heap(bound: f32) -> Heap {
        let mut h = Heap::default();
        h.0.insert(ZERO, 0);
        h.0.insert(A + COLLIDABLE_MOTION, MOTION_A);
        h.0.insert(B + COLLIDABLE_MOTION, MOTION_B);
        h.0.insert(AGENT + field::MANAGER, 0x9000);
        // The axis is 16 bytes at `+0x20`, so its `w` lane is the bound at `+0x2c`.
        put4(&mut h, AGENT + field::AXIS, [1.0, 0.0, 0.0, bound]);
        put4(&mut h, MOTION_A, [0.0, 0.0, 0.0, 0.25]);
        put4(&mut h, MOTION_A + MOTION_TO, [1.0, 0.0, 0.0, 0.0]);
        put4(&mut h, MOTION_B, [5.0, 0.0, 0.0, 0.5]);
        put4(&mut h, MOTION_B + MOTION_TO, [5.0, 0.0, 0.0, 0.0]);
        h
    }

    #[test]
    fn a_separated_pair_shrinks_its_bound_by_the_reach() {
        // Reach: (0.5 + 0.25) + (0 - 1) = -0.25, so the bound grows.
        let h = heap(2.0);
        let mut j = Journal::new(&h);
        let s = process(&mut j, &ARGS, FPU).unwrap();
        assert_eq!((s.bound, s.manager), (f(2.25), 0x9000));
        assert_eq!(j.finish().into_iter().collect::<Vec<_>>(), vec![(AGENT + field::BOUND, f(2.25))]);
        // B closing on A: reach (0.5 + 0.25) + 1.5 = 2.25.
        let mut h = heap(2.5);
        put4(&mut h, MOTION_B + MOTION_TO, [6.5, 0.0, 0.0, 0.0]);
        put4(&mut h, MOTION_A + MOTION_TO, [0.0, 0.0, 0.0, 0.0]);
        let mut j = Journal::new(&h);
        assert_eq!(process(&mut j, &ARGS, FPU).map(|s| s.bound), Ok(f(0.25)));
    }

    #[test]
    fn a_bound_that_reaches_zero_points_or_unmasked_floats_decline() {
        for bound in [0.0, -1.0] {
            assert_eq!(process(&mut Journal::new(&heap(bound)), &ARGS, FPU), Err(Fallback::Closest), "{bound}");
        }
        assert_eq!(process(&mut Journal::new(&heap(f32::NAN)), &ARGS, FPU), Err(Fallback::Float));
        // B closes by 1: reach (0.5 + 0.25) + 1 = 1.75, past a bound of 0.5.
        let mut h = heap(0.5);
        put4(&mut h, MOTION_B + MOTION_TO, [6.0, 0.0, 0.0, 0.0]);
        put4(&mut h, MOTION_A + MOTION_TO, [0.0, 0.0, 0.0, 0.0]);
        assert_eq!(process(&mut Journal::new(&h), &ARGS, FPU), Err(Fallback::Closest));
        let mut h = heap(2.0);
        h.0.insert(AGENT + field::POINTS, 1);
        assert_eq!(process(&mut Journal::new(&h), &ARGS, FPU), Err(Fallback::Points));
        let unmasked = Fpu { mxcsr: 0x1f00, ..FPU };
        assert_eq!(process(&mut Journal::new(&heap(2.0)), &ARGS, unmasked), Err(Fallback::Float));
        let mut h = heap(2.0);
        h.0.insert(A + COLLIDABLE_MOTION, MOTION_A + 4);
        assert_eq!(process(&mut Journal::new(&h), &ARGS, FPU), Err(Fallback::Memory));
    }

    #[test]
    fn declines_are_counted_by_reason_in_order() {
        let names = fallbacks().map(|(n, _)| n);
        assert_eq!(names, ["memory", "closest", "points", "float", "monitor", "unobserved"]);
        let before = fallbacks()[1].1;
        count(Fallback::Closest);
        assert!(fallbacks()[1].1 > before);
    }

    #[test]
    fn lanes_past_z_do_not_enter_the_projection() {
        let mut h = heap(2.0);
        // The axis's `w` is the bound (2.0, nonzero); the motion's `w` lanes are huge.
        put4(&mut h, MOTION_B + MOTION_TO, [5.0, 0.0, 0.0, 1e30]);
        assert_eq!(process(&mut Journal::new(&h), &ARGS, FPU).map(|s| s.bound), Ok(f(2.25)));
    }
}
