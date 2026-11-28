//! The island collide's two pair passes (docs/engine/havok-collide.md,
//! "The pair passes"), thiscall on the island, `(input)`, `ret 4`:
//! `0x00317950` when the world's `+0x23e` asks for the adaptive pass, else
//! `0x00317c00`. Frame replays: the frame, its exception record, the pair
//! walk, the time-of-impact terms and the manifold scans run here; the
//! point array's constructor and destructor (`0x00317060`, `0x00317100`),
//! each agent's `vt[+0x10]` (collide) and its manager's `vt[+0x0c]`
//! (process), the earliest-point scan `0x003163c0` and the
//! sub-step queue `0x00316460` stay guest calls, resumed in this frame with
//! retail's registers and stack.
use super::*;
use super::spatial::{finish_fpu, fp_error, load_fpu};

pub const GUEST_CALLS: &[u32] = &[POINTS_INIT, POINTS_FREE, EARLIEST, SUBSTEP];

pub(super) const ADAPTIVE_SITES: &[u32] = &[0x3179a8, 0x317a41, 0x317aaa, 0x317aec, 0x317b22, 0x317b90, 0x317bba];
pub(super) const PLAIN_SITES: &[u32] = &[0x317c5f, 0x317cb1, 0x317cd2, 0x317cf1];

const MONITOR_HEAD: u32 = 0x0048_0154;
const MONITOR_END: u32 = 0x0048_0158;
const ADAPTIVE_HANDLER: u32 = 0x0037_5d88;
const PLAIN_HANDLER: u32 = 0x0037_5da8;
const POINTS_INIT: u32 = 0x317060;
const POINTS_FREE: u32 = 0x317100;
const EARLIEST: u32 = 0x3163c0;
const SUBSTEP: u32 = 0x316460;
/// The distance a fresh manifold point must beat on the far pass
/// (`fcomp [0x0045dbd8]`).
const FAR_LIMIT: u32 = 0x0045_dbd8;
/// `0xc47a0000`, -1000.0: the far pass's time of impact.
const FAR_TOI: u32 = 0xc47a_0000;

/// The island's pair array: `+0x68` the 16-byte pairs (`[0]`, `[1]` the
/// two collidables' `+0x10`, `[2]` the agent, `[3]` the pair's step
/// state), `+0x6c` the count.
const I_WORLD: u32 = 0x20;
const I_PAIRS: u32 = 0x68;
const I_PAIR_COUNT: u32 = 0x6c;
/// The world's time-of-impact terms and the collide input.
const W_TOI_BASE: u32 = 0x244;
const W_TOI_STEP: u32 = 0x248;
const W_COLLIDE_INPUT: u32 = 0x254;

fn monitor_entry(c: &mut CpuAbi, head: u32, end: u32) {
    arithmetic(c, head, end, true);
    if head < end {
        unimplemented!("havok: the monitor stream turned on inside an island's pair pass");
    }
    c.eax = byte(c.eax, 0);
    logic(c, 0, 0x80);
}

fn monitor_exit(c: &mut CpuAbi, g: &Guest) -> Result<()> {
    c.ecx = g.u32(MONITOR_HEAD)?;
    let end = g.u32(MONITOR_END)?;
    arithmetic(c, c.ecx, end, true);
    if c.ecx < end {
        unimplemented!("havok: the monitor stream turned on inside an island's pair pass");
    }
    Ok(())
}

/// `dec`/`inc` keep the carry flag.
fn step_by(c: &mut CpuAbi, x: u32, sub: bool) -> u32 {
    let carry = (c.eflags & 1, c.eflags_defined & 1);
    let out = arithmetic(c, x, 1, sub);
    c.eflags = (c.eflags & !1) | carry.0;
    c.eflags_defined = (c.eflags_defined & !1) | carry.1;
    out
}

/// `fnstsw ax; test ah, mask`: the condition bits into `ax`, the test's
/// flags; true when the parity flag is set.
fn status_test(c: &mut CpuAbi, status: u16, mask: u8) -> u8 {
    c.eax = (c.eax & !0xffff) | u32::from(status);
    let r = (status >> 8) as u8 & mask;
    logic(c, u32::from(r), 0x80);
    r
}

/// `fcomp dword`.
fn fcomp_m32(x: &mut crate::light_constants::X87, bits: u32) -> Result<()> {
    let r = x87::abi::cmp(&mut x.0, 0, x87::abi::src_kind::F32, u64::from(bits), 1, false);
    crate::light_constants::X87::ok(r).map_err(fp_error)
}

// --- 0x00317c00 --------------------------------------------------------

/// `S`, esp after `push edi`; `ebp` the caller's esp minus 4.
fn s(c: &CpuAbi, off: u32) -> u32 {
    c.esp.wrapping_add(off)
}

pub(super) fn plain(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Result<TransferAbi> {
    match pc {
        0x317c00 => {
            push(c, g, c.ebp)?;
            c.ebp = c.esp;
            c.esp &= !0xf;
            logic(c, c.esp, 1 << 31);
            push(c, g, u32::MAX)?;
            push(c, g, PLAIN_HANDLER)?;
            c.eax = g.u32(c.fs_base)?;
            push(c, g, c.eax)?;
            g.set_u32(c.fs_base, c.esp)?;
            c.esp = arithmetic(c, c.esp, 0x38, true);
            push(c, g, c.ebx)?;
            push(c, g, c.esi)?;
            push(c, g, c.edi)?;
            c.edi = g.u32(MONITOR_END)?;
            c.esi = c.ecx;
            c.ecx = g.u32(MONITOR_HEAD)?;
            monitor_entry(c, c.ecx, c.edi);
            push(c, g, 0x40)?;
            c.ecx = s(c, 0x30);
            g.call(c, POINTS_INIT, PLAIN_SITES[0])
        }
        0x317c5f => {
            c.ebx = g.u32(c.esi.wrapping_add(I_PAIRS))?;
            c.esi = g.u32(c.esi.wrapping_add(I_PAIR_COUNT))?;
            c.eax = c.esi.wrapping_sub(1);
            logic(c, c.eax, 1 << 31);
            c.ecx = s(c, 0x2c);
            g.set_u32(s(c, 0x4c), 0)?;
            g.set_u32(s(c, 0x10), c.ecx)?;
            if (c.eax as i32) < 0 {
                return plain_tail(c, g);
            }
            c.eax = step_by(c, c.eax, false);
            g.set_u32(s(c, 0x28), c.eax)?;
            plain_pair(c, g)
        }
        0x317cb1 => {
            c.eax = g.u32(s(c, 0x10))?;
            c.ecx = g.u32(c.eax.wrapping_add(4))?;
            logic(c, c.ecx, 1 << 31);
            if c.ecx == 0 {
                return plain_next(c, g);
            }
            c.ecx = g.u32(c.ebx.wrapping_add(8))?;
            c.ecx = g.u32(c.ecx.wrapping_add(8))?;
            c.edx = g.u32(c.ecx)?;
            c.eax = s(c, 0x10);
            push(c, g, c.eax)?;
            c.eax = g.u32(c.ebp.wrapping_add(8))?;
            push(c, g, c.eax)?;
            push(c, g, c.edi)?;
            push(c, g, c.esi)?;
            let f = g.u32(c.edx.wrapping_add(0xc))?;
            g.call(c, f, PLAIN_SITES[2])
        }
        0x317cd2 => plain_next(c, g),
        0x317cf1 => {
            monitor_exit(c, g)?;
            c.ecx = g.u32(s(c, 0x44))?;
            c.edi = pop(c, g)?;
            c.esi = pop(c, g)?;
            g.set_u32(c.fs_base, c.ecx)?;
            c.ebx = pop(c, g)?;
            c.esp = c.ebp;
            c.ebp = pop(c, g)?;
            g.ret(c, 4)
        }
        _ => unreachable!(),
    }
}

/// `0x00317c81`: pair `ebx`: when it has an agent, the point array
/// emptied and the agent's `vt[+0x10](a, b, input, &points)`.
fn plain_pair(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.eax = g.u32(c.ebx.wrapping_add(8))?;
    logic(c, c.eax, 1 << 31);
    if c.eax == 0 {
        return plain_next(c, g);
    }
    c.edx = g.u32(s(c, 0x10))?;
    g.set_u32(c.edx.wrapping_add(4), 0)?;
    c.edi = g.u32(c.ebx.wrapping_add(4))?;
    c.esi = g.u32(c.ebx)?;
    c.ecx = g.u32(c.ebx.wrapping_add(8))?;
    c.eax = g.u32(c.ecx)?;
    c.edx = s(c, 0x10);
    push(c, g, c.edx)?;
    c.edx = g.u32(c.ebp.wrapping_add(8))?;
    push(c, g, c.edx)?;
    c.edi = arithmetic(c, c.edi, 0x10, true);
    push(c, g, c.edi)?;
    c.esi = arithmetic(c, c.esi, 0x10, true);
    push(c, g, c.esi)?;
    let f = g.u32(c.eax.wrapping_add(0x10))?;
    g.call(c, f, PLAIN_SITES[1])
}

/// `0x00317cd2`.
fn plain_next(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.eax = g.u32(s(c, 0x28))?;
    c.ebx = arithmetic(c, c.ebx, 0x10, false);
    c.eax = step_by(c, c.eax, true);
    g.set_u32(s(c, 0x28), c.eax)?;
    if c.eax != 0 {
        return plain_pair(c, g);
    }
    plain_tail(c, g)
}

/// `0x00317ce0`: the point array's destructor.
fn plain_tail(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.ecx = s(c, 0x2c);
    g.set_u32(s(c, 0x4c), u32::MAX)?;
    g.call(c, POINTS_FREE, PLAIN_SITES[3])
}

// --- 0x00317950 --------------------------------------------------------

/// `T`, esp inside the pair loop (after `push ebx; push ebp`). The frame:
/// `T+0x10` the point array's handle, `T+0x14` the time-of-impact word
/// (an integer, then a float), `T+0x18` the pairs left, `T+0x1c` the
/// point array, `T+0x40` the input.
fn t(c: &CpuAbi, off: u32) -> u32 {
    c.esp.wrapping_add(off)
}

pub(super) fn adaptive(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Result<TransferAbi> {
    match pc {
        0x317950 => {
            c.eax = g.u32(c.fs_base)?;
            push(c, g, u32::MAX)?;
            push(c, g, ADAPTIVE_HANDLER)?;
            push(c, g, c.eax)?;
            g.set_u32(c.fs_base, c.esp)?;
            c.esp = arithmetic(c, c.esp, 0x20, true);
            push(c, g, c.esi)?;
            c.esi = g.u32(MONITOR_END)?;
            push(c, g, c.edi)?;
            c.edi = c.ecx;
            c.ecx = g.u32(MONITOR_HEAD)?;
            monitor_entry(c, c.ecx, c.esi);
            push(c, g, 0x40)?;
            c.ecx = c.esp.wrapping_add(0x18);
            g.call(c, POINTS_INIT, ADAPTIVE_SITES[0])
        }
        0x3179a8 => {
            // esp is S, before `push ebx; push ebp`.
            c.eax = g.u32(c.edi.wrapping_add(I_PAIR_COUNT))?;
            c.eax = step_by(c, c.eax, true);
            c.esi = g.u32(c.edi.wrapping_add(I_PAIRS))?;
            c.ecx = c.esp.wrapping_add(0x14);
            g.set_u32(c.esp.wrapping_add(0x30), 0)?;
            g.set_u32(c.esp.wrapping_add(8), c.ecx)?;
            if (c.eax as i32) < 0 {
                return adaptive_tail(c, g);
            }
            c.eax = step_by(c, c.eax, false);
            push(c, g, c.ebx)?;
            g.set_u32(c.esp.wrapping_add(0x14), c.eax)?;
            c.ecx = 2;
            push(c, g, c.ebp)?;
            adaptive_pair(c, g)
        }
        0x317a41 => near_scan(c, g),
        0x317aaa => {
            let mut x = load_fpu(c);
            let at = t(c, 0x14);
            fcomp_m32(&mut x, g.u32(at)?)?;
            finish_fpu(c, &*g, x, 0x317aaa, at)?;
            let status = c.x87.status;
            if status_test(c, status, 0x41) == 0 {
                g.set_u32(c.esi.wrapping_add(0xc), c.ebx)?;
            }
            process(c, g)
        }
        0x317aec => process(c, g),
        0x317b22 => {
            let state = g.u32(c.esi.wrapping_add(0xc))?;
            arithmetic(c, state, 0xffff_fffe, true);
            if state != 0xffff_fffe {
                return process(c, g);
            }
            c.eax = g.u32(c.edi.wrapping_add(I_WORLD))?;
            c.ecx = g.u32(c.eax.wrapping_add(W_COLLIDE_INPUT))?;
            c.eax = g.u32(c.ecx.wrapping_add(0xc))?;
            logic(c, c.eax, 1 << 31);
            if c.eax == 0 {
                return process(c, g);
            }
            c.eax = g.u32(t(c, 0x10))?;
            c.ebx = g.u32(c.eax.wrapping_add(4))?;
            c.edx = 0;
            logic(c, c.ebx, 1 << 31);
            if (c.ebx as i32) > 0 {
                c.ecx = g.u32(c.eax)?;
                c.ecx = arithmetic(c, c.ecx, 0xc, false);
                let mut x = load_fpu(c);
                let limit = g.u32(FAR_LIMIT)?;
                loop {
                    x.fld(g.u32(c.ecx)?).map_err(fp_error)?;
                    fcomp_m32(&mut x, limit)?;
                    let status = x.0.status;
                    status_test(c, status, 5);
                    if c.eflags & 4 == 0 {
                        finish_fpu(c, &*g, x, 0x317b52, FAR_LIMIT)?;
                        return process(c, g);
                    }
                    c.edx = step_by(c, c.edx, false);
                    c.ecx = arithmetic(c, c.ecx, 0x30, false);
                    arithmetic(c, c.edx, c.ebx, true);
                    if (c.edx as i32) >= (c.ebx as i32) {
                        break;
                    }
                }
                finish_fpu(c, &*g, x, 0x317b52, FAR_LIMIT)?;
            }
            g.set_u32(c.esi.wrapping_add(0xc), 0)?;
            process(c, g)
        }
        0x317b90 => {
            c.ecx = 2;
            adaptive_next(c, g)
        }
        0x317bba => {
            monitor_exit(c, g)?;
            c.edi = pop(c, g)?;
            c.esi = pop(c, g)?;
            c.ecx = g.u32(c.esp.wrapping_add(0x20))?;
            g.set_u32(c.fs_base, c.ecx)?;
            c.esp = arithmetic(c, c.esp, 0x2c, false);
            g.ret(c, 4)
        }
        _ => unreachable!(),
    }
}

/// `0x003179d1`: pair `esi`, `ecx` 2. A pair with an agent empties the
/// point array and collides: a pair whose state `+0xc` is negative takes
/// the far pass (time of impact -1000), else its time of impact is
/// `state * W+0x248 + W+0x244`.
fn adaptive_pair(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.eax = g.u32(c.esi.wrapping_add(8))?;
    logic(c, c.eax, 1 << 31);
    if c.eax == 0 {
        return adaptive_next(c, g);
    }
    c.edx = g.u32(t(c, 0x10))?;
    c.ebp = t(c, 0x10);
    g.set_u32(c.edx.wrapping_add(4), 0)?;
    c.eax = g.u32(c.esi.wrapping_add(0xc))?;
    logic(c, c.eax, 1 << 31);
    push(c, g, c.ebp)?;
    c.ebp = g.u32(c.esp.wrapping_add(0x44))?;
    g.set_u32(c.esp.wrapping_add(0x18), c.eax)?;
    push(c, g, c.ebp)?;
    // esp is T - 8 until the collide call returns.
    let tt = |c: &CpuAbi, off: u32| c.esp.wrapping_add(8).wrapping_add(off);
    if (c.eax as i32) < 0 {
        c.edx = g.u32(c.edi.wrapping_add(I_WORLD))?;
        c.eax = g.u32(c.edx.wrapping_add(W_COLLIDE_INPUT))?;
        g.set_u32(c.eax.wrapping_add(0xc), c.ecx)?;
        c.ecx = g.u32(c.edi.wrapping_add(I_WORLD))?;
        c.edx = g.u32(c.ecx.wrapping_add(W_COLLIDE_INPUT))?;
        g.set_u32(c.edx.wrapping_add(0x10), FAR_TOI)?;
        return collide(c, g, ADAPTIVE_SITES[4]);
    }
    c.eax = g.u32(c.edi.wrapping_add(I_WORLD))?;
    let mut x = load_fpu(c);
    let at = tt(c, 0x14);
    x.fild(g.u32(at)? as i32).map_err(fp_error)?;
    x.fmul_m(g.u32(c.eax.wrapping_add(W_TOI_STEP))?).map_err(fp_error)?;
    x.fadd_m(g.u32(c.eax.wrapping_add(W_TOI_BASE))?).map_err(fp_error)?;
    c.eax = g.u32(c.eax.wrapping_add(W_COLLIDE_INPUT))?;
    g.set_u32(c.eax.wrapping_add(0xc), c.ecx)?;
    c.ecx = g.u32(c.edi.wrapping_add(I_WORLD))?;
    c.edx = g.u32(c.ecx.wrapping_add(W_COLLIDE_INPUT))?;
    g.set_u32(at, x.fst_m32().map_err(fp_error)?)?;
    let out = c.edx.wrapping_add(0x10);
    g.set_u32(out, x.fstp_m32().map_err(fp_error)?)?;
    finish_fpu(c, &*g, x, 0x317a29, out)?;
    collide(c, g, ADAPTIVE_SITES[1])
}

/// `0x00317a2c` / `0x00317b0d`: the agent's `vt[+0x10](a, b, input,
/// &points)`, the last two arguments already pushed.
fn collide(c: &mut CpuAbi, g: &mut Guest, site: u32) -> Result<TransferAbi> {
    c.eax = g.u32(c.esi.wrapping_add(4))?;
    c.edx = g.u32(c.esi)?;
    c.ecx = g.u32(c.esi.wrapping_add(8))?;
    c.ebx = g.u32(c.ecx)?;
    c.eax = arithmetic(c, c.eax, 0x10, true);
    c.edx = arithmetic(c, c.edx, 0x10, true);
    push(c, g, c.eax)?;
    push(c, g, c.edx)?;
    let f = g.u32(c.ebx.wrapping_add(0x10))?;
    g.call(c, f, site)
}

/// `0x00317a41`: after the near collide. When the input asks for it and
/// no point is nearer than the time of impact, a pair with a state counts
/// one down when the earliest point (`0x003163c0`) is past the previous
/// step's time; when a point is nearer, the state counts up and the pair
/// queues a sub-step (`0x00316460`).
fn near_scan(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.eax = g.u32(c.edi.wrapping_add(I_WORLD))?;
    c.ecx = g.u32(c.eax.wrapping_add(W_COLLIDE_INPUT))?;
    c.eax = g.u32(c.ecx.wrapping_add(0xc))?;
    logic(c, c.eax, 1 << 31);
    if c.eax == 0 {
        return substep(c, g);
    }
    c.eax = g.u32(t(c, 0x10))?;
    c.ebx = g.u32(c.eax.wrapping_add(4))?;
    c.edx = 0;
    logic(c, c.ebx, 1 << 31);
    if (c.ebx as i32) > 0 {
        c.ecx = g.u32(c.eax)?;
        c.ecx = arithmetic(c, c.ecx, 0xc, false);
        let mut x = load_fpu(c);
        let at = t(c, 0x14);
        loop {
            x.fld(g.u32(c.ecx)?).map_err(fp_error)?;
            fcomp_m32(&mut x, g.u32(at)?)?;
            let status = x.0.status;
            status_test(c, status, 5);
            if c.eflags & 4 == 0 {
                finish_fpu(c, &*g, x, 0x317a65, at)?;
                return substep(c, g);
            }
            c.edx = step_by(c, c.edx, false);
            c.ecx = arithmetic(c, c.ecx, 0x30, false);
            arithmetic(c, c.edx, c.ebx, true);
            if (c.edx as i32) >= (c.ebx as i32) {
                break;
            }
        }
        finish_fpu(c, &*g, x, 0x317a65, at)?;
    }
    // 0x00317a78.
    c.eax = g.u32(c.esi.wrapping_add(0xc))?;
    logic(c, c.eax, 1 << 31);
    if (c.eax as i32) <= 0 {
        return process(c, g);
    }
    c.ebx = c.eax.wrapping_sub(1);
    c.eax = g.u32(c.edi.wrapping_add(I_WORLD))?;
    let at = t(c, 0x14);
    g.set_u32(at, c.ebx)?;
    let mut x = load_fpu(c);
    x.fild(c.ebx as i32).map_err(fp_error)?;
    x.fmul_m(g.u32(c.eax.wrapping_add(W_TOI_STEP))?).map_err(fp_error)?;
    x.fadd_m(g.u32(c.eax.wrapping_add(W_TOI_BASE))?).map_err(fp_error)?;
    c.eax = t(c, 0x10);
    g.set_u32(at, x.fstp_m32().map_err(fp_error)?)?;
    finish_fpu(c, &*g, x, 0x317aa1, at)?;
    g.call(c, EARLIEST, ADAPTIVE_SITES[2])
}

/// `0x00317ac1`: the state counts up and the pair queues a sub-step at
/// the time of impact plus one step, `0x00316460(input, pair, &points,
/// toi)`.
fn substep(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.eax = g.u32(c.esi.wrapping_add(0xc))?;
    let at = t(c, 0x14);
    let mut x = load_fpu(c);
    x.fld(g.u32(at)?).map_err(fp_error)?;
    c.eax = step_by(c, c.eax, false);
    g.set_u32(c.esi.wrapping_add(0xc), c.eax)?;
    c.edx = g.u32(c.edi.wrapping_add(I_WORLD))?;
    x.fadd_m(g.u32(c.edx.wrapping_add(W_TOI_STEP))?).map_err(fp_error)?;
    c.ecx = t(c, 0x10);
    g.set_u32(at, x.fstp_m32().map_err(fp_error)?)?;
    finish_fpu(c, &*g, x, 0x317ad9, at)?;
    c.eax = g.u32(at)?;
    push(c, g, c.eax)?;
    push(c, g, c.ecx)?;
    push(c, g, c.esi)?;
    push(c, g, c.ebp)?;
    c.ecx = c.edi;
    g.call(c, SUBSTEP, ADAPTIVE_SITES[3])
}

/// `0x00317b6e`: the agent's manager `vt[+0x0c](a, b, input, &points)`.
fn process(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.edx = g.u32(c.esi.wrapping_add(8))?;
    c.ecx = g.u32(c.edx.wrapping_add(8))?;
    c.eax = g.u32(c.esi.wrapping_add(4))?;
    c.edx = g.u32(c.esi)?;
    c.ebx = g.u32(c.ecx)?;
    c.ebp = t(c, 0x10);
    push(c, g, c.ebp)?;
    c.ebp = g.u32(c.esp.wrapping_add(0x44))?;
    push(c, g, c.ebp)?;
    c.eax = arithmetic(c, c.eax, 0x10, true);
    c.edx = arithmetic(c, c.edx, 0x10, true);
    push(c, g, c.eax)?;
    push(c, g, c.edx)?;
    let f = g.u32(c.ebx.wrapping_add(0xc))?;
    g.call(c, f, ADAPTIVE_SITES[5])
}

/// `0x00317b95`.
fn adaptive_next(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.eax = g.u32(t(c, 0x18))?;
    c.esi = arithmetic(c, c.esi, 0x10, false);
    c.eax = step_by(c, c.eax, true);
    g.set_u32(t(c, 0x18), c.eax)?;
    if c.eax != 0 {
        return adaptive_pair(c, g);
    }
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    adaptive_tail(c, g)
}

/// `0x00317ba9`: esp is S; the point array's destructor.
fn adaptive_tail(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.ecx = c.esp.wrapping_add(0x14);
    g.set_u32(c.esp.wrapping_add(0x30), u32::MAX)?;
    g.call(c, POINTS_FREE, ADAPTIVE_SITES[6])
}
