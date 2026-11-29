//! The unit's leaves (slice 6a of docs/engine/sim-rewrite-objects.md;
//! contracts in docs/engine/object-update.md, "Slice 6a bodies"): the
//! direction clamp `cba50`, the idle test `c85c0`, and the aim update
//! `c7840` taken from its port (`sim_physics::unit_aim`). The unit update
//! `c6b30`, the movement `c60c0` and its clamp and aim update are typed in
//! `sim_objects::unit_update`; the movement's register body is gone.
//!
//! Every body is a segment over the retail frame, the retail code block by
//! block, keyed by retail address: at each call and return the eight
//! integer registers, the `xmm` registers, MXCSR and the x87 state are
//! retail's. Arithmetic flags are left undefined at every transfer of
//! `cba50` and `c85c0`: no caller and no callee reads them
//! (`scripts/sim-liveness.py`, docs/engine/object-update.md, "Register
//! liveness"). `c7840` reproduces them, as its port does.
//!
//! **`cba50 (unit: eax, direction: stack 0, look: stack 1) -> al`; `ret
//! 8`.** (Kept only for the biped's look, which calls it from
//! `biped/look.rs`; the unit's own clamp is typed.) Frame `E` after `sub esp, 50`; `ebx` (the body), `ebp` (the
//! limits: record `+4`, or `+14` for the look), then `esi`, `edi` pushed.
//! When the record's bit (5, or 6 for the look) is clear it returns 0.
//! Otherwise it takes the unit's frame (`b9fc0` into `[E+4]`, `[E+10]`);
//! for the look it first re-bases the frame on the aim (body `+168`, two
//! cross products normalised by `30bf0`, with `11d000` when the first is
//! degenerate); builds the matrix (`1420f0` into `[E+1c]`), takes the
//! direction's yaw and pitch in it (`fpatan`, `fsqrt`), clamps them to
//! the record's four limits and, if either clamped, writes the direction
//! back from the clamped angles (`fsin`, `fcos`). `al` is whether it
//! clamped.
//!
//! **`c85c0 (unit: eax) -> al`; `ret`.** `ecx`, `ebx`, `esi`, `edi`
//! saved; the saved `ecx`'s top byte (`[esp+f]`) becomes the result 1, so
//! `ecx` returns with it. 0 when the unit has a parent (body `+14`), when
//! bit 26 or 27 of its record word (body `+ [body+346] + 4`) is set, or
//! when any of seven `e6fe0(unit, n)` tests answers; then 0 when either
//! held weapon (body `+212` indices into `+218`) answers `100880`
//! (`ebp` the index, `edi` the index byte, `ebx` none). Else 1.

use super::functions::{Ss, above, call, fp_error, fpu, fpu_done, lo, load, movaps, ret, ss, ucomiss_lahf_jp, zero};
use super::{Cx, Next, Result, unowned};
use crate::light_constants::X87;
use guest_layout::points;
use crate::sim_physics::unit_aim;
use crate::sim_physics::{ARITH, byte, pop, push};
use runtime::{CpuAbi, Guest};
use x87::abi::{arith_op, unary_op};

pub const GUEST_CALLS: &[u32] = &[
    callee::FRAME,
    callee::NORMALIZE,
    callee::PERPENDICULAR,
    callee::MATRIX,
    callee::STATE,
    callee::WEAPON,
];

const NONE: u32 = u32::MAX;
/// The degenerate length `cba50` compares against (L: zero).
const THRESHOLD: u32 = 0x0045_dbd8;
/// Pointers to constant vectors (L: zero, and two axes).
const VECTOR_88: u32 = 0x0046_8788;

pub(super) mod callee {
        /// `(unit: eax, out: esi, edi)`: the unit's frame.
    pub const FRAME: u32 = 0xb9fc0;
                    /// Normalise `[eax]` in place; the length in `xmm0`.
    pub const NORMALIZE: u32 = 0x30bf0;
    pub const PERPENDICULAR: u32 = 0x11d000;
    /// `(eax, ecx, edx, esi)`: a matrix from a frame.
    pub const MATRIX: u32 = 0x1420f0;
    /// `(unit: eax, n: ecx) -> al`: one unit state test.
    pub const STATE: u32 = 0xe6fe0;
    /// `(weapon: eax, ebx) -> al`.
    pub const WEAPON: u32 = 0x100880;
}

// ---------------------------------------------------------------- shared

fn sx16(v: u16) -> u32 {
    v as i16 as i32 as u32
}

fn sx8(v: u8) -> u32 {
    v as i8 as i32 as u32
}

/// `movss [addr], xmm[r]`.
fn st(c: &CpuAbi, g: &mut Guest, addr: u32, r: usize) -> Result<()> {
    g.set_u32(addr, lo(c, r))
}

/// `op xmm[d], xmm[s]`.
fn ssr(c: &mut CpuAbi, op: Ss, d: usize, s: usize) -> Result<u32> {
    let b = lo(c, s);
    ss(c, op, d, b)
}

/// `fcomip st, st(1)`: EFLAGS from the x87 compare; ZF, PF and CF.
fn fcomip(c: &mut CpuAbi, x: &mut X87) -> Result<u32> {
    let f = x.fcomip(1).map_err(fp_error)?;
    c.eflags = (c.eflags & !ARITH) | f;
    c.eflags_defined |= ARITH;
    Ok(f)
}

/// `jbe` after a compare.
fn jbe(f: u32) -> bool {
    f & 0x41 != 0
}

fn x_ok<T>(r: std::result::Result<T, crate::light_constants::Error>) -> Result<T> {
    r.map_err(fp_error)
}

/// Whether `pc` is `entry` or one of `sites`.
fn owned(pc: u32, entry: u32, sites: &[u32]) -> Result<()> {
    if pc == entry || sites.contains(&pc) { Ok(()) } else { Err(unowned(pc)) }
}

// ---------------------------------------------------------------- cba50

/// `cba50`'s return sites.
pub(super) const CLAMP_SITES: [u32; 5] = [0xcbaad, 0xcbb67, 0xcbb7d, 0xcbb82, 0xcbb99];

/// `cba50 (unit: eax, direction: stack 0, look: stack 1) -> al`. Kept
/// only for the biped's look (`biped/look.rs`, which calls it as a guest
/// function); the unit movement's clamp is typed
/// (`sim_objects::unit_update::clamp`).
pub(super) fn clamp(cx: &mut Cx<'_>, pc: u32) -> Result<Next> {
    let (c, g) = (&mut *cx.cpu, &mut *cx.g);
    let entry = points::UNIT_CLAMP_DIRECTION.base;
    owned(pc, entry, &CLAMP_SITES)?;
    // `E` from the `esp` at a site (four pushes).
    let e = |c: &CpuAbi| c.esp.wrapping_add(0x10);
    let mut at = pc;
    loop {
        at = match at {
            0xcba50 => {
                c.esp = c.esp.wrapping_sub(0x50);
                let base = c.esp;
                c.edx = g.u32(points::OBJECTS.base)?;
                c.edx = g.u32(c.edx.wrapping_add(0x44))?;
                c.ecx = (c.eax & 0xffff).wrapping_mul(3);
                push(c, g, c.ebx)?;
                c.ebx = g.u32(c.edx.wrapping_add(c.ecx.wrapping_mul(4)).wrapping_add(8))?;
                c.ecx = sx16(g.u16(c.ebx.wrapping_add(0x33e))?);
                let look = g.u8(base.wrapping_add(0x58))?;
                c.edx = byte(c.edx, look);
                c.ecx = c.ecx.wrapping_add(c.ebx);
                let bits = g.u8(c.ecx)?;
                push(c, g, c.ebp)?;
                g.set_u8(base.wrapping_add(3), 0)?;
                let dl = if look != 0 {
                    c.ebp = c.ecx.wrapping_add(0x14);
                    bits >> 6
                } else {
                    c.ebp = c.ecx.wrapping_add(4);
                    bits >> 5
                } & 1;
                c.edx = byte(c.edx, dl);
                if dl == 0 {
                    0xcbd39
                } else {
                    push(c, g, c.esi)?;
                    push(c, g, c.edi)?;
                    c.edi = base.wrapping_add(4);
                    c.esi = base.wrapping_add(0x10);
                    return call(c, callee::FRAME, 0xcbaad);
                }
            }
            0xcbaad => {
                let base = e(c);
                let look = g.u8(base.wrapping_add(0x58))?;
                c.eax = byte(c.eax, look);
                if look == 0 {
                    0xcbb82
                } else {
                    let s = |o: u32| base.wrapping_add(o);
                    load(c, 2, g.u32(s(0xc))?);
                    load(c, 4, g.u32(s(8))?);
                    c.ebx = c.ebx.wrapping_add(0x168);
                    c.eax = g.u32(c.ebx)?;
                    c.ecx = g.u32(c.ebx.wrapping_add(4))?;
                    c.edx = g.u32(c.ebx.wrapping_add(8))?;
                    movaps(c, 3, 2);
                    g.set_u32(s(0x18), c.edx)?;
                    load(c, 1, c.edx);
                    movaps(c, 0, 1);
                    ssr(c, Ss::Mul, 0, 4)?;
                    g.set_u32(s(0x14), c.ecx)?;
                    load(c, 5, c.ecx);
                    ssr(c, Ss::Mul, 3, 5)?;
                    ssr(c, Ss::Sub, 0, 3)?;
                    load(c, 3, g.u32(s(4))?);
                    g.set_u32(s(0x10), c.eax)?;
                    load(c, 6, c.eax);
                    rebase_look_up(c)?;
                    c.eax = c.edi;
                    st(c, g, s(4), 4)?;
                    st(c, g, s(8), 1)?;
                    st(c, g, s(0xc), 2)?;
                    return call(c, callee::NORMALIZE, 0xcbb67);
                }
            }
            0xcbb67 => {
                if ucomiss_lahf_jp(c, lo(c, 0), g.u32(THRESHOLD)?)? {
                    0xcbb82
                } else {
                    c.eax = c.edi;
                    c.ecx = c.esi;
                    return call(c, callee::PERPENDICULAR, 0xcbb7d);
                }
            }
            0xcbb7d => return call(c, callee::NORMALIZE, 0xcbb82),
            0xcbb82 => {
                let base = e(c);
                c.esi = g.u32(VECTOR_88)?;
                c.eax = base.wrapping_add(4);
                c.ecx = base.wrapping_add(0x10);
                c.edx = base.wrapping_add(0x1c);
                return call(c, callee::MATRIX, 0xcbb99);
            }
            0xcbb99 => return clamp_angles(c, g, e(c)),
            0xcbd39 => {
                // `esp` is `E - 8`.
                let al = g.u8(c.esp.wrapping_add(8).wrapping_add(3))?;
                c.eax = byte(c.eax, al);
                c.ebp = pop(c, g)?;
                c.ebx = pop(c, g)?;
                c.esp = c.esp.wrapping_add(0x50);
                return ret(c, 8);
            }
            _ => return Err(unowned(at)),
        };
    }
}

/// Both cross products at the look clamp. By this point the memory loads
/// have cleared every source's upper lanes and left.x is already in xmm0.
/// The register sequence also handles exceptional inputs and sticky flags.
fn rebase_look_up(c: &mut CpuAbi) -> Result<()> {
    let frame_up = [lo(c, 3), lo(c, 4), lo(c, 2)];
    let aim = [lo(c, 6), lo(c, 5), lo(c, 1)];
    if sim_core::det::fast_env(c.mxcsr) && sim_core::det::host_fast_env()
        && let Some(basis) = ::sim_objects::unit::look_up(frame_up, aim, lo(c, 0))
    {
        let [x, y, z] = basis.up;
        let [x_sub, y_sub, z_sub] = basis.subtrahends;
        for (r, value) in [(0, z_sub), (1, y), (2, z), (3, y_sub), (4, x), (7, x_sub)] {
            load(c, r, value);
        }
        return Ok(());
    }
    rebase_look_up_scalar(c)
}

fn rebase_look_up_scalar(c: &mut CpuAbi) -> Result<()> {
    movaps(c, 7, 1);
    ssr(c, Ss::Mul, 7, 3)?;
    ssr(c, Ss::Mul, 2, 6)?;
    ssr(c, Ss::Sub, 2, 7)?;
    ssr(c, Ss::Mul, 4, 6)?;
    movaps(c, 7, 2);
    ssr(c, Ss::Mul, 3, 5)?;
    ssr(c, Ss::Sub, 3, 4)?;
    ssr(c, Ss::Mul, 7, 1)?;
    movaps(c, 4, 3);
    ssr(c, Ss::Mul, 1, 0)?;
    ssr(c, Ss::Mul, 4, 5)?;
    ssr(c, Ss::Mul, 3, 6)?;
    ssr(c, Ss::Mul, 2, 6)?;
    ssr(c, Ss::Mul, 0, 5)?;
    ssr(c, Ss::Sub, 4, 7)?;
    ssr(c, Ss::Sub, 1, 3)?;
    ssr(c, Ss::Sub, 2, 0)?;
    Ok(())
}

/// `cbb99` to the return: the direction's yaw and pitch in the matrix at
/// `[E+1c]`, clamped to the limits at `ebp`, and written back if either
/// clamped.
fn clamp_angles(c: &mut CpuAbi, g: &mut Guest, base: u32) -> Result<Next> {
    let s = |o: u32| base.wrapping_add(o);
    c.eax = g.u32(s(0x54))?;
    load(c, 1, g.u32(c.eax.wrapping_add(4))?);
    load(c, 2, g.u32(c.eax.wrapping_add(8))?);
    load(c, 3, g.u32(s(0x28))?);
    load(c, 4, g.u32(s(0x24))?);
    load(c, 0, g.u32(c.eax)?);
    ssr(c, Ss::Mul, 3, 2)?;
    ssr(c, Ss::Mul, 4, 1)?;
    ssr(c, Ss::Add, 3, 4)?;
    load(c, 4, g.u32(s(0x20))?);
    ssr(c, Ss::Mul, 4, 0)?;
    ssr(c, Ss::Add, 3, 4)?;
    load(c, 4, g.u32(s(0x30))?);
    st(c, g, s(0x10), 3)?;
    load(c, 3, g.u32(s(0x34))?);
    ssr(c, Ss::Mul, 3, 2)?;
    ssr(c, Ss::Mul, 4, 1)?;
    ssr(c, Ss::Add, 3, 4)?;
    load(c, 4, g.u32(s(0x2c))?);
    ssr(c, Ss::Mul, 4, 0)?;
    ssr(c, Ss::Add, 3, 4)?;
    st(c, g, s(0x14), 3)?;
    let mut x = fpu(c);
    x_ok(x.fld(g.u32(s(0x14))?))?;
    x_ok(x.fld(g.u32(s(0x10))?))?;
    load(c, 3, g.u32(s(0x40))?);
    x_ok(x.unary(unary_op::PATAN))?;
    ssr(c, Ss::Mul, 3, 2)?;
    load(c, 2, g.u32(s(0x3c))?);
    ssr(c, Ss::Mul, 2, 1)?;
    load(c, 1, g.u32(s(0x38))?);
    ssr(c, Ss::Add, 3, 2)?;
    ssr(c, Ss::Mul, 1, 0)?;
    ssr(c, Ss::Add, 3, 1)?;
    st(c, g, s(0x18), 3)?;
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    // The yaw, then the pitch: atan2(z, sqrt(y*y + x*x)).
    g.set_u32(s(4), x_ok(x.fstp_m32())?)?;
    x_ok(x.fld(g.u32(s(0x18))?))?;
    let y = g.u32(s(0x14))?;
    x_ok(x.fld(y))?;
    x_ok(x.fmul_m(y))?;
    let xv = g.u32(s(0x10))?;
    x_ok(x.fld(xv))?;
    x_ok(x.fmul_m(xv))?;
    x_ok(x.arith_reg(arith_op::ADD, 1, 0, true))?;
    x_ok(x.unary(unary_op::SQRT))?;
    x_ok(x.fxch(1))?;
    x_ok(x.fxch(1))?;
    x_ok(x.unary(unary_op::PATAN))?;
    g.set_u32(s(8), x_ok(x.fstp_m32())?)?;
    // The yaw against its minimum, on the x87.
    x_ok(x.fld(g.u32(s(4))?))?;
    x_ok(x.fld(g.u32(c.ebp)?))?;
    let flags = fcomip(c, &mut x)?;
    x_ok(x.fstp_st(0))?;
    let limits = c.ebp;
    if !jbe(flags) {
        load(c, 0, g.u32(limits)?);
        st(c, g, s(4), 0)?;
        g.set_u8(s(3), 1)?;
    } else {
        load(c, 0, g.u32(s(4))?);
        if above(c, lo(c, 0), g.u32(limits.wrapping_add(4))?)? {
            load(c, 0, g.u32(limits.wrapping_add(4))?);
            st(c, g, s(4), 0)?;
            g.set_u8(s(3), 1)?;
        }
    }
    // cbc91: the pitch.
    load(c, 1, g.u32(limits.wrapping_add(8))?);
    load(c, 0, g.u32(s(8))?);
    let clamped = if above(c, lo(c, 1), lo(c, 0))? {
        movaps(c, 0, 1);
        st(c, g, s(8), 0)?;
        g.set_u8(s(3), 1)?;
        true
    } else if above(c, lo(c, 0), g.u32(limits.wrapping_add(0xc))?)? {
        load(c, 0, g.u32(limits.wrapping_add(0xc))?);
        st(c, g, s(8), 0)?;
        g.set_u8(s(3), 1)?;
        true
    } else {
        let cl = g.u8(s(3))?;
        c.ecx = byte(c.ecx, cl);
        cl != 0
    };
    if !clamped {
        // cbd45: the x87 state as the compare left it.
        fpu_done(c, g, X87(x.0), 0xcbc65, limits)?;
        fpu_done(c, g, x, 0xcbc6a, 0)?;
        c.ebp = pop(c, g)?;
        c.eax = byte(c.eax, c.ecx as u8);
        c.ebx = pop(c, g)?;
        c.esp = c.esp.wrapping_add(0x50);
        return ret(c, 8);
    }
    // cbcd1: the direction from the clamped angles, in world space.
    let (pitch, yaw) = (g.u32(s(8))?, g.u32(s(4))?);
    x_ok(x.fld(pitch))?;
    x_ok(x.fcos())?;
    x_ok(x.fld(yaw))?;
    x_ok(x.fcos())?;
    x_ok(x.arith_st(arith_op::MUL, 1))?;
    x_ok(x.fld(yaw))?;
    x_ok(x.fsin())?;
    x_ok(x.arith_st(arith_op::MUL, 2))?;
    x_ok(x.fld(pitch))?;
    x_ok(x.fsin())?;
    let out = c.eax;
    for (i, (up, left, forward)) in [(0x38u32, 0x2cu32, 0x20u32), (0x3c, 0x30, 0x24)].into_iter().enumerate() {
        x_ok(x.fld(g.u32(s(up))?))?;
        x_ok(x.arith_st(arith_op::MUL, 1))?;
        x_ok(x.fld_st(2))?;
        x_ok(x.fmul_m(g.u32(s(left))?))?;
        x_ok(x.arith_reg(arith_op::ADD, 1, 0, true))?;
        x_ok(x.fld(g.u32(s(forward))?))?;
        x_ok(x.arith_st(arith_op::MUL, 4))?;
        x_ok(x.arith_reg(arith_op::ADD, 1, 0, true))?;
        g.set_u32(out.wrapping_add(4 * i as u32), x_ok(x.fstp_m32())?)?;
    }
    x_ok(x.fmul_m(g.u32(s(0x40))?))?;
    x_ok(x.fxch(1))?;
    x_ok(x.fmul_m(g.u32(s(0x34))?))?;
    x_ok(x.arith_reg(arith_op::ADD, 1, 0, true))?;
    x_ok(x.fld(g.u32(s(0x28))?))?;
    x_ok(x.arith_st(arith_op::MUL, 2))?;
    x_ok(x.arith_reg(arith_op::ADD, 1, 0, true))?;
    g.set_u32(out.wrapping_add(8), x_ok(x.fstp_m32())?)?;
    x_ok(x.fstp_st(0))?;
    x_ok(x.fstp_st(0))?;
    fpu_done(c, g, X87(x.0), 0xcbd32, out.wrapping_add(8))?;
    fpu_done(c, g, x, 0xcbd37, 0)?;
    // cbd39
    let al = g.u8(s(3))?;
    c.eax = byte(c.eax, al);
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = c.esp.wrapping_add(0x50);
    ret(c, 8)
}

// ---------------------------------------------------------------- c85c0

/// `c85c0`'s return sites: the seven state tests, then the weapon test.
pub(super) const IDLE_SITES: [u32; 8] = [0xc8623, 0xc8633, 0xc8643, 0xc8650, 0xc8660, 0xc8670, 0xc8680, 0xc86c1];

/// The state tests' `ecx`, in call order.
const IDLE_STATES: [u32; 7] = [0x16, 8, 0x12, 0, 1, 0xa, 0xb];

/// `c85c0 (unit: eax) -> al`.
pub(super) fn idle(cx: &mut Cx<'_>, pc: u32) -> Result<Next> {
    let (c, g) = (&mut *cx.cpu, &mut *cx.g);
    let entry = points::UNIT_IDLE_TEST.base;
    owned(pc, entry, &IDLE_SITES)?;
    let mut at = pc;
    loop {
        at = match at {
            0xc85c0 => {
                push(c, g, c.ecx)?;
                push(c, g, c.ebx)?;
                c.ebx = g.u32(points::OBJECTS.base)?;
                push(c, g, c.esi)?;
                push(c, g, c.edi)?;
                c.edi = c.eax;
                c.esi = (c.eax & 0xffff).wrapping_mul(3) << 2;
                c.eax = g.u32(c.ebx.wrapping_add(0x44))?;
                c.eax = g.u32(c.esi.wrapping_add(c.eax).wrapping_add(8))?;
                let parent = g.u32(c.eax.wrapping_add(0x14))?;
                g.set_u8(c.esp.wrapping_add(0xf), 1)?;
                if parent != NONE {
                    0xc8684
                } else {
                    let mut out = false;
                    for shift in [26, 27] {
                        c.ecx = sx16(g.u16(c.eax.wrapping_add(0x346))?);
                        c.edx = g.u32(c.ecx.wrapping_add(c.eax).wrapping_add(4))? >> shift;
                        if c.edx & 1 != 0 {
                            out = true;
                            break;
                        }
                    }
                    if out {
                        0xc8684
                    } else {
                        c.ecx = IDLE_STATES[0];
                        c.eax = c.edi;
                        return call(c, callee::STATE, IDLE_SITES[0]);
                    }
                }
            }
            0xc8623 | 0xc8633 | 0xc8643 | 0xc8650 | 0xc8660 | 0xc8670 | 0xc8680 => {
                let k = IDLE_SITES.iter().position(|&s| s == at).expect("a state site");
                if c.eax as u8 != 0 {
                    0xc8684
                } else if k + 1 < IDLE_STATES.len() {
                    c.ecx = IDLE_STATES[k + 1];
                    c.eax = c.edi;
                    return call(c, callee::STATE, IDLE_SITES[k + 1]);
                } else {
                    // c868b: the held weapons.
                    c.eax = g.u32(c.ebx.wrapping_add(0x44))?;
                    c.esi = g.u32(c.esi.wrapping_add(c.eax).wrapping_add(8))?;
                    push(c, g, c.ebp)?;
                    c.ebp = 0;
                    c.edi = c.esi.wrapping_add(0x212);
                    0xc86a0
                }
            }
            0xc86a0 => {
                let ax = sx8(g.u8(c.edi)?) & 0xffff;
                c.eax = (c.eax & 0xffff_0000) | ax;
                if ax == 0xffff {
                    0xc86c5
                } else {
                    c.ecx = sx16(ax as u16);
                    c.eax = g.u32(c.esi.wrapping_add(c.ecx.wrapping_mul(4)).wrapping_add(0x218))?;
                    if c.eax == NONE {
                        0xc86c5
                    } else {
                        c.ebx = NONE;
                        return call(c, callee::WEAPON, 0xc86c1);
                    }
                }
            }
            0xc86c1 => {
                if c.eax as u8 != 0 {
                    // c86d6
                    c.ebp = pop(c, g)?;
                    c.edi = pop(c, g)?;
                    c.esi = pop(c, g)?;
                    c.eax &= !0xff;
                    c.ebx = pop(c, g)?;
                    c.ecx = pop(c, g)?;
                    return ret(c, 0);
                }
                0xc86c5
            }
            0xc86c5 => {
                c.ebp = c.ebp.wrapping_add(1);
                c.edi = c.edi.wrapping_add(1);
                if (c.ebp as i32) < 2 {
                    0xc86a0
                } else {
                    let al = g.u8(c.esp.wrapping_add(0x13))?;
                    c.eax = byte(c.eax, al);
                    c.ebp = pop(c, g)?;
                    c.edi = pop(c, g)?;
                    c.esi = pop(c, g)?;
                    c.ebx = pop(c, g)?;
                    c.ecx = pop(c, g)?;
                    return ret(c, 0);
                }
            }
            0xc8684 => {
                c.edi = pop(c, g)?;
                c.esi = pop(c, g)?;
                c.eax &= !0xff;
                c.ebx = pop(c, g)?;
                c.ecx = pop(c, g)?;
                return ret(c, 0);
            }
            _ => return Err(unowned(at)),
        };
    }
}

// ---------------------------------------------------------------- c7840

/// `c7840`'s return sites (the port's).
pub(super) const AIM_SITES: &[u32] = unit_aim::SITES;

/// `c7840`: the aim update (`eax`, `esi`, `edi` and five stack arguments;
/// `ret 14`), the port `sim_physics::unit_aim` run as a body. The port
/// keeps the flags, `xmm` and x87 state at every transfer.
pub(super) fn aim(cx: &mut Cx<'_>, pc: u32) -> Result<Next> {
    let (c, g) = (&mut *cx.cpu, &mut *cx.g);
    owned(pc, points::UNIT_AIM_UPDATE.base, AIM_SITES)?;
    Ok(match unit_aim::step(c, g, pc)? {
        unit_aim::Exit::Call(target, site) => Next::Call { target, site },
        unit_aim::Exit::Ret(pop) => Next::Ret { pop },
    })
}

#[cfg(test)]
mod tests;
