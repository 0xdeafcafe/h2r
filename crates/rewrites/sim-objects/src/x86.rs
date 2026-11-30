//! The integer flags of a transcribed retail function: one retail
//! instruction per call, over [`Fl`] (the five flags `jcc` reads), so a
//! branch tests the flags the instruction before it left, as retail does,
//! and `lahf` reads them back. Operand sizes are `bits` (8, 16 or 32); a
//! value is the low `bits` of a `u32`.

use crate::xmm::Flags;

/// `CF`, `ZF`, `SF`, `OF` and `PF`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fl {
    pub cf: bool,
    pub zf: bool,
    pub sf: bool,
    pub of: bool,
    pub pf: bool,
}

const fn mask(bits: u32) -> u32 {
    if bits == 32 { u32::MAX } else { (1 << bits) - 1 }
}

fn sign(v: u32, bits: u32) -> bool {
    (v >> (bits - 1)) & 1 != 0
}

fn parity(v: u32) -> bool {
    (v & 0xff).count_ones() % 2 == 0
}

fn result(v: u32, bits: u32, cf: bool, of: bool) -> (u32, Fl) {
    let v = v & mask(bits);
    (v, Fl { cf, zf: v == 0, sf: sign(v, bits), of, pf: parity(v) })
}

/// `add`.
pub fn add(a: u32, b: u32, bits: u32) -> (u32, Fl) {
    let (a, b) = (a & mask(bits), b & mask(bits));
    let wide = u64::from(a) + u64::from(b);
    let r = wide as u32 & mask(bits);
    let cf = wide >> bits != 0;
    let of = sign(a, bits) == sign(b, bits) && sign(r, bits) != sign(a, bits);
    result(r, bits, cf, of)
}

/// `sub` and `cmp`.
pub fn sub(a: u32, b: u32, bits: u32) -> (u32, Fl) {
    let (a, b) = (a & mask(bits), b & mask(bits));
    let r = a.wrapping_sub(b) & mask(bits);
    let of = sign(a, bits) != sign(b, bits) && sign(r, bits) != sign(a, bits);
    result(r, bits, a < b, of)
}

/// `and`, `or`, `xor` and `test`: the result, with `CF` and `OF` clear.
pub fn logic(r: u32, bits: u32) -> (u32, Fl) {
    result(r, bits, false, false)
}

/// `inc`: `CF` stays.
pub fn inc(a: u32, bits: u32, old: Fl) -> (u32, Fl) {
    let (r, f) = add(a, 1, bits);
    (r, Fl { cf: old.cf, ..f })
}

/// `dec`: `CF` stays.
pub fn dec(a: u32, bits: u32, old: Fl) -> (u32, Fl) {
    let (r, f) = sub(a, 1, bits);
    (r, Fl { cf: old.cf, ..f })
}

/// `neg`.
pub fn neg(a: u32, bits: u32) -> (u32, Fl) {
    let (r, f) = sub(0, a, bits);
    (r, Fl { cf: a & mask(bits) != 0, ..f })
}

/// `shl` by `n` (taken mod 32); the flags stay when it is 0.
pub fn shl(a: u32, n: u32, bits: u32, old: Fl) -> (u32, Fl) {
    let n = n & 31;
    if n == 0 {
        return (a & mask(bits), old);
    }
    let a = a & mask(bits);
    let wide = u64::from(a) << n;
    let cf = n <= bits && (wide >> bits) & 1 != 0;
    let r = wide as u32 & mask(bits);
    let of = sign(r, bits) != cf;
    result(r, bits, cf, of)
}

/// `shr` by `n` (taken mod 32).
pub fn shr(a: u32, n: u32, bits: u32, old: Fl) -> (u32, Fl) {
    let n = n & 31;
    if n == 0 {
        return (a & mask(bits), old);
    }
    let a = a & mask(bits);
    let cf = n <= bits && (a >> (n - 1)) & 1 != 0;
    let r = if n >= bits { 0 } else { a >> n };
    result(r, bits, cf, sign(a, bits))
}

/// `sar` by `n` (taken mod 32).
pub fn sar(a: u32, n: u32, bits: u32, old: Fl) -> (u32, Fl) {
    let n = n & 31;
    if n == 0 {
        return (a & mask(bits), old);
    }
    let signed = ((a & mask(bits)) << (32 - bits)) as i32 >> (32 - bits);
    let n = n.min(31);
    let cf = (signed >> (n - 1)) & 1 != 0;
    result((signed >> n) as u32, bits, cf, false)
}

/// `imul r32, r/m32`: the truncated product, `CF` and `OF` set when it
/// does not fit.
pub fn imul(a: u32, b: u32) -> (u32, Fl) {
    let wide = i64::from(a as i32) * i64::from(b as i32);
    let r = wide as i32;
    let over = i64::from(r) != wide;
    let (r, f) = result(r as u32, 32, over, over);
    (r, Fl { zf: f.zf, ..f })
}

/// `imul r/m32` (one operand): `edx:eax = eax * v`, signed.
pub fn imul_wide(eax: u32, v: u32) -> (u32, u32, Fl) {
    let wide = i64::from(eax as i32) * i64::from(v as i32);
    let over = i64::from(wide as i32) != wide;
    (wide as u32, (wide >> 32) as u32, Fl { cf: over, of: over, ..Fl::default() })
}

impl Fl {
    /// What `comiss` or `ucomiss` leaves: unordered sets `ZF`, `PF` and
    /// `CF`; `OF` and `SF` are clear.
    pub fn from_compare(f: Flags) -> Fl {
        use std::cmp::Ordering::*;
        match f.0 {
            None => Fl { cf: true, zf: true, pf: true, ..Fl::default() },
            Some(Greater) => Fl::default(),
            Some(Less) => Fl { cf: true, ..Fl::default() },
            Some(Equal) => Fl { zf: true, ..Fl::default() },
        }
    }

    /// What `fcomip` leaves, from the x87 model's flag word.
    pub fn from_eflags(e: u32) -> Fl {
        Fl { cf: e & 1 != 0, pf: e & 4 != 0, zf: e & 0x40 != 0, sf: false, of: false }
    }

    /// `lahf`'s `ah`: `SF ZF 0 AF 0 PF 1 CF` (`AF` is not modelled).
    pub fn ah(self) -> u32 {
        u32::from(self.sf) << 7 | u32::from(self.zf) << 6 | u32::from(self.pf) << 2 | 2 | u32::from(self.cf)
    }

    pub fn ja(self) -> bool {
        !self.cf && !self.zf
    }
    pub fn jbe(self) -> bool {
        self.cf || self.zf
    }
    pub fn jl(self) -> bool {
        self.sf != self.of
    }
    pub fn jge(self) -> bool {
        self.sf == self.of
    }
    pub fn jle(self) -> bool {
        self.zf || self.sf != self.of
    }
    pub fn jg(self) -> bool {
        !self.zf && self.sf == self.of
    }
}

/// Copies `count` dwords from `esi` to `edi` (`rep movsd`, direction flag
/// clear); the registers it leaves.
pub fn rep_movsd<H: crate::damage::guest::GuestMem + ?Sized>(
    h: &mut H,
    mut edi: u32,
    mut esi: u32,
    count: u32,
) -> (u32, u32) {
    for _ in 0..count {
        let v = h.read_u32(esi);
        h.write_u32(edi, v);
        esi = esi.wrapping_add(4);
        edi = edi.wrapping_add(4);
    }
    (edi, esi)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_set_the_flags_jcc_reads() {
        let (_, f) = sub(1, 2, 32);
        assert!(f.cf && f.sf && !f.zf && f.jl() && f.jbe() && !f.ja());
        let (_, f) = sub(0x80, 1, 8);
        assert!(f.of && !f.sf && f.jg() == false && f.jl());
        let (_, f) = sub(5, 5, 32);
        assert!(f.zf && f.jle() && f.jge());
    }

    #[test]
    fn lahf_packs_the_flags() {
        let f = Fl { cf: true, zf: false, sf: true, of: false, pf: true };
        assert_eq!(f.ah(), 0x80 | 0x04 | 0x02 | 1);
        assert_eq!(Fl::from_eflags(0x45).ah() & 0x44, 0x44);
    }

    #[test]
    fn shifts_and_inc() {
        let (r, f) = shr(0x31, 4, 8, Fl::default());
        assert_eq!((r, f.cf), (3, false));
        let (r, f) = shr(0xff, 1, 32, Fl::default());
        assert_eq!((r, f.cf), (0x7f, true));
        let (r, _) = sar(0xffff_fff8, 2, 32, Fl::default());
        assert_eq!(r, 0xffff_fffe);
        let (r, f) = inc(0xff, 8, Fl { cf: true, ..Fl::default() });
        assert_eq!((r, f.cf, f.zf), (0, true, true));
    }
}

/// `adc`: `a + b + CF`.
pub fn adc(a: u32, b: u32, old: Fl, bits: u32) -> (u32, Fl) {
    let (a, b) = (a & mask(bits), b & mask(bits));
    let wide = u64::from(a) + u64::from(b) + u64::from(old.cf);
    let r = wide as u32 & mask(bits);
    let of = sign(a, bits) == sign(b, bits) && sign(r, bits) != sign(a, bits);
    result(r, bits, wide >> bits != 0, of)
}

/// `sbb`: `a - b - CF`.
pub fn sbb(a: u32, b: u32, old: Fl, bits: u32) -> (u32, Fl) {
    let (a, b) = (a & mask(bits), b & mask(bits));
    let r = a.wrapping_sub(b).wrapping_sub(u32::from(old.cf)) & mask(bits);
    let of = sign(a, bits) != sign(b, bits) && sign(r, bits) != sign(a, bits);
    result(r, bits, u64::from(a) < u64::from(b) + u64::from(old.cf), of)
}

/// `not`.
pub fn not(a: u32, bits: u32) -> u32 {
    !a & mask(bits)
}
