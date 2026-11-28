//! The island's broadphase pass `0x003175e0` (docs/engine/havok-collide.md,
//! "The island's broadphase pass"): thiscall on the island, `(broadphase,
//! input)`, `ret 8`. A frame replay: the frame, its exception record, the
//! two LIFO blocks, the tolerance term, the AABB loop and the copy of the
//! island's queued pairs run here; the array constructors and destructors,
//! the LIFO's virtuals, each entity's shape AABB, the broadphase update,
//! the array growth and the agent pass stay guest calls, resumed in this
//! frame with retail's registers and stack.
use super::*;
use super::spatial::{finish_fpu, fp_error, load_fpu};

pub const GUEST_CALLS: &[u32] = &[ARRAY_INIT, ARRAY_FREE, ARRAY_RESERVE, AGENTS];

pub(super) const SITES: &[u32] = &[
    0x317642, 0x31765d, 0x317687, 0x3176c0, 0x317758, 0x3177bc, 0x31781d, 0x317883, 0x3178b5, 0x3178e2,
    0x317929, 0x31793a,
];

const MONITOR_HEAD: u32 = 0x0048_0154;
const MONITOR_END: u32 = 0x0048_0158;
/// The thread's LIFO allocator: `+0x08` the cursor, `+0x0c` the bytes
/// left, `+0x14` the block the cursor sits in; `vt[+0x24]` allocates past
/// the block, `vt[+0x28]` frees.
const LIFO: u32 = 0x0048_0118;
/// The scope record's handler (`0x003175e8`'s immediate).
const HANDLER: u32 = 0x0037_5d70;
/// The tolerance scale `fmul [0x0045dbbc]`.
const TOLERANCE_SCALE: u32 = 0x0045_dbbc;
const ARRAY_INIT: u32 = 0x30d870;
const ARRAY_FREE: u32 = 0x30d900;
const ARRAY_RESERVE: u32 = 0x2d9160;
const AGENTS: u32 = 0x3173f0;

/// The island's words.
const I_WORLD: u32 = 0x20;
const I_COLLIDED: u32 = 0x30;
const I_ENTITIES: u32 = 0x3c;
const I_ENTITY_COUNT: u32 = 0x40;
const I_QUEUED: u32 = 0x74;
const I_QUEUED_COUNT: u32 = 0x78;
/// The world's words: the array allocator, the input source.
const W_ALLOCATOR: u32 = 0x238;
const W_INPUT_SOURCE: u32 = 0xcc;

/// The frame below the saved registers (`S`, esp after `push edi`).
const HANDLES: u32 = 0x10;
const AABBS: u32 = 0x14;
const COUNTER: u32 = 0x18;
const TOLERANCE: u32 = 0x1c;
const HANDLE_BYTES: u32 = 0x20;
const AABB_BYTES: u32 = 0x24;
const ADDED: u32 = 0x28;
const REMOVED: u32 = 0x3c;
const SCOPE: u32 = 0x58;
const BROADPHASE_ARG: u32 = 0x60;

/// `cmp ecx, [MONITOR_END]` (or `esi`), `setb al`, `test al, al`. The
/// port's entry condition holds the stream off; a callee turning it on
/// would need the `rdtsc` records retail writes.
fn monitor_check(c: &mut CpuAbi, end: u32) {
    arithmetic(c, c.ecx, end, true);
    if c.ecx < end {
        unimplemented!("havok: the monitor stream turned on inside the island's broadphase pass");
    }
    c.eax = byte(c.eax, 0);
    logic(c, 0, 0x80);
}

fn frame(c: &CpuAbi, off: u32) -> u32 {
    c.esp.wrapping_add(off)
}

/// `dec`/`inc` keep the carry flag.
fn step_by(c: &mut CpuAbi, x: u32, sub: bool) -> u32 {
    let carry = (c.eflags & 1, c.eflags_defined & 1);
    let out = arithmetic(c, x, 1, sub);
    c.eflags = (c.eflags & !1) | carry.0;
    c.eflags_defined = (c.eflags_defined & !1) | carry.1;
    out
}

pub(super) fn run(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Result<TransferAbi> {
    match pc {
        0x3175e0 => {
            push(c, g, u32::MAX)?;
            c.eax = g.u32(c.fs_base)?;
            push(c, g, HANDLER)?;
            push(c, g, c.eax)?;
            g.set_u32(c.fs_base, c.esp)?;
            c.esp = arithmetic(c, c.esp, 0x40, true);
            push(c, g, c.ebx)?;
            push(c, g, c.ebp)?;
            push(c, g, c.esi)?;
            c.esi = g.u32(MONITOR_END)?;
            c.ebp = c.ecx;
            c.ecx = g.u32(MONITOR_HEAD)?;
            monitor_check(c, c.esi);
            push(c, g, c.edi)?;
            // 0x0031762f: the added-pairs array.
            c.ecx = g.u32(c.ebp.wrapping_add(I_WORLD))?;
            c.edx = g.u32(c.ecx.wrapping_add(W_ALLOCATOR))?;
            push(c, g, c.edx)?;
            c.ecx = frame(c, 0x2c);
            g.call(c, ARRAY_INIT, SITES[0])
        }
        0x317642 => {
            // The removed-pairs array.
            c.eax = g.u32(c.ebp.wrapping_add(I_WORLD))?;
            c.ecx = g.u32(c.eax.wrapping_add(W_ALLOCATOR))?;
            push(c, g, c.ecx)?;
            c.ecx = frame(c, 0x40);
            g.set_u32(frame(c, 0x5c), 0)?;
            g.call(c, ARRAY_INIT, SITES[1])
        }
        0x31765d => {
            // 0x0031765d: the handle block, 32 bytes an entity.
            c.esi = g.u32(c.ebp.wrapping_add(I_ENTITY_COUNT))?;
            c.ecx = g.u32(LIFO)?;
            c.eax = g.u32(c.ecx.wrapping_add(0xc))?;
            c.edx = c.esi.wrapping_shl(5).wrapping_add(0xf) & !0xf;
            logic(c, c.edx, 1 << 31);
            arithmetic(c, c.edx, c.eax, true);
            g.set_u8(frame(c, SCOPE), 1)?;
            g.set_u32(frame(c, AABB_BYTES), c.edx)?;
            if (c.edx as i32) > (c.eax as i32) {
                c.eax = g.u32(c.ecx)?;
                push(c, g, c.edx)?;
                let f = g.u32(c.eax.wrapping_add(0x24))?;
                return g.call(c, f, SITES[2]);
            }
            c.edi = g.u32(c.ecx.wrapping_add(8))?;
            c.ebx = c.edi.wrapping_add(c.edx);
            c.eax = arithmetic(c, c.eax, c.edx, true);
            g.set_u32(c.ecx.wrapping_add(8), c.ebx)?;
            g.set_u32(c.ecx.wrapping_add(0xc), c.eax)?;
            g.set_u32(frame(c, AABBS), c.edi)?;
            handle_block(c, g)
        }
        0x317687 => {
            g.set_u32(frame(c, AABBS), c.eax)?;
            handle_block(c, g)
        }
        0x3176c0 => {
            g.set_u32(frame(c, HANDLES), c.eax)?;
            tolerance(c, g)
        }
        0x317758 => aabb_tail(c, g),
        0x3177bc => {
            c.ecx = g.u32(MONITOR_HEAD)?;
            let end = g.u32(MONITOR_END)?;
            monitor_check(c, end);
            queued(c, g)
        }
        0x31781d => {
            c.esp = arithmetic(c, c.esp, 0xc, false);
            copy_queued(c, g)
        }
        0x317883 => free_aabbs(c, g),
        0x3178b5 => agents(c, g),
        0x3178e2 => {
            g.set_u8(c.ebp.wrapping_add(I_COLLIDED), 1)?;
            c.esi = g.u32(MONITOR_END)?;
            c.ecx = g.u32(MONITOR_HEAD)?;
            c.edi = pop(c, g)?;
            arithmetic(c, c.ecx, c.esi, true);
            if c.ecx < c.esi {
                unimplemented!("havok: the monitor stream turned on inside the island's broadphase pass");
            }
            c.esi = pop(c, g)?;
            c.eax = byte(c.eax, 0);
            logic(c, 0, 0x80);
            c.ebp = pop(c, g)?;
            c.ebx = pop(c, g)?;
            // 0x0031791b: esp is S + 0x10.
            c.ecx = frame(c, 0x2c);
            g.set_u8(frame(c, 0x48), 0)?;
            g.call(c, ARRAY_FREE, SITES[10])
        }
        0x317929 => {
            c.ecx = frame(c, 0x18);
            g.set_u32(frame(c, 0x48), u32::MAX)?;
            g.call(c, ARRAY_FREE, SITES[11])
        }
        0x31793a => {
            c.ecx = g.u32(frame(c, 0x40))?;
            g.set_u32(c.fs_base, c.ecx)?;
            c.esp = arithmetic(c, c.esp, 0x4c, false);
            g.ret(c, 8)
        }
        _ => unreachable!(),
    }
}

/// `0x0031769f`: the handle block, 4 bytes an entity.
fn handle_block(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.ecx = g.u32(LIFO)?;
    c.edx = g.u32(c.ecx.wrapping_add(0xc))?;
    c.eax = c.esi.wrapping_mul(4).wrapping_add(0xf) & !0xf;
    logic(c, c.eax, 1 << 31);
    arithmetic(c, c.eax, c.edx, true);
    g.set_u32(frame(c, HANDLE_BYTES), c.eax)?;
    if (c.eax as i32) > (c.edx as i32) {
        c.edx = g.u32(c.ecx)?;
        push(c, g, c.eax)?;
        let f = g.u32(c.edx.wrapping_add(0x24))?;
        return g.call(c, f, SITES[3]);
    }
    c.esi = g.u32(c.ecx.wrapping_add(8))?;
    c.edi = c.esi.wrapping_add(c.eax);
    c.edx = arithmetic(c, c.edx, c.eax, true);
    g.set_u32(c.ecx.wrapping_add(8), c.edi)?;
    g.set_u32(c.ecx.wrapping_add(0xc), c.edx)?;
    g.set_u32(frame(c, HANDLES), c.esi)?;
    tolerance(c, g)
}

/// `0x003176d8`: the AABB tolerance, `input[+8] * [0x0045dbbc]` on the
/// x87 under the caller's control word, then the AABB loop.
fn tolerance(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.eax = g.u32(c.ebp.wrapping_add(I_WORLD))?;
    c.eax = g.u32(c.eax.wrapping_add(W_INPUT_SOURCE))?;
    let mut x = load_fpu(c);
    x.fld(g.u32(c.eax.wrapping_add(8))?).map_err(fp_error)?;
    c.ecx = g.u32(MONITOR_HEAD)?;
    c.esi = g.u32(MONITOR_END)?;
    x.fmul_m(g.u32(TOLERANCE_SCALE)?).map_err(fp_error)?;
    monitor_check(c, c.esi);
    let at = frame(c, TOLERANCE);
    g.set_u32(at, x.fstp_m32().map_err(fp_error)?)?;
    finish_fpu(c, &*g, x, 0x3176fd, at)?;
    // 0x0031771f.
    c.eax = g.u32(c.ebp.wrapping_add(I_ENTITY_COUNT))?;
    c.eax = step_by(c, c.eax, true);
    c.esi = g.u32(frame(c, AABBS))?;
    c.ebx = g.u32(c.ebp.wrapping_add(I_ENTITIES))?;
    c.edi = g.u32(frame(c, HANDLES))?;
    if (c.eax as i32) < 0 {
        return update(c, g);
    }
    c.eax = step_by(c, c.eax, false);
    g.set_u32(frame(c, COUNTER), c.eax)?;
    aabb(c, g)
}

/// `0x00317735`: entity `[ebx]`'s handle to `[edi]`, its shape's AABB
/// (`vt[+0x18]`: transform, tolerance, out) to `esi`.
fn aabb(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.eax = g.u32(c.ebx)?;
    c.eax = arithmetic(c, c.eax, 0xc, false);
    c.ecx = if c.eax == 0 { 0 } else { c.eax.wrapping_add(0x10) };
    if c.eax == 0 {
        logic(c, 0, 1 << 31);
    }
    g.set_u32(c.edi, c.ecx)?;
    c.ecx = g.u32(c.eax)?;
    c.eax = g.u32(c.eax.wrapping_add(8))?;
    c.edx = g.u32(c.ecx)?;
    push(c, g, c.esi)?;
    let tolerance = g.u32(frame(c, 0x20))?;
    push(c, g, tolerance)?;
    c.eax = arithmetic(c, c.eax, 0x20, false);
    push(c, g, c.eax)?;
    let f = g.u32(c.edx.wrapping_add(0x18))?;
    g.call(c, f, SITES[4])
}

/// `0x00317758`.
fn aabb_tail(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.eax = g.u32(frame(c, COUNTER))?;
    c.esi = arithmetic(c, c.esi, 0x20, false);
    c.ebx = arithmetic(c, c.ebx, 4, false);
    c.edi = arithmetic(c, c.edi, 4, false);
    c.eax = step_by(c, c.eax, true);
    g.set_u32(frame(c, COUNTER), c.eax)?;
    if c.eax != 0 {
        return aabb(c, g);
    }
    c.ecx = g.u32(MONITOR_HEAD)?;
    update(c, g)
}

/// `0x00317772`: the broadphase update `vt[+0x14](handles, aabbs, n,
/// &added, &removed)`.
fn update(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    let end = g.u32(MONITOR_END)?;
    monitor_check(c, end);
    c.eax = g.u32(c.ebp.wrapping_add(I_ENTITY_COUNT))?;
    c.ebx = g.u32(frame(c, AABBS))?;
    c.ecx = g.u32(frame(c, BROADPHASE_ARG))?;
    c.edx = g.u32(c.ecx)?;
    c.esi = frame(c, REMOVED);
    push(c, g, c.esi)?;
    c.esi = frame(c, 0x2c);
    push(c, g, c.esi)?;
    push(c, g, c.eax)?;
    c.eax = g.u32(frame(c, 0x1c))?;
    push(c, g, c.ebx)?;
    push(c, g, c.eax)?;
    let f = g.u32(c.edx.wrapping_add(0x14))?;
    g.call(c, f, SITES[5])
}

/// `0x003177eb`: the island's queued pairs append to the added array.
fn queued(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.ecx = g.u32(c.ebp.wrapping_add(I_QUEUED_COUNT))?;
    logic(c, c.ecx, 1 << 31);
    if (c.ecx as i32) <= 0 {
        return free_handles(c, g);
    }
    c.eax = g.u32(frame(c, ADDED + 4))?;
    c.esi = c.eax.wrapping_add(c.ecx);
    c.edi = c.eax;
    c.eax = g.u32(frame(c, ADDED + 8))? & 0x7fff_ffff;
    logic(c, c.eax, 1 << 31);
    arithmetic(c, c.eax, c.esi, true);
    if (c.eax as i32) >= (c.esi as i32) {
        return copy_queued(c, g);
    }
    c.eax = arithmetic(c, c.eax, c.eax, false);
    arithmetic(c, c.esi, c.eax, true);
    if (c.esi as i32) >= (c.eax as i32) {
        c.eax = c.esi;
    }
    push(c, g, 8)?;
    push(c, g, c.eax)?;
    c.eax = frame(c, 0x30);
    push(c, g, c.eax)?;
    g.call(c, ARRAY_RESERVE, SITES[6])
}

/// `0x00317820`.
fn copy_queued(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.ecx = g.u32(c.ebp.wrapping_add(I_QUEUED_COUNT))?;
    c.eax = 0;
    logic(c, c.ecx, 1 << 31);
    g.set_u32(frame(c, ADDED + 4), c.esi)?;
    if (c.ecx as i32) > 0 {
        c.ecx = c.edi.wrapping_mul(8);
        loop {
            c.edx = g.u32(c.ebp.wrapping_add(I_QUEUED))?;
            c.esi = g.u32(c.edx.wrapping_add(c.eax.wrapping_mul(8)))?;
            c.edi = g.u32(frame(c, ADDED))?;
            g.set_u32(c.ecx.wrapping_add(c.edi), c.esi)?;
            c.edx = g.u32(c.edx.wrapping_add(c.eax.wrapping_mul(8)).wrapping_add(4))?;
            c.esi = g.u32(frame(c, ADDED))?;
            g.set_u32(c.ecx.wrapping_add(c.esi).wrapping_add(4), c.edx)?;
            c.edx = g.u32(c.ebp.wrapping_add(I_QUEUED_COUNT))?;
            c.eax = step_by(c, c.eax, false);
            c.ecx = arithmetic(c, c.ecx, 8, false);
            arithmetic(c, c.eax, c.edx, true);
            if (c.eax as i32) >= (c.edx as i32) {
                break;
            }
        }
    }
    g.set_u32(c.ebp.wrapping_add(I_QUEUED_COUNT), 0)?;
    free_handles(c, g)
}

/// A LIFO block's release: `vt[+0x28](block, bytes)` unless the block is
/// the cursor's own and the cursor is in it, else the cursor steps back.
/// `None` when it stepped back inline.
fn release(c: &mut CpuAbi, g: &mut Guest, block: u32) -> Result<Option<u32>> {
    logic(c, c.eax, 1 << 31);
    c.ecx = g.u32(LIFO)?;
    if c.eax != 0 {
        c.edx = g.u32(c.ecx.wrapping_add(0x14))?;
        arithmetic(c, block, c.edx, true);
        let call = block == c.edx || {
            logic(c, c.edx, 1 << 31);
            c.edx == 0
        };
        if call {
            c.edx = g.u32(c.ecx)?;
            return Ok(Some(g.u32(c.edx.wrapping_add(0x28))?));
        }
    }
    c.esi = g.u32(c.ecx.wrapping_add(8))?;
    c.edx = g.u32(c.ecx.wrapping_add(0xc))?;
    c.esi = arithmetic(c, c.esi, c.eax, true);
    c.edx = arithmetic(c, c.edx, c.eax, false);
    g.set_u32(c.ecx.wrapping_add(8), c.esi)?;
    g.set_u32(c.ecx.wrapping_add(0xc), c.edx)?;
    Ok(None)
}

/// `0x0031785f`: the handle block back to the LIFO.
fn free_handles(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.eax = g.u32(frame(c, HANDLE_BYTES))?;
    let block = if c.eax != 0 { g.u32(frame(c, HANDLES))? } else { c.esi };
    if c.eax != 0 {
        c.esi = block;
    }
    match release(c, g, block)? {
        Some(f) => {
            push(c, g, c.eax)?;
            push(c, g, c.esi)?;
            g.call(c, f, SITES[7])
        }
        None => free_aabbs(c, g),
    }
}

/// `0x00317895`: the AABB block back to the LIFO.
fn free_aabbs(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.eax = g.u32(frame(c, AABB_BYTES))?;
    match release(c, g, c.ebx)? {
        Some(f) => {
            push(c, g, c.eax)?;
            push(c, g, c.ebx)?;
            g.call(c, f, SITES[8])
        }
        None => agents(c, g),
    }
}

/// `0x003178c7`: the agent pass `0x003173f0(added, n, removed, n)`.
fn agents(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.eax = g.u32(frame(c, REMOVED + 4))?;
    c.ecx = g.u32(frame(c, REMOVED))?;
    c.edx = g.u32(frame(c, ADDED + 4))?;
    push(c, g, c.eax)?;
    c.eax = g.u32(frame(c, 0x2c))?;
    push(c, g, c.ecx)?;
    push(c, g, c.edx)?;
    push(c, g, c.eax)?;
    c.ecx = c.ebp;
    g.call(c, AGENTS, SITES[9])
}
