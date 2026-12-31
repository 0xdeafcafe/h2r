//! DXT blocks as ASTC 4x4 blocks, for a GPU that takes no BC textures but
//! does take ASTC (an Apple TV, an iPhone, a Quest). A block stays 16 texels
//! and becomes 16 bytes, a quarter of what its RGBA8 takes.
//!
//! No search for a good block: a DXT block is two colours and a mix for each
//! texel, and so is an ASTC block of one partition. The colours carry over
//! at 8 bits and the four mixes are ASTC's own (0, 21, 43 and 64 of 64), so
//! a colour block comes out within a level or two of what BC hardware shows.
//! A block whose alpha varies has a second set of mixes for the alpha, which
//! leaves 45 bits for the ends: 48 levels each (docs/platform/gfx/graphics.md,
//! "Textures a device does not take").
//!
//! Written from the Khronos Data Format Specification, chapter "ASTC
//! Compressed Texture Image Formats".

use crate::dxt::BcKind;

/// Bytes of an ASTC block.
pub const BLOCK: usize = 16;

/// Block modes for a 4x4 grid of weights: of 4 levels, of 8, and of 4 on two
/// planes.
const FOUR: u128 = 0x042;
const EIGHT: u128 = 0x053;
const FOUR_TWICE: u128 = 0x442;
/// Colour ends as they are, for RGB and for RGBA.
const RGB: u128 = 8;
const RGBA: u128 = 12;

/// `blocks` of `kind` as ASTC 4x4 blocks, in the same order.
pub fn from_bc(kind: BcKind, blocks: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(blocks.len() / kind.block_bytes() * BLOCK);
    for block in blocks.chunks_exact(kind.block_bytes()) {
        out.extend_from_slice(&one(kind, block).to_le_bytes());
    }
    out
}

fn one(kind: BcKind, block: &[u8]) -> u128 {
    let (alpha, colour) = match kind {
        BcKind::Bc1 => (None, block),
        BcKind::Bc2 => (Some(explicit(&block[..8])), &block[8..]),
        BcKind::Bc3 => (Some(interpolated(&block[..8])), &block[8..]),
    };
    let half = |at: usize| u16::from_le_bytes([colour[at], colour[at + 1]]);
    let (c0, c1) = (half(0), half(2));
    let picks = u32::from_le_bytes([colour[4], colour[5], colour[6], colour[7]]);
    let pick = |i: usize| (picks >> (2 * i)) & 3;
    // BC1's other way: one colour half way, and a clear texel.
    let three = kind == BcKind::Bc1 && c0 <= c1;
    let ends = [crate::dxt::expand565(c0), crate::dxt::expand565(c1)];
    let clear: [bool; 16] = std::array::from_fn(|i| three && pick(i) == 3);
    let alpha = match alpha {
        Some(alpha) => Some(alpha),
        None => clear.contains(&true).then(|| clear.map(|c| if c { 0 } else { 255 })),
    };
    // How far each texel is from the first colour to the second, in 64ths.
    let mix: [u32; 16] = std::array::from_fn(|i| match (three, pick(i)) {
        (_, 0) => 0,
        (_, 1) => 64,
        (false, 2) => 21,
        (false, _) => 43,
        (true, 2) => 32,
        (true, _) => 0,
    });
    let Some(alpha) = alpha else {
        return if three { opaque(ends, mix, EIGHT, 3) } else { opaque(ends, mix, FOUR, 2) };
    };
    let (low, high) = (*alpha.iter().min().expect("16"), *alpha.iter().max().expect("16"));
    if low != high {
        return varied(ends, mix, [low, high], alpha);
    }
    if low == 255 {
        return opaque(ends, mix, FOUR, 2);
    }
    let (ends, mix) = in_order(ends, mix);
    let mut b = Bits::of(FOUR, RGBA);
    for c in 0..3 {
        b.put(u128::from(ends[0][c]), 8);
        b.put(u128::from(ends[1][c]), 8);
    }
    b.put(u128::from(low), 8);
    b.put(u128::from(low), 8);
    b.weights(mix.map(|m| (nearest(m, 2), 2)))
}

/// One colour plane and no alpha.
fn opaque(ends: [[u8; 3]; 2], mix: [u32; 16], mode: u128, bits: u32) -> u128 {
    let (ends, mix) = in_order(ends, mix);
    let mut b = Bits::of(mode, RGB);
    for c in 0..3 {
        b.put(u128::from(ends[0][c]), 8);
        b.put(u128::from(ends[1][c]), 8);
    }
    b.weights(mix.map(|m| (nearest(m, bits), bits)))
}

/// Mixes of their own for the alpha.
fn varied(ends: [[u8; 3]; 2], mix: [u32; 16], [low, high]: [u8; 2], alpha: [u8; 16]) -> u128 {
    // Ordered as they come out of their 48 levels, which can turn them round.
    let level = |c: [u8; 3]| c.map(|v| LEVELS[usize::from(v)]);
    let (a, b) = (level(ends[0]), level(ends[1]));
    let sum = |c: [u8; 3]| c.iter().map(|v| u32::from(widen(*v))).sum::<u32>();
    let turned = sum(b) < sum(a);
    let ([a, b], mix) = if turned { ([b, a], mix.map(|m| 64 - m)) } else { ([a, b], mix) };
    let mut out = Bits::of(FOUR_TWICE, RGBA);
    let (low, high) = (LEVELS[usize::from(low)], LEVELS[usize::from(high)]);
    out.trits([a[0], b[0], a[1], b[1], a[2], b[2], low, high]);
    // Which channel the second plane is.
    out.0 |= 3 << 62;
    let (from, to) = (i32::from(widen(low)), i32::from(widen(high)));
    let mut weights = [(0, 0); 32];
    for i in 0..16 {
        let far = (i32::from(alpha[i]) - from).clamp(0, to - from) as u32;
        let far = if to > from { (far * 64 + (to - from) as u32 / 2) / (to - from) as u32 } else { 0 };
        weights[2 * i] = (nearest(mix[i], 2), 2);
        weights[2 * i + 1] = (nearest(far, 2), 2);
    }
    out.weights(weights)
}

/// ASTC reads colours the other way round when the first is the brighter, so
/// they go in with the darker first.
fn in_order([a, b]: [[u8; 3]; 2], mix: [u32; 16]) -> ([[u8; 3]; 2], [u32; 16]) {
    let sum = |c: [u8; 3]| c.iter().map(|v| u32::from(*v)).sum::<u32>();
    if sum(b) < sum(a) { ([b, a], mix.map(|m| 64 - m)) } else { ([a, b], mix) }
}

/// What a weight of `bits` bits stands for, in 64ths.
fn weight(level: u32, bits: u32) -> u32 {
    let six = if bits == 2 { level * 0b01_0101 } else { level << 3 | level };
    six + u32::from(six > 32)
}

/// The level of `bits` bits nearest to `mix`.
fn nearest(mix: u32, bits: u32) -> u32 {
    (0..1 << bits).min_by_key(|l| weight(*l, bits).abs_diff(mix)).expect("levels")
}

/// A level of 48 (a trit over four bits) as the 8 bits it stands for.
const fn widen(level: u8) -> u8 {
    let (bits, trit) = ((level & 15) as u32, (level >> 4) as u32);
    let (a, b, c, d) = (bits & 1, bits >> 1 & 1, bits >> 2 & 1, bits >> 3 & 1);
    let all = if a == 1 { 0x1ff } else { 0 };
    let high = (d << 2 | c << 1 | b) << 6 | (d << 2 | c << 1 | b);
    let t = (trit * 22 + high) ^ all;
    ((all & 0x80) | t >> 2) as u8
}

/// The level of 48 nearest to each 8-bit value.
static LEVELS: std::sync::LazyLock<[u8; 256]> = std::sync::LazyLock::new(|| {
    std::array::from_fn(|v| (0..48).min_by_key(|l| usize::from(widen(*l)).abs_diff(v)).expect("48 levels"))
});

/// Five trits as the eight bits the format packs them in.
fn trits_of(t: u32) -> [u32; 5] {
    let bit = |n: u32| t >> n & 1;
    let (c, t3, t4) = if t >> 2 & 7 == 7 {
        ((t >> 5 & 7) << 2 | t & 3, 2, 2)
    } else if t >> 5 & 3 == 3 {
        (t & 31, bit(7), 2)
    } else {
        (t & 31, t >> 5 & 3, bit(7))
    };
    let c_bit = |n: u32| c >> n & 1;
    if c & 3 == 3 {
        return [c_bit(3) << 1 | c_bit(2) & (1 ^ c_bit(3)), c_bit(4), 2, t3, t4];
    }
    if c >> 2 & 3 == 3 {
        return [c & 3, 2, 2, t3, t4];
    }
    [c_bit(1) << 1 | c_bit(0) & (1 ^ c_bit(1)), c >> 2 & 3, c_bit(4), t3, t4]
}

/// The packing of every five trits, by their number in base three.
static PACKED: std::sync::LazyLock<[u8; 243]> = std::sync::LazyLock::new(|| {
    let mut out = [0; 243];
    for t in (0..256).rev() {
        let at = trits_of(t).iter().rev().fold(0, |n, trit| n * 3 + *trit as usize);
        out[at] = t as u8;
    }
    out
});

/// A block as it fills up, and the next free bit.
struct Bits(u128, u32);

impl Bits {
    fn of(mode: u128, ends: u128) -> Self {
        Self(mode | ends << 13, 17)
    }

    fn put(&mut self, value: u128, bits: u32) {
        self.0 |= value << self.1;
        self.1 += bits;
    }

    /// Eight levels of 48: their low bits with their trits between them.
    fn trits(&mut self, levels: [u8; 8]) {
        for five in levels.chunks(5) {
            let number = five.iter().rev().fold(0, |n, l| n * 3 + usize::from(l >> 4));
            let packed = u128::from(PACKED[number]);
            for (level, (from, bits)) in five.iter().zip([(0, 2), (2, 2), (4, 1), (5, 2), (7, 1)]) {
                self.put(u128::from(level & 15), 4);
                self.put(packed >> from & ((1 << bits) - 1), bits);
            }
        }
    }

    /// The weights, which come from the far end with their bits turned round.
    fn weights<const N: usize>(self, weights: [(u32, u32); N]) -> u128 {
        let (mut all, mut at) = (0u128, 0);
        for (level, bits) in weights {
            all |= u128::from(level) << at;
            at += bits;
        }
        self.0 | all.reverse_bits()
    }
}

/// A level's bytes for each 8-byte half of alpha: DXT3's four bits a texel.
fn explicit(half: &[u8]) -> [u8; 16] {
    std::array::from_fn(|i| (half[i / 2] >> (4 * (i % 2)) & 15) * 17)
}

fn interpolated(half: &[u8]) -> [u8; 16] {
    crate::dxt::decode_bc3_alpha(half)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a decoder reads of a block this module writes, by the
    /// specification's own steps.
    fn read(block: &[u8]) -> [[u8; 4]; 16] {
        let bits = u128::from_le_bytes(block.try_into().unwrap());
        let (mode, twice) = (bits & 0x7ff, bits >> 10 & 1 == 1);
        let each = if mode == EIGHT { 3 } else { 2 };
        assert!([FOUR, EIGHT, FOUR_TWICE].contains(&mode) && bits >> 11 & 3 == 0);
        let kind = bits >> 13 & 15;
        let mut ends = [0u8; 8];
        let count = if kind == RGBA { 8 } else { 6 };
        if twice {
            let mut at = 17;
            let mut take = |n: u32| {
                let v = (bits >> at) as u32 & ((1 << n) - 1);
                at += n;
                v
            };
            for five in ends.chunks_mut(5) {
                let (mut low, mut packed) = ([0; 5], 0);
                for (i, (from, n)) in [(0, 2), (2, 2), (4, 1), (5, 2), (7, 1)].into_iter().enumerate().take(five.len()) {
                    low[i] = take(4);
                    packed |= take(n) << from;
                }
                for (i, end) in five.iter_mut().enumerate() {
                    *end = widen((trits_of(packed)[i] << 4 | low[i]) as u8);
                }
            }
            assert_eq!(bits >> 62 & 3, 3, "the alpha has the second plane");
        } else {
            for (i, end) in ends.iter_mut().enumerate().take(count) {
                *end = (bits >> (17 + 8 * i)) as u8;
            }
        }
        if count == 6 {
            (ends[6], ends[7]) = (255, 255);
        }
        let sum = |o: usize| (0..3).map(|c| u32::from(ends[2 * c + o])).sum::<u32>();
        assert!(sum(1) >= sum(0), "the brighter end is second");
        let turned = bits.reverse_bits();
        let level = |n: u32| weight((turned >> (n * each)) as u32 & ((1 << each) - 1), each);
        std::array::from_fn(|i| {
            let i = i as u32;
            let (colour, alpha) = if twice { (level(2 * i), level(2 * i + 1)) } else { (level(i), level(i)) };
            std::array::from_fn(|c| {
                let w = if c == 3 { alpha } else { colour };
                ((u32::from(ends[2 * c]) * (64 - w) + u32::from(ends[2 * c + 1]) * w + 32) / 64) as u8
            })
        })
    }

    fn worst(kind: BcKind, block: &[u8]) -> [u8; 4] {
        let was = crate::dxt::decode_level(kind, block, 4, 4).unwrap();
        let is = read(&from_bc(kind, block));
        let mut worst = [0; 4];
        for (was, is) in was.chunks_exact(4).zip(is) {
            // A clear texel's colour is not seen.
            for c in if was[3] == 0 { 3..4 } else { 0..4 } {
                worst[c] = worst[c].max(was[c].abs_diff(is[c]));
            }
        }
        worst
    }

    /// Numbers with no pattern, the same each time.
    fn noise() -> impl FnMut() -> u8 {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u8
        }
    }

    #[test]
    fn a_colour_block_is_the_same_but_for_rounding() {
        let mut next = noise();
        for _ in 0..4000 {
            let mut block: [u8; 8] = std::array::from_fn(|_| next());
            let (c0, c1) = (u16::from_le_bytes([block[0], block[1]]), u16::from_le_bytes([block[2], block[3]]));
            if c0 < c1 {
                block.swap(0, 2);
                block.swap(1, 3);
            } else if c0 == c1 {
                continue;
            }
            assert!(worst(BcKind::Bc1, &block).iter().all(|d| *d <= 3), "{block:?}: {:?}", worst(BcKind::Bc1, &block));
        }
    }

    #[test]
    fn a_cut_out_block_is_clear_where_it_was() {
        let mut next = noise();
        for _ in 0..2000 {
            let mut block: [u8; 8] = std::array::from_fn(|_| next());
            let (c0, c1) = (u16::from_le_bytes([block[0], block[1]]), u16::from_le_bytes([block[2], block[3]]));
            if c0 > c1 {
                block.swap(0, 2);
                block.swap(1, 3);
            }
            let was = crate::dxt::decode_level(BcKind::Bc1, &block, 4, 4).unwrap();
            let is = read(&from_bc(BcKind::Bc1, &block));
            assert!(was.chunks_exact(4).zip(is).all(|(was, is)| was[3] == is[3]), "{block:?}");
        }
    }

    #[test]
    fn alpha_that_varies_keeps_its_ends_and_stays_near() {
        let mut next = noise();
        for kind in [BcKind::Bc2, BcKind::Bc3] {
            for _ in 0..4000 {
                let block: [u8; 16] = std::array::from_fn(|_| next());
                let [r, g, b, a] = worst(kind, &block);
                assert!(r.max(g).max(b) <= 8, "{kind:?} {block:?}: {r} {g} {b}");
                assert!(a <= 46, "{kind:?} {block:?}: {a}");
            }
        }
        // Clear and solid, as a decal has it.
        let decal = [255, 0, 0b0000_1000, 0, 0, 0, 0, 0, 0xff, 0xff, 0, 0, 0, 0, 0, 0];
        assert_eq!(worst(BcKind::Bc3, &decal)[3], 0);
    }

    #[test]
    fn five_trits_pack_and_unpack() {
        for number in 0..243usize {
            let trits: [u32; 5] = std::array::from_fn(|i| (number / 3usize.pow(i as u32) % 3) as u32);
            assert_eq!(trits_of(PACKED[number].into()), trits);
        }
        let mut seen: Vec<u8> = (0..48).map(widen).collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!((seen.len(), seen[0], seen[47]), (48, 0, 255));
    }
}
