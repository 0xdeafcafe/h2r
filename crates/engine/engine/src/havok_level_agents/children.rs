//! The child-list update `0x2e96a0` (thiscall on the agent, `ret 0x10`;
//! docs/engine/sim-havok/havok-level-agents.md, "Child-list update"): the
//! BV-tree and sphere welding agents keep one child agent per child shape
//! of the tree that overlaps the other body, in a twelve-byte array at
//! `agent + 0xc` (count `+0x10`, capacity `+0x14`) of `{key, -, agent}`.
//!
//! | # | Retail | Here |
//! |---|---|---|
//! | 1 | `0x2da4d0`: A's transform in B's space (`[[A + 8] + 0x20]` under `[[B + 8] + 0x20]`) | [`relative`] (`sim_havok::gjk::relative`) |
//! | 2 | x87: `t = input[+8] * [0x45dbbc]`, then `t + input[+8]` (binary32 stores) | [`widen`] |
//! | 3 | `[A]->vt[+0x18](relative, t + tolerance, aabb)` | a guest call |
//! | 4 | byte `[0x461f08]` set: every lane of `\|agent[+0x30] - max\|` and then of `\|agent[+0x20] - min\|` (the mask `0x455940`) not above `t` returns at once (eax 1) | [`within`] |
//! | 5 | the AABB to `agent + 0x20`; a query array on the frame (128 inline words, capacity `0x80000080`); `[B]->vt[+0x30](aabb, query)` | a guest call; on a wide map the level's box query is [`super::wide::query`] |
//! | 6 | byte `[0x480398]` set: the linear walk (stale children destroyed and removed in place, then new keys inserted at their query index); clear: the merge (the keys sorted by `0x2e9360`, the children and keys merged into a LIFO array `0x2e93e0`, the agent's array regrown when short and overwritten, the LIFO array freed `0x2e9480`) | [`linear`], [`merge`], [`sort`] |
//! | 7 | a new key: the container `[[B] + 0xc]`'s `vt[+0x34](key, buffer)`, then the filter `[input + 4]`'s `vt[0](out, input, A, collidable, container, key)`; its byte set: the create callback `(A, collidable, input, [agent + 8])` (`0x2e90f0` inline: `[[input] + 0x18c + 4 (32 type(A) + type(B))]`), clear: the empty agent `0x4805a4` (`0x301a40` inline) | [`child`], [`create`]; on a wide map a type 7 key's shape is [`super::wide::child_shape`] |
//! | 8 | the query array's storage freed when it grew (`[0x480118]->vt[+0x14]`) | [`update`] |
//!
//! The array regrowth `0x2d9160` is [`reserve`] over the memory system's
//! two virtuals. Every virtual is a guest call but the level shape's two on
//! a wide map ([`super::wide`]).
use guest_layout::entry::{Cx, EntryError, EntryFuture, FpEffect, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_havok::fp::X87;
use sim_havok::jacobian::Fpu;
use sim_havok::mem::{Journal, Words};

use crate::havok_shell::{MXCSR_MASKS, X87_CONTROL};

/// MXCSR's six sticky exception flags.
pub const MXCSR_FLAGS: u32 = 0x3f;

pub const UPDATE: u32 = 0x002e_96a0;
/// The create callback the BV-tree agent passes.
pub const CREATE: u32 = 0x002e_90f0;
/// `0x301a40`'s answer: the shared empty agent.
pub const EMPTY_AGENT: u32 = 0x0048_05a4;
/// The relative transform, the regrowth and the sort, inline.
pub const RELATIVE: u32 = 0x002d_a4d0;
pub const RESERVE: u32 = 0x002d_9160;
pub const GROW: u32 = 0x002d_91d0;
pub const SORT: u32 = 0x002e_9360;
pub const LOCAL_NEW: u32 = 0x002e_93e0;
pub const LOCAL_FREE: u32 = 0x002e_9480;
pub const EMPTY_GET: u32 = 0x0030_1a40;

const TOLERANCE_SCALE: u32 = 0x0045_dbbc;
const ABS_MASK: u32 = 0x0045_5940;
/// The AABB cache test is on.
const CACHE_ON: u32 = 0x0046_1f08;
/// The linear walk instead of the merge.
const LINEAR: u32 = 0x0048_0398;
/// The memory system: `vt[+0x10]` allocate, `vt[+0x14]` free, `vt[+0x24]`
/// and `vt[+0x28]` the LIFO's; `+8` its cursor, `+0xc` the bytes left,
/// `+0x14` its last heap block.
const MEMORY: u32 = 0x0048_0118;
const CLASS_ARRAY: u32 = 0x12;
const NOT_OWNED: u32 = 0x8000_0000;
const INLINE: u32 = 0x80;
pub const CHILD_BYTES: u32 = 12;

/// The frame below the caller's: the relative transform, the AABB, the
/// temporary collidable `{shape, key, motion, parent}`, the LIFO array's
/// header, the filter's byte, the query array's header, the child-shape
/// buffer and the query's 128 inline keys.
const REL: u32 = 0x000;
const AABB: u32 = 0x040;
const COLLIDABLE: u32 = 0x060;
const LOCAL: u32 = 0x070;
const OUT: u32 = 0x084;
const QUERY: u32 = 0x090;
const SHAPE: u32 = 0x0a0;
const KEYS: u32 = 0x1a0;
pub const FRAME_BYTES: u32 = KEYS + 4 * INLINE;

type R<T> = Result<T, MemFault>;

/// The guest's words, for a journal.
pub(super) struct GuestWords<'a>(pub(super) &'a dyn GuestMemory);

impl Words for GuestWords<'_> {
    fn get(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

/// Where a call's arguments go: below `base`, the lowest byte in use.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub base: u32,
    /// `base`'s distance below the entry `esp` ([`GuestCall::reserve`]).
    pub reserve: u32,
}

impl Frame {
    /// A frame of `bytes`, 16-aligned, below `top` for an entry entered at
    /// `esp`.
    pub fn below(esp: u32, top: u32, bytes: u32) -> Self {
        let base = top.wrapping_sub(bytes) & !15;
        Frame { base, reserve: esp.wrapping_sub(base) }
    }
    pub fn at(&self, offset: u32) -> u32 {
        self.base.wrapping_add(offset)
    }
}

/// The MXCSR an entry's SSE arithmetic runs under: the guest's at entry
/// (the step's, every exception masked), its flags cleared so that what
/// the arithmetic raises can be told apart.
pub fn sse_control(cx: &Cx) -> u32 {
    cx.mxcsr().unwrap_or(MXCSR_MASKS) & !MXCSR_FLAGS
}

/// The exception flags an entry's SSE arithmetic left in `after`, for the
/// CPU's MXCSR ([`FpEffect`]).
pub fn sse_flags(cx: &Cx, after: u32) {
    if after & MXCSR_FLAGS != 0 {
        cx.fp(FpEffect { mxcsr: Some((!0, after & MXCSR_FLAGS)), x87_status: None });
    }
}

/// What an entry's x87 instructions left in the status word ([`X87::exit`]).
pub fn x87_flags(cx: &Cx, x: &X87) {
    cx.fp(FpEffect { mxcsr: None, x87_status: Some(x.exit()) });
}

/// `this->vt[slot](args)`, thiscall.
/// Named for the debug live-in check: every virtual a level agent calls
/// takes `this` in ecx, which the call sets, and the table lists none of
/// them (the test in `super`).
pub async fn vcall(cx: &Cx, f: Frame, this: u32, slot: u32, args: &[u32]) -> Result<u32, EntryError> {
    let target = cx.read(|m| -> R<u32> { m.u32(m.u32(this)?.wrapping_add(slot)) })?;
    let call = GuestCall::new(target).ecx(this).args(args.iter().copied()).reserve(f.reserve);
    Ok(cx.call_as("a level agent's virtual", call).await?.eax)
}

/// `target(args)`, cdecl.
pub async fn ccall(cx: &Cx, f: Frame, target: u32, args: &[u32]) -> Result<u32, EntryError> {
    let call = GuestCall::new(target).args(args.iter().copied()).reserve(f.reserve);
    Ok(cx.call_as("a level agent's cdecl callee", call).await?.eax)
}

/// The memory system's allocate, `vt[+0x10](bytes, 0x12)`.
pub async fn allocate(cx: &Cx, f: Frame, bytes: u32) -> Result<u32, EntryError> {
    let memory = cx.read(|m| m.u32(MEMORY))?;
    vcall(cx, f, memory, 0x10, &[bytes, CLASS_ARRAY]).await
}

/// The memory system's free, `vt[+0x14](block, bytes, 0x12)`.
pub async fn free(cx: &Cx, f: Frame, block: u32, bytes: u32) -> Result<u32, EntryError> {
    let memory = cx.read(|m| m.u32(MEMORY))?;
    vcall(cx, f, memory, 0x14, &[block, bytes, CLASS_ARRAY]).await
}

/// `0x2d9160(array, capacity, element)`: a block of `capacity` elements,
/// the count's bytes copied (`0x2d8db0`), the old data freed when owned
/// (sized by its capacity), then the pointer and the capacity stored.
pub async fn reserve(cx: &Cx, f: Frame, array: u32, capacity: u32, element: u32) -> Result<(), EntryError> {
    let block = allocate(cx, f, capacity.wrapping_mul(element)).await?;
    let old = cx.write(|m| -> R<u32> {
        let data = m.u32(array)?;
        let bytes = m.u32(array.wrapping_add(4))?.wrapping_mul(element);
        copy(m, data, block, bytes)?;
        Ok(data)
    })?;
    let capacity_word = cx.read(|m| m.u32(array.wrapping_add(8)))?;
    if (capacity_word as i32) >= 0 {
        free(cx, f, old, (capacity_word & !NOT_OWNED).wrapping_mul(element)).await?;
    }
    cx.write(|m| -> R<()> {
        m.set_u32(array, block)?;
        m.set_u32(array.wrapping_add(8), capacity)
    })?;
    Ok(())
}

/// `0x2d91d0(array, element)`: [`reserve`] to twice the count, one when
/// empty.
pub async fn grow(cx: &Cx, f: Frame, array: u32, element: u32) -> Result<(), EntryError> {
    let count = cx.read(|m| m.u32(array.wrapping_add(4)))?;
    let capacity = if count == 0 { 1 } else { count.wrapping_add(count) };
    reserve(cx, f, array, capacity, element).await
}

/// `0x2d8db0`: `bytes` forward, words then bytes.
fn copy(m: &mut dyn GuestMemory, from: u32, to: u32, bytes: u32) -> R<()> {
    let words = bytes / 4;
    for i in 0..words {
        let w = m.u32(from.wrapping_add(4 * i))?;
        m.set_u32(to.wrapping_add(4 * i), w)?;
    }
    for i in 4 * words..bytes {
        let b = m.u8(from.wrapping_add(i))?;
        m.set_u8(to.wrapping_add(i), b)?;
    }
    Ok(())
}

/// One twelve-byte element, word by word.
fn move12(m: &mut dyn GuestMemory, from: u32, to: u32) -> R<()> {
    for k in 0..3 {
        let w = m.u32(from.wrapping_add(4 * k))?;
        m.set_u32(to.wrapping_add(4 * k), w)?;
    }
    Ok(())
}

/// Step 1: `0x2da4d0` with `out` = `rel`, the transposed rotation `B`'s.
pub fn relative(m: &mut dyn GuestMemory, rel: u32, a: u32, b: u32, mxcsr: u32) -> R<u32> {
    let bt = m.u32(b.wrapping_add(8))?.wrapping_add(0x20);
    let at = m.u32(a.wrapping_add(8))?.wrapping_add(0x20);
    let words = GuestWords(m);
    let mut j = Journal::new(&words);
    let fpu = Fpu { mxcsr, control: X87_CONTROL };
    let Ok(after) = sim_havok::gjk::relative_mxcsr(&mut j, rel, bt, at, fpu) else {
        // Masked, so only memory: a transform unmapped or not 16-aligned,
        // where `movaps` faults.
        return Err(MemFault { addr: bt, len: 0x40, write: false });
    };
    let writes = j.finish();
    for (at, w) in writes {
        m.set_u32(at, w)?;
    }
    Ok(after)
}

/// Step 2: `(t, t + tolerance)` for `t = tolerance * scale`, as the x87
/// computes them under the game's control word (`fld`, `fmul`, `fstp`,
/// `fld`, `fadd`, `fstp`), and what those six leave in the status word
/// ([`X87::exit`]).
pub fn widen(tolerance: u32, scale: u32) -> (u32, u32, (u16, u16)) {
    let mut x = X87::new(X87_CONTROL);
    let t = x.mul32(tolerance, scale);
    let w = t.and_then(|t| x.add32(t, tolerance));
    match (t, w) {
        (Some(t), Some(w)) => (t, w, x.exit()),
        _ => logging::gap!(
            {
                let t = (f64::from(f32::from_bits(tolerance)) * f64::from(f32::from_bits(scale))) as f32;
                (t.to_bits(), ((f64::from(t) + f64::from(f32::from_bits(tolerance))) as f32).to_bits(), x.exit())
            },
            "physics.level_agents: the x87 tolerance {tolerance:#x} * {scale:#x} reported a fault under {X87_CONTROL:#x}; host binary64 used"
        ),
    }
}

/// Step 4, one bound: no lane of `|cached - new|` (`subps`, `andps`) is
/// above `t` (`cmpltps`, `movmskps & 7`), all four lanes computed under
/// `mxcsr`, which takes their exception flags. An unmasked exception (the
/// game masks them all) is a gap, answered as not within.
pub fn within(mxcsr: &mut u32, cached: [u32; 4], new: [u32; 4], mask: [u32; 4], t: u32) -> bool {
    let pack = |v: [u32; 4]| v.iter().rev().fold(0u128, |a, &w| (a << 32) | u128::from(w));
    let d = simd::subps(mxcsr, pack(cached), pack(new)).map(|d| d & pack(mask));
    let lt = d.and_then(|d| simd::cmpps(mxcsr, pack([t; 4]), d, 1));
    match lt {
        Ok(lt) => (0..3).all(|i| (lt >> (32 * i)) as u32 == 0),
        Err(_) => logging::gap!(false, "physics.level_agents: an unmasked SSE exception in the cached AABB test under {:#x}", *mxcsr),
    }
}

fn lanes(m: &dyn GuestMemory, at: u32) -> R<[u32; 4]> {
    Ok([m.u32(at)?, m.u32(at.wrapping_add(4))?, m.u32(at.wrapping_add(8))?, m.u32(at.wrapping_add(12))?])
}

fn put_lanes(m: &mut dyn GuestMemory, at: u32, v: [u32; 4]) -> R<()> {
    for (i, w) in v.into_iter().enumerate() {
        m.set_u32(at.wrapping_add(4 * i as u32), w)?;
    }
    Ok(())
}

/// `0x2e9360(keys, lo, hi, -)`: the quicksort of the query's keys
/// (unsigned), middle pivot, Hoare partition, the left part recursed and
/// the right part looped.
pub fn sort(m: &mut dyn GuestMemory, keys: u32, lo: i32, hi: i32) -> R<()> {
    let at = |i: i32| keys.wrapping_add((i as u32).wrapping_mul(4));
    let mut lo = lo;
    loop {
        let pivot = m.u32(at(lo.wrapping_add(hi) >> 1))?;
        let (mut i, mut j) = (lo, hi);
        loop {
            while m.u32(at(i))? < pivot {
                i = i.wrapping_add(1);
            }
            while pivot < m.u32(at(j))? {
                j = j.wrapping_sub(1);
            }
            if j < i {
                break;
            }
            if j != i {
                let x = m.u32(at(i))?;
                let y = m.u32(at(j))?;
                m.set_u32(at(j), x)?;
                m.set_u32(at(i), y)?;
            }
            j = j.wrapping_sub(1);
            i = i.wrapping_add(1);
            if i > j {
                break;
            }
        }
        if lo < j {
            sort(m, keys, lo, j)?;
        }
        if i >= hi {
            return Ok(());
        }
        lo = i;
    }
}

/// What a new child needs: the frame, the bodies, the container and the
/// create callback with its last argument.
#[derive(Clone, Copy, Debug)]
pub struct Make {
    pub frame: Frame,
    pub a: u32,
    pub input: u32,
    pub container: u32,
    pub create: u32,
    pub manager: u32,
}

/// Step 7 for the key at `q`: the child agent.
pub async fn child(cx: &Cx, k: Make, q: u32) -> Result<u32, EntryError> {
    let f = k.frame;
    let (collidable, out, shape_buffer) = (f.at(COLLIDABLE), f.at(OUT), f.at(SHAPE));
    let key = cx.read(|m| m.u32(q))?;
    let shape = super::wide::child_shape(cx, f, k.container, key, shape_buffer).await?;
    cx.write(|m| -> R<()> {
        m.set_u32(collidable.wrapping_add(4), key)?;
        m.set_u32(collidable, shape)
    })?;
    let (filter, key) = cx.read(|m| -> R<(u32, u32)> { Ok((m.u32(k.input.wrapping_add(4))?, m.u32(q)?)) })?;
    let p = vcall(cx, f, filter, 0, &[out, k.input, k.a, collidable, k.container, key]).await?;
    if cx.read(|m| m.u8(p))? == 0 {
        return Ok(EMPTY_AGENT);
    }
    create(cx, f, k.create, k.a, collidable, k.input, k.manager).await
}

/// The create callback; `0x2e90f0` inline: the dispatcher `[input]`'s
/// function for the two shapes' types (`vt[+0x14]`), cdecl with the same
/// four arguments.
pub async fn create(cx: &Cx, f: Frame, callback: u32, a: u32, b: u32, input: u32, manager: u32) -> Result<u32, EntryError> {
    if callback != CREATE {
        return ccall(cx, f, callback, &[a, b, input, manager]).await;
    }
    let (dispatcher, shape_a) = cx.read(|m| -> R<(u32, u32)> { Ok((m.u32(input)?, m.u32(a)?)) })?;
    let type_a = vcall(cx, f, shape_a, 0x14, &[]).await?;
    let shape_b = cx.read(|m| m.u32(b))?;
    let type_b = vcall(cx, f, shape_b, 0x14, &[]).await?;
    let index = (type_a << 5).wrapping_add(type_b);
    let target = cx.read(|m| m.u32(dispatcher.wrapping_add(0x18c).wrapping_add(index.wrapping_mul(4))))?;
    ccall(cx, f, target, &[a, b, input, manager]).await
}

/// `0x2e93e0(n)` on `local` (twelve-byte elements; `0x2faeb0` the same for
/// 48): a LIFO array of `n` elements
/// (`{data, 0, n | 0x80000000, storage, n}`), from the cursor `+8` when
/// the rounded bytes fit `+0xc`, else `vt[+0x24](bytes)`.
pub async fn local_new(cx: &Cx, f: Frame, local: u32, n: u32, element: u32) -> Result<(), EntryError> {
    let bytes = n.wrapping_mul(element).wrapping_add(15) & !15;
    let (memory, left) = cx.write(|m| -> R<(u32, u32)> {
        m.set_u32(local, 0)?;
        m.set_u32(local.wrapping_add(4), 0)?;
        m.set_u32(local.wrapping_add(8), NOT_OWNED)?;
        let memory = m.u32(MEMORY)?;
        Ok((memory, m.u32(memory.wrapping_add(0xc))?))
    })?;
    let data = if (bytes as i32) > (left as i32) {
        vcall(cx, f, memory, 0x24, &[bytes]).await?
    } else {
        cx.write(|m| -> R<u32> {
            let cursor = m.u32(memory.wrapping_add(8))?;
            m.set_u32(memory.wrapping_add(8), cursor.wrapping_add(bytes))?;
            m.set_u32(memory.wrapping_add(0xc), left.wrapping_sub(bytes))?;
            Ok(cursor)
        })?
    };
    cx.write(|m| -> R<()> {
        m.set_u32(local.wrapping_add(8), n | NOT_OWNED)?;
        m.set_u32(local.wrapping_add(0x10), n)?;
        m.set_u32(local, data)?;
        m.set_u32(local.wrapping_add(0xc), data)
    })?;
    Ok(())
}

/// `0x2e9480` on `local` (`0x2faf50` for 48-byte elements): the storage back to the LIFO (`vt[+0x28]` when
/// it is the last heap block `+0x14` or there is none, else the cursor
/// moved back), then the data freed when the array grew.
/// The eax retail returns: the capacity word when the array never grew
/// (negative, not owned), else the free's.
pub async fn local_free(cx: &Cx, f: Frame, local: u32, element: u32) -> Result<u32, EntryError> {
    let (n, storage, memory) = cx.read(|m| -> R<(u32, u32, u32)> {
        Ok((m.u32(local.wrapping_add(0x10))?, m.u32(local.wrapping_add(0xc))?, m.u32(MEMORY)?))
    })?;
    let bytes = n.wrapping_mul(element).wrapping_add(15) & !15;
    let last = if bytes != 0 { Some(cx.read(|m| m.u32(memory.wrapping_add(0x14)))?) } else { None };
    match last {
        Some(last) if storage == last || last == 0 => {
            vcall(cx, f, memory, 0x28, &[storage, bytes]).await?;
        }
        _ => cx.write(|m| -> R<()> {
            let cursor = m.u32(memory.wrapping_add(8))?;
            let left = m.u32(memory.wrapping_add(0xc))?;
            m.set_u32(memory.wrapping_add(8), cursor.wrapping_sub(bytes))?;
            m.set_u32(memory.wrapping_add(0xc), left.wrapping_add(bytes))
        })?,
    }
    let capacity = cx.read(|m| m.u32(local.wrapping_add(8)))?;
    if (capacity as i32) < 0 {
        return Ok(capacity);
    }
    let data = cx.read(|m| m.u32(local))?;
    free(cx, f, data, (capacity & !NOT_OWNED).wrapping_mul(element)).await
}

/// `0x2e96a0` with its frame below `top`. The eax it returns.
pub async fn update(cx: &Cx, top: u32, agent: u32, a: u32, b: u32, input: u32, create: u32) -> Result<u32, EntryError> {
    let f = Frame::below(cx.entry().esp, top, FRAME_BYTES + 0x10);
    let (rel, aabb, query) = (f.at(REL), f.at(AABB), f.at(QUERY));
    let control = sse_control(cx);
    let after = cx.write(|m| relative(m, rel, a, b, control))?;
    let (tolerance, scale, shape_a) =
        cx.read(|m| -> R<(u32, u32, u32)> { Ok((m.u32(input.wrapping_add(8))?, m.u32(TOLERANCE_SCALE)?, m.u32(a)?)) })?;
    let (t, wide, x87) = widen(tolerance, scale);
    sse_flags(cx, after);
    cx.fp(FpEffect { mxcsr: None, x87_status: Some(x87) });
    vcall(cx, f, shape_a, 0x18, &[rel, wide, aabb]).await?;
    let mut sse = control;
    let fresh = cx.read(|m| -> R<Option<([u32; 4], [u32; 4])>> {
        let (min, max) = (lanes(m, aabb)?, lanes(m, aabb.wrapping_add(0x10))?);
        if m.u8(CACHE_ON)? != 0 {
            let mask = lanes(m, ABS_MASK)?;
            if within(&mut sse, lanes(m, agent.wrapping_add(0x30))?, max, mask, t)
                && within(&mut sse, lanes(m, agent.wrapping_add(0x20))?, min, mask, t)
            {
                return Ok(None);
            }
        }
        Ok(Some((min, max)))
    })?;
    sse_flags(cx, sse);
    let Some((min, max)) = fresh else {
        return Ok(1);
    };
    let tree = cx.write(|m| -> R<u32> {
        put_lanes(m, agent.wrapping_add(0x20), min)?;
        put_lanes(m, agent.wrapping_add(0x30), max)?;
        m.set_u32(query, f.at(KEYS))?;
        m.set_u32(query.wrapping_add(4), 0)?;
        m.set_u32(query.wrapping_add(8), NOT_OWNED | INLINE)?;
        m.u32(b)
    })?;
    super::wide::query(cx, f, tree, aabb, query).await?;
    let (is_linear, container, manager) = cx.write(|m| -> R<(bool, u32, u32)> {
        let linear = m.u8(LINEAR)? != 0;
        let container = m.u32(tree.wrapping_add(0xc))?;
        let motion = m.u32(b.wrapping_add(8))?;
        let collidable = f.at(COLLIDABLE);
        m.set_u32(collidable.wrapping_add(0xc), b)?;
        m.set_u32(collidable.wrapping_add(8), motion)?;
        Ok((linear, container, m.u32(agent.wrapping_add(8))?))
    })?;
    let make = Make { frame: f, a, input, container, create, manager };
    if is_linear {
        linear(cx, make, agent, query).await?;
    } else {
        merge(cx, make, agent, query).await?;
    }
    let (capacity, data) = cx.read(|m| -> R<(u32, u32)> { Ok((m.u32(query.wrapping_add(8))?, m.u32(query)?)) })?;
    if (capacity as i32) < 0 {
        return Ok(capacity);
    }
    free(cx, f, data, (capacity & !NOT_OWNED).wrapping_mul(4)).await
}

/// The linear walk (`[0x480398]` set): each child whose key is not the
/// next key (nor any key) destroyed (`vt[+0x14]`) and removed in place;
/// then, unless the counts agree, each key not at its child inserted at
/// its index, the array regrown to `max(2 capacity, count + 1)` when full.
async fn linear(cx: &Cx, k: Make, agent: u32, query: u32) -> Result<(), EntryError> {
    let f = k.frame;
    let array = agent.wrapping_add(0xc);
    let (data, count, keys, keys_count) = cx.read(|m| -> R<(u32, u32, u32, u32)> {
        Ok((m.u32(array)?, m.u32(array.wrapping_add(4))?, m.u32(query)?, m.u32(query.wrapping_add(4))?))
    })?;
    let keys_end = keys.wrapping_add(keys_count.wrapping_mul(4));
    let mut end = data.wrapping_add(count.wrapping_mul(CHILD_BYTES));
    let mut ch = data;
    let mut cursor = keys;
    while ch != end {
        let hit = cx.read(|m| -> R<Option<u32>> {
            let key = m.u32(ch)?;
            if cursor != keys_end && key == m.u32(cursor)? {
                return Ok(Some(cursor));
            }
            let mut p = keys;
            while p != keys_end {
                if key == m.u32(p)? {
                    return Ok(Some(p));
                }
                p = p.wrapping_add(4);
            }
            Ok(None)
        })?;
        match hit {
            Some(p) => cursor = p.wrapping_add(4),
            None => {
                let child = cx.read(|m| m.u32(ch.wrapping_add(8)))?;
                vcall(cx, f, child, 0x14, &[]).await?;
                cx.write(|m| -> R<()> {
                    let count = m.u32(array.wrapping_add(4))?.wrapping_sub(1);
                    m.set_u32(array.wrapping_add(4), count)?;
                    let data = m.u32(array)?;
                    let mut i = (ch.wrapping_sub(data) as i32) / CHILD_BYTES as i32;
                    let mut off = (i as u32).wrapping_mul(CHILD_BYTES);
                    while i < m.u32(array.wrapping_add(4))? as i32 {
                        let at = m.u32(array)?.wrapping_add(off);
                        move12(m, at.wrapping_add(CHILD_BYTES), at)?;
                        i = i.wrapping_add(1);
                        off = off.wrapping_add(CHILD_BYTES);
                    }
                    Ok(())
                })?;
                cursor = keys_end;
                ch = ch.wrapping_sub(CHILD_BYTES);
                end = end.wrapping_sub(CHILD_BYTES);
            }
        }
        ch = ch.wrapping_add(CHILD_BYTES);
    }
    let (mut count, data) = cx.read(|m| -> R<(u32, u32)> { Ok((m.u32(array.wrapping_add(4))?, m.u32(array)?)) })?;
    if keys_count == count {
        return Ok(());
    }
    let mut end = data.wrapping_add(count.wrapping_mul(CHILD_BYTES));
    let mut ch = data;
    let mut q = keys;
    while q != keys_end {
        let matched = cx.read(|m| -> R<bool> { Ok(ch != end && m.u32(ch)? == m.u32(q)?) })?;
        if !matched {
            let index = ((q.wrapping_sub(keys)) as i32) >> 2;
            let grown = count.wrapping_add(1);
            let above = count.wrapping_sub(index as u32);
            let capacity = cx.read(|m| m.u32(array.wrapping_add(8)))? & !NOT_OWNED;
            if (capacity as i32) < (grown as i32) {
                let doubled = capacity.wrapping_add(capacity);
                let want = if (grown as i32) < (doubled as i32) { doubled } else { grown };
                reserve(cx, f, array, want, CHILD_BYTES).await?;
            }
            let off = (index as u32).wrapping_mul(CHILD_BYTES);
            let slot = cx.write(|m| -> R<u32> {
                let slot = m.u32(array)?.wrapping_add(off);
                let n = above.wrapping_sub(1);
                if (n as i32) >= 0 {
                    let mut to = slot.wrapping_add(CHILD_BYTES).wrapping_add(n.wrapping_mul(CHILD_BYTES));
                    let mut left = n.wrapping_add(1);
                    loop {
                        move12(m, to.wrapping_sub(CHILD_BYTES), to)?;
                        to = to.wrapping_sub(CHILD_BYTES);
                        left = left.wrapping_sub(1);
                        if left == 0 {
                            break;
                        }
                    }
                }
                let slot = m.u32(array)?.wrapping_add(off);
                m.set_u32(array.wrapping_add(4), grown)?;
                Ok(slot)
            })?;
            let made = child(cx, k, q).await?;
            let (c, e) = cx.write(|m| -> R<(u32, u32)> {
                m.set_u32(slot.wrapping_add(8), made)?;
                let key = m.u32(q)?;
                m.set_u32(slot, key)?;
                let c = m.u32(array.wrapping_add(4))?;
                Ok((c, m.u32(array)?.wrapping_add(c.wrapping_mul(CHILD_BYTES))))
            })?;
            count = c;
            end = e;
            ch = slot;
        }
        q = q.wrapping_add(4);
        ch = ch.wrapping_add(CHILD_BYTES);
    }
    Ok(())
}

/// The merge (`[0x480398]` clear): the keys sorted, then children and
/// keys walked in order into a LIFO array, a child whose key is gone
/// destroyed (`vt[+0x14]` when set), a new key made; the agent's array
/// regrown (freed when owned, then allocated) when its capacity is short,
/// overwritten, and the LIFO array freed.
async fn merge(cx: &Cx, k: Make, agent: u32, query: u32) -> Result<(), EntryError> {
    let f = k.frame;
    let local = f.at(LOCAL);
    let (keys_count, keys) = cx.read(|m| -> R<(u32, u32)> { Ok((m.u32(query.wrapping_add(4))?, m.u32(query)?)) })?;
    if (keys_count as i32) > 1 {
        cx.write(|m| sort(m, keys, 0, keys_count.wrapping_sub(1) as i32))?;
    }
    let (keys_count, data, count, keys) = cx.read(|m| -> R<(u32, u32, u32, u32)> {
        Ok((m.u32(query.wrapping_add(4))?, m.u32(agent.wrapping_add(0xc))?, m.u32(agent.wrapping_add(0x10))?, m.u32(query)?))
    })?;
    let end = data.wrapping_add(count.wrapping_mul(CHILD_BYTES));
    let keys_end = keys.wrapping_add(keys_count.wrapping_mul(4));
    local_new(cx, f, local, keys_count, CHILD_BYTES).await?;
    let capacity = cx.read(|m| m.u32(local.wrapping_add(8)))? & !NOT_OWNED;
    if (capacity as i32) < (keys_count as i32) {
        let doubled = capacity.wrapping_add(capacity);
        let want = if (keys_count as i32) < (doubled as i32) { doubled } else { keys_count };
        reserve(cx, f, local, want, CHILD_BYTES).await?;
    }
    let mut to = cx.write(|m| -> R<u32> {
        m.set_u32(local.wrapping_add(4), keys_count)?;
        m.u32(local)
    })?;
    let mut ch = data;
    let mut q = keys;
    while ch != end {
        if q == keys_end {
            while ch != end {
                let child = cx.read(|m| m.u32(ch.wrapping_add(8)))?;
                if child != 0 {
                    vcall(cx, f, child, 0x14, &[]).await?;
                }
                ch = ch.wrapping_add(CHILD_BYTES);
            }
            break;
        }
        let (key, had) = cx.read(|m| -> R<(u32, u32)> { Ok((m.u32(q)?, m.u32(ch)?)) })?;
        if key == had {
            cx.write(|m| move12(m, ch, to))?;
            to = to.wrapping_add(CHILD_BYTES);
            ch = ch.wrapping_add(CHILD_BYTES);
            q = q.wrapping_add(4);
        } else if key > had {
            let child = cx.read(|m| m.u32(ch.wrapping_add(8)))?;
            if child != 0 {
                vcall(cx, f, child, 0x14, &[]).await?;
            }
            ch = ch.wrapping_add(CHILD_BYTES);
        } else {
            let made = child(cx, k, q).await?;
            put_child(cx, to, made, q)?;
            to = to.wrapping_add(CHILD_BYTES);
            q = q.wrapping_add(4);
        }
    }
    while q != keys_end {
        let made = child(cx, k, q).await?;
        put_child(cx, to, made, q)?;
        q = q.wrapping_add(4);
        to = to.wrapping_add(CHILD_BYTES);
    }
    let (word, kept) = cx.read(|m| -> R<(u32, u32)> { Ok((m.u32(agent.wrapping_add(0x14))?, m.u32(local.wrapping_add(4))?)) })?;
    if ((word & !NOT_OWNED) as i32) < (kept as i32) {
        if (word as i32) >= 0 {
            let old = cx.read(|m| m.u32(agent.wrapping_add(0xc)))?;
            free(cx, f, old, (word & !NOT_OWNED).wrapping_mul(CHILD_BYTES)).await?;
        }
        let block = allocate(cx, f, kept.wrapping_mul(CHILD_BYTES)).await?;
        cx.write(|m| -> R<()> {
            m.set_u32(agent.wrapping_add(0xc), block)?;
            m.set_u32(agent.wrapping_add(0x14), kept)
        })?;
    }
    cx.write(|m| -> R<()> {
        let kept = m.u32(local.wrapping_add(4))?;
        let mut to = m.u32(agent.wrapping_add(0xc))?;
        m.set_u32(agent.wrapping_add(0x10), kept)?;
        if (kept as i32) > 0 {
            let mut from = m.u32(local)?;
            for _ in 0..kept {
                move12(m, from, to)?;
                from = from.wrapping_add(CHILD_BYTES);
                to = to.wrapping_add(CHILD_BYTES);
            }
        }
        Ok(())
    })?;
    local_free(cx, f, local, CHILD_BYTES).await?;
    Ok(())
}

/// A made child: its agent at `+8`, then its key (read again) at `+0`.
fn put_child(cx: &Cx, to: u32, made: u32, q: u32) -> R<()> {
    cx.write(|m| -> R<()> {
        m.set_u32(to.wrapping_add(8), made)?;
        let key = m.u32(q)?;
        m.set_u32(to, key)
    })
}

/// The typed entry at `0x2e96a0`.
pub fn entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let e = cx.entry();
        let (a, b, input, create) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?, cx.arg(3)?);
        let eax = update(&cx, e.esp, e.ecx, a, b, input, create).await?;
        Ok(Ret::new(eax, 0x10))
    })
}

/// Every guest function the update calls by address: none. The create
/// callback and the virtuals are read from the guest.
pub const GUEST_CALLS: &[u32] = &[];

#[cfg(test)]
mod tests;
