//! Pictures of other tools in: Photoshop's flat copy of a PSD, a Targa and a
//! DirectDraw surface, beside a PNG, each as 8-bit RGBA from the top left.

use crate::canvas::check_size;
use crate::error::Error;
use crate::png_io::decode_png;

/// A picture as its width, its height and its RGBA8.
type Flat = (u32, u32, Vec<u8>);

fn wrong(why: &str) -> Error {
    Error::Png(why.to_owned())
}

/// The bytes of a file, read from the front.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let (a, b) = self
            .0
            .split_at_checked(n)
            .ok_or_else(|| wrong("the file is cut short"))?;
        self.0 = b;
        Ok(a)
    }

    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }

    fn u16_le(&mut self) -> Result<u16, Error> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32_le(&mut self) -> Result<u32, Error> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn u16_be(&mut self) -> Result<u16, Error> {
        Ok(self.u16_le()?.swap_bytes())
    }

    fn u32_be(&mut self) -> Result<u32, Error> {
        Ok(self.u32_le()?.swap_bytes())
    }
}

/// A PNG, PSD, TGA or DDS as `(width, height, RGBA8)`. A PSD is read as the
/// flat picture Photoshop keeps in it, and a DDS as its largest copy.
pub fn decode_picture(bytes: &[u8]) -> Result<Flat, Error> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => decode_png(bytes),
        [b'8', b'B', b'P', b'S', ..] => psd(Bytes(&bytes[4..])),
        [b'D', b'D', b'S', b' ', ..] => dds(Bytes(&bytes[4..])),
        // A Targa has no mark of its own: its header is one that can be.
        _ => tga(Bytes(bytes)),
    }
}

/// `value`'s bits under `mask` as 0 to 255.
fn channel(value: u32, mask: u32, without: u8) -> u8 {
    if mask == 0 {
        return without;
    }
    let most = u64::from(mask >> mask.trailing_zeros());
    let v = u64::from((value & mask) >> mask.trailing_zeros());
    ((v * 255 + most / 2) / most) as u8
}

fn rgb555(v: u16) -> [u8; 4] {
    let v = u32::from(v);
    [
        channel(v, 0x7c00, 0),
        channel(v, 0x03e0, 0),
        channel(v, 0x001f, 0),
        255,
    ]
}

fn tga(mut f: Bytes<'_>) -> Result<Flat, Error> {
    let unknown = || wrong("this is not a PNG, JPG, TGA, PSD or DDS picture");
    let (id, mapped, kind) = (f.u8()?, f.u8()?, f.u8()?);
    let (_, map_len, map_bits) = (f.u16_le()?, usize::from(f.u16_le()?), f.u8()?);
    f.take(4)?;
    let (w, h) = (u32::from(f.u16_le()?), u32::from(f.u16_le()?));
    let (bits, about) = (f.u8()?, f.u8()?);
    let known = match kind {
        1 | 9 => mapped == 1 && bits == 8 && matches!(map_bits, 15 | 16 | 24 | 32),
        2 | 10 => matches!(bits, 15 | 16 | 24 | 32),
        3 | 11 => bits == 8,
        _ => false,
    };
    if !known || mapped > 1 {
        return Err(unknown());
    }
    check_size(w, h)?;
    f.take(usize::from(id))?;
    let colour = |b: &[u8]| match *b {
        [g] => [g, g, g, 255],
        [a, b] => rgb555(u16::from_le_bytes([a, b])),
        [b, g, r] => [r, g, b, 255],
        [b, g, r, a] => [r, g, b, a],
        _ => [0; 4],
    };
    let wide = |bits: u8| usize::from(bits).div_ceil(8);
    let map: Vec<[u8; 4]> = if mapped == 1 {
        f.take(map_len * wide(map_bits))?
            .chunks_exact(wide(map_bits))
            .map(colour)
            .collect()
    } else {
        Vec::new()
    };
    let one = |b: &[u8]| {
        if matches!(kind, 1 | 9) {
            map.get(usize::from(b[0]))
                .copied()
                .unwrap_or([0, 0, 0, 255])
        } else {
            colour(b)
        }
    };
    let count = w as usize * h as usize;
    let mut px: Vec<[u8; 4]> = Vec::with_capacity(count);
    if kind < 9 {
        px.extend(
            f.take(count * wide(bits))?
                .chunks_exact(wide(bits))
                .map(one),
        );
    } else {
        while px.len() < count {
            let head = f.u8()?;
            let run = usize::from(head & 0x7f) + 1;
            if head & 0x80 != 0 {
                let c = one(f.take(wide(bits))?);
                px.extend(std::iter::repeat_n(c, run));
            } else {
                px.extend(f.take(run * wide(bits))?.chunks_exact(wide(bits)).map(one));
            }
        }
        px.truncate(count);
    }
    // Tools that write no alpha leave it at nothing.
    if px.iter().all(|p| p[3] == 0) {
        px.iter_mut().for_each(|p| p[3] = 255);
    }
    let (down, back) = (about & 0x20 != 0, about & 0x10 != 0);
    let mut out = Vec::with_capacity(count * 4);
    for y in 0..h as usize {
        let y = if down { y } else { h as usize - 1 - y };
        for x in 0..w as usize {
            let x = if back { w as usize - 1 - x } else { x };
            out.extend(px[y * w as usize + x]);
        }
    }
    Ok((w, h, out))
}

/// One row of PackBits, `wide` bytes of it.
fn unpacked(mut row: Bytes<'_>, wide: usize) -> Result<Vec<u8>, Error> {
    let mut out = Vec::with_capacity(wide);
    while out.len() < wide {
        let n = row.u8()?;
        match n {
            0..=127 => out.extend(row.take(usize::from(n) + 1)?),
            128 => {}
            _ => out.extend(std::iter::repeat_n(row.u8()?, 257 - usize::from(n))),
        }
    }
    out.truncate(wide);
    Ok(out)
}

fn psd(mut f: Bytes<'_>) -> Result<Flat, Error> {
    if f.u16_be()? != 1 {
        return Err(wrong("a large PSB is not read. Save it as a PSD"));
    }
    f.take(6)?;
    let channels = usize::from(f.u16_be()?);
    let (h, w) = (f.u32_be()?, f.u32_be()?);
    let (depth, mode) = (f.u16_be()?, f.u16_be()?);
    check_size(w, h)?;
    let colours = match mode {
        1 => 1,
        3 => 3,
        _ => {
            return Err(wrong(
                "the PSD is not in RGB or grey. Change its mode and save it again",
            ));
        }
    };
    if channels < colours || !matches!(depth, 8 | 16) {
        return Err(wrong(
            "the PSD does not have 8 or 16 bits a channel. Change that and save it again",
        ));
    }
    // Its palette, its settings and its layers.
    for _ in 0..3 {
        let n = f.u32_be()?;
        f.take(n as usize)?;
    }
    let step = usize::from(depth / 8);
    let (wide, high) = (w as usize * step, h as usize);
    let used = channels.min(colours + 1);
    let mut planes: Vec<Vec<u8>> = Vec::with_capacity(used);
    match f.u16_be()? {
        0 => {
            for _ in 0..used {
                planes.push(f.take(wide * high)?.to_vec());
            }
        }
        1 => {
            let lens = (0..channels * high)
                .map(|_| Ok(usize::from(f.u16_be()?)))
                .collect::<Result<Vec<_>, Error>>()?;
            for lens in lens.chunks_exact(high).take(used) {
                let mut plane = Vec::with_capacity(wide * high);
                for n in lens {
                    plane.extend(unpacked(Bytes(f.take(*n)?), wide)?);
                }
                planes.push(plane);
            }
        }
        _ => {
            return Err(wrong(
                "the PSD has no flat copy. Save it with Maximise Compatibility on",
            ));
        }
    }
    let mut out = Vec::with_capacity(w as usize * high * 4);
    for n in 0..w as usize * high {
        // The high byte of a 16-bit one is first.
        let at = |k: usize| planes[k][n * step];
        let rgb = if colours == 1 {
            [at(0); 3]
        } else {
            [at(0), at(1), at(2)]
        };
        out.extend(rgb);
        out.push(if used > colours { at(colours) } else { 255 });
    }
    Ok((w, h, out))
}

/// How a DDS keeps its pixels.
enum Kept {
    /// DXT1, DXT3 or DXT5.
    Blocks(u8),
    /// The bits a pixel, and those of red, green, blue and alpha.
    Masks(u32, [u32; 4]),
}

fn dds(mut f: Bytes<'_>) -> Result<Flat, Error> {
    f.take(8)?;
    let (h, w) = (f.u32_le()?, f.u32_le()?);
    check_size(w, h)?;
    f.take(60)?;
    let (flags, code, bits) = (f.u32_le()?, f.take(4)?, f.u32_le()?);
    let mut masks = [0; 4];
    for m in &mut masks {
        *m = f.u32_le()?;
    }
    f.take(20)?;
    let other = || {
        wrong("the DDS is kept in a way that is not read. Save it as DXT1, DXT5 or plain colour")
    };
    let kept = if flags & 4 != 0 {
        match code {
            b"DXT1" => Kept::Blocks(1),
            b"DXT2" | b"DXT3" => Kept::Blocks(3),
            b"DXT4" | b"DXT5" => Kept::Blocks(5),
            b"DX10" => {
                let format = f.u32_le()?;
                f.take(16)?;
                match format {
                    28 | 29 => Kept::Masks(32, [0xff, 0xff00, 0xff_0000, 0xff00_0000]),
                    87 | 91 => Kept::Masks(32, [0xff_0000, 0xff00, 0xff, 0xff00_0000]),
                    71 | 72 => Kept::Blocks(1),
                    74 | 75 => Kept::Blocks(3),
                    77 | 78 => Kept::Blocks(5),
                    _ => return Err(other()),
                }
            }
            _ => return Err(other()),
        }
    } else {
        // Without the flag the alpha's bits mean nothing.
        let alpha = if flags & 3 != 0 { masks[3] } else { 0 };
        // Greys have the red mask alone.
        let rgb = if flags & 0x2_0000 != 0 {
            [masks[0]; 3]
        } else {
            [masks[0], masks[1], masks[2]]
        };
        Kept::Masks(bits, [rgb[0], rgb[1], rgb[2], alpha])
    };
    let rgba = match kept {
        Kept::Blocks(kind) => blocks(f, w, h, kind)?,
        Kept::Masks(bits @ (8 | 16 | 24 | 32), [r, g, b, a]) => {
            let step = bits as usize / 8;
            let data = f.take(w as usize * h as usize * step)?;
            let value = |p: &[u8]| p.iter().rev().fold(0u32, |n, b| n << 8 | u32::from(*b));
            data.chunks_exact(step)
                .map(value)
                .flat_map(|v| {
                    [
                        channel(v, r, 0),
                        channel(v, g, 0),
                        channel(v, b, 0),
                        channel(v, a, 255),
                    ]
                })
                .collect()
        }
        Kept::Masks(..) => return Err(other()),
    };
    Ok((w, h, rgba))
}

fn blocks(mut f: Bytes<'_>, w: u32, h: u32, kind: u8) -> Result<Vec<u8>, Error> {
    let (w, h) = (w as usize, h as usize);
    let mut out = vec![0; w * h * 4];
    for by in 0..h.div_ceil(4) {
        for bx in 0..w.div_ceil(4) {
            let alpha = if kind == 1 {
                None
            } else {
                Some(alphas(f.take(8)?, kind))
            };
            let px = colours(f.take(8)?, kind == 1);
            for (n, mut c) in px.into_iter().enumerate() {
                let (x, y) = (bx * 4 + n % 4, by * 4 + n / 4);
                if x < w && y < h {
                    if let Some(a) = &alpha {
                        c[3] = a[n];
                    }
                    let at = (y * w + x) * 4;
                    out[at..at + 4].copy_from_slice(&c);
                }
            }
        }
    }
    Ok(out)
}

/// The sixteen alphas of a DXT3 or DXT5 block.
fn alphas(b: &[u8], kind: u8) -> [u8; 16] {
    let bits = b.iter().rev().fold(0u64, |n, b| n << 8 | u64::from(*b));
    if kind == 3 {
        return std::array::from_fn(|n| (bits >> (4 * n) & 15) as u8 * 17);
    }
    let (a, z) = (u32::from(b[0]), u32::from(b[1]));
    let step = |k: u32| match k {
        0 => a,
        1 => z,
        k if a > z => ((8 - k) * a + (k - 1) * z) / 7,
        6 => 0,
        7 => 255,
        k => ((6 - k) * a + (k - 1) * z) / 5,
    };
    std::array::from_fn(|n| step((bits >> (16 + 3 * n) & 7) as u32) as u8)
}

/// The sixteen colours of a block. With `clear` the fourth of its colours
/// may be nothing at all, as in a DXT1.
fn colours(b: &[u8], clear: bool) -> [[u8; 4]; 16] {
    let (a, z) = (
        u16::from_le_bytes([b[0], b[1]]),
        u16::from_le_bytes([b[2], b[3]]),
    );
    let wide = |v: u16| {
        [
            channel(v.into(), 0xf800, 0),
            channel(v.into(), 0x07e0, 0),
            channel(v.into(), 0x001f, 0),
        ]
    };
    let (one, two) = (wide(a), wide(z));
    let mix = |x: u32, y: u32| {
        let c: [u8; 3] = std::array::from_fn(|n| {
            ((x * u32::from(one[n]) + y * u32::from(two[n])) / (x + y)) as u8
        });
        [c[0], c[1], c[2], 255]
    };
    let four = !clear || a > z;
    let ends = if four {
        [mix(2, 1), mix(1, 2)]
    } else {
        [mix(1, 1), [0; 4]]
    };
    let all = [mix(1, 0), mix(0, 1), ends[0], ends[1]];
    let bits = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
    std::array::from_fn(|n| all[(bits >> (2 * n) & 3) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    fn tga_head(kind: u8, w: u16, h: u16, bits: u8, about: u8) -> Vec<u8> {
        let mut f = vec![0, 0, kind, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        f.extend(w.to_le_bytes());
        f.extend(h.to_le_bytes());
        f.extend([bits, about]);
        f
    }

    #[test]
    fn a_targa_is_read_from_the_foot_up_or_the_top_down() {
        let two = [0, 0, 255, 255, 0, 0];
        for (about, want) in [(0, [BLUE, RED]), (0x20, [RED, BLUE])] {
            let mut f = tga_head(2, 1, 2, 24, about);
            f.extend(two);
            assert_eq!(decode_picture(&f).unwrap(), (1, 2, want.concat()));
        }
    }

    #[test]
    fn a_packed_targa_with_no_alpha_is_whole() {
        let mut f = tga_head(10, 3, 1, 32, 0x20);
        // Two of red, then one blue as it is.
        f.extend([0x81, 0, 0, 255, 0, 0x00, 255, 0, 0, 0]);
        assert_eq!(
            decode_picture(&f).unwrap(),
            (3, 1, [RED, RED, BLUE].concat())
        );
        f.truncate(20);
        assert!(decode_picture(&f).is_err(), "cut short");
    }

    #[test]
    fn a_psd_is_its_flat_copy() {
        let head = |channels: u16| {
            let mut f = b"8BPS\0\x01\0\0\0\0\0\0".to_vec();
            f.extend(channels.to_be_bytes());
            f.extend([1u32, 4].map(u32::to_be_bytes).concat());
            f.extend([0, 8, 0, 3]);
            // No palette, no settings, and three bytes of layers.
            f.extend([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, 9, 9, 9]);
            f
        };
        let mut raw = head(4);
        raw.extend([0, 0]);
        raw.extend([[1; 4], [2; 4], [3; 4], [4; 4]].concat());
        assert_eq!(
            decode_picture(&raw).unwrap(),
            (4, 1, [[1, 2, 3, 4]; 4].concat())
        );
        let mut packed = head(3);
        packed.extend([0, 1, 0, 2, 0, 2, 0, 5]);
        packed.extend([253, 7, 253, 8, 3, 1, 2, 3, 4]);
        let want = [1, 2, 3, 4].map(|b| [7, 8, b, 255]);
        assert_eq!(decode_picture(&packed).unwrap(), (4, 1, want.concat()));
    }

    fn dds_head(w: u32, h: u32, flags: u32, code: &[u8; 4], bits: u32, masks: [u32; 4]) -> Vec<u8> {
        let mut f = b"DDS ".to_vec();
        f.extend([124, 0, h, w].map(u32::to_le_bytes).concat());
        f.extend([0; 60]);
        f.extend(flags.to_le_bytes());
        f.extend(code);
        f.extend(bits.to_le_bytes());
        f.extend(masks.map(u32::to_le_bytes).concat());
        f.extend([0; 20]);
        assert_eq!(f.len(), 128);
        f
    }

    #[test]
    fn a_dds_is_read_in_blocks_or_by_its_bits() {
        let mut f = dds_head(
            2,
            2,
            0x41,
            &[0; 4],
            32,
            [0xff_0000, 0xff00, 0xff, 0xff00_0000],
        );
        f.extend(
            [
                [0, 0, 255, 255],
                [255, 0, 0, 255],
                [0, 0, 255, 128],
                [0, 0, 0, 0],
            ]
            .concat(),
        );
        let want = [RED, BLUE, [255, 0, 0, 128], [0; 4]];
        assert_eq!(decode_picture(&f).unwrap(), (2, 2, want.concat()));

        // Red and blue ends: the first four are red, blue and the two between.
        let block = [0x00, 0xf8, 0x1f, 0x00, 0b1110_0100, 0, 0, 0];
        let mut f = dds_head(4, 1, 4, b"DXT1", 0, [0; 4]);
        f.extend(block);
        let (.., px) = decode_picture(&f).unwrap();
        assert_eq!(
            px,
            [RED, BLUE, [170, 0, 85, 255], [85, 0, 170, 255]].concat()
        );

        // Six alphas between the ends, nothing and everything.
        let mut f = dds_head(4, 1, 4, b"DXT5", 0, [0; 4]);
        f.extend([0, 100, 0b1000_1000, 0b0000_1111, 0, 0, 0, 0]);
        f.extend(block);
        let (.., px) = decode_picture(&f).unwrap();
        assert_eq!([3, 7, 11, 15].map(|n| px[n]), [0, 100, 0, 255]);
    }

    #[test]
    fn what_is_no_picture_says_so() {
        assert!(
            decode_picture(b"hello, this is a letter")
                .unwrap_err()
                .to_string()
                .contains("not a PNG")
        );
        assert!(decode_picture(&[]).is_err());
    }
}
