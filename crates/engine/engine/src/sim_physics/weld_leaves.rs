//! The weld pass's leaves as Rust kernels with typed entries
//! (docs/engine/sim-havok/havok-collide.md, "The weld pass"). Each kernel
//! is its function entered with `esp` at the pushed return address and the
//! arguments above it, and leaves what the function leaves: every register
//! it writes, the arithmetic flags, the x87 state (stack, status, tag, the
//! last instruction and operand pointers), MXCSR, the XMM registers it
//! writes, and every store, its own frame and saved registers included,
//! so the stack below the return holds the bytes retail's frame leaves.
//!
//! | Address | Function | Guest calls |
//! |---|---|---|
//! | `0x002da730` | [`rotate`]: `out = M.c0 * v.x + M.c1 * v.y + M.c2 * v.z`, packed | none |
//! | `0x002f97e0` | [`test`]: whether a candidate is out of the weld's reach | none |
//! | `0x002f9b40` | [`assign`]: one `0x80`-byte candidate record copied | none |
//! | `0x002f9c10` | the candidate array's setup on the memory system | `[vt+0x24]` when the LIFO block is short |
//! | `0x002f9ca0` | the candidate array's release | `[vt+0x28]`, then `[vt+0x14]` for an owned buffer |
//! | `0x002f9e80` | a push of the uninitialised record (see below) | the array growth `0x002d91d0` when full |
//! | `0x002fa0d0` | [`weld`]: the later candidates the welded one hides removed | none; calls [`test`] |
//!
//! The memory system is `[0x00480118]`: its vtable at `+0x00`, the LIFO
//! cursor at `+0x08`, the bytes left at `+0x0c` and the block that owns the
//! LIFO at `+0x14`. A guest call is made at retail's esp with retail's ecx
//! and arguments; the caller pushes its return token where retail has the
//! return address, and [`resume`] carries on when it returns.
//!
//! The push copies a local record nothing writes but its two flag bytes:
//! the other `0x7e` bytes are whatever the frames below the caller left on
//! the stack, as in retail (`docs/engine/sim-havok/havok-collide.md`,
//! "Stale candidate bytes"). The kernel copies the same guest bytes.
//!
//! The SEH records the array functions link at `fs:[0]` are written and
//! unlinked as retail does. An unmasked x87 or SSE exception is a guest
//! fault at the instruction, as retail's trap would be.
use super::*;
use super::havok::{put_vector, simd_fault, vector};
use super::spatial::{finish_fpu, fp_error, load_fpu};
use crate::light_constants::X87;

/// The memory system's descriptor pointer.
const MEMORY: u32 = 0x0048_0118;
/// The weld test's first bound: the candidate's distance must be below it.
const TEST_BOUND: u32 = 0x0041_2f58;
/// The array growth, cdecl `(array, element size)`.
pub const ARRAY_GROW: u32 = 0x002d_91d0;

/// The leaves with a typed entry, in the order `sim_bridge` installs them.
pub const POINTS: &[&points::Point] = &[
    &points::HAVOK_ROTATE,
    &points::HAVOK_WELD_TEST,
    &points::HAVOK_WELD_ASSIGN,
    &points::HAVOK_WELD_ARRAY_NEW,
    &points::HAVOK_WELD_ARRAY_FREE,
    &points::HAVOK_WELD_PUSH,
    &points::HAVOK_WELD,
];

/// The guest functions the leaves call by address (the memory system's
/// virtuals are called through its vtable).
pub const GUEST_CALLS: &[u32] = &[ARRAY_GROW];

/// Where a leaf stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leaf {
    /// A guest call: its arguments stored, esp at the first, ecx set. The
    /// caller pushes its return, enters `target` and, when it returns,
    /// calls [`resume`] with `then`.
    Call { target: u32, then: Then },
    /// The leaf returned: esp past the return and the arguments. The
    /// caller returns to `target`.
    Done { target: u32 },
}

/// What a leaf does after its guest call returns; `entry` is the esp at
/// the leaf's entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    /// The array setup after the memory system's allocate.
    ArrayNew { entry: u32 },
    /// The array release after the LIFO free.
    ArrayFreeBlock { entry: u32 },
    /// The array release after the owned buffer's free.
    ArrayFreeOwned { entry: u32 },
    /// The push after the array grew.
    PushGrown { entry: u32 },
}

/// The leaf at `pc` (a [`POINTS`] base) entered with `c`.
pub fn enter(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Result<Leaf> {
    let entry = c.esp;
    let target = g.u32(entry)?;
    let done = Leaf::Done { target };
    Ok(match pc {
        _ if pc == points::HAVOK_ROTATE.base => {
            rotate(c, g)?;
            done
        }
        _ if pc == points::HAVOK_WELD_TEST.base => {
            test(c, g)?;
            done
        }
        _ if pc == points::HAVOK_WELD_ASSIGN.base => {
            assign(c, g)?;
            done
        }
        _ if pc == points::HAVOK_WELD.base => {
            weld(c, g)?;
            done
        }
        _ if pc == points::HAVOK_WELD_ARRAY_NEW.base => array_new(c, g)?,
        _ if pc == points::HAVOK_WELD_ARRAY_FREE.base => array_free(c, g)?,
        _ if pc == points::HAVOK_WELD_PUSH.base => push_record(c, g)?,
        _ => {
            return Err(GuestFault {
                addr: pc,
                len: 1,
                access: runtime::guest::Access::Execute,
                reason: runtime::guest::FaultReason::Unmapped,
            })
        }
    })
}

/// After the guest call a [`Leaf::Call`] asked for has returned.
pub fn resume(then: Then, c: &mut CpuAbi, g: &mut Guest) -> Result<Leaf> {
    match then {
        Then::ArrayNew { entry } => array_new_finish(c, g, entry),
        Then::ArrayFreeBlock { entry } => array_free_owned(c, g, entry),
        Then::ArrayFreeOwned { entry } => array_free_exit(c, g, entry),
        Then::PushGrown { entry } => {
            // `add esp, 8` after the cdecl call.
            c.esp = arithmetic(c, c.esp, 8, false);
            push_finish(c, g, entry)
        }
    }
}

/// `shl v, n` for `0 < n < 32`: CF the last bit out, OF undefined.
pub(super) fn shl(c: &mut CpuAbi, v: u32, n: u32) -> u32 {
    let result = v << n;
    logic(c, result, 1 << 31);
    c.eflags |= (v >> (32 - n)) & 1;
    c.eflags_defined &= !0x800;
    result
}

/// `and r, imm` with the result's flags.
fn and(c: &mut CpuAbi, v: u32, mask: u32) -> u32 {
    let result = v & mask;
    logic(c, result, 1 << 31);
    result
}

fn lane(v: u128, i: u32) -> u32 {
    (v >> (32 * i)) as u32
}

/// `shufps dst, src, imm`: lanes 0 and 1 from `dst`, 2 and 3 from `src`.
fn shuf(dst: u128, src: u128, imm: u8) -> u128 {
    let pick = |v: u128, k: u8| u128::from(lane(v, u32::from(k & 3)));
    pick(dst, imm) | pick(dst, imm >> 2) << 32 | pick(src, imm >> 4) << 64 | pick(src, imm >> 6) << 96
}

fn set_xmm(c: &mut CpuAbi, i: usize, v: u128) {
    c.xmm[i] = v.to_le_bytes();
}

/// The stdcall argument `n` of a call entered at `entry`.
fn arg(g: &Guest, entry: u32, n: u32) -> Result<u32> {
    g.u32(entry.wrapping_add(4 + 4 * n))
}

/// `fld dword [operand]`, then `fcomp dword [against]`; returns the status
/// word `fnstsw ax` reads.
fn compare(x: &mut X87, value: u32, against: u32) -> Result<u16> {
    x.fld(value).map_err(fp_error)?;
    X87::ok(x87::abi::cmp(&mut x.0, 0, x87::abi::src_kind::F32, u64::from(against), 1, false)).map_err(fp_error)?;
    Ok(x.0.status)
}

/// `0x002da730`, `ret 8`: `[ecx] = M[0] * v.x + M[1] * v.y + M[2] * v.z`
/// for the three aligned rows `M` at the first argument (each row a column
/// of the rotation, its fourth lane carried) and the aligned vector at the
/// second. eax is the vector; xmm0 to xmm7 hold the last values the
/// shuffles leave.
pub fn rotate(c: &mut CpuAbi, g: &mut Guest) -> Result<()> {
    let entry = c.esp;
    g.set_u32(entry.wrapping_sub(4), c.ebp)?;
    and(c, entry.wrapping_sub(4), !15);
    let m = g.u32(entry.wrapping_add(4))?;
    let x3 = vector(g, m.wrapping_add(0x20))?;
    let x5 = vector(g, m.wrapping_add(0x10))?;
    let x2 = vector(g, m)?;
    c.eax = g.u32(entry.wrapping_add(8))?;
    let x1 = vector(g, c.eax)?;
    let x4 = shuf(x3, x3, 0x44);
    let x0 = shuf(x2, x5, 0x44);
    let x7 = shuf(x3, x3, 0xee);
    let x2 = shuf(x2, x5, 0xee);
    let x3 = shuf(x1, x1, 0x55);
    let x5 = shuf(x0, x4, 0xdd);
    let x5 = simd::mulps(&mut c.mxcsr, x5, x3).map_err(simd_fault)?;
    let x0 = shuf(x0, x4, 0x88);
    let x3 = shuf(x1, x1, 0);
    let x0 = simd::mulps(&mut c.mxcsr, x0, x3).map_err(simd_fault)?;
    let x6 = shuf(x1, x1, 0xaa);
    let x2 = shuf(x2, x7, 0x88);
    let x2 = simd::mulps(&mut c.mxcsr, x2, x6).map_err(simd_fault)?;
    let x0 = simd::addps(&mut c.mxcsr, x0, x5).map_err(simd_fault)?;
    let x0 = simd::addps(&mut c.mxcsr, x0, x2).map_err(simd_fault)?;
    put_vector(g, c.ecx, x0)?;
    for (i, v) in [x0, x1, x2, x3, x4, x5, x6, x7].into_iter().enumerate() {
        set_xmm(c, i, v);
    }
    c.esp = entry.wrapping_add(12);
    Ok(())
}

/// `0x002f97e0`, stdcall `(out, query, candidate, tolerances)`, `ret 0x10`:
/// stores 1 at `out` when the candidate (a point at `+0x00`, a normal at
/// `+0x10`, its distance at `+0x0c`) is out of the weld's reach, else 0;
/// eax is `out`. Out of reach: the distance not below `[0x00412f58]`, the
/// normals' dot product not below `tolerances + 0x10`, or the offset along
/// the query's normal not inside `tolerances + 0x0c` (ordered compares, so
/// a NaN is out of reach for the first two and in reach for the last).
pub fn test(c: &mut CpuAbi, g: &mut Guest) -> Result<()> {
    let entry = c.esp;
    let frame = entry.wrapping_sub(4);
    g.set_u32(frame, c.ebp)?;
    let aligned = frame & !15;
    let local = aligned.wrapping_sub(4);
    g.set_u32(aligned.wrapping_sub(0x10), c.esi)?;
    let candidate = arg(g, entry, 2)?;
    c.ecx = candidate;
    let mut x = load_fpu(c);
    let status = compare(&mut x, g.u32(candidate.wrapping_add(0xc))?, g.u32(TEST_BOUND)?)?;
    c.eax = (c.eax & 0xffff_0000) | u32::from(status);
    let r = u32::from(status >> 8) & 5;
    logic(c, r, 0x80);
    let mut last = (0x002f_97f0, TEST_BOUND);
    let out_of_reach = 'test: {
        if matches!(r, 1 | 4) {
            break 'test true;
        }
        let query = arg(g, entry, 1)?;
        c.edx = query;
        let x1 = vector(g, query.wrapping_add(0x10))?;
        let x2 = vector(g, candidate.wrapping_add(0x10))?;
        let tolerances = arg(g, entry, 3)?;
        c.esi = tolerances;
        let x0 = simd::mulps(&mut c.mxcsr, x1, x2).map_err(simd_fault)?;
        let x2 = shuf(x0, x0, 0x55);
        c.eax = local;
        let x2 = simd::addss(&mut c.mxcsr, x2, lane(x0, 0)).map_err(simd_fault)?;
        let x3 = shuf(x0, x0, 0xaa);
        let x3 = simd::addss(&mut c.mxcsr, x3, lane(x2, 0)).map_err(simd_fault)?;
        for (i, v) in [x0, x1, x2, x3].into_iter().enumerate() {
            set_xmm(c, i, v);
        }
        g.set_u32(local, lane(x3, 0))?;
        let bound = tolerances.wrapping_add(0x10);
        let status = compare(&mut x, g.u32(local)?, g.u32(bound)?)?;
        last = (0x002f_9837, bound);
        c.eax = (c.eax & 0xffff_0000) | u32::from(status);
        let r = u32::from(status >> 8) & 5;
        logic(c, r, 0x80);
        if matches!(r, 0 | 5) {
            break 'test true;
        }
        let x0 = vector(g, query)?;
        let x2 = vector(g, candidate)?;
        let x2 = simd::subps(&mut c.mxcsr, x2, x0).map_err(simd_fault)?;
        let x0 = simd::mulps(&mut c.mxcsr, x2, x1).map_err(simd_fault)?;
        let x1 = shuf(x0, x0, 0x55);
        let x1 = simd::addss(&mut c.mxcsr, x1, lane(x0, 0)).map_err(simd_fault)?;
        let x2 = shuf(x0, x0, 0xaa);
        c.ecx = local;
        let x2 = simd::addss(&mut c.mxcsr, x2, lane(x1, 0)).map_err(simd_fault)?;
        for (i, v) in [x0, x1, x2].into_iter().enumerate() {
            set_xmm(c, i, v);
        }
        g.set_u32(local, lane(x2, 0))?;
        let bound = tolerances.wrapping_add(0xc);
        let status = compare(&mut x, g.u32(local)?, g.u32(bound)?)?;
        last = (0x002f_9872, bound);
        c.eax = (c.eax & 0xffff_0000) | u32::from(status);
        let r = u32::from(status >> 8) & 0x41;
        logic(c, r, 0x80);
        matches!(r, 0 | 0x41)
    };
    finish_fpu(c, g, x, last.0, last.1)?;
    c.eax = arg(g, entry, 0)?;
    g.set_u8(c.eax, u8::from(out_of_reach))?;
    c.esi = g.u32(aligned.wrapping_sub(0x10))?;
    c.ebp = g.u32(frame)?;
    c.esp = entry.wrapping_add(0x14);
    Ok(())
}

/// `0x002f9b40`, `ret 4`: the `0x80`-byte candidate record at the argument
/// copied to ecx, field by field in retail's order (six aligned vectors,
/// five dwords, two bytes; `+0x28` and `+0x7e` are not copied). eax is the
/// destination, ecx the source with `+0x7d` in its low byte, edx
/// `+0x78` with `+0x7c` in its low byte, xmm0 the last vector.
pub fn assign(c: &mut CpuAbi, g: &mut Guest) -> Result<()> {
    let entry = c.esp;
    let dst = c.ecx;
    c.eax = dst;
    let src = g.u32(entry.wrapping_add(4))?;
    c.ecx = src;
    let at = |base: u32, off: u32| base.wrapping_add(off);
    for off in [0x00, 0x10] {
        let v = vector(g, at(src, off))?;
        set_xmm(c, 0, v);
        put_vector(g, at(dst, off), v)?;
    }
    for off in [0x20, 0x24] {
        c.edx = g.u32(at(src, off))?;
        g.set_u32(at(dst, off), c.edx)?;
    }
    for off in [0x30, 0x40, 0x50, 0x60] {
        let v = vector(g, at(src, off))?;
        set_xmm(c, 0, v);
        put_vector(g, at(dst, off), v)?;
    }
    for off in [0x70, 0x74, 0x78] {
        c.edx = g.u32(at(src, off))?;
        g.set_u32(at(dst, off), c.edx)?;
    }
    c.edx = byte(c.edx, g.u8(at(src, 0x7c))?);
    g.set_u8(at(dst, 0x7c), c.edx as u8)?;
    c.ecx = byte(c.ecx, g.u8(at(src, 0x7d))?);
    g.set_u8(at(dst, 0x7d), c.ecx as u8)?;
    c.esp = entry.wrapping_add(8);
    Ok(())
}

/// `0x002fa0d0`, thiscall `(query, array, from, count, tolerances)`,
/// `ret 0x14`: walks the candidates `from..count` of the array's data
/// (`[array]`, `0x80` bytes each, re-read every step). A candidate whose
/// `+0x7c` flag is 1 and that [`test`] keeps in reach of the query is
/// removed: the last candidate is swapped into its place (the two records
/// exchanged field by field, its distances through the x87 stack) and the
/// count drops, the same index tried again. eax is the new count. The
/// count argument's slot holds it too, as retail decrements it in place.
pub fn weld(c: &mut CpuAbi, g: &mut Guest) -> Result<()> {
    let entry = c.esp;
    let frame = entry.wrapping_sub(4);
    g.set_u32(frame, c.ebp)?;
    let aligned = frame & !15;
    let f = aligned.wrapping_sub(0xc0);
    let at = |base: u32, off: u32| base.wrapping_add(off);
    let count_slot = at(entry, 0x10);
    c.eax = g.u32(count_slot)?;
    for (off, v) in [(0xb8, c.ebx), (0xbc, c.esi), (0xc0, c.edi)] {
        g.set_u32(aligned.wrapping_sub(off), v)?;
    }
    c.edi = g.u32(at(entry, 0xc))?;
    arithmetic(c, c.edi, c.eax, true);
    g.set_u32(at(f, 0x2c), c.ecx)?;
    g.set_u32(at(f, 0x14), c.edi)?;
    if (c.edi as i32) >= (c.eax as i32) {
        return weld_exit(c, g, entry, f);
    }
    c.ebx = c.eax << 7;
    c.edi <<= 7;
    loop {
        c.ecx = g.u32(at(entry, 8))?;
        c.esi = g.u32(c.ecx)?;
        let flag = g.u8(c.edi.wrapping_add(c.esi).wrapping_add(0x7c))?;
        arithmetic(c, u32::from(flag), 1, true);
        let mut keep = flag != 1;
        if !keep {
            c.edx = g.u32(at(entry, 0x14))?;
            c.ecx = g.u32(at(entry, 4))?;
            c.eax = c.edi.wrapping_add(c.esi).wrapping_add(0x50);
            // The test's arguments and return, as retail pushes them.
            for (off, v) in [(4, c.edx), (8, c.eax), (0xc, c.ecx)] {
                g.set_u32(f.wrapping_sub(off), v)?;
            }
            c.ecx = g.u32(at(f, 0x2c))?;
            c.edx = at(f, 0x13);
            g.set_u32(f.wrapping_sub(0x10), c.edx)?;
            g.set_u32(f.wrapping_sub(0x14), 0x002f_a12b)?;
            c.esp = f.wrapping_sub(0x14);
            test(c, g)?;
            let out = g.u8(c.eax)?;
            arithmetic(c, u32::from(out), 0, true);
            if out != 0 {
                c.eax = g.u32(count_slot)?;
                keep = true;
            } else {
                weld_swap(c, g, f, count_slot)?;
            }
        }
        if keep {
            let i = g.u32(at(f, 0x14))?;
            g.set_u32(at(f, 0x14), i.wrapping_add(1))?;
            c.edi = arithmetic(c, c.edi, 0x80, false);
        }
        let i = g.u32(at(f, 0x14))?;
        arithmetic(c, i, c.eax, true);
        if (i as i32) >= (c.eax as i32) {
            return weld_exit(c, g, entry, f);
        }
    }
}

/// The swap of candidate `i` (`edi + esi`) with the last (`ebx + esi -
/// 0x80`), transcribed from `0x002fa134..0x002fa2c2`: each read and store
/// in retail's order, through the frame's saved pointers.
fn weld_swap(c: &mut CpuAbi, g: &mut Guest, f: u32, count_slot: u32) -> Result<()> {
    let at = |base: u32, off: u32| base.wrapping_add(off);
    let i = c.edi.wrapping_add(c.esi);
    let end = c.ebx.wrapping_add(c.esi);
    let last = |off: u32| end.wrapping_sub(off);
    let mut x = load_fpu(c);
    let x4 = vector(g, at(i, 0x50))?;
    x.fld(g.u32(at(i, 0x20))?).map_err(fp_error)?;
    let x5 = vector(g, at(i, 0x60))?;
    x.fld(g.u32(at(i, 0x24))?).map_err(fp_error)?;
    c.ecx = g.u32(at(i, 0x74))?;
    x.fxch(1).map_err(fp_error)?;
    c.eax = g.u32(at(i, 0x70))?;
    let mut x6 = vector(g, last(0x80))?;
    c.edx = g.u32(at(i, 0x78))?;
    let x0 = vector(g, i)?;
    let x1 = vector(g, at(i, 0x10))?;
    let x2 = vector(g, at(i, 0x30))?;
    let x3 = vector(g, at(i, 0x40))?;
    put_vector(g, i, x6)?;
    x6 = vector(g, last(0x70))?;
    put_vector(g, at(i, 0x10), x6)?;
    g.set_u32(at(f, 0xb8), c.edx)?;
    c.edx = g.u32(last(0x60))?;
    g.set_u32(at(i, 0x20), c.edx)?;
    g.set_u32(at(f, 0xb0), c.eax)?;
    c.eax = byte(c.eax, g.u8(at(i, 0x7c))?);
    g.set_u32(at(f, 0xb4), c.ecx)?;
    c.ecx = byte(c.ecx, g.u8(at(i, 0x7d))?);
    g.set_u8(at(f, 0xbc), c.eax as u8)?;
    g.set_u8(at(f, 0xbd), c.ecx as u8)?;
    c.ecx = last(0x70);
    c.eax = last(0x60);
    g.set_u32(at(f, 0x3c), c.eax)?;
    c.eax = last(0x5c);
    g.set_u32(at(f, 0x24), c.eax)?;
    c.eax = g.u32(c.eax)?;
    g.set_u32(at(i, 0x24), c.eax)?;
    for off in [0x30, 0x40, 0x50, 0x60] {
        x6 = vector(g, last(0x80 - off))?;
        put_vector(g, at(i, off), x6)?;
    }
    c.eax = last(0x50);
    g.set_u32(at(f, 0x34), c.eax)?;
    c.eax = last(0x40);
    g.set_u32(at(f, 0x18), c.eax)?;
    c.eax = last(0x30);
    for (back, slot, field) in [(0x10, 0x1c, 0x70), (0xc, 0x20, 0x74), (8, 0x28, 0x78)] {
        c.edx = last(back);
        g.set_u32(at(f, slot), c.edx)?;
        c.edx = g.u32(c.edx)?;
        g.set_u32(at(i, field), c.edx)?;
    }
    for (back, slot, field) in [(4, 0x30, 0x7c), (3, 0x38, 0x7d)] {
        c.edx = last(back);
        g.set_u32(at(f, slot), c.edx)?;
        c.edx = byte(c.edx, g.u8(c.edx)?);
        g.set_u8(at(i, field), c.edx as u8)?;
    }
    c.edx = g.u32(at(f, 0x24))?;
    put_vector(g, c.ecx, x1)?;
    c.ecx = g.u32(at(f, 0x3c))?;
    g.set_u32(c.ecx, x.fstp_m32().map_err(fp_error)?)?;
    c.ecx = g.u32(at(f, 0x34))?;
    put_vector(g, c.ecx, x2)?;
    c.ecx = g.u32(at(f, 0x1c))?;
    let distance = c.edx;
    g.set_u32(distance, x.fstp_m32().map_err(fp_error)?)?;
    finish_fpu(c, g, x, 0x002f_a261, distance)?;
    c.edx = g.u32(at(f, 0x18))?;
    put_vector(g, c.edx, x3)?;
    c.edx = g.u32(at(f, 0xb4))?;
    put_vector(g, last(0x80), x0)?;
    put_vector(g, c.eax, x4)?;
    put_vector(g, c.eax.wrapping_add(0x10), x5)?;
    c.eax = g.u32(at(f, 0xb0))?;
    g.set_u32(c.ecx, c.eax)?;
    c.eax = g.u32(at(f, 0x20))?;
    c.ecx = g.u32(at(f, 0xb8))?;
    g.set_u32(c.eax, c.edx)?;
    c.edx = g.u32(at(f, 0x28))?;
    c.eax = byte(c.eax, g.u8(at(f, 0xbc))?);
    g.set_u32(c.edx, c.ecx)?;
    c.ecx = g.u32(at(f, 0x30))?;
    c.edx = byte(c.edx, g.u8(at(f, 0xbd))?);
    g.set_u8(c.ecx, c.eax as u8)?;
    c.ecx = g.u32(count_slot)?;
    c.eax = g.u32(at(f, 0x38))?;
    c.ecx = c.ecx.wrapping_sub(1);
    g.set_u8(c.eax, c.edx as u8)?;
    g.set_u32(count_slot, c.ecx)?;
    c.ebx = arithmetic(c, c.ebx, 0x80, true);
    c.eax = c.ecx;
    for (n, v) in [x0, x1, x2, x3, x4, x5, x6].into_iter().enumerate() {
        set_xmm(c, n, v);
    }
    Ok(())
}

fn weld_exit(c: &mut CpuAbi, g: &mut Guest, entry: u32, f: u32) -> Result<()> {
    c.edi = g.u32(f)?;
    c.esi = g.u32(f.wrapping_add(4))?;
    c.ebx = g.u32(f.wrapping_add(8))?;
    c.ebp = g.u32(entry.wrapping_sub(4))?;
    c.esp = entry.wrapping_add(0x18);
    Ok(())
}

/// The SEH record the array functions link: `-1`, the handler their
/// `push imm32` names (read at `handler`), the old `fs:[0]`. Leaves esp at
/// the record.
fn link(c: &mut CpuAbi, g: &mut Guest, handler: u32) -> Result<()> {
    push(c, g, u32::MAX)?;
    let handler = g.u32(handler)?;
    push(c, g, handler)?;
    c.eax = g.u32(c.fs_base)?;
    push(c, g, c.eax)?;
    g.set_u32(c.fs_base, c.esp)
}

/// The array functions' exit: `fs:[0]` unlinked from the record at
/// `entry - 0xc` (ecx the old link), `add esp, 0x10`, the return.
fn unlink(c: &mut CpuAbi, g: &mut Guest, entry: u32, args: u32) -> Result<Leaf> {
    c.ecx = g.u32(entry.wrapping_sub(0xc))?;
    g.set_u32(c.fs_base, c.ecx)?;
    arithmetic(c, entry.wrapping_sub(0x10), 0x10, false);
    let target = g.u32(entry)?;
    c.esp = entry.wrapping_add(4 + args);
    Ok(Leaf::Done { target })
}

/// The LIFO size of `capacity` records: `((n << 8) + 0xf) & !0xf`.
fn lifo_size(c: &mut CpuAbi, n: u32) -> u32 {
    let shifted = shl(c, n, 8);
    let added = arithmetic(c, shifted, 0xf, false);
    and(c, added, !0xf)
}

/// `0x002f9c10`, thiscall `(capacity)`, `ret 4`: the array header at ecx
/// (data, count, capacity with the "not owned" bit, data again, capacity)
/// set up over a LIFO block of `capacity * 0x100` bytes, rounded to 16:
/// bumped off the memory system's LIFO when it has room, else its
/// allocate `[vt+0x24]`.
fn array_new(c: &mut CpuAbi, g: &mut Guest) -> Result<Leaf> {
    let entry = c.esp;
    link(c, g, 0x002f_9c13)?;
    for v in [c.ecx, c.ebx, c.esi] {
        push(c, g, v)?;
    }
    c.esi = c.ecx;
    c.eax = 0;
    logic(c, 0, 1 << 31);
    g.set_u32(entry.wrapping_sub(0x10), c.esi)?;
    g.set_u32(c.esi, 0)?;
    g.set_u32(c.esi.wrapping_add(4), 0)?;
    g.set_u32(c.esi.wrapping_add(8), 0x8000_0000)?;
    c.ebx = g.u32(entry.wrapping_add(4))?;
    c.ecx = g.u32(MEMORY)?;
    c.edx = g.u32(c.ecx.wrapping_add(0xc))?;
    g.set_u32(entry.wrapping_sub(4), 0)?;
    c.eax = lifo_size(c, c.ebx);
    arithmetic(c, c.eax, c.edx, true);
    if (c.eax as i32) > (c.edx as i32) {
        c.edx = g.u32(c.ecx)?;
        push(c, g, c.eax)?;
        let target = g.u32(c.edx.wrapping_add(0x24))?;
        return Ok(Leaf::Call { target, then: Then::ArrayNew { entry } });
    }
    push(c, g, c.ebp)?;
    push(c, g, c.edi)?;
    c.edi = g.u32(c.ecx.wrapping_add(8))?;
    c.ebp = c.edi.wrapping_add(c.eax);
    c.edx = arithmetic(c, c.edx, c.eax, true);
    c.eax = c.edi;
    c.edi = pop(c, g)?;
    g.set_u32(c.ecx.wrapping_add(8), c.ebp)?;
    g.set_u32(c.ecx.wrapping_add(0xc), c.edx)?;
    c.ebp = pop(c, g)?;
    array_new_finish(c, g, entry)
}

/// The header filled from the block in eax; esi the header, ebx the
/// capacity, as retail keeps them across the allocate.
fn array_new_finish(c: &mut CpuAbi, g: &mut Guest, entry: u32) -> Result<Leaf> {
    c.ecx = c.ebx;
    g.set_u32(c.esi, c.eax)?;
    c.ecx |= 0x8000_0000;
    g.set_u32(c.esi.wrapping_add(0xc), c.eax)?;
    g.set_u32(c.esi.wrapping_add(8), c.ecx)?;
    g.set_u32(c.esi.wrapping_add(0x10), c.ebx)?;
    c.eax = c.esi;
    c.esp = entry.wrapping_sub(0x18);
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    unlink(c, g, entry, 4)
}

/// `0x002f9ca0`, thiscall, `ret 0`: the array at ecx released. Its LIFO
/// block goes back through `[vt+0x28]` when it is the block that owns the
/// LIFO or no block does, else (or when it is empty) by moving the cursor
/// back; a buffer the array owns (capacity's top bit clear) is freed
/// through `[vt+0x14]` with class `0x12`.
fn array_free(c: &mut CpuAbi, g: &mut Guest) -> Result<Leaf> {
    let entry = c.esp;
    link(c, g, 0x002f_9ca3)?;
    push(c, g, c.ecx)?;
    push(c, g, c.esi)?;
    c.esi = c.ecx;
    push(c, g, c.edi)?;
    g.set_u32(entry.wrapping_sub(0x10), c.esi)?;
    c.eax = g.u32(c.esi.wrapping_add(0x10))?;
    c.edx = g.u32(c.esi.wrapping_add(0xc))?;
    c.ecx = g.u32(MEMORY)?;
    c.eax = lifo_size(c, c.eax);
    g.set_u32(entry.wrapping_sub(4), 0)?;
    let mut bump = c.eax == 0;
    if !bump {
        c.edi = g.u32(c.ecx.wrapping_add(0x14))?;
        arithmetic(c, c.edx, c.edi, true);
        if c.edx != c.edi {
            logic(c, c.edi, 1 << 31);
            bump = c.edi != 0;
        }
    }
    if !bump {
        c.edi = g.u32(c.ecx)?;
        push(c, g, c.eax)?;
        push(c, g, c.edx)?;
        let target = g.u32(c.edi.wrapping_add(0x28))?;
        return Ok(Leaf::Call { target, then: Then::ArrayFreeBlock { entry } });
    }
    c.edi = g.u32(c.ecx.wrapping_add(8))?;
    c.edx = g.u32(c.ecx.wrapping_add(0xc))?;
    c.edi = arithmetic(c, c.edi, c.eax, true);
    c.edx = arithmetic(c, c.edx, c.eax, false);
    g.set_u32(c.ecx.wrapping_add(8), c.edi)?;
    g.set_u32(c.ecx.wrapping_add(0xc), c.edx)?;
    array_free_owned(c, g, entry)
}

/// The release's second half: an owned buffer freed, esi the array.
fn array_free_owned(c: &mut CpuAbi, g: &mut Guest, entry: u32) -> Result<Leaf> {
    c.eax = g.u32(c.esi.wrapping_add(8))?;
    logic(c, c.eax, 1 << 31);
    g.set_u32(entry.wrapping_sub(4), u32::MAX)?;
    if (c.eax as i32) < 0 {
        return array_free_exit(c, g, entry);
    }
    c.ecx = g.u32(MEMORY)?;
    c.edx = g.u32(c.ecx)?;
    c.eax = and(c, c.eax, 0x7fff_ffff);
    c.esp = entry.wrapping_sub(0x18);
    push(c, g, 0x12)?;
    c.eax = shl(c, c.eax, 8);
    push(c, g, c.eax)?;
    c.eax = g.u32(c.esi)?;
    push(c, g, c.eax)?;
    let target = g.u32(c.edx.wrapping_add(0x14))?;
    Ok(Leaf::Call { target, then: Then::ArrayFreeOwned { entry } })
}

fn array_free_exit(c: &mut CpuAbi, g: &mut Guest, entry: u32) -> Result<Leaf> {
    c.esp = entry.wrapping_sub(0x18);
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    unlink(c, g, entry, 0)
}

/// `0x002f9e80`, thiscall, `ret 0`: one record appended to the array at
/// ecx (grown by `0x002d91d0` when full) and filled from a local record
/// whose flags `+0x7c` and `+0x7d` are zero and whose other bytes are the
/// stale stack the module comment names. eax is the new record, ecx the
/// data.
fn push_record(c: &mut CpuAbi, g: &mut Guest) -> Result<Leaf> {
    let entry = c.esp;
    push(c, g, c.ebp)?;
    c.ebp = c.esp;
    let aligned = and(c, c.esp, !15);
    c.esp = arithmetic(c, aligned, 0x8c, true);
    c.eax = byte(c.eax, 0);
    logic(c, 0, 0x80);
    push(c, g, c.esi)?;
    c.esi = c.ecx;
    c.ecx = g.u32(c.esi.wrapping_add(4))?;
    g.set_u8(aligned.wrapping_sub(3), 0)?;
    g.set_u8(aligned.wrapping_sub(4), 0)?;
    c.eax = g.u32(c.esi.wrapping_add(8))?;
    c.eax = and(c, c.eax, 0x7fff_ffff);
    arithmetic(c, c.ecx, c.eax, true);
    if c.ecx == c.eax {
        push(c, g, 0x80)?;
        push(c, g, c.esi)?;
        return Ok(Leaf::Call { target: ARRAY_GROW, then: Then::PushGrown { entry } });
    }
    push_finish(c, g, entry)
}

fn push_finish(c: &mut CpuAbi, g: &mut Guest, entry: u32) -> Result<Leaf> {
    let aligned = entry.wrapping_sub(4) & !15;
    let record = aligned.wrapping_sub(0x80);
    c.eax = g.u32(c.esi.wrapping_add(4))?;
    c.edx = g.u32(c.esi)?;
    c.ecx = shl(c, c.eax, 7);
    c.ecx = arithmetic(c, c.ecx, c.edx, false);
    c.edx = record;
    c.eax = c.eax.wrapping_add(1);
    push(c, g, c.edx)?;
    g.set_u32(c.esi.wrapping_add(4), c.eax)?;
    push(c, g, 0x002f_9ed6)?;
    assign(c, g)?;
    c.eax = g.u32(c.esi.wrapping_add(4))?;
    c.ecx = g.u32(c.esi)?;
    c.eax = shl(c, c.eax, 7).wrapping_add(c.ecx).wrapping_sub(0x80);
    c.esi = pop(c, g)?;
    c.esp = entry.wrapping_sub(4);
    c.ebp = pop(c, g)?;
    let target = g.u32(entry)?;
    c.esp = entry.wrapping_add(4);
    Ok(Leaf::Done { target })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shuffles_take_two_lanes_from_each_source() {
        let a = 0x0000_0003_0000_0002_0000_0001_0000_0000u128;
        let b = 0x0000_0013_0000_0012_0000_0011_0000_0010u128;
        let v = shuf(a, b, 0b11_10_01_00);
        assert_eq!([lane(v, 0), lane(v, 1), lane(v, 2), lane(v, 3)], [0, 1, 0x12, 0x13]);
        let v = shuf(a, b, 0x55);
        assert_eq!([lane(v, 0), lane(v, 1), lane(v, 2), lane(v, 3)], [1, 1, 0x11, 0x11]);
    }

    #[test]
    fn a_shift_carries_its_last_bit_out() {
        let mut c = CpuAbi::default();
        assert_eq!(shl(&mut c, 0x0200_0001, 7), 0x80);
        assert_eq!(c.eflags & 1, 1);
        assert_eq!(c.eflags_defined & 0x800, 0);
        assert_eq!(shl(&mut c, 0x0100_0000, 8), 0);
        assert_eq!(c.eflags & 0x41, 0x41);
    }
}
