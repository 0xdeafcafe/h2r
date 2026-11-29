//! Targeting (lane 2): `25e000` to `268000`.

use crate::cx::AiCx;
use crate::entry::{Entry, Port};
use crate::fp;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[(0x264260, "targeting::f264260")];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[];

/// A guest vector of three floats.
fn vec3(cx: &mut AiCx, at: u32) -> [f32; 3] {
    [0, 4, 8].map(|o| f32::from_bits(cx.mem_u32(at.wrapping_add(o))))
}

/// `264260` (`eax` a pointer to a vector, `ecx` a pointer to another, stack 0 a float `scale`): how the second
/// faces the first. With `c = -(b . a)` (summed z, y, x): `c <= 0` has a spread of the float maximum;
/// `c >= 1` has none; else `sqrt(1 - c * c)` in the x87, times `scale`, stored as a float. Then 0 when `c`
/// is above 0.9925 or the spread under 0.5; 1 when `c` is above 0.9063 or the spread under 1.5; else 2 when
/// `c` is above 0.5, 3 when above 0, and 4.
pub fn f264260(cx: &mut AiCx, a: u32, b: u32, scale: f32) -> u32 {
    let (a, b) = (vec3(cx, a), vec3(cx, b));
    let dot = b[2] * a[2] + b[1] * a[1] + b[0] * a[0];
    let c = 0.0f32 - dot;
    let spread = if !(0.0f32 < c) {
        f32::MAX
    } else if c >= 1.0 {
        0.0
    } else {
        let x = fp::x87();
        let t = fp::ld(&x, c);
        let sq = x.mul(t, t);
        let r = x.sqrt(x.sub(fp::ld(&x, 1.0), sq));
        f32::from_bits(x.store32(x.mul(r, fp::ld(&x, scale))))
    };
    if c > f32::from_bits(0x3f7e_147b) || 0.5 > spread {
        0
    } else if c > f32::from_bits(0x3f68_0347) || 1.5 > spread {
        1
    } else if c > 0.5 {
        2
    } else if c > 0.0 {
        3
    } else {
        4
    }
}
