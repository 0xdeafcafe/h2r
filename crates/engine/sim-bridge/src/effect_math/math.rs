//! The effect leaves and straight-line vector work: the in-range test
//! (`0x176210`), a part's random value (`0x177c50`), the six chain points
//! (`0x1763a0`) and a location's marker matrix (`0x1786f0`).

use runtime::{CpuAbi, Guest};

use super::cpu::*;

const ONE: u32 = 0x45_dbc0;
const EPSILON: u32 = 0x45_dbdc;
const TAGS: u32 = 0x4e_3b44;

/// Read a word, then write it elsewhere, leaving it in `register`.
fn copy(g: &mut Guest, register: &mut u32, from: u32, to: u32) -> Fault {
    *register = g.u32(from)?;
    g.set_u32(to, *register)
}

/// `movss xmm[r], dword [addr]`.
pub(super) fn movss(c: &mut CpuAbi, g: &Guest, r: usize, addr: u32) -> Fault {
    let v = g.u32(addr)?;
    load_ss(c, r, v);
    Ok(())
}

/// `movss dword [addr], xmm[r]`.
pub(super) fn store_ss(c: &CpuAbi, g: &mut Guest, addr: u32, r: usize) -> Fault {
    g.set_u32(addr, low_ss(c, r))
}

/// `mulss xmm[r], xmm[by]`.
pub(super) fn mul(c: &mut CpuAbi, r: usize, by: usize) -> Fault {
    mulss(c, r, low_ss(c, by))
}

pub(super) fn add_ss(c: &mut CpuAbi, r: usize, by: usize) -> Fault {
    addss(c, r, low_ss(c, by))
}

pub(super) fn sub_ss(c: &mut CpuAbi, r: usize, by: usize) -> Fault {
    subss(c, r, low_ss(c, by))
}

/// `mulss xmm[r], dword [addr]`.
pub(super) fn mul_m(c: &mut CpuAbi, g: &Guest, r: usize, addr: u32) -> Fault {
    let v = g.u32(addr)?;
    mulss(c, r, v)
}

pub(super) fn add_m(c: &mut CpuAbi, g: &Guest, r: usize, addr: u32) -> Fault {
    let v = g.u32(addr)?;
    addss(c, r, v)
}

pub(super) fn sub_m(c: &mut CpuAbi, g: &Guest, r: usize, addr: u32) -> Fault {
    let v = g.u32(addr)?;
    subss(c, r, v)
}

/// `ucomiss xmm[r], source; lahf; test ah, 0x44`: whether the two differ,
/// which is when `jp` is taken and `jnp` is not.
pub(super) fn differs(c: &mut CpuAbi, r: usize, source: u32) -> Fault<bool> {
    ucomiss(c, r, source)?;
    lahf(c);
    test8(c, (c.eax >> 8) as u8 & 0x44);
    Ok(parity(c))
}

/// `fld dword [addr]`.
pub(super) fn fld_m(c: &mut CpuAbi, g: &Guest, site: Site, addr: u32) -> Fault {
    let v = g.u32(addr)?;
    fld32(c, site, addr, v)
}

pub(super) fn fmul_m(c: &mut CpuAbi, g: &Guest, site: Site, addr: u32) -> Fault {
    let v = g.u32(addr)?;
    fmul32(c, site, addr, v)
}

/// `fst [slot]; fabs; fld [epsilon]; fcompi; fstp st(0)`, with the `fst` at
/// `pc`: store the length and test whether it is too short to divide by
/// (`ja`).
pub(super) fn too_short(c: &mut CpuAbi, g: &mut Guest, pc: u32, slot: u32) -> Fault<bool> {
    fst32(c, g, (pc, 0xd954), slot)?;
    fabs(c, (pc + 4, 0xd9e1))?;
    fld_m(c, g, (pc + 6, 0xd905), EPSILON)?;
    fcompi(c, (pc + 12, 0xdff1))?;
    fdrop(c, (pc + 14, 0xddd8))?;
    Ok(above(c))
}

// ---- 0x176210 ----

const GAME_STATE: u32 = 0x51_0c50;
const PLAYER_POSITION: u32 = 0x16_f3a0;
const CLUSTERS: u32 = 0x4c_56c0;

/// `0x176210(edi: effect) -> al`: whether a player is in the effect's range
/// band, or can see its cluster.
pub(super) fn in_player_range(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.edi, 4))?;
    cmp(c, c.eax, u32::MAX);
    push(c, g, c.ebx)?;
    set_low8(&mut c.ebx, 1);
    if equal(c) {
        return range_answer(c, g);
    }
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.edi, 0x5c))?;
    test(c, c.esi);
    if equal(c) {
        return range_leave(c, g);
    }
    let cluster = g.u16(at(c.esi, 0x20))?;
    cmp16(c, cluster, 0xffff);
    if equal(c) {
        return range_leave(c, g);
    }
    c.ecx = g.u32(GAME_STATE)?;
    test(c, c.ecx);
    if !equal(c) {
        let v = g.u8(at(c.ecx, 5))?;
        set_low8(&mut c.edx, u32::from(v));
        test8(c, v);
        if !equal(c) {
            return range_leave(c, g);
        }
    }
    c.ecx = g.u32(TAGS)?;
    clear(c, 0);
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.eax = g.u32(at(c.eax, c.ecx).wrapping_add(8))?;
    movss(c, g, 4, at(c.eax, 0x28))?;
    movss(c, g, 5, at(c.eax, 0x2c))?;
    if !differs(c, 4, low_ss(c, 0))? || !differs(c, 5, low_ss(c, 0))? {
        return range_leave(c, g);
    }
    movss(c, g, 3, 0x44_aed4)?;
    c.edx = zero(c);
    player_position(c, g)
}

fn player_position(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = c.edx;
    g.call(c, PLAYER_POSITION, 0x17_6297)
}

pub(super) fn in_player_range_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    test(c, c.eax);
    if !equal(c) {
        movss(c, g, 1, at(c.esi, 0xc))?;
        sub_m(c, g, 1, at(c.eax, 4))?;
        movss(c, g, 0, at(c.esi, 8))?;
        sub_m(c, g, 0, c.eax)?;
        movss(c, g, 2, at(c.esi, 0x10))?;
        sub_m(c, g, 2, at(c.eax, 8))?;
        movaps(c, 6, 1);
        mul(c, 6, 1)?;
        mul(c, 0, 0)?;
        movaps(c, 1, 2);
        add_ss(c, 0, 6)?;
        mul(c, 1, 2)?;
        add_ss(c, 0, 1)?;
        comiss(c, 3, low_ss(c, 0))?;
        if above(c) {
            movaps(c, 3, 0);
        }
    }
    c.edx = inc(c, c.edx);
    cmp(c, c.edx, 4);
    if less(c) {
        return player_position(c, g);
    }
    movaps(c, 0, 4);
    mul(c, 0, 4)?;
    comiss(c, 0, low_ss(c, 3))?;
    if above(c) {
        return range_leave(c, g);
    }
    movaps(c, 0, 5);
    mul(c, 0, 5)?;
    comiss(c, 3, low_ss(c, 0))?;
    if above(c) {
        set_low8(&mut c.ebx, 0);
        test8(c, 0);
        return range_leave(c, g);
    }
    c.edx = g.u32(at(c.edi, 0x5c))?;
    c.eax = sx16(u32::from(g.u16(at(c.edx, 0x20))?));
    c.ecx = c.eax;
    c.ecx = and(c, c.ecx, 0x1f);
    c.edx = shl(c, 1, c.ecx);
    c.eax = sar(c, c.eax, 5);
    let word = g.u32(c.eax.wrapping_mul(4).wrapping_add(CLUSTERS))?;
    test(c, word & c.edx);
    let seen = u32::from(!equal(c));
    set_low8(&mut c.ebx, seen);
    range_leave(c, g)
}

fn range_leave(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    range_answer(c, g)
}

fn range_answer(c: &mut CpuAbi, g: &mut Guest) -> Step {
    set_low8(&mut c.eax, c.ebx);
    c.ebx = pop(c, g)?;
    g.ret(c, 0)
}

// ---- 0x177c50 ----

/// `test mask, 1 << n` and, when set, `xmm[r] *= [effect + offset]` through
/// `xmm[r]`, stored back to `slot`.
pub(super) fn random_value(c: &mut CpuAbi, g: &mut Guest) -> Step {
    movss(c, g, 1, at(c.esp, 8))?;
    let low = c.edx & 0xff;
    set_low8(&mut c.ecx, low);
    c.eax = shl(c, 1, c.ecx);
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 8))?;
    movaps(c, 0, 1);
    test(c, c.esi & c.eax);
    store_ss(c, g, at(c.esp, 0xc), 0)?;
    if !equal(c) {
        movss(c, g, 0, at(c.ebx, 0x6c))?;
        mul(c, 0, 1)?;
        store_ss(c, g, at(c.esp, 0xc), 0)?;
    }
    test(c, c.edi & c.eax);
    if !equal(c) {
        movss(c, g, 2, at(c.ebx, 0x70))?;
        mul(c, 2, 0)?;
        store_ss(c, g, at(c.esp, 0xc), 2)?;
    }
    movss(c, g, 0, at(c.esp, 0x10))?;
    c.ecx = at(c.edx, 1);
    c.eax = shl(c, 1, c.ecx);
    sub_ss(c, 0, 1)?;
    store_ss(c, g, at(c.esp, 8), 0)?;
    test(c, c.esi & c.eax);
    if !equal(c) {
        movss(c, g, 1, at(c.ebx, 0x6c))?;
        mul(c, 1, 0)?;
        movaps(c, 0, 1);
        store_ss(c, g, at(c.esp, 8), 0)?;
    }
    test(c, c.edi & c.eax);
    if !equal(c) {
        movss(c, g, 1, at(c.ebx, 0x70))?;
        mul(c, 1, 0)?;
        store_ss(c, g, at(c.esp, 8), 1)?;
    }
    c.eax = g.u32(c.ebp)?;
    c.eax = imul(c, c.eax, 0x19_660d);
    c.eax = add(c, c.eax, 0x3c6e_f35f);
    g.set_u32(c.ebp, c.eax)?;
    c.eax = shr(c, c.eax, 0x10);
    test(c, c.eax);
    g.set_u32(at(c.esp, 0x10), c.eax)?;
    let v = g.u32(at(c.esp, 0x10))?;
    fild32(c, (0x17_7cf0, 0xdb44), at(c.esp, 0x10), v)?;
    // `shr 16` leaves the value positive, so retail's sign fix-up
    // (`fadd [0x45dbb8]`) is never reached.
    if less(c) {
        let v = g.u32(0x45_dbb8)?;
        fadd32(c, (0x17_7cf6, 0xd805), 0x45_dbb8, v)?;
    }
    let v = g.u32(0x45_dc50)?;
    fmul32(c, (0x17_7cfc, 0xd80d), 0x45_dc50, v)?;
    c.ebp = pop(c, g)?;
    fmul_m(c, g, (0x17_7d03, 0xd84c), at(c.esp, 4))?;
    let v = g.u32(at(c.esp, 8))?;
    fadd32(c, (0x17_7d07, 0xd844), at(c.esp, 8), v)?;
    g.ret(c, 0xc)
}

// ---- 0x1763a0 ----

/// `0x1763a0(eax: points, ecx: direction, edx: position; stack: normal)`:
/// the six named points an effect chain is placed by; `ret 4`.
pub(super) fn chain_points(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ecx)?;
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.esi = c.edx;
    c.edx = c.ecx;
    c.ebx = g.u32(c.edx)?;
    c.edi = c.eax;
    g.set_u32(c.edi, c.ebx)?;
    copy(g, &mut c.ebx, at(c.edx, 4), at(c.edi, 4))?;
    c.edx = g.u32(at(c.edx, 8))?;
    g.set_u32(at(c.edi, 8), c.edx)?;
    // Each named point: its tag, then the direction.
    for (slot, name) in [
        (0x18, 0x0600_00b8),
        (0x34, 0x0700_054c),
        (0x50, 0x0800_0550),
        (0x6c, 0x0a00_00bf),
    ] {
        g.set_u32(at(c.eax, slot), name)?;
        c.edi = c.ecx;
        c.ebx = g.u32(c.edi)?;
        c.edx = at(c.eax, slot + 4);
        g.set_u32(c.edx, c.ebx)?;
        copy(g, &mut c.ebx, at(c.edi, 4), at(c.edx, 4))?;
        c.edi = g.u32(at(c.edi, 8))?;
        g.set_u32(at(c.edx, 8), c.edi)?;
    }
    g.set_u32(at(c.eax, 0x88), 0x0700_00c0)?;
    c.edi = g.u32(c.ecx)?;
    c.edx = at(c.eax, 0x8c);
    g.set_u32(c.edx, c.edi)?;
    copy(g, &mut c.edi, at(c.ecx, 4), at(c.edx, 4))?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    g.set_u32(at(c.edx, 8), c.ecx)?;
    c.ecx = g.u32(at(c.esp, 0x18))?;
    g.set_u32(at(c.eax, 0xa4), 0x0200_00ca)?;
    c.ebx = g.u32(c.ecx)?;
    movss(c, g, 0, 0x45_dbcc)?;
    c.edx = at(c.eax, 0xc);
    c.edi = c.edx;
    g.set_u32(c.edi, c.ebx)?;
    copy(g, &mut c.ebx, at(c.ecx, 4), at(c.edi, 4))?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    g.set_u32(at(c.edi, 8), c.ecx)?;
    c.ecx = at(c.eax, 0x28);
    c.edi = c.esi;
    c.ebp = g.u32(c.edi)?;
    c.ebx = c.ecx;
    g.set_u32(c.ebx, c.ebp)?;
    copy(g, &mut c.ebp, at(c.edi, 4), at(c.ebx, 4))?;
    c.edi = g.u32(at(c.edi, 8))?;
    g.set_u32(at(c.ebx, 8), c.edi)?;
    for (from, to) in [(0, 0x44), (4, 0x48), (8, 0x4c)] {
        movss(c, g, 1, at(c.esi, from))?;
        mul(c, 1, 0)?;
        store_ss(c, g, at(c.eax, to), 1)?;
    }
    reflect(c, g)?;
    normalize(c, g)?;
    c.ecx = g.u32(at(c.esp, 0x18))?;
    c.esi = g.u32(c.ecx)?;
    g.set_u32(c.edx, c.esi)?;
    copy(g, &mut c.esi, at(c.ecx, 4), at(c.edx, 4))?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    g.set_u32(at(c.edx, 8), c.ecx)?;
    c.ecx = g.u32(0x46_87bc)?;
    c.esi = g.u32(c.ecx)?;
    c.edx = at(c.eax, 0x7c);
    g.set_u32(c.edx, c.esi)?;
    copy(g, &mut c.esi, at(c.ecx, 4), at(c.edx, 4))?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    g.set_u32(at(c.edx, 8), c.ecx)?;
    c.edx = g.u32(0x46_87b0)?;
    c.ecx = g.u32(c.edx)?;
    c.eax = add(c, c.eax, 0x98);
    g.set_u32(c.eax, c.ecx)?;
    c.ecx = g.u32(at(c.edx, 4))?;
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    g.set_u32(at(c.eax, 4), c.ecx)?;
    c.edx = g.u32(at(c.edx, 8))?;
    c.ebp = pop(c, g)?;
    g.set_u32(at(c.eax, 8), c.edx)?;
    c.ebx = pop(c, g)?;
    c.ecx = pop(c, g)?;
    g.ret(c, 4)
}

/// `[eax + 0x60] = d - n * (d . n) * k`, with `d` at `ecx` and `n` at `edx`.
fn reflect(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    movss(c, g, 0, at(c.ecx, 4))?;
    mul_m(c, g, 0, at(c.edx, 4))?;
    movss(c, g, 1, at(c.ecx, 8))?;
    mul_m(c, g, 1, at(c.edx, 8))?;
    movss(c, g, 2, c.ecx)?;
    add_ss(c, 0, 1)?;
    movss(c, g, 1, c.ecx)?;
    mul_m(c, g, 1, c.edx)?;
    add_ss(c, 0, 1)?;
    mul_m(c, g, 0, 0x45_dc0c)?;
    movss(c, g, 1, c.edx)?;
    mul(c, 1, 0)?;
    sub_ss(c, 2, 1)?;
    store_ss(c, g, at(c.eax, 0x60), 2)?;
    movss(c, g, 2, at(c.ecx, 4))?;
    movaps(c, 1, 0);
    mul_m(c, g, 1, at(c.edx, 4))?;
    sub_ss(c, 2, 1)?;
    store_ss(c, g, at(c.eax, 0x64), 2)?;
    movss(c, g, 1, at(c.edx, 8))?;
    mul(c, 1, 0)?;
    movss(c, g, 0, at(c.ecx, 8))?;
    sub_ss(c, 0, 1)?;
    store_ss(c, g, at(c.eax, 0x68), 0)
}

/// Normalize the vector at `ecx` in place, its length through `[esp + 0x10]`.
fn normalize(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    fld_m(c, g, (0x17_6524, 0xd941), at(c.ecx, 8))?;
    fld_m(c, g, (0x17_6527, 0xd941), at(c.ecx, 4))?;
    fld_m(c, g, (0x17_652a, 0xd901), c.ecx)?;
    fld_st(c, (0x17_652c, 0xd9c0), 0)?;
    fmul_st(c, (0x17_652e, 0xd8c9), 1)?;
    fld_st(c, (0x17_6530, 0xd9c2), 2)?;
    fmul_st(c, (0x17_6532, 0xd8cb), 3)?;
    faddp(c, (0x17_6534, 0xdec1))?;
    fld_st(c, (0x17_6536, 0xd9c3), 3)?;
    fmul_st(c, (0x17_6538, 0xd8cc), 4)?;
    faddp(c, (0x17_653a, 0xdec1))?;
    fsqrt(c, (0x17_653c, 0xd9fa))?;
    fstp_st(c, (0x17_653e, 0xdddb), 3)?;
    fdrop(c, (0x17_6540, 0xddd8))?;
    fdrop(c, (0x17_6542, 0xddd8))?;
    if too_short(c, g, 0x17_6544, at(c.esp, 0x10))? {
        return Ok(());
    }
    movss(c, g, 0, ONE)?;
    let v = g.u32(at(c.esp, 0x10))?;
    divss(c, 0, v)?;
    movaps(c, 1, 0);
    mul_m(c, g, 1, c.ecx)?;
    store_ss(c, g, c.ecx, 1)?;
    movaps(c, 1, 0);
    mul_m(c, g, 1, at(c.ecx, 4))?;
    mul_m(c, g, 0, at(c.ecx, 8))?;
    store_ss(c, g, at(c.ecx, 4), 1)?;
    store_ss(c, g, at(c.ecx, 8), 0)
}

// ---- 0x1786f0 ----

/// `0x1786f0(eax: marker list, dx: index, esi: out location)`: the marker's
/// position and axes, through its node matrix when the list names one.
pub(super) fn marker(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let v = g.u16(c.eax)?;
    set_low16(&mut c.ecx, u32::from(v));
    clear(c, 0);
    movss(c, g, 7, ONE)?;
    c.esp = sub(c, c.esp, 0x1c);
    push(c, g, c.ebx)?;
    set_u16(g, c.esi, c.ecx)?;
    c.ecx = g.u32(at(c.eax, 4))?;
    test(c, c.ecx);
    push(c, g, c.ebp)?;
    push(c, g, c.edi)?;
    if equal(c) {
        marker_direct(c, g)?;
    } else {
        marker_through_matrix(c, g)?;
    }
    c.eax = at(c.esp, 0x10);
    c.ecx = at(c.esp, 0x1c);
    g.call(c, 0x11_d000, 0x17_88e7)
}

fn marker_direct(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.ecx = sx16(c.edx);
    c.edx = g.u32(at(c.eax, 0xc))?;
    c.ecx = imul(c, c.ecx, 0x1c);
    c.eax = at(c.ecx, c.edx);
    c.ecx = c.eax;
    c.edi = g.u32(c.ecx)?;
    c.ebx = g.u32(at(c.ecx, 4))?;
    c.ebp = g.u32(at(c.ecx, 8))?;
    c.eax = add(c, c.eax, 0xc);
    c.edx = g.u32(c.eax)?;
    c.ecx = g.u32(at(c.eax, 4))?;
    g.set_u32(at(c.esp, 0x1c), c.edx)?;
    c.edx = g.u32(at(c.eax, 8))?;
    movss(c, g, 4, at(c.esp, 0x1c))?;
    g.set_u32(at(c.esp, 0x20), c.ecx)?;
    movss(c, g, 2, at(c.esp, 0x20))?;
    g.set_u32(at(c.esp, 0x24), c.edx)?;
    movss(c, g, 3, at(c.esp, 0x24))
}

/// The matrix at `ecx` (`scale, forward, left, up, position`) applied to
/// the marker's position and direction at `edx`.
fn marker_through_matrix(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.eax = g.u32(at(c.eax, 0xc))?;
    movss(c, g, 1, c.ecx)?;
    c.edx = sx16(c.edx);
    c.edx = imul(c, c.edx, 0x1c);
    c.edx = add(c, c.edx, c.eax);
    if differs(c, 1, low_ss(c, 0))? {
        position_through_matrix(c, g)?;
    } else {
        store_ss(c, g, at(c.esp, 0x10), 0)?;
        store_ss(c, g, at(c.esp, 0x14), 0)?;
    }
    movss(c, g, 1, at(c.edx, 0x10))?;
    movss(c, g, 5, at(c.edx, 0x14))?;
    movss(c, g, 4, at(c.ecx, 0xc))?;
    movss(c, g, 2, at(c.ecx, 8))?;
    movss(c, g, 3, at(c.ecx, 0x14))?;
    c.ebx = g.u32(at(c.esp, 0x14))?;
    c.edi = g.u32(at(c.esp, 0x10))?;
    mul(c, 2, 1)?;
    mul(c, 4, 5)?;
    add_ss(c, 4, 2)?;
    movss(c, g, 2, at(c.ecx, 4))?;
    mul(c, 3, 1)?;
    store_ss(c, g, at(c.esp, 0x18), 0)?;
    movss(c, g, 0, at(c.edx, 0xc))?;
    c.ebp = g.u32(at(c.esp, 0x18))?;
    mul(c, 2, 0)?;
    add_ss(c, 4, 2)?;
    movss(c, g, 2, at(c.ecx, 0x18))?;
    mul(c, 2, 5)?;
    add_ss(c, 2, 3)?;
    movss(c, g, 3, at(c.ecx, 0x10))?;
    mul(c, 3, 0)?;
    add_ss(c, 2, 3)?;
    movss(c, g, 3, at(c.ecx, 0x24))?;
    mul(c, 3, 5)?;
    movss(c, g, 5, at(c.ecx, 0x20))?;
    mul(c, 5, 1)?;
    movss(c, g, 1, at(c.ecx, 0x1c))?;
    add_ss(c, 3, 5)?;
    mul(c, 1, 0)?;
    add_ss(c, 3, 1)?;
    store_ss(c, g, at(c.esp, 0x1c), 4)?;
    store_ss(c, g, at(c.esp, 0x20), 2)?;
    store_ss(c, g, at(c.esp, 0x24), 3)
}

/// The transformed position: `x, y` to `[esp+0x10..]`, `z` left in `xmm0`.
fn position_through_matrix(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    movss(c, g, 0, c.ecx)?;
    for (register, offset) in [(1, 0), (2, 4), (3, 8)] {
        movss(c, g, register, at(c.edx, offset))?;
    }
    for (register, offset) in [(1, 0x28), (2, 0x2c), (3, 0x30)] {
        sub_m(c, g, register, at(c.ecx, offset))?;
    }
    if differs(c, 0, low_ss(c, 7))? {
        movaps(c, 0, 7);
        let v = g.u32(c.ecx)?;
        divss(c, 0, v)?;
        movaps(c, 4, 0);
        mul(c, 4, 1)?;
        movaps(c, 1, 4);
        movaps(c, 4, 0);
        mul(c, 4, 2)?;
        mul(c, 0, 3)?;
        movaps(c, 2, 4);
        movaps(c, 3, 0);
    }
    // Each row: `z * row.z + y * row.y + x * row.x`.
    for (row, slot) in [(4, 0x10), (0x10, 0x14)] {
        movss(c, g, 0, at(c.ecx, row + 8))?;
        movss(c, g, 4, at(c.ecx, row + 4))?;
        mul(c, 0, 3)?;
        mul(c, 4, 2)?;
        add_ss(c, 0, 4)?;
        movss(c, g, 4, at(c.ecx, row))?;
        mul(c, 4, 1)?;
        add_ss(c, 0, 4)?;
        store_ss(c, g, at(c.esp, slot), 0)?;
    }
    movss(c, g, 0, at(c.ecx, 0x24))?;
    mul(c, 0, 3)?;
    movss(c, g, 3, at(c.ecx, 0x20))?;
    mul(c, 3, 2)?;
    movss(c, g, 2, at(c.ecx, 0x1c))?;
    add_ss(c, 0, 3)?;
    mul(c, 2, 1)?;
    add_ss(c, 0, 2)
}

/// From `0x1788e7`: normalize the direction and write the location.
pub(super) fn marker_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    fld_m(c, g, (0x17_88e7, 0xd944), at(c.esp, 0x18))?;
    fmul_m(c, g, (0x17_88eb, 0xd84c), at(c.esp, 0x18))?;
    movss(c, g, 0, at(c.esp, 0x18))?;
    fld_m(c, g, (0x17_88f5, 0xd944), at(c.esp, 0x14))?;
    movss(c, g, 1, at(c.esp, 0x14))?;
    fmul_m(c, g, (0x17_88ff, 0xd84c), at(c.esp, 0x14))?;
    faddp(c, (0x17_8903, 0xdec1))?;
    fld_m(c, g, (0x17_8905, 0xd944), at(c.esp, 0x10))?;
    fmul_m(c, g, (0x17_8909, 0xd84c), at(c.esp, 0x10))?;
    faddp(c, (0x17_890d, 0xdec1))?;
    fsqrt(c, (0x17_890f, 0xd9fa))?;
    if too_short(c, g, 0x17_8911, at(c.esp, 0xc))? {
        movss(c, g, 5, at(c.esp, 0x10))?;
    } else {
        movaps(c, 6, 7);
        let v = g.u32(at(c.esp, 0xc))?;
        divss(c, 6, v)?;
        movaps(c, 5, 6);
        mul_m(c, g, 5, at(c.esp, 0x10))?;
        mul(c, 1, 6)?;
        mul(c, 0, 6)?;
        store_ss(c, g, at(c.esp, 0x10), 5)?;
        store_ss(c, g, at(c.esp, 0x14), 1)?;
        store_ss(c, g, at(c.esp, 0x18), 0)?;
    }
    c.ecx = g.u32(at(c.esp, 0x1c))?;
    c.edx = g.u32(at(c.esp, 0x20))?;
    store_ss(c, g, at(c.esi, 4), 7)?;
    c.eax = at(c.esi, 8);
    g.set_u32(c.eax, c.ecx)?;
    c.ecx = g.u32(at(c.esp, 0x24))?;
    g.set_u32(at(c.eax, 4), c.edx)?;
    g.set_u32(at(c.eax, 8), c.ecx)?;
    c.eax = g.u32(at(c.esp, 0x10))?;
    c.ecx = g.u32(at(c.esp, 0x14))?;
    movaps(c, 7, 0);
    movaps(c, 6, 1);
    mul(c, 7, 2)?;
    mul(c, 6, 3)?;
    mul(c, 0, 4)?;
    mul(c, 3, 5)?;
    sub_ss(c, 0, 3)?;
    store_ss(c, g, at(c.esi, 0x18), 0)?;
    clear(c, 0);
    mul(c, 2, 5)?;
    mul(c, 1, 4)?;
    c.edx = at(c.esi, 0x20);
    sub_ss(c, 6, 7)?;
    store_ss(c, g, at(c.esi, 0x14), 6)?;
    sub_ss(c, 2, 1)?;
    store_ss(c, g, at(c.esi, 0x1c), 2)?;
    g.set_u32(c.edx, c.eax)?;
    c.eax = g.u32(at(c.esp, 0x18))?;
    g.set_u32(at(c.edx, 4), c.ecx)?;
    g.set_u32(at(c.edx, 8), c.eax)?;
    c.eax = at(c.esi, 0x2c);
    for offset in [0, 4, 8] {
        store_ss(c, g, at(c.eax, offset), 0)?;
    }
    g.set_u32(c.eax, c.edi)?;
    g.set_u32(at(c.eax, 4), c.ebx)?;
    c.edi = pop(c, g)?;
    g.set_u32(at(c.eax, 8), c.ebp)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 0x1c);
    g.ret(c, 0)
}
