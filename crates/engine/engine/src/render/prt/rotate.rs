//! The frame's rotation for the SH (`0x00142bf0`) and the SH rotation
//! (`0x00143600`, band matrices applied by `0x00143250`).
//!
//! `0x00143600` keeps its band matrices and products in a 0x300-byte stack
//! frame. The port keeps that frame as [`Frame`], addressed by the same
//! `[esp+X]` displacements as the disassembly under the same push depth,
//! so each line reads against the original.

use super::{Channel, Error, Sse, X87};
use guest_layout::memory::GuestMemory;

/// The 3x3 the SH rotation reads: `0x00142bf0`'s nine stored words.
pub(super) type Rotation = [u32; 9];

/// `0x0045dbc0`: the numerator of `0x00142bf0`'s `1 / det`.
const ONE: u32 = 0x0045_dbc0;

/// `0x00142bf0`: the inverse of the frame's 3x3 (`frame[0..9]`) by
/// cofactors, `out[3j + i] = (f[i1][j1] * f[i2][j2] - f[i1][j2] * f[i2][j1])
/// * (ONE / det)` with `i1, i2 = i + 1, i + 2` and `j1, j2 = j + 1, j + 2`
/// (mod 3), `i` outer. Reads nothing past `frame[8]`; the position is
/// unused. The guest copies the nine words to its stack first when the
/// input and `out` are the same; the port's input is a copy already. No x87.
pub(super) fn rotation(
    m: &dyn GuestMemory,
    sse: &mut Sse,
    _control: u16,
    frame: &[u32; 12],
    det: u32,
) -> Result<Rotation, Error> {
    let inv = sse.div(m.u32(ONE)?, det)?;
    let mut out = [0u32; 9];
    for i in 0..3 {
        let (i1, i2) = ((i + 1) % 3, (i + 2) % 3);
        for j in 0..3 {
            let (j1, j2) = ((j + 1) % 3, (j + 2) % 3);
            // `0x00142c89`..`0x00142cbc`.
            let a = sse.mul(frame[3 * i1 + j1], frame[3 * i2 + j2])?;
            let b = sse.mul(frame[3 * i1 + j2], frame[3 * i2 + j1])?;
            let c = sse.sub(a, b)?;
            out[3 * j + i] = sse.mul(c, inv)?;
        }
    }
    Ok(out)
}

/// `0x00143600`'s 0x300 bytes of locals, by word. `depth` is the bytes
/// pushed since `sub esp, 300h`, so `[esp+X]` is the word at `X - depth`.
/// A read of a word the port never wrote is a porting fault: `Error::Data`.
struct Frame {
    words: [Option<u32>; 0xc0],
    depth: usize,
}

impl Frame {
    fn new() -> Self {
        Frame {
            words: [None; 0xc0],
            depth: 0,
        }
    }
    fn slot(&self, x: usize) -> usize {
        (x - self.depth) / 4
    }
    fn get(&self, x: usize) -> Result<u32, Error> {
        self.words[self.slot(x)].ok_or(Error::Data)
    }
    fn set(&mut self, x: usize, v: u32) {
        let i = self.slot(x);
        self.words[i] = Some(v);
    }
    /// `N` words from frame offset `at` (bytes above the post-`sub` ESP).
    fn block<const N: usize>(&self, at: usize) -> Result<[u32; N], Error> {
        let mut w = [0u32; N];
        for (i, v) in w.iter_mut().enumerate() {
            *v = self.words[at / 4 + i].ok_or(Error::Data)?;
        }
        Ok(w)
    }
}

/// Frame offset of both band matrices (`lea edx, [esp+24Ch]` under 16
/// pushed bytes).
const MATRIX: usize = 0x23c;

/// `0x00143600`'s image constants.
mod constant {
    /// `0x0014371b`: qword under the first `fsqrt`.
    pub const ROOT_A: u32 = 0x0045_dec8;
    /// `0x001438b2`: qword under the second `fsqrt`.
    pub const ROOT_B: u32 = 0x0045_dec0;
    pub const K_DC5C: u32 = 0x0045_dc5c;
    pub const K_DEBC: u32 = 0x0045_debc;
    pub const K_DEB8: u32 = 0x0045_deb8;
    pub const K_DD34: u32 = 0x0045_dd34;
    pub const K_DBBC: u32 = 0x0045_dbbc;
    pub const K_DC6C: u32 = 0x0045_dc6c;
    pub const K_DC68: u32 = 0x0045_dc68;
}

fn qword(m: &dyn GuestMemory, at: u32) -> Result<u64, Error> {
    Ok(m.u32(at)? as u64 | (m.u32(at + 4)? as u64) << 32)
}

/// `0x00143600`: `input` rotated by `rotation`, order `order`. Band 0 is
/// copied (`out[0]`); band 1 (`out[1..4]` from `input[1..4]`) is always
/// rotated, whatever the order; order 3 adds band 2 (`out[4..9]` from
/// `input[4..9]`). The rest of `out` is untouched. Orders above 3 run code
/// the port does not carry: `Error::Data`, nothing written.
pub(super) fn rotate(
    m: &dyn GuestMemory,
    sse: &mut Sse,
    control: u16,
    rotation: &Rotation,
    order: u32,
    input: &Channel,
    out: &mut Channel,
) -> Result<(), Error> {
    use constant::*;
    use x87::abi::arith_op::MUL;
    use x87::abi::unary_op::SQRT;
    if order > 3 {
        return Err(Error::Data);
    }
    let r = rotation;
    let mut f = Frame::new();
    // `0x00143606`..`0x00143628`.
    let mut x0 = r[4];
    let mut x2 = r[1];
    let mut x5 = r[5];
    let mut x6 = r[6];
    let mut x7 = r[8];
    let mut x1 = r[0];
    let mut x3 = r[2];
    let mut x4 = r[3];
    f.depth = 8; // push ebx; push ebp
    f.set(0x88, x2);
    f.set(0x24c, x2);
    f.depth = 12; // push edi
    f.set(0xa4, x0);
    f.set(0x248, x0);
    x0 = 0; // xorps
    f.set(0x0c, x7);
    x2 = x0;
    x2 = sse.sub(x2, x5)?;
    f.set(0x18, x6);
    x6 = r[7];
    f.set(0x254, x2);
    x2 = f.get(0x0c)?;
    f.set(0x258, x2);
    x7 = x0;
    x2 = x0;
    x0 = sse.sub(x0, f.get(0x18)?)?;
    f.depth = 16; // push ecx
    out[0] = input[0]; // `0x001436a9`
    x7 = sse.sub(x7, x6)?;
    x2 = sse.sub(x2, x3)?;
    f.depth = 20; // push edx
    f.set(0x88, x1);
    f.set(0x24, x3);
    f.set(0x60, x4);
    f.set(0x18, x5);
    f.set(0x130, x6);
    f.set(0x254, x7);
    f.set(0x264, x2);
    f.set(0x268, x4);
    f.set(0x26c, x0);
    f.set(0x270, x1);
    // `0x0014370d`: band 1, EBX = 3.
    band(sse, 3, &f.block::<9>(MATRIX)?, &input[1..4], &mut out[1..4])?;
    f.depth = 12; // `ret 8`
    if order <= 2 {
        return Ok(()); // `0x00143715`
    }

    // `0x0014371b`: band 2.
    let mut x = X87::new(control);
    x.fld_m64(qword(m, ROOT_A)?)?;
    x1 = f.get(0x58)?;
    x.unary(SQRT)?;
    x2 = f.get(0x80)?;
    x5 = f.get(0xa4)?;
    x3 = f.get(0x8c)?;
    x4 = f.get(0x18)?;
    x6 = f.get(0x128)?;
    x0 = x1;
    x0 = sse.mul(x0, x2)?;
    f.set(0x98, x0);
    f.set(0x30, x0);
    x0 = x5;
    x0 = sse.mul(x0, x3)?;
    f.set(0xd4, x0);
    f.set(0x94, x0);
    x0 = x4;
    x0 = sse.mul(x0, x1)?;
    f.set(0x108, x0);
    f.set(0x7c, x0);
    x0 = x6;
    x0 = sse.mul(x0, x5)?;
    f.set(0xac, x0);
    x0 = x4;
    x0 = sse.mul(x0, x4)?;
    f.set(0x10c, x0);
    f.set(0x34, x0);
    x0 = x6;
    x0 = sse.mul(x0, x6)?;
    f.set(0xd0, x0);
    f.set(0x9c, x0);
    x0 = x4;
    x0 = sse.mul(x0, x2)?;
    f.set(0xf4, x0);
    f.set(0x88, x0);
    x0 = x6;
    x0 = sse.mul(x0, x3)?;
    f.set(0x84, x0);
    x0 = x2;
    x0 = sse.mul(x0, x2)?;
    f.set(0xf0, x0);
    f.set(0x70, x0);
    x0 = x3;
    x0 = sse.mul(x0, x3)?;
    f.set(0x90, x0);
    f.set(0x60, x0);
    x0 = x1;
    x0 = sse.mul(x0, x1)?;
    f.set(0xa0, x0);
    f.set(0x64, x0);
    x0 = x5;
    x0 = sse.mul(x0, x5)?;
    f.set(0xe0, x0);
    f.set(0xa8, x0);
    // `0x0014385b`.
    x7 = x5;
    x7 = sse.mul(x7, x2)?;
    f.set(0x104, x7);
    x0 = x1;
    x0 = sse.mul(x0, x3)?;
    x7 = sse.add(x7, x0)?;
    f.set(0xd8, x0);
    x0 = x4;
    x0 = sse.mul(x0, x5)?;
    f.set(0x6c, x0);
    f.set(0x248, x7);
    x7 = 0; // xorps
    x0 = x6;
    x0 = sse.mul(x0, x1)?;
    x7 = sse.sub(x7, x0)?;
    x7 = sse.sub(x7, f.get(0x6c)?)?;
    f.set(0x24c, x7);
    // `0x001438b2`: sqrt(ROOT_A) * sqrt(ROOT_B), stored as f32.
    x.fld_m64(qword(m, ROOT_B)?)?;
    x.unary(SQRT)?;
    x.fxch(1)?;
    x.fxch(1)?;
    x.arith_reg(MUL, 1, 0, true)?;
    let root = x.fstp_m32()?;
    f.set(0x5c, root);
    x0 = f.get(0x5c)?;
    x7 = x0;
    x7 = sse.mul(x7, x6)?;
    x7 = sse.mul(x7, x4)?;
    x7 = sse.mul(x7, m.u32(K_DC5C)?)?;
    f.set(0x250, x7);
    x7 = 0; // xorps
    x4 = sse.mul(x4, x3)?;
    f.set(0x3c, x4);
    x4 = x6;
    x4 = sse.mul(x4, x2)?;
    x7 = sse.sub(x7, x4)?;
    x7 = sse.sub(x7, f.get(0x3c)?)?;
    f.set(0x254, x7);
    // `0x0014390d`.
    x7 = x5;
    x7 = sse.mul(x7, x1)?;
    f.set(0x5c, x7);
    x1 = x5;
    x4 = x3;
    x4 = sse.mul(x4, x2)?;
    f.set(0x120, x4);
    x4 = sse.sub(x4, x7)?;
    x7 = f.get(0x10)?;
    x7 = sse.mul(x7, x3)?;
    f.set(0xb8, x7);
    x7 = 0; // xorps
    f.set(0x258, x4);
    x4 = f.get(0x1c)?;
    x1 = sse.mul(x1, x4)?;
    x7 = sse.sub(x7, x1)?;
    x7 = sse.sub(x7, f.get(0xb8)?)?;
    f.set(0x25c, x7);
    x7 = f.get(0x0c)?;
    x7 = sse.mul(x7, x5)?;
    f.set(0xec, x1);
    x1 = x6;
    x1 = sse.mul(x1, f.get(0x10)?)?;
    x1 = sse.add(x1, x7)?;
    f.set(0x260, x1);
    // `0x00143999`.
    x1 = x0;
    x1 = sse.mul(x1, f.get(0x0c)?)?;
    x7 = x1;
    x7 = sse.mul(x7, x6)?;
    x7 = sse.mul(x7, m.u32(K_DEBC)?)?;
    x6 = sse.mul(x6, x4)?;
    f.set(0x264, x7);
    x7 = f.get(0x0c)?;
    x7 = sse.mul(x7, x3)?;
    x6 = sse.add(x6, x7)?;
    x7 = f.get(0x10)?;
    f.set(0x268, x6);
    x6 = x7;
    x6 = sse.mul(x6, x5)?;
    f.set(0x114, x6);
    x5 = x4;
    x5 = sse.mul(x5, x3)?;
    x6 = sse.sub(x6, x5)?;
    f.set(0xdc, x5);
    f.set(0x26c, x6);
    // `0x00143a08`.
    x6 = f.get(0x30)?;
    x3 = x7;
    x3 = sse.mul(x3, x4)?;
    x5 = x3;
    x5 = sse.mul(x5, m.u32(K_DEB8)?)?;
    f.set(0xf8, x3);
    x3 = m.u32(K_DD34)?;
    x6 = sse.mul(x6, x3)?;
    x5 = sse.sub(x5, x6)?;
    x6 = f.get(0x94)?;
    x5 = sse.mul(x5, x0)?;
    x6 = sse.mul(x6, x0)?;
    x6 = sse.mul(x6, x3)?;
    x5 = sse.sub(x5, x6)?;
    f.set(0x270, x5);
    // `0x00143a5b`.
    x5 = f.get(0x7c)?;
    x5 = sse.mul(x5, x0)?;
    x6 = x1;
    x6 = sse.mul(x6, x7)?;
    x6 = sse.mul(x6, m.u32(K_DEB8)?)?;
    x5 = sse.mul(x5, x3)?;
    x5 = sse.sub(x5, x6)?;
    x6 = f.get(0xac)?;
    x7 = f.get(0x34)?;
    x6 = sse.mul(x6, x0)?;
    x6 = sse.mul(x6, x3)?;
    x5 = sse.add(x5, x6)?;
    x6 = m.u32(K_DBBC)?;
    x7 = sse.mul(x7, x6)?;
    f.set(0x274, x5);
    // `0x00143aac`.
    x5 = f.get(0x0c)?;
    x5 = sse.mul(x5, x5)?;
    f.set(0xe8, x5);
    x5 = sse.sub(x5, x7)?;
    x7 = f.get(0x9c)?;
    x7 = sse.mul(x7, x6)?;
    x5 = sse.sub(x5, x7)?;
    f.set(0x278, x5);
    // `0x00143add`.
    x5 = f.get(0x88)?;
    x7 = f.get(0x70)?;
    x5 = sse.mul(x5, x0)?;
    x5 = sse.mul(x5, x3)?;
    x6 = x1;
    x6 = sse.mul(x6, x4)?;
    x6 = sse.mul(x6, m.u32(K_DEB8)?)?;
    x5 = sse.sub(x5, x6)?;
    x6 = f.get(0x84)?;
    x6 = sse.mul(x6, x0)?;
    x6 = sse.mul(x6, x3)?;
    x5 = sse.add(x5, x6)?;
    x6 = f.get(0x10)?;
    f.set(0x27c, x5);
    // `0x00143b2b`.
    x6 = sse.mul(x6, x6)?;
    f.set(0xfc, x6);
    x6 = sse.mul(x6, x3)?;
    x5 = x4;
    x5 = sse.mul(x5, x4)?;
    f.set(0x124, x5);
    x5 = sse.mul(x5, x0)?;
    x5 = sse.mul(x5, x3)?;
    x3 = m.u32(K_DC6C)?;
    x7 = sse.mul(x7, x3)?;
    x6 = sse.add(x6, x7)?;
    x7 = f.get(0x58)?;
    x6 = sse.mul(x6, x0)?;
    x5 = sse.sub(x5, x6)?;
    x6 = f.get(0x60)?;
    x6 = sse.mul(x6, x0)?;
    x6 = sse.mul(x6, x3)?;
    x3 = f.get(0xa8)?;
    x5 = sse.sub(x5, x6)?;
    x6 = x3;
    x6 = sse.add(x6, f.get(0x64)?)?;
    x6 = sse.mul(x6, x0)?;
    x6 = sse.mul(x6, m.u32(K_DC6C)?)?;
    x5 = sse.add(x5, x6)?;
    x6 = f.get(0x10)?;
    f.set(0x280, x5);
    // `0x00143bb5`.
    x5 = 0; // xorps
    x7 = sse.mul(x7, x4)?;
    x6 = sse.mul(x6, x2)?;
    x5 = sse.sub(x5, x6)?;
    x5 = sse.sub(x5, x7)?;
    f.set(0x284, x5);
    x5 = f.get(0x18)?;
    x5 = sse.mul(x5, f.get(0x10)?)?;
    f.set(0xa8, x7);
    x7 = f.get(0x0c)?;
    f.set(0xc4, x6);
    x6 = f.get(0x58)?;
    f.set(0x110, x5);
    x7 = sse.mul(x7, x6)?;
    x7 = sse.add(x7, x5)?;
    x5 = f.get(0x18)?;
    x1 = sse.mul(x1, x5)?;
    x1 = sse.mul(x1, m.u32(K_DEBC)?)?;
    f.set(0x28c, x1);
    // `0x00143c27`.
    x1 = x5;
    x5 = f.get(0x0c)?;
    x1 = sse.mul(x1, x4)?;
    f.set(0x288, x7);
    f.set(0xe4, x1);
    x5 = sse.mul(x5, x2)?;
    x3 = sse.add(x3, f.get(0x70)?)?;
    x5 = sse.add(x5, x1)?;
    x1 = f.get(0x10)?;
    x1 = sse.mul(x1, x6)?;
    f.set(0x118, x1);
    x4 = sse.mul(x4, x2)?;
    x2 = f.get(0x9c)?;
    x1 = sse.sub(x1, x4)?;
    f.set(0x294, x1);
    x1 = f.get(0x30)?;
    x1 = sse.sub(x1, f.get(0x94)?)?;
    f.set(0x298, x1);
    x1 = f.get(0xac)?;
    x1 = sse.sub(x1, f.get(0x7c)?)?;
    f.set(0x29c, x1);
    // `0x00143cb1`.
    x1 = f.get(0x34)?;
    x1 = sse.mul(x1, x0)?;
    x2 = sse.mul(x2, x0)?;
    x0 = f.get(0x84)?;
    x0 = sse.sub(x0, f.get(0x88)?)?;
    f.set(0x11c, x4);
    x4 = m.u32(K_DC68)?;
    x1 = sse.mul(x1, x4)?;
    x2 = sse.mul(x2, x4)?;
    x1 = sse.sub(x1, x2)?;
    f.set(0x2a0, x1);
    x1 = f.get(0x60)?;
    f.set(0x2a4, x0);
    x0 = m.u32(K_DBBC)?;
    x1 = sse.mul(x1, x0)?;
    x3 = sse.mul(x3, x0)?;
    x3 = sse.sub(x3, x1)?;
    x1 = f.get(0x64)?;
    f.depth = 16; // push ecx
    x1 = sse.mul(x1, x0)?;
    x3 = sse.sub(x3, x1)?;
    f.depth = 20; // push edx
    f.set(0x298, x5);
    f.set(0x2b0, x3);
    // `0x00143d4e`: band 2, EBX = 5.
    band(sse, 5, &f.block::<25>(MATRIX)?, &input[4..9], &mut out[4..9])?;
    Ok(()) // `0x00143d56`, order 3
}

/// `0x00143250`: `out[r] = v . matrix[r]` for an `n`x`n` row-major
/// `matrix` (EBX = `n`, EAX `out`, stack `matrix`, `v`). Each row starts
/// `v[0] * m[0]` and adds each product to the running sum as
/// `product + sum`; for `n >= 5` it takes columns 1.. in fours
/// (`0x001432a2`), the first of each four as `v * m` and the other three
/// as `m * v`, then the rest one at a time as `v * m` (`0x00143310`).
fn band(sse: &mut Sse, n: usize, matrix: &[u32], v: &[u32], out: &mut [u32]) -> Result<(), Error> {
    for (r, o) in out.iter_mut().enumerate().take(n) {
        let k = r * n;
        let mut sum = sse.mul(v[0], matrix[k])?;
        let mut j = 1;
        if n >= 5 {
            for _ in 0..(n - 5) / 4 + 1 {
                let p = sse.mul(v[j], matrix[k + j])?;
                sum = sse.add(p, sum)?;
                let p = sse.mul(matrix[k + j + 1], v[j + 1])?;
                sum = sse.add(p, sum)?;
                let p = sse.mul(matrix[k + j + 2], v[j + 2])?;
                sum = sse.add(p, sum)?;
                let p = sse.mul(matrix[k + j + 3], v[j + 3])?;
                sum = sse.add(p, sum)?;
                j += 4;
            }
        }
        while j < n {
            let p = sse.mul(v[j], matrix[k + j])?;
            sum = sse.add(p, sum)?;
            j += 1;
        }
        *o = sum;
    }
    Ok(())
}
