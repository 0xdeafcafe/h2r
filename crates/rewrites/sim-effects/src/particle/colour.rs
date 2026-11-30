//! The system colour `0x175a80` (docs/rewrites/sim-effects/sim-effects.md, "Effect
//! location walk and owner pairs"), with the colour unpack `0x131bb0` and
//! pack `0x131ed0` it is made of.
//!
//! `0x178c80` calls it once a tick, after the node copy, with the two
//! answers of the particle tag's interface (vtable slots `+0x44` and
//! `+0x48`) and the effect's two colours (`+0x104`, `+0x108`):
//!
//! ```text
//!   slot +0x44   slot +0x48   system +0x50 (the colour) becomes
//!   0            0            kept
//!   0            1            effect colour B, each channel times [0x45dbbc]
//!   1            0            effect colour A
//!   1            1            A times B, channel by channel
//! ```
//!
//! A colour is the low 24 bits, red at 16, green at 8, blue at 0. Unpacked,
//! a channel is the byte times `[0x45dbb4]` (`1 / 255`); packed, it is the
//! channel times `[0x45dc38]` (255), rounded by `fistp` (to nearest, ties to
//! even) and masked to a byte. The pack leaves the top byte zero. The x87
//! products are exact at the game's 53-bit precision (a byte or a binary32
//! times a binary32), so binary64 arithmetic then one rounding is the same
//! value.

use super::shape::Retail;
use super::update::mulss;

/// `[0x45dbb4]`: `1 / 255`.
pub const BYTE_SCALE: u32 = 0x0045_dbb4;
/// `[0x45dc38]`: the pack's scale, 255.
pub const PACK_SCALE: u32 = 0x0045_dc38;
/// `[0x45dbbc]`: what colour B is scaled by when only slot `+0x48` is set.
pub const B_SCALE: u32 = 0x0045_dbbc;

/// The particle tag's two answers and the effect's two colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tint {
    /// The interface's vtable slot `+0x44`.
    pub by_effect: bool,
    /// The interface's vtable slot `+0x48`.
    pub modulate: bool,
    /// The effect's `+0x104` and `+0x108`.
    pub colours: [u32; 2],
}

/// `0x131bb0`: a packed colour's red, green and blue as floats.
pub fn unpack(r: &dyn Retail, c: u32) -> [f32; 3] {
    let scale = f64::from(f32::from_bits(r.word(BYTE_SCALE)));
    [16, 8, 0].map(|shift| (f64::from((c >> shift) & 0xff) * scale) as f32)
}

/// `0x131ed0`: each lane times the pack scale, `fistp`'d and masked to a
/// byte; red is the third `fistp`, so it lands at bit 16. A lane that does
/// not fit the integer is the integer indefinite, whose low byte is zero.
pub fn pack(r: &dyn Retail, v: [f32; 3]) -> u32 {
    let scale = f64::from(f32::from_bits(r.word(PACK_SCALE)));
    let lane = |x: f32| -> u32 {
        let p = f64::from(x) * scale;
        let rounded = p.round_ties_even();
        if rounded.is_finite() && rounded.abs() < 2_147_483_648.0 { (rounded as i32 as u32) & 0xff } else { 0 }
    };
    lane(v[2]) | lane(v[1]) << 8 | lane(v[0]) << 16
}

/// `0x175a80`: the system's colour after the tick, `None` when it keeps
/// the one it has.
pub fn system_colour(r: &dyn Retail, t: &Tint) -> Option<u32> {
    let [a, b] = t.colours;
    match (t.by_effect, t.modulate) {
        (false, false) => None,
        (false, true) => {
            let k = f32::from_bits(r.word(B_SCALE));
            let [x, y, z] = unpack(r, b);
            Some(pack(r, [mulss(x, k), mulss(y, k), mulss(z, k)]))
        }
        (true, false) => Some(a),
        (true, true) => {
            let (p, q) = (unpack(r, a), unpack(r, b));
            Some(pack(r, [mulss(p[0], q[0]), mulss(p[1], q[1]), mulss(p[2], q[2])]))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Image;

    impl Retail for Image {
        fn byte(&self, at: u32) -> u8 {
            let word = match at & !3 {
                BYTE_SCALE => (1.0f32 / 255.0).to_bits(),
                PACK_SCALE => 255.0f32.to_bits(),
                B_SCALE => 0.5f32.to_bits(),
                _ => 0,
            };
            word.to_le_bytes()[(at & 3) as usize]
        }
    }

    #[test]
    fn a_byte_survives_unpack_and_pack() {
        for c in [0x00_00_00_00, 0x00_ff_ff_ff, 0x00_12_34_56, 0x00_80_01_fe] {
            assert_eq!(pack(&Image, unpack(&Image, c)), c);
        }
    }

    #[test]
    fn pack_drops_the_top_byte_and_unpack_ignores_it() {
        assert_eq!(pack(&Image, unpack(&Image, 0xff_10_20_30)), 0x00_10_20_30);
    }

    #[test]
    fn the_four_cases() {
        let t = |by_effect, modulate| Tint { by_effect, modulate, colours: [0x00_80_40_20, 0x00_ff_80_00] };
        assert_eq!(system_colour(&Image, &t(false, false)), None);
        assert_eq!(system_colour(&Image, &t(true, false)), Some(0x00_80_40_20));
        assert_eq!(system_colour(&Image, &t(false, true)), Some(0x00_80_40_00));
        let both = system_colour(&Image, &t(true, true)).unwrap();
        assert_eq!(both >> 16, 0x80 * 0xff / 255);
        assert_eq!(both & 0xff, 0);
    }
}
