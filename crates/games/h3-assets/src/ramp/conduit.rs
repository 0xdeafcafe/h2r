//! Halo 3's numeric HUD text as the ten sprites of a Halo 2 digit widget.
//! See `docs/games/h3/bitmaps.md`, "HUD digits".

use h1_assets::models::Converted;
use h3_map::bitmap::{Format, Level, Sprite};
use h3_map::font::{Glyph, Package};

use super::bitmap;
use crate::bitmaps::convert_with;
use crate::{Error, Result};

/// A decimal digit sheet. All metrics use Conduit-18's source pixels.
#[derive(Clone, Debug)]
pub struct DigitSheet {
    /// One Halo 2 image, sequence 0, sprites 0 through 9 in order.
    pub bitmap: Converted,
    /// Distance between consecutive pen positions.
    pub advance: f32,
    /// First row of ink across all digits, measured from the cell's top edge.
    pub ink_top: f32,
    /// Edge just below the last row of ink, in the same coordinates.
    pub ink_bottom: f32,
    /// Width of each sprite, excluding the texture gutter.
    pub width: f32,
    /// Height of each sprite, excluding the texture gutter.
    pub height: f32,
}

/// Pack the font package's HUD face into the sequence `tags::hud_digit` reads.
pub fn digits(package: &Package) -> Result<DigitSheet> {
    let face = package.face(8)?;
    let glyphs = (b'0'..=b'9')
        .map(|unit| face.glyph(u16::from(unit)))
        .collect::<h3_map::Result<Vec<_>>>()?;
    pack(&glyphs)
}

fn pack(glyphs: &[Glyph]) -> Result<DigitSheet> {
    if glyphs.len() != 10 {
        return Err(Error::Invalid(format!(
            "Conduit-18: expected ten digits, got {}",
            glyphs.len()
        )));
    }
    // Conduit's recorded advance starts at the glyph's left bearing.
    let step = |g: &Glyph| i32::from(g.record.x_offset) + i32::from(g.record.advance);
    let advance = step(&glyphs[0]);
    let height = u32::from(glyphs[0].record.height);
    let baseline = glyphs[0].record.y_offset;
    if advance <= 0 || height == 0 {
        return Err(Error::Invalid(format!(
            "Conduit-18: invalid {advance}x{height} digit cell"
        )));
    }
    let width = advance as u32;
    // Keep UVs exact when the HUD walk multiplies by the image size and
    // rounds corners. A transparent texel on each edge isolates bilinear taps.
    let stride = width + 2;
    let w = (stride * 10).next_power_of_two();
    let h = (height + 2).next_power_of_two();
    if w > 4096 || h > 4096 {
        return Err(Error::Invalid(format!("Conduit-18: {w}x{h} digit image")));
    }
    let mut sheet = bitmap(w, h);
    let sequence = &mut sheet.sequences[0];
    sequence.name = "digits".into();
    // As in ramp::baked, straight alpha and B,G,R,A storage. Both text
    // outputs select chgd highlight (#5da9ff). Keep the colour in the
    // gutter too so filtering changes only the coverage.
    let mut data = [0xffu8, 0xa9, 0x5d, 0].repeat((w * h) as usize);
    let (mut ink_top, mut ink_bottom) = (height, 0);
    for (digit, glyph) in glyphs.iter().enumerate() {
        let r = &glyph.record;
        if step(glyph) != advance
            || r.x_offset < 0
            || r.width == 0
            || i32::from(r.x_offset) + i32::from(r.width) > advance
            || r.y_offset != baseline
            || u32::from(r.height) != height
            || glyph.pixels.len() != usize::from(r.width) * usize::from(r.height)
        {
            return Err(Error::Invalid(format!(
                "Conduit-18: digit {digit} does not fit its cell"
            )));
        }
        let left = digit as u32 * stride + 1;
        let mut drawn = false;
        for (y, row) in glyph.pixels.chunks_exact(usize::from(r.width)).enumerate() {
            let start = (y as u32 + 1) * w + left + r.x_offset as u32;
            for (x, pixel) in row.iter().enumerate() {
                let alpha = (pixel >> 12) as u8 * 17;
                if alpha != 0 {
                    data[(start as usize + x) * 4 + 3] = alpha;
                    ink_top = ink_top.min(y as u32);
                    ink_bottom = ink_bottom.max(y as u32 + 1);
                    drawn = true;
                }
            }
        }
        if !drawn {
            return Err(Error::Invalid(format!("Conduit-18: digit {digit} is blank")));
        }
        sequence.sprites.push(Sprite {
            image: 0,
            bounds: [
                left as f32 / w as f32,
                (left + width) as f32 / w as f32,
                1.0 / h as f32,
                (1 + height) as f32 / h as f32,
            ],
            registration: [0.0; 2],
        });
    }
    let level = Level {
        level: 0,
        face: 0,
        width: w,
        height: h,
        format: Format::A8R8G8B8,
        data,
    };
    let (bitmap, _) = convert_with(&sheet, |_| Ok(vec![level.clone()]))?;
    Ok(DigitSheet {
        bitmap,
        advance: advance as f32,
        ink_top: ink_top as f32,
        ink_bottom: ink_bottom as f32,
        width: width as f32,
        height: height as f32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use h3_map::font::GlyphRecord;
    use map::build::{Block, FixupKind};
    use tags::records::BitmapSprite;
    use tags::wire::BinaryRecord;

    fn block(root: &Block, offset: u32, expected: u32) -> &Block {
        let fixup = root.fixups.iter().find(|f| f.offset == offset).unwrap();
        let FixupKind::Block { count, child } = &fixup.kind else {
            panic!("missing block")
        };
        assert_eq!(*count, expected);
        child
    }

    fn tiny_digits() -> Vec<Glyph> {
        (1..=10u16)
            .map(|a| Glyph {
                record: GlyphRecord {
                    advance: 1,
                    data_len: 0,
                    width: 1,
                    height: 4,
                    x_offset: 1,
                    y_offset: 3,
                    data_offset: 0,
                },
                pixels: vec![0x0fff, (a << 12) | 0xfff, 0xffff, 0x0fff],
            })
            .collect()
    }

    #[test]
    fn digit_sprites_keep_pen_bearing_alpha_and_transparent_gutters() {
        let d = pack(&tiny_digits()).unwrap();
        assert_eq!((d.advance, d.width, d.height), (2.0, 2.0, 4.0));
        assert_eq!((d.ink_top, d.ink_bottom), (1.0, 3.0));
        let seq = block(&d.bitmap.root, 0x3c, 1);
        let sprites = block(seq, 0x34, 10);
        assert_eq!(d.bitmap.raw.len(), 1);
        let pixels = gfx::swizzle::unswizzle(&d.bitmap.raw[0].0, 64, 8, 1, 4).unwrap();
        for digit in 0..10 {
            let record = &sprites.bytes[digit * BitmapSprite::SIZE..];
            assert_eq!(&record[..2], &[0, 0]);
            let bounds = [8, 12, 16, 20].map(|at| f32::from_le_bytes(record[at..at + 4].try_into().unwrap()));
            let x = digit * 4 + 1;
            assert_eq!(
                bounds,
                [x as f32 / 64.0, (x + 2) as f32 / 64.0, 1.0 / 8.0, 5.0 / 8.0]
            );
            let at = (2 * 64 + x + 1) * 4;
            assert_eq!(&pixels[at..at + 4], &[0xff, 0xa9, 0x5d, (digit as u8 + 1) * 17]);
            assert_eq!(pixels[at + 64 * 4 + 3], 255);
            for delta in [-2isize, -1, 1] {
                assert_eq!(pixels[at.checked_add_signed(delta * 4).unwrap() + 3], 0);
            }
        }
    }

    #[test]
    fn digit_sheet_rejects_incomplete_empty_and_misaligned_cells() {
        let mut g = tiny_digits();
        assert!(pack(&g[..9]).is_err());
        g[3].record.x_offset = -1;
        assert!(pack(&g).is_err());
        g[3].record.x_offset = 1;
        g[3].pixels.fill(0x0fff);
        assert!(pack(&g).is_err());
        g[3].pixels.pop();
        assert!(pack(&g).is_err());
    }

    #[test]
    #[ignore = "reads the Halo 3 disc ($H3_ISO)"]
    fn disc_conduit_digits_match_the_source_coverage() {
        let Some(path) = crate::tests::iso_path() else {
            eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
            return;
        };
        let package = Package::read(std::fs::File::open(path).unwrap()).unwrap();
        let d = digits(&package).unwrap();
        assert_eq!((d.advance, d.width, d.height), (12.0, 12.0, 26.0));
        assert_eq!((d.ink_top, d.ink_bottom), (3.0, 20.0));
        let pixels = gfx::swizzle::unswizzle(&d.bitmap.raw[0].0, 256, 32, 1, 4).unwrap();
        let sums = [1172, 767, 905, 900, 996, 970, 1118, 732, 1235, 1174];
        for (digit, sum) in sums.into_iter().enumerate() {
            let x = 1 + 14 * digit;
            let coverage: u32 = pixels
                .chunks_exact(256 * 4)
                .flat_map(|row| row[x * 4..(x + 12) * 4].chunks_exact(4))
                .map(|px| u32::from(px[3]))
                .sum();
            assert_eq!(coverage, sum * 17, "digit {digit}");
        }
    }
}
