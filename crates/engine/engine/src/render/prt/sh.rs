//! The SH of a directional light: `0x00146020` and the basis it
//! evaluates, `0x00143360`.
//!
//! The basis mixes x87 (the square roots of the band constants, some of
//! the products) and SSE (the rest); each value is made by the unit and in
//! the order the original makes it.

use super::Channel;
use crate::light_constants::{Error, Sse, X87};
use guest_layout::memory::GuestMemory;
use x87::abi::arith_op::{DIVR, MUL, SUB};
use x87::abi::unary_op::SQRT;

/// The image's constants, by address.
const ONE: u32 = 0x0045_dbc0;
const C_BBC: u32 = 0x0045_dbbc;
const C_BC4: u32 = 0x0045_dbc4;
const C_BD4: u32 = 0x0045_dbd4;
const C_BF0: u32 = 0x0045_dbf0;
const C_C20: u32 = 0x0045_dc20;
const C_ED8: u32 = 0x0045_ded8;
/// Doubles whose square roots the bands take.
const Q_EE8: u32 = 0x0045_dee8;
const Q_EE0: u32 = 0x0045_dee0;
const Q_EC0: u32 = 0x0045_dec0;
const Q_EC8: u32 = 0x0045_dec8;
const Q_ED0: u32 = 0x0045_ded0;
const Q_EB0: u32 = 0x0045_deb0;
const Q_EA8: u32 = 0x0045_dea8;
const Q_EA0: u32 = 0x0045_dea0;
const Q_E98: u32 = 0x0045_de98;
/// `0x00146020`'s scale: `[0x0045e070]` over `[0x0045dc2c]` for orders up
/// to 2, else over `[0x0045dca0]`.
const LIGHT_SCALE: u32 = 0x0045_e070;
const LOW_ORDERS: u32 = 0x0045_dc2c;
const HIGH_ORDERS: u32 = 0x0045_dca0;

/// The most coefficients a channel holds (order 4).
const MAX_ORDER: u32 = 4;

fn qword(m: &dyn GuestMemory, at: u32) -> Result<u64, Error> {
    Ok(u64::from(m.u32(at)?) | u64::from(m.u32(at + 4)?) << 32)
}

/// `fld qword [at]; fsqrt`.
fn root(x: &mut X87, m: &dyn GuestMemory, at: u32) -> Result<(), Error> {
    x.fld_m64(qword(m, at)?)?;
    x.unary(SQRT)
}

/// `0x00143360`: EAX `out`, ECX the direction, EDX the order. Bands 0 and
/// 1 always (four words), band 2 above order 2, band 3 above order 3;
/// words past them are left as they are.
pub(super) fn basis(
    m: &dyn GuestMemory, sse: &mut Sse, control: u16, order: u32, dir: [u32; 3], out: &mut Channel,
) -> Result<(), Error> {
    let [x, y, z] = dir;
    let mut f = X87::new(control);
    let (bc4, bbc) = (m.u32(C_BC4)?, m.u32(C_BBC)?);
    // 0x00143366..0x0014339e: l0 = 1 / sqrt(q).
    root(&mut f, m, Q_EE8)?;
    f.arith_m(DIVR, m.u32(ONE)?)?;
    let l0 = f.fstp_m32()?;
    // 0x001433a1..0x001433ac: l10 = sqrt(q) * l0.
    root(&mut f, m, Q_EE0)?;
    f.arith_m(MUL, l0)?;
    let k1 = f.fstp_m32()?;
    // 0x001433b6: l0 * c, stored after band 1's first word.
    f.fld(l0)?;
    f.arith_m(MUL, bbc)?;
    let t = sse.mul(k1, y)?;
    out[1] = sse.mul(t, bc4)?;
    out[0] = f.fstp_m32()?;
    let t = sse.mul(k1, z)?;
    let u = sse.mul(k1, x)?;
    out[2] = sse.mul(t, bbc)?;
    out[3] = sse.mul(u, bc4)?;
    if order <= 2 {
        return Ok(());
    }
    // 0x001433f7..: band 2.
    root(&mut f, m, Q_EC0)?;
    let yx = sse.mul(y, x)?;
    let xx = sse.mul(x, x)?;
    let yy = sse.mul(y, y)?;
    let diff = sse.sub(xx, yy)?;
    let lc = f.fstp_m32()?;
    f.fld(z)?;
    f.arith_m(MUL, z)?;
    let k2 = sse.mul(lc, l0)?;
    let scaled = sse.mul(diff, lc)?;
    let t = sse.mul(yx, k2)?;
    let zz = f.fstp_m32()?;
    out[4] = sse.mul(t, bbc)?;
    root(&mut f, m, Q_EC8)?;
    let t = sse.mul(k2, z)?;
    let t = sse.mul(t, y)?;
    let zx = sse.mul(z, x)?;
    out[5] = sse.mul(t, bc4)?;
    let t = sse.mul(zx, k2)?;
    out[7] = sse.mul(t, bc4)?;
    let t = sse.mul(scaled, l0)?;
    let c20 = m.u32(C_C20)?;
    out[8] = sse.mul(t, c20)?;
    // 0x001434ab..0x001434c6: sqrt(q) * (zz * c - 1) * l0 * c.
    f.fld(zz)?;
    f.arith_m(MUL, m.u32(C_BD4)?)?;
    f.arith_m(SUB, m.u32(ONE)?)?;
    f.arith_reg(MUL, 1, 0, true)?;
    f.arith_m(MUL, l0)?;
    f.arith_m(MUL, c20)?;
    out[6] = f.fstp_m32()?;
    if order <= 3 {
        return Ok(());
    }
    // 0x001434cf..: band 3.
    let (bd4, ed8) = (m.u32(C_BD4)?, m.u32(C_ED8)?);
    f.fld_m64(qword(m, Q_ED0)?)?;
    let zc = sse.mul(zz, m.u32(C_BF0)?)?;
    f.unary(SQRT)?;
    let zc1 = sse.sub(zc, m.u32(ONE)?)?;
    let yc = sse.mul(yy, bd4)?;
    let xy = sse.sub(xx, yc)?;
    root(&mut f, m, Q_EB0)?;
    f.arith_st(MUL, 1)?;
    let lc = f.fstp_m32()?;
    f.fld_m64(qword(m, Q_EA8)?)?;
    let t = sse.mul(xy, lc)?;
    f.unary(SQRT)?;
    let t = sse.mul(t, l0)?;
    let t = sse.mul(t, x)?;
    out[15] = sse.mul(t, ed8)?;
    root(&mut f, m, Q_EA0)?;
    f.arith_st(MUL, 2)?;
    let l20 = f.fstp_m32()?;
    f.fld(xx)?;
    f.arith_m(MUL, bd4)?;
    let t = sse.mul(zc1, l20)?;
    let t = sse.mul(t, l0)?;
    let t = sse.mul(t, y)?;
    f.arith_m(SUB, yy)?;
    out[11] = sse.mul(t, ed8)?;
    f.arith_m(MUL, lc)?;
    let t = sse.mul(l0, x)?;
    let t = sse.mul(t, zc1)?;
    f.arith_m(MUL, l0)?;
    let t = sse.mul(t, l20)?;
    out[13] = sse.mul(t, ed8)?;
    f.arith_m(MUL, y)?;
    f.arith_m(MUL, ed8)?;
    out[9] = f.fstp_m32()?;
    f.fld(yx)?;
    f.arith_st(MUL, 1)?;
    f.arith_m(MUL, l0)?;
    f.arith_m(MUL, z)?;
    f.arith_m(MUL, bbc)?;
    out[10] = f.fstp_m32()?;
    root(&mut f, m, Q_E98)?;
    f.fld(zc)?;
    f.arith_m(SUB, bd4)?;
    f.arith_reg(MUL, 1, 0, true)?;
    f.arith_m(MUL, l0)?;
    f.arith_m(MUL, z)?;
    f.arith_m(MUL, c20)?;
    out[12] = f.fstp_m32()?;
    f.fld(l0)?;
    f.arith_m(MUL, z)?;
    f.arith_st(MUL, 1)?;
    f.arith_m(MUL, diff)?;
    f.arith_m(MUL, c20)?;
    out[14] = f.fstp_m32()?;
    f.fstp_st(0)?;
    f.fstp_st(0)
}

/// `0x00146020`: ECX the direction, EDX the order, stack the light's
/// red, green and blue, then the three channels out (green and blue may
/// be none). Each out takes `order²` words of the basis
/// ([`basis`]) times `[0x0045e070]` over the order's constant, times its
/// colour. An order above 4 reads past the basis the call made, and is
/// refused.
pub(super) fn directional_light(
    m: &dyn GuestMemory, sse: &mut Sse, control: u16, order: u32, dir: [u32; 3], colour: [u32; 3],
    r: &mut Channel, g: Option<&mut Channel>, b: Option<&mut Channel>,
) -> Result<(), Error> {
    if order > MAX_ORDER {
        return Err(Error::Data);
    }
    let mut y: Channel = [0; 16];
    basis(m, sse, control, order, dir, &mut y)?;
    let over = m.u32(if order <= 2 { LOW_ORDERS } else { HIGH_ORDERS })?;
    let k = sse.div(m.u32(LIGHT_SCALE)?, over)?;
    let n = (order * order) as usize;
    let scale = sse.mul(k, colour[0])?;
    for i in 0..n {
        r[i] = sse.mul(y[i], scale)?;
    }
    if let Some(g) = g {
        let scale = sse.mul(k, colour[1])?;
        for i in 0..n {
            g[i] = sse.mul(y[i], scale)?;
        }
    }
    if let Some(b) = b {
        let scale = sse.mul(k, colour[2])?;
        for i in 0..n {
            b[i] = sse.mul(y[i], scale)?;
        }
    }
    Ok(())
}
