//! Decoding a [`Level`](crate::bitmap::Level) to RGBA8.
//!
//! Each format's channels are put where its name says; nothing is gamma
//! corrected or normalised. The one-channel and two-channel formats put the
//! channel in all of R, G and B (alpha 255, or the second channel for the
//! mono + alpha ones); the alpha-only formats are white with that alpha;
//! `dxn` and `ctx1` (normals) keep their two channels in R and G with B 0.
//! Half floats are clamped to 0..1.

use crate::bitmap::{Format, Level};
use crate::{Error, Result};

/// The 5:6:5 colour as 8-bit channels (the top bits replicated).
fn rgb565(v: u16) -> [u8; 3] {
    let (r, g, b) = ((v >> 11) as u8 & 31, (v >> 5) as u8 & 63, v as u8 & 31);
    [(r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2)]
}

/// The four colours of a BC1 colour half. With `four` set, or `c0 > c1`, they
/// are the endpoints and two thirds blends; else a half blend and a
/// transparent black.
fn bc1_palette(block: &[u8], four: bool) -> [[u8; 4]; 4] {
    let (c0, c1) = (u16::from_le_bytes([block[0], block[1]]), u16::from_le_bytes([block[2], block[3]]));
    let (a, b) = (rgb565(c0), rgb565(c1));
    let mix = |wa: u32, wb: u32, d: u32| -> [u8; 4] {
        let c = |i: usize| ((wa * a[i] as u32 + wb * b[i] as u32) / d) as u8;
        [c(0), c(1), c(2), 255]
    };
    if c0 > c1 || four {
        [[a[0], a[1], a[2], 255], [b[0], b[1], b[2], 255], mix(2, 1, 3), mix(1, 2, 3)]
    } else {
        [[a[0], a[1], a[2], 255], [b[0], b[1], b[2], 255], mix(1, 1, 2), [0, 0, 0, 0]]
    }
}

/// The 5:6:5 colour of linear light as one kept in gamma 2.
fn rgb565_in_gamma(v: u16) -> u16 {
    let root = |c: u16, most: u16| ((f32::from(c) * f32::from(most)).sqrt() + 0.5) as u16;
    root(v >> 11, 31) << 11 | root(v >> 5 & 63, 63) << 5 | root(v & 31, 31)
}

/// A BC1 colour half of linear light as one kept in gamma 2, by its two ends.
/// Unless `four`, their order says how many colours it has, and is kept.
fn bc1_in_gamma(block: &mut [u8], four: bool) {
    let ends = [0, 2].map(|o| u16::from_le_bytes([block[o], block[o + 1]]));
    let [mut a, mut b] = ends.map(rgb565_in_gamma);
    if !four && ends[0] > ends[1] && a <= b {
        if a == b {
            // One colour: with the ends level, no texel may ask for the clear one.
            block[4..8].fill(0);
        } else {
            // The ends change places, and every texel with them.
            (a, b) = (b, a);
            for x in &mut block[4..8] {
                *x ^= 0x55;
            }
        }
    } else if !four && ends[0] <= ends[1] && a > b {
        (a, b) = (b, a);
        for x in &mut block[4..8] {
            // 0 and 1 change places; the half blend and the clear one stay.
            *x ^= 0x55 & !(*x >> 1);
        }
    }
    block[..2].copy_from_slice(&a.to_le_bytes());
    block[2..4].copy_from_slice(&b.to_le_bytes());
}

/// The 16 values of a BC4 block (8 bytes: two endpoints, 16 3-bit codes).
fn bc4(block: &[u8]) -> [u8; 16] {
    let (a0, a1) = (block[0] as u32, block[1] as u32);
    let mut v = [0u8; 8];
    v[0] = a0 as u8;
    v[1] = a1 as u8;
    if a0 > a1 {
        for i in 1..7u32 {
            v[1 + i as usize] = (((7 - i) * a0 + i * a1) / 7) as u8;
        }
    } else {
        for i in 1..5u32 {
            v[1 + i as usize] = (((5 - i) * a0 + i * a1) / 5) as u8;
        }
        v[6] = 0;
        v[7] = 255;
    }
    let mut bits = 0u64;
    for (i, b) in block[2..8].iter().enumerate() {
        bits |= (*b as u64) << (8 * i);
    }
    let mut out = [0u8; 16];
    for (i, o) in out.iter_mut().enumerate() {
        *o = v[((bits >> (3 * i)) & 7) as usize];
    }
    out
}

/// The 16 4-bit values of a DXT3 alpha block, as 8-bit.
fn bc2_alpha(block: &[u8]) -> [u8; 16] {
    let bits = u64::from_le_bytes(block[..8].try_into().unwrap());
    let mut out = [0u8; 16];
    for (i, o) in out.iter_mut().enumerate() {
        *o = (((bits >> (4 * i)) & 15) * 17) as u8;
    }
    out
}

/// A half float as an `f32`.
fn half(v: u16) -> f32 {
    let (sign, exp, frac) = ((v >> 15) & 1, (v >> 10) & 31, (v & 1023) as f32);
    let m = match exp {
        0 => frac / 1024.0 * 2f32.powi(-14),
        31 => {
            if frac == 0.0 {
                f32::INFINITY
            } else {
                f32::NAN
            }
        }
        e => (1.0 + frac / 1024.0) * 2f32.powi(e as i32 - 15),
    };
    if sign == 1 { -m } else { m }
}

fn unit(v: f32) -> u8 {    if v.is_nan() { 0 } else { (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8 }
}

impl Level {
    /// The level as RGBA8 rows, `width * height * 4` bytes.
    ///
    /// `v8u8` is signed: each byte `s` comes out as `s + 128` (u in red, v
    /// in green, blue 0, alpha 255), so `t * 2 - 1` reads the vector back as
    /// a bump map's `x` and `y` (docs/games/h3/bitmaps.md, "Formats").
    ///
    /// Fails for the formats no Halo 3 map seen uses and nothing converts:
    /// `g8b8`, `q8w8v8u8`, `a2r10g10b10`, `a16b16g16r16`, `v16u16` and
    /// `dxt3a_1111`.
    pub fn to_rgba8(&self) -> Result<Vec<u8>> {
        let (w, h) = (self.width as usize, self.height as usize);
        let (bw, bh) = (self.blocks_wide(), self.blocks_high());
        let shape = self.format.shape();
        if self.data.len() != bw * bh * shape.bytes {
            return Err(Error::Invalid(format!("level data is {} bytes, {bw}x{bh} blocks of {} bytes need {}", self.data.len(), shape.bytes, bw * bh * shape.bytes)));
        }
        let mut out = vec![0u8; w * h * 4];
        if self.format.is_block() {
            for by in 0..bh {
                for bx in 0..bw {
                    let block = &self.data[(by * bw + bx) * shape.bytes..][..shape.bytes];
                    let texels = self.block(block)?;
                    for (i, t) in texels.iter().enumerate() {
                        let (x, y) = (bx * 4 + (i & 3), by * 4 + (i >> 2));
                        if x < w && y < h {
                            out[(y * w + x) * 4..][..4].copy_from_slice(t);
                        }
                    }
                }
            }
        } else {
            for (i, px) in self.data.chunks_exact(shape.bytes).enumerate() {
                out[i * 4..][..4].copy_from_slice(&self.texel(px)?);
            }
        }
        Ok(out)
    }

    /// Turns colours kept as linear light into ones kept in gamma 2, which is
    /// how Halo 2 reads every picture. The alpha is left. Returns whether the
    /// format is one it turns: `dxt1`, `dxt3` and `dxt5`.
    pub fn linear_to_gamma(&mut self) -> bool {
        let (size, at) = match self.format {
            Format::Dxt1 => (8, 0),
            Format::Dxt3 | Format::Dxt5 => (16, 8),
            _ => return false,
        };
        for block in self.data.chunks_exact_mut(size) {
            bc1_in_gamma(&mut block[at..], at != 0);
        }
        true
    }

    /// The 16 texels of a compressed block.
    fn block(&self, b: &[u8]) -> Result<[[u8; 4]; 16]> {
        let mut t = [[0u8, 0, 0, 255]; 16];
        match self.format {
            Format::Dxt1 => {
                let pal = bc1_palette(b, false);
                let idx = u32::from_le_bytes(b[4..8].try_into().unwrap());
                for (i, o) in t.iter_mut().enumerate() {
                    *o = pal[((idx >> (2 * i)) & 3) as usize];
                }
            }
            Format::Dxt3 | Format::Dxt5 => {
                let pal = bc1_palette(&b[8..], true);
                let idx = u32::from_le_bytes(b[12..16].try_into().unwrap());
                let alpha = if self.format == Format::Dxt3 { bc2_alpha(b) } else { bc4(b) };
                for (i, o) in t.iter_mut().enumerate() {
                    let c = pal[((idx >> (2 * i)) & 3) as usize];
                    *o = [c[0], c[1], c[2], alpha[i]];
                }
            }
            Format::Dxn => {
                let (x, y) = (bc4(b), bc4(&b[8..]));
                for (i, o) in t.iter_mut().enumerate() {
                    *o = [x[i], y[i], 0, 255];
                }
            }
            Format::DxnMonoAlpha => {
                let (m, a) = (bc4(b), bc4(&b[8..]));
                for (i, o) in t.iter_mut().enumerate() {
                    *o = [m[i], m[i], m[i], a[i]];
                }
            }
            Format::Dxt5A | Format::Dxt5AMono | Format::Dxt5AAlpha => {
                let v = bc4(b);
                for (i, o) in t.iter_mut().enumerate() {
                    *o = if self.format == Format::Dxt5A || self.format == Format::Dxt5AAlpha { [255, 255, 255, v[i]] } else { [v[i], v[i], v[i], 255] };
                }
            }
            Format::Dxt3A | Format::Dxt3AMono | Format::Dxt3AAlpha => {
                let v = bc2_alpha(b);
                for (i, o) in t.iter_mut().enumerate() {
                    *o = if self.format == Format::Dxt3A || self.format == Format::Dxt3AAlpha { [255, 255, 255, v[i]] } else { [v[i], v[i], v[i], 255] };
                }
            }
            Format::Ctx1 => {
                let (x0, y0, x1, y1) = (b[0] as u32, b[1] as u32, b[2] as u32, b[3] as u32);
                let idx = u32::from_le_bytes(b[4..8].try_into().unwrap());
                let pal = [
                    [x0 as u8, y0 as u8],
                    [x1 as u8, y1 as u8],
                    [((2 * x0 + x1) / 3) as u8, ((2 * y0 + y1) / 3) as u8],
                    [((x0 + 2 * x1) / 3) as u8, ((y0 + 2 * y1) / 3) as u8],
                ];
                for (i, o) in t.iter_mut().enumerate() {
                    let c = pal[((idx >> (2 * i)) & 3) as usize];
                    *o = [c[0], c[1], 0, 255];
                }
            }
            f => return Err(Error::Unsupported(format!("decoding {}", f.name()))),
        }
        Ok(t)
    }

    /// One texel of an uncompressed format.
    fn texel(&self, p: &[u8]) -> Result<[u8; 4]> {
        let le16 = || u16::from_le_bytes([p[0], p[1]]);
        Ok(match self.format {
            Format::A8 => [255, 255, 255, p[0]],
            Format::Y8 | Format::R8 => [p[0], p[0], p[0], 255],
            Format::Ay8 => [p[0], p[0], p[0], p[0]],
            Format::A8Y8 => [p[0], p[0], p[0], p[1]],
            Format::R5G6B5 => {
                let c = rgb565(le16());
                [c[0], c[1], c[2], 255]
            }
            Format::A1R5G5B5 => {
                let v = le16();
                let e = |s: u32| {
                    let c = ((v >> s) & 31) as u8;
                    (c << 3) | (c >> 2)
                };
                [e(10), e(5), e(0), if v & 0x8000 != 0 { 255 } else { 0 }]
            }
            Format::A4R4G4B4 | Format::A4R4G4B4Font => {
                let v = le16();
                let e = |s: u32| (((v >> s) & 15) * 17) as u8;
                [e(8), e(4), e(0), e(12)]
            }
            // Little-endian words: bytes B, G, R, A.
            Format::A8R8G8B8 => [p[2], p[1], p[0], p[3]],
            Format::X8R8G8B8 => [p[2], p[1], p[0], 255],
            // Signed bytes, u first: biased to unsigned.
            Format::V8U8 => [p[0].wrapping_add(128), p[1].wrapping_add(128), 0, 255],
            Format::AbgrFp16 => {
                let c = |i: usize| unit(half(u16::from_le_bytes([p[2 * i], p[2 * i + 1]])));
                [c(0), c(1), c(2), c(3)]
            }
            Format::AbgrFp32 => {
                let c = |i: usize| unit(f32::from_le_bytes(p[4 * i..4 * i + 4].try_into().unwrap()));
                [c(0), c(1), c(2), c(3)]
            }
            f => return Err(Error::Unsupported(format!("decoding {}", f.name()))),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(format: Format, data: Vec<u8>) -> Level {
        Level { level: 0, face: 0, width: 4, height: 4, format, data }
    }

    /// Every texel is the root of what it was, within what 5:6:5 ends hold.
    fn is_root(mut l: Level) {
        let before = l.to_rgba8().unwrap();
        assert!(l.linear_to_gamma());
        for (a, b) in before.chunks_exact(4).zip(l.to_rgba8().unwrap().chunks_exact(4)) {
            assert_eq!(a[3], b[3], "the alpha stays");
            for (a, b) in a.iter().zip(b).take(3) {
                let root = (f32::from(*a) / 255.0).sqrt() * 255.0;
                assert!((root - f32::from(*b)).abs() < 24.0, "{a} -> {b}, not {root}");
            }
        }
    }

    #[test]
    fn linear_blocks_become_gamma_ones() {
        // Near ends, as leaves have: 0x3a28 over 0x2966.
        let ends = [0x28, 0x3a, 0x66, 0x29];
        let texels = [0b1110_0100, 0b0001_1011, 0, 0xff];
        let colour = [ends, texels].concat();
        is_root(level(Format::Dxt1, colour.clone()));
        is_root(level(Format::Dxt5, [vec![200, 10, 1, 2, 3, 4, 5, 6], colour].concat()));
        // Three colours and a clear one.
        is_root(level(Format::Dxt1, [[0x66, 0x29, 0x28, 0x3a], texels].concat()));
    }

    #[test]
    fn a_blocks_kind_survives_ends_that_change_order() {
        // Reds of 30 and 29 are one in gamma, so the green below decides.
        for (c0, c1) in [(0xf000u16, 0xefe0u16), (0xefe0, 0xf000), (0x0841, 0x0840)] {
            let data = [c0.to_le_bytes(), c1.to_le_bytes(), [0b1110_0100, 0b1110_0100], [0b1110_0100, 0b1110_0100]].concat();
            let mut l = level(Format::Dxt1, data);
            let clear = |l: &Level| l.to_rgba8().unwrap().chunks_exact(4).map(|t| t[3]).collect::<Vec<_>>();
            let before = clear(&l);
            l.linear_to_gamma();
            assert_eq!(before, clear(&l), "{c0:x} {c1:x}");
        }
    }

    #[test]
    fn other_formats_are_left() {
        assert!(!level(Format::A8, vec![7; 16]).linear_to_gamma());
    }
}
