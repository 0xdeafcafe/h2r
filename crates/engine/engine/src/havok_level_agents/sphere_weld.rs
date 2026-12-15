//! The sphere welding agent's process call `0x2fb150` (`vt[+0x10]` of
//! `0x412fb0`; thiscall on the agent, `(A, B, input, collector)`,
//! `ret 0x10`; docs/engine/sim-havok/havok-level-agents.md, "The sphere
//! welding agent"). A sphere against a welded tree: each child that a
//! sphere-against-polygon agent serves gives one candidate point, the
//! candidates are ordered by distance, the ones a nearer candidate's plane
//! hides are dropped, and the rest go to the collector with their contact
//! ids.
//!
//! | # | Retail | Here |
//! |---|---|---|
//! | 1 | the collidable `{[[B] + 0xc], [B + 4], [B + 8], B}` (B's wrapped tree); the child-list update `0x2e96a0(A, it, input, 0x2e90f0)` | [`children::update`] |
//! | 2 | a LIFO array of `[agent + 0x10]` 48-byte candidates (`0x2faeb0`) | [`children::local_new`] |
//! | 3 | each child whose agent is not the empty agent: its shape (`[tree + 0xc]->vt[+0x34]`), the two shapes' types (`vt[+0x14]`, the child's first); the dispatcher's function for them `0x2f0e70` (sphere against triangle): a candidate `{-, FLT_MAX, -, agent, shape, key}` (the array grown by `0x2d91d0` when full) and its kind `0x2f0f70`; any other: the child's `vt[+0x10](A, collidable, input, collector)` | [`point`] |
//! | 4 | a selection sort on the active candidates' distance (`+0xc`, x87 `fcom`, the first strictly smaller); after each pick, every later candidate of kind 2 not nearer than `[0x412f58]` whose offset from the pick along the pick's normal is not above `[[input + 0xc] + 0xc]` gets kind 0 and swaps with the last active one | [`order`] |
//! | 5 | each candidate (all of them): kind set: copied to the collector (grown when full); an agent with no id (`+0xc` word `0xffff`) asks the manager `[agent + 8]`'s `vt[+4](A, collidable, input, point)`; an id goes to the point's `+0x20`, none drops the point; kind 0 with an id: `vt[+8](id)` and the id cleared | [`emit`] |
//! | 6 | the LIFO array given back (`0x2faf50`) | [`children::local_free`] |
//!
//! `0x2f0f70` ([`point`]): the polygon's three vertices into B's space,
//! `0x308d90(A's centre, vertices, agent + 0x10, out)` (a guest call),
//! then, when the radii and the tolerance reach the distance, the
//! candidate's position `centre + normal (polygon radius - distance)`,
//! its distance `distance - radii` and its normal. Kind 1, or 2 when
//! `0x308d90` answered non-zero; 0 out of reach.
use guest_layout::entry::{Cx, EntryError, EntryFuture, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_havok::fp::{Arith, Exact, X87};

use super::children::{self, Frame, EMPTY_AGENT, CHILD_BYTES};
use crate::havok_shell::X87_CONTROL;

pub const PROCESS: u32 = 0x002f_b150;
/// The dispatcher function of a sphere against a triangle: registered for
/// Havok types 4 and 5 (`0x2f1ae8`, `0x2e5d50`). Halo's convex polygon (type
/// `0x18`, a level child) is an alternate of type 1, the convex shape
/// (`0x1c3a40`), not of the triangle, so a polygon child never meets it.
pub const SPHERE_TRIANGLE_CREATE: u32 = 0x002f_0e70;
/// The candidate's kind (`0x2f0f70`) and the closest feature it calls.
pub const KIND: u32 = 0x002f_0f70;
pub const CLOSEST: u32 = 0x0030_8d90;
pub const LOCAL_NEW: u32 = 0x002f_aeb0;
pub const LOCAL_FREE: u32 = 0x002f_af50;
/// The distance below which a candidate is never hidden.
const NEAR: u32 = 0x0041_2f58;
const FLT_MAX: u32 = 0x7f7f_ffff;
const NO_ID: u16 = 0xffff;
// The x87 status word's condition codes, as `fnstsw ax` shows them.
const SW_C0: u16 = 0x0100;
const SW_C2: u16 = 0x0400;
const SW_C3: u16 = 0x4000;
pub const CANDIDATE: u32 = 0x30;
const C_DISTANCE: u32 = 0x0c;
const C_NORMAL: u32 = 0x10;
const C_AGENT: u32 = 0x20;
const C_SHAPE: u32 = 0x24;
const C_KEY: u32 = 0x28;
const C_KIND: u32 = 0x2c;

/// The frame: the child-shape buffer, the collidable the children get,
/// B's wrapped collidable, the candidates' header, then `0x2f0f70`'s
/// vertices and `0x308d90`'s answer.
const BUFFER: u32 = 0x000;
const COLLIDABLE: u32 = 0x100;
const WRAPPED: u32 = 0x110;
const LOCAL: u32 = 0x120;
const VERTICES: u32 = 0x140;
const OUT: u32 = 0x170;
const FRAME_BYTES: u32 = 0x190;

type R<T> = Result<T, MemFault>;

/// Every guest function the agent calls by address.
pub const GUEST_CALLS: &[u32] = &[CLOSEST];

fn lanes(m: &dyn GuestMemory, at: u32) -> R<[u32; 4]> {
    Ok([m.u32(at)?, m.u32(at.wrapping_add(4))?, m.u32(at.wrapping_add(8))?, m.u32(at.wrapping_add(12))?])
}

fn put_lanes(m: &mut dyn GuestMemory, at: u32, v: [u32; 4]) -> R<()> {
    for (i, w) in v.into_iter().enumerate() {
        m.set_u32(at.wrapping_add(4 * i as u32), w)?;
    }
    Ok(())
}

fn copy(m: &mut dyn GuestMemory, from: u32, to: u32, bytes: u32) -> R<()> {
    for i in (0..bytes).step_by(4) {
        let w = m.u32(from.wrapping_add(i))?;
        m.set_u32(to.wrapping_add(i), w)?;
    }
    Ok(())
}

/// Two candidates exchanged whole (the same one: unchanged).
fn swap(m: &mut dyn GuestMemory, a: u32, b: u32) -> R<()> {
    let mut x = [0u8; CANDIDATE as usize];
    let mut y = [0u8; CANDIDATE as usize];
    m.read(a, &mut x)?;
    m.read(b, &mut y)?;
    m.write(a, &y)?;
    m.write(b, &x)
}

/// `0x2f0f70`'s vertices: each of the polygon's three (`+0x10`, `+0x20`,
/// `+0x30`) by B's transform `t`, `(c0 x + c1 y) + (c2 z + t)`, under
/// `mxcsr`; the MXCSR the packed arithmetic leaves.
pub fn vertices(m: &mut dyn GuestMemory, polygon: u32, t: u32, out: u32, mxcsr: u32) -> R<u32> {
    let mut e = Exact::new(mxcsr);
    let c = [lanes(m, t)?, lanes(m, t.wrapping_add(0x10))?, lanes(m, t.wrapping_add(0x20))?, lanes(m, t.wrapping_add(0x30))?];
    for i in 0..3u32 {
        let v = lanes(m, polygon.wrapping_add(0x10 + 0x10 * i))?;
        let mut r = [0u32; 4];
        for l in 0..4 {
            let zc = e.mul(c[2][l], v[2]);
            let z = e.add(zc, c[3][l]);
            let y = e.mul(c[1][l], v[1]);
            let x = e.mul(c[0][l], v[0]);
            let xy = e.add(x, y);
            r[l] = e.add(xy, z);
        }
        put_lanes(m, out.wrapping_add(0x10 * i), r)?;
    }
    Ok(e.mxcsr)
}

/// An x87 step the model reports a fault for (none under the game's
/// masked control word): a gap, named.
fn x87_gap<T>(what: &str, default: T) -> T {
    logging::gap!(default, "physics.level_agents: the sphere welding agent's x87 {what} reported a fault under {X87_CONTROL:#x}")
}

/// What [`reach`] decided and what its float instructions left.
pub struct Reach {
    pub kind: u32,
    pub x87: X87,
    pub mxcsr: u32,
}

/// `0x2f0f70` after its closest-feature call: the kind, and the candidate
/// written when in reach. `radius_a`, `radius_b` and `tolerance` are the
/// sphere's, the polygon's and the input's; `answer` is `0x308d90`'s eax.
/// The x87 runs retail's instructions in order:
///
/// ```text
/// fld ra; fadd rb                    radii
/// fld st(0); fadd tolerance          reach
/// fcomp distance; test ah, 0x41      out unless reach is above, ordered
/// fld rb; fsub distance; fstp        depth
/// fld distance; fsub st, st(1)       gap (fstp to + 0x0c)
/// fstp st(0)                         radii dropped (out of reach as well)
/// ```
#[allow(clippy::too_many_arguments)]
pub fn reach(m: &mut dyn GuestMemory, out: u32, centre: u32, candidate: u32, radius_a: u32, radius_b: u32, tolerance: u32, answer: u32, mxcsr: u32) -> R<Reach> {
    let mut x = X87::new(X87_CONTROL);
    let distance = m.u32(out.wrapping_add(0x10))?;
    let compared = (|| {
        x.fld32(radius_a)?;
        x.fadd32(radius_b)?;
        x.fld_st(0)?;
        x.fadd32(tolerance)?;
        x.fcom32(distance, true)
    })();
    let Some(cc) = compared else {
        return Ok(Reach { kind: x87_gap("reach", 0), x87: x, mxcsr });
    };
    if cc & (SW_C0 | SW_C3) != 0 {
        if x.fpop().is_none() {
            x87_gap("pop", ());
        }
        return Ok(Reach { kind: 0, x87: x, mxcsr });
    }
    let depth = (|| {
        x.fld32(radius_b)?;
        x.fsub32(distance)?;
        x.fstp32()
    })();
    let Some(depth) = depth else {
        return Ok(Reach { kind: x87_gap("depth", 0), x87: x, mxcsr });
    };
    let normal = lanes(m, out)?;
    let c = lanes(m, centre)?;
    let gap = (|| {
        x.fld32(distance)?;
        x.fsub_st(1)?;
        let gap = x.fstp32()?;
        x.fpop()?;
        Some(gap)
    })();
    let Some(gap) = gap else {
        return Ok(Reach { kind: x87_gap("gap", 0), x87: x, mxcsr });
    };
    let mut e = Exact::new(mxcsr);
    let mut p = [0u32; 4];
    for l in 0..4 {
        let s = e.mul(depth, normal[l]);
        p[l] = e.add(c[l], s);
    }
    put_lanes(m, candidate.wrapping_add(C_NORMAL), normal)?;
    put_lanes(m, candidate, p)?;
    m.set_u32(candidate.wrapping_add(C_DISTANCE), gap)?;
    Ok(Reach { kind: if answer != 0 { 2 } else { 1 }, x87: x, mxcsr: e.mxcsr })
}

/// `0x2f0f70(A, collidable, input, agent + 0x10, candidate)`.
async fn point(cx: &Cx, f: Frame, a: u32, collidable: u32, input: u32, feature: u32, candidate: u32) -> Result<u32, EntryError> {
    let (vertices_at, out) = (f.at(VERTICES), f.at(OUT));
    let control = children::sse_control(cx);
    let (shape_a, centre, polygon, after) = cx.write(|m| -> R<(u32, u32, u32, u32)> {
        let shape_a = m.u32(a)?;
        let centre = m.u32(a.wrapping_add(8))?.wrapping_add(0x50);
        let t = m.u32(collidable.wrapping_add(8))?.wrapping_add(0x20);
        let polygon = m.u32(collidable)?;
        let after = vertices(m, polygon, t, vertices_at, control)?;
        Ok((shape_a, centre, polygon, after))
    })?;
    children::sse_flags(cx, after);
    let answer = children::ccall(cx, f, CLOSEST, &[centre, vertices_at, feature, out]).await?;
    let r = cx.write(|m| -> R<Reach> {
        let (radius_a, radius_b, tolerance) =
            (m.u32(shape_a.wrapping_add(0xc))?, m.u32(polygon.wrapping_add(0xc))?, m.u32(input.wrapping_add(8))?);
        reach(m, out, centre, candidate, radius_a, radius_b, tolerance, answer, control)
    })?;
    children::x87_flags(cx, &r.x87);
    children::sse_flags(cx, r.mxcsr);
    Ok(r.kind)
}

/// Step 4 on `count` candidates at `data`: the active count left, and the
/// x87 and MXCSR state its instructions leave. The pick is retail's x87
/// scan: `fld` the first distance, then for each later one (the first
/// included) `fcom`; neither C0 nor C3 (strictly above, ordered) drops
/// the held one (`fstp st(0)`) and loads the new; the held one dropped at
/// the end. The hide test of a kind-2 candidate: `fld` the limit, `fld`
/// its distance, `fcomp` the near distance; not below it (`test ah, 5;
/// jp`), the offset along the pick's normal (SSE) is `fld`ed and
/// `fcomp`ed against the limit, the limit dropped, and C0 or C3 alone
/// (`test ah, 0x41; jp` not taken: at most, ordered) hides it; below it,
/// the limit is dropped.
pub fn order(m: &mut dyn GuestMemory, data: u32, count: u32, input: u32, mxcsr: u32) -> R<(u32, X87, u32)> {
    let at = |i: u32| data.wrapping_add(i.wrapping_mul(CANDIDATE));
    let near = m.u32(NEAR)?;
    let mut x = X87::new(X87_CONTROL);
    let mut e = Exact::new(mxcsr);
    let mut active = count;
    let mut j = 0u32;
    while (j as i32) < (active as i32) {
        let mut pick = j;
        if x.fld32(m.u32(at(j).wrapping_add(C_DISTANCE))?).is_none() {
            x87_gap("load", ());
        }
        let mut k = j;
        while (k as i32) < (active as i32) {
            let d = m.u32(at(k).wrapping_add(C_DISTANCE))?;
            let cc = x.fcom32(d, false).unwrap_or_else(|| x87_gap("compare", SW_C0));
            if cc & (SW_C0 | SW_C3) == 0 {
                if x.fpop().and_then(|_| x.fld32(d)).is_none() {
                    x87_gap("reload", ());
                }
                pick = k;
            }
            k = k.wrapping_add(1);
        }
        if x.fpop().is_none() {
            x87_gap("pop", ());
        }
        swap(m, at(pick), at(j))?;
        let first = at(j);
        let mut k = j.wrapping_add(1);
        while (k as i32) < (active as i32) {
            let c = at(k);
            if m.u32(c.wrapping_add(C_KIND))? == 2 {
                let limit = m.u32(m.u32(input.wrapping_add(0xc))?.wrapping_add(0xc))?;
                let distance = m.u32(c.wrapping_add(C_DISTANCE))?;
                let cc = x
                    .fld32(limit)
                    .and_then(|_| x.fld32(distance))
                    .and_then(|_| x.fcom32(near, true))
                    .unwrap_or_else(|| x87_gap("near compare", SW_C0));
                // `test ah, 5; jp`: C0 and C2 equal (not below, or unordered).
                let low = (cc & (SW_C0 | SW_C2)) == 0 || (cc & (SW_C0 | SW_C2)) == (SW_C0 | SW_C2);
                if low {
                    let (p, q, n) = (lanes(m, c)?, lanes(m, first)?, lanes(m, first.wrapping_add(C_NORMAL))?);
                    let d: [u32; 4] = std::array::from_fn(|l| {
                        let s = e.sub(p[l], q[l]);
                        e.mul(s, n[l])
                    });
                    let xy = e.add(d[1], d[0]);
                    let along = e.add(d[2], xy);
                    let cc = x
                        .fld32(along)
                        .and_then(|_| x.fcom_st(1, true))
                        .unwrap_or_else(|| x87_gap("limit compare", 0));
                    if x.fpop().is_none() {
                        x87_gap("pop", ());
                    }
                    // `test ah, 0x41; jp` not taken: one of C0 and C3.
                    let hit = cc & (SW_C0 | SW_C3);
                    if hit == SW_C0 || hit == SW_C3 {
                        m.set_u32(c.wrapping_add(C_KIND), 0)?;
                        active = active.wrapping_sub(1);
                        swap(m, c, at(active))?;
                        continue;
                    }
                } else if x.fpop().is_none() {
                    x87_gap("pop", ());
                }
            }
            k = k.wrapping_add(1);
        }
        j = j.wrapping_add(1);
    }
    Ok((active, x, e.mxcsr))
}

/// The typed entry at `0x2fb150`. eax is `0x2faf50`'s, the last call
/// retail makes: the candidates' capacity word when the array never grew,
/// else the memory system's free's.
pub fn entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let e = cx.entry();
        let agent = e.ecx;
        let (a, b, input, collector) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?, cx.arg(3)?);
        let f = Frame::below(e.esp, e.esp, FRAME_BYTES + 0x10);
        let (buffer, collidable, wrapped, local) = (f.at(BUFFER), f.at(COLLIDABLE), f.at(WRAPPED), f.at(LOCAL));
        let tree = cx.write(|m| -> R<u32> {
            let tree = m.u32(m.u32(b)?.wrapping_add(0xc))?;
            m.set_u32(wrapped, tree)?;
            m.set_u32(wrapped.wrapping_add(4), m.u32(b.wrapping_add(4))?)?;
            m.set_u32(wrapped.wrapping_add(8), m.u32(b.wrapping_add(8))?)?;
            m.set_u32(wrapped.wrapping_add(0xc), b)?;
            Ok(tree)
        })?;
        children::update(&cx, f.base, agent, a, wrapped, input, children::CREATE).await?;
        let n = cx.read(|m| m.u32(agent.wrapping_add(0x10)))?;
        children::local_new(&cx, f, local, n, CANDIDATE).await?;
        cx.write(|m| -> R<()> {
            m.set_u32(collidable.wrapping_add(0xc), b)?;
            m.set_u32(collidable.wrapping_add(8), m.u32(b.wrapping_add(8))?)
        })?;
        let mut i = 0u32;
        while (i as i32) < (cx.read(|m| m.u32(agent.wrapping_add(0x10)))? as i32) {
            let entry = cx.read(|m| m.u32(agent.wrapping_add(0xc)))?.wrapping_add(i.wrapping_mul(CHILD_BYTES));
            i = i.wrapping_add(1);
            if cx.read(|m| m.u32(entry.wrapping_add(8)))? == EMPTY_AGENT {
                continue;
            }
            let (container, key) = cx.read(|m| -> R<(u32, u32)> { Ok((m.u32(tree.wrapping_add(0xc))?, m.u32(entry)?)) })?;
            let shape = super::wide::child_shape(&cx, f, container, key, buffer).await?;
            let shape_a = cx.write(|m| -> R<u32> {
                let shape_a = m.u32(a)?;
                m.set_u32(collidable, shape)?;
                m.set_u32(collidable.wrapping_add(4), m.u32(entry)?)?;
                Ok(shape_a)
            })?;
            let type_b = children::vcall(&cx, f, shape, 0x14, &[]).await?;
            let type_a = children::vcall(&cx, f, shape_a, 0x14, &[]).await?;
            let index = (type_a << 5).wrapping_add(type_b);
            let create = cx.read(|m| -> R<u32> { m.u32(m.u32(input)?.wrapping_add(0x18c).wrapping_add(index.wrapping_mul(4))) })?;
            if create != SPHERE_TRIANGLE_CREATE {
                let child = cx.read(|m| m.u32(entry.wrapping_add(8)))?;
                children::vcall(&cx, f, child, 0x10, &[a, collidable, input, collector]).await?;
                continue;
            }
            let (count, capacity) = cx.read(|m| -> R<(u32, u32)> { Ok((m.u32(local.wrapping_add(4))?, m.u32(local.wrapping_add(8))?)) })?;
            if count == capacity & 0x7fff_ffff {
                children::grow(&cx, f, local, CANDIDATE).await?;
            }
            let (candidate, feature) = cx.write(|m| -> R<(u32, u32)> {
                let count = m.u32(local.wrapping_add(4))?.wrapping_add(1);
                m.set_u32(local.wrapping_add(4), count)?;
                let child = m.u32(entry.wrapping_add(8))?;
                let candidate = m.u32(local)?.wrapping_add(count.wrapping_sub(1).wrapping_mul(CANDIDATE));
                m.set_u32(candidate.wrapping_add(C_AGENT), child)?;
                m.set_u32(candidate.wrapping_add(C_SHAPE), shape)?;
                m.set_u32(candidate.wrapping_add(C_KEY), m.u32(entry)?)?;
                m.set_u32(candidate.wrapping_add(C_DISTANCE), FLT_MAX)?;
                Ok((candidate, child.wrapping_add(0x10)))
            })?;
            let kind = point(&cx, f, a, collidable, input, feature, candidate).await?;
            cx.write(|m| m.set_u32(candidate.wrapping_add(C_KIND), kind))?;
        }
        let (data, count) = cx.read(|m| -> R<(u32, u32)> { Ok((m.u32(local)?, m.u32(local.wrapping_add(4))?)) })?;
        if (count as i32) > 0 {
            let control = children::sse_control(&cx);
            let (_, x87, after) = cx.write(|m| order(m, data, count, input, control))?;
            children::x87_flags(&cx, &x87);
            children::sse_flags(&cx, after);
        }
        emit(&cx, f, agent, a, b, input, collector, tree, local).await?;
        let eax = children::local_free(&cx, f, local, CANDIDATE).await?;
        Ok(Ret::new(eax, 0x10))
    })
}

/// Step 5 over every candidate.
#[allow(clippy::too_many_arguments)]
async fn emit(cx: &Cx, f: Frame, agent: u32, a: u32, b: u32, input: u32, collector: u32, tree: u32, local: u32) -> Result<(), EntryError> {
    let (buffer, collidable) = (f.at(BUFFER), f.at(COLLIDABLE));
    let mut r = 0u32;
    while (r as i32) < (cx.read(|m| m.u32(local.wrapping_add(4)))? as i32) {
        let candidate = cx.read(|m| m.u32(local))?.wrapping_add(r.wrapping_mul(CANDIDATE));
        r = r.wrapping_add(1);
        let (kind, child) = cx.read(|m| -> R<(u32, u32)> { Ok((m.u32(candidate.wrapping_add(C_KIND))?, m.u32(candidate.wrapping_add(C_AGENT))?)) })?;
        if kind == 0 {
            let id = cx.read(|m| m.u16(child.wrapping_add(0xc)))?;
            if id != NO_ID {
                let manager = cx.read(|m| m.u32(agent.wrapping_add(8)))?;
                children::vcall(cx, f, manager, 8, &[u32::from(id)]).await?;
                cx.write(|m| -> R<()> {
                    let child = m.u32(candidate.wrapping_add(C_AGENT))?;
                    m.set_u16(child.wrapping_add(0xc), NO_ID)
                })?;
            }
            continue;
        }
        let points = cx.read(|m| m.u32(collector))?;
        let (count, capacity) = cx.read(|m| -> R<(u32, u32)> { Ok((m.u32(points.wrapping_add(4))?, m.u32(points.wrapping_add(8))?)) })?;
        if count == capacity & 0x7fff_ffff {
            children::grow(cx, f, points, CANDIDATE).await?;
        }
        let (slot, id) = cx.write(|m| -> R<(u32, u16)> {
            let count = m.u32(points.wrapping_add(4))?;
            let slot = m.u32(points)?.wrapping_add(count.wrapping_mul(CANDIDATE));
            m.set_u32(points.wrapping_add(4), count.wrapping_add(1))?;
            copy(m, candidate, slot, 0x20)?;
            let child = m.u32(candidate.wrapping_add(C_AGENT))?;
            Ok((slot, m.u16(child.wrapping_add(0xc))?))
        })?;
        if id == NO_ID {
            let (container, key, manager) = cx.write(|m| -> R<(u32, u32, u32)> {
                m.set_u32(collidable.wrapping_add(0xc), b)?;
                m.set_u32(collidable.wrapping_add(8), m.u32(b.wrapping_add(8))?)?;
                Ok((m.u32(tree.wrapping_add(0xc))?, m.u32(candidate.wrapping_add(C_KEY))?, m.u32(agent.wrapping_add(8))?))
            })?;
            let shape = super::wide::child_shape(cx, f, container, key, buffer).await?;
            cx.write(|m| -> R<()> {
                let key = m.u32(candidate.wrapping_add(C_KEY))?;
                m.set_u32(collidable.wrapping_add(4), key)?;
                m.set_u32(collidable, shape)
            })?;
            let added = children::vcall(cx, f, manager, 4, &[a, collidable, input, slot]).await?;
            cx.write(|m| -> R<()> {
                let child = m.u32(candidate.wrapping_add(C_AGENT))?;
                m.set_u16(child.wrapping_add(0xc), added as u16)
            })?;
        }
        cx.write(|m| -> R<()> {
            let child = m.u32(candidate.wrapping_add(C_AGENT))?;
            let id = m.u16(child.wrapping_add(0xc))?;
            if id != NO_ID {
                m.set_u16(slot.wrapping_add(0x20), id)
            } else {
                let points = m.u32(collector)?;
                let count = m.u32(points.wrapping_add(4))?;
                m.set_u32(points.wrapping_add(4), count.wrapping_sub(1))
            }
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
