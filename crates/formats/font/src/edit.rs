//! Edits of a font file past a glyph's pixels (`docs/formats/font/fonts.md`,
//! "Editing"): the kerning table, a unit's metrics, and the italic shear
//! of a glyph or of a run of units. Each takes the font's bytes and returns
//! new bytes that [`Font::parse`] and [`Font::validate`] accept whenever the
//! input did; nothing is changed in place.
//!
//! The italic is a horizontal shear about the glyph's baseline: a row `d`
//! pixels above the baseline moves `slant * d` pixels right, a row below it
//! moves left, so the baseline row stays where it was. The bitmap widens to
//! hold the moved rows, its `x_offset` takes the left edge's move, and the
//! advance gives it back so the pen steps as before.
use std::collections::HashSet;

use crate::encode::quantize_alpha;
use crate::patch::{Replacement, apply};
use crate::{
    CHARMAP_ENTRIES, Error, Font, HEADER_OFFSET, KernPair, MAX_GLYPH_EDGE, MAX_KERN_PAIRS,
    RECORD_LEN, RECORDS_OFFSET, Result,
};

/// A glyph's placement on the pen ([`crate::GlyphRecord`]'s three fields).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Metrics {
    pub advance: i16,
    pub x_offset: i16,
    pub y_offset: i16,
}

fn put16(f: &mut [u8], o: usize, v: u16) {
    f[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
fn put32(f: &mut [u8], o: usize, v: u32) {
    f[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

/// The font with `pairs` as its whole kerning table: the header's count,
/// its pair slots (the unused ones zeroed) and the bit set of first units
/// (`0x1a4`) the engine checks before it looks a pair up (`0x122570`).
///
/// Refused: more than 96 pairs, a unit of 0 (the engine never kerns it) or
/// the same pair twice.
pub fn set_kerning(data: &[u8], pairs: &[KernPair]) -> Result<Vec<u8>> {
    Font::parse(data)?;
    if pairs.len() > MAX_KERN_PAIRS {
        return Err(Error::Invalid("more than 96 kerning pairs"));
    }
    let mut seen = HashSet::new();
    for p in pairs {
        if p.first == 0 || p.second == 0 {
            return Err(Error::Invalid("a kerning pair names unit 0"));
        }
        if !seen.insert((p.first, p.second)) {
            return Err(Error::Invalid("a kerning pair is listed twice"));
        }
    }
    let mut out = data.to_vec();
    let h = HEADER_OFFSET;
    put32(&mut out, h + 0x20, pairs.len() as u32);
    for i in 0..MAX_KERN_PAIRS {
        let o = h + 0x24 + i * 4;
        match pairs.get(i) {
            Some(p) => {
                out[o] = p.first;
                out[o + 1] = p.second;
                put16(&mut out, o + 2, p.amount as u16);
            }
            None => out[o..o + 4].fill(0),
        }
    }
    let mut bits = [0u32; 8];
    for p in pairs {
        bits[usize::from(p.first >> 5)] |= 1 << (p.first & 31);
    }
    for (i, w) in bits.iter().enumerate() {
        put32(&mut out, h + 0x1a4 + i * 4, *w);
    }
    Ok(out)
}

/// How many character-map entries point at record `index`.
pub fn users(font: &Font<'_>, index: u32) -> usize {
    (0..CHARMAP_ENTRIES)
        .filter(|u| font.glyph_index(*u as u16) == index)
        .count()
}

/// The font with `unit` placed by `m`.
///
/// A unit that owns its record (not record 0, no other unit maps to it) has
/// the record's three fields rewritten in place. A unit that shares its
/// record gets a record of its own with the same pixels ([`apply`]), so
/// the units it shared with keep theirs. Refused: a shared record without
/// pixels (record 0, the blank most fonts map the space and unmapped units
/// to), which has nothing to copy: draw the glyph first.
pub fn set_metrics(data: &[u8], unit: u16, m: Metrics) -> Result<Vec<u8>> {
    let font = Font::parse(data)?;
    let index = font.glyph_index(unit);
    if index != 0 && users(&font, index) == 1 {
        font.record(index)?;
        let mut out = data.to_vec();
        let o = RECORDS_OFFSET + index as usize * RECORD_LEN;
        put16(&mut out, o, m.advance as u16);
        put16(&mut out, o + 8, m.x_offset as u16);
        put16(&mut out, o + 10, m.y_offset as u16);
        return Ok(out);
    }
    let g = font.glyph(unit)?;
    if g.pixels.is_empty() {
        return Err(Error::Invalid(
            "the unit shares a record without pixels: give it a bitmap first",
        ));
    }
    apply(
        data,
        &[Replacement {
            unit,
            width: g.record.width,
            height: g.record.height,
            advance: m.advance,
            x_offset: m.x_offset,
            y_offset: Some(m.y_offset),
            pixels: g.pixels,
        }],
    )
}

/// A sheared bitmap ([`shear`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sheared {
    pub width: u16,
    pub height: u16,
    /// Added to the glyph's `x_offset` (and taken from its advance).
    pub x_shift: i16,
    /// ARGB4444, row-major, `width * height`.
    pub pixels: Vec<u16>,
}

/// Shear ARGB4444 `pixels` (`width` by `height`, row-major) by `slant`
/// pixels right per pixel up, about the row `baseline` (the glyph's
/// `y_offset`: its top row is drawn that many rows above the baseline).
///
/// Each output pixel takes the coverage of the source span it covers
/// (linear between the two source pixels it straddles), snapped to the
/// alphas a run byte carries ([`quantize_alpha`]); its colour is the more
/// covering source pixel's. A slant of 0 returns the input. Refused: a
/// slant that is not finite or above 2, or a result wider than 128.
pub fn shear(width: u16, height: u16, pixels: &[u16], baseline: i32, slant: f32) -> Result<Sheared> {
    let (w, h) = (usize::from(width), usize::from(height));
    if pixels.len() != w * h {
        return Err(Error::Invalid("pixel count is not width * height"));
    }
    if !slant.is_finite() || slant.abs() > 2.0 {
        return Err(Error::Invalid("slant must be a number from -2 to 2"));
    }
    if slant == 0.0 || w == 0 || h == 0 {
        return Ok(Sheared { width, height, x_shift: 0, pixels: pixels.to_vec() });
    }
    let shift = |y: usize| slant * (baseline as f32 - (y as f32 + 0.5));
    let (a, b) = (shift(0), shift(h - 1));
    let lo = a.min(b).floor() as i32;
    let hi = a.max(b).ceil() as i32;
    let nw = w + (hi - lo) as usize;
    if nw > usize::from(MAX_GLYPH_EDGE) {
        return Err(Error::Invalid("the sheared glyph is wider than 128 pixels"));
    }
    let src = |x: i64, y: usize| -> (f32, u16) {
        if x < 0 || x >= w as i64 {
            return (0.0, 0xfff);
        }
        let p = pixels[y * w + x as usize];
        (f32::from(p >> 12), p & 0xfff)
    };
    let mut out = vec![0u16; nw * h];
    for y in 0..h {
        let s = shift(y);
        for ox in 0..nw {
            // The output pixel [ox, ox + 1) is the source span [t, t + 1).
            let t = ox as f32 + lo as f32 - s;
            let x0 = t.floor();
            let f = t - x0;
            let (a0, c0) = src(x0 as i64, y);
            let (a1, c1) = src(x0 as i64 + 1, y);
            let alpha = a0 * (1.0 - f) + a1 * f;
            let a4 = quantize_alpha((alpha.round() as u16).min(15));
            let colour = if a0 * (1.0 - f) >= a1 * f { c0 } else { c1 };
            out[y * nw + ox] = a4 << 12 | colour;
        }
    }
    Ok(Sheared {
        width: nw as u16,
        height,
        x_shift: lo as i16,
        pixels: out,
    })
}

/// The font with every unit of `units` that has pixels sheared by `slant`
/// ([`shear`]), each keeping its pen step. Units without pixels (the
/// space) are left as they are. Returns the new bytes and how many units
/// were sheared.
pub fn italic(data: &[u8], units: &[u16], slant: f32) -> Result<(Vec<u8>, usize)> {
    let font = Font::parse(data)?;
    let mut seen = HashSet::new();
    let mut reps = Vec::new();
    for &u in units {
        if !seen.insert(u) || !font.has_glyph(u) {
            continue;
        }
        let g = font.glyph(u)?;
        if g.pixels.is_empty() {
            continue;
        }
        let r = g.record;
        let s = shear(r.width, r.height, &g.pixels, i32::from(r.y_offset), slant)?;
        reps.push(Replacement {
            unit: u,
            width: s.width,
            height: s.height,
            advance: r.advance - s.x_shift,
            x_offset: r.x_offset + s.x_shift,
            y_offset: Some(r.y_offset),
            pixels: s.pixels,
        });
    }
    let n = reps.len();
    Ok((apply(data, &reps)?, n))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{G, build, solid};

    fn font() -> Vec<u8> {
        build(
            10,
            3,
            1,
            &[
                G { unit: 0x20, advance: 4, x_offset: 0, y_offset: 10, width: 0, height: 0, data: vec![] },
                solid(u16::from(b'A'), 3, 0),
                solid(u16::from(b'B'), 3, 1),
            ],
            &[(b'A', b'B', -1)],
        )
    }

    #[test]
    fn kerning_is_replaced_with_its_bit_set() {
        let f = font();
        let pairs = [
            KernPair { first: b'B', second: b'A', amount: 2 },
            KernPair { first: b'A', second: b'A', amount: -3 },
        ];
        let out = set_kerning(&f, &pairs).unwrap();
        let k = Font::parse(&out).unwrap();
        assert_eq!(k.header.kerning, pairs.to_vec());
        assert_eq!(k.kerning(u16::from(b'B'), u16::from(b'A')), 2);
        assert_eq!(k.kerning(u16::from(b'A'), u16::from(b'A')), -3);
        // The old pair is gone.
        assert_eq!(k.kerning(u16::from(b'A'), u16::from(b'B')), 0);
        k.validate().unwrap();
        // Emptying the table clears the bit set too.
        let none = set_kerning(&out, &[]).unwrap();
        assert_eq!(Font::parse(&none).unwrap().header.kern_first, [0; 8]);
    }

    #[test]
    fn kerning_refuses_too_many_zero_units_and_repeats() {
        let f = font();
        let many: Vec<KernPair> = (1..=97u8).map(|i| KernPair { first: i, second: 1, amount: 1 }).collect();
        assert!(set_kerning(&f, &many).is_err());
        assert!(set_kerning(&f, &[KernPair { first: 0, second: 1, amount: 1 }]).is_err());
        let p = KernPair { first: 1, second: 2, amount: 1 };
        assert!(set_kerning(&f, &[p, p]).is_err());
    }

    #[test]
    fn an_owned_record_takes_metrics_in_place() {
        let f = font();
        let m = Metrics { advance: 7, x_offset: -1, y_offset: 4 };
        let out = set_metrics(&f, u16::from(b'A'), m).unwrap();
        assert_eq!(out.len(), f.len(), "nothing appended");
        let k = Font::parse(&out).unwrap();
        let r = k.glyph(u16::from(b'A')).unwrap().record;
        assert_eq!((r.advance, r.x_offset, r.y_offset), (7, -1, 4));
        k.validate().unwrap();
    }

    #[test]
    fn a_shared_record_is_split_and_a_blank_one_refused() {
        let mut f = font();
        // 'C' shares 'A''s record.
        let o = crate::CHARMAP_OFFSET + usize::from(b'C') * 4;
        f[o..o + 4].copy_from_slice(&1u32.to_le_bytes());
        let m = Metrics { advance: 9, x_offset: 0, y_offset: 1 };
        let out = set_metrics(&f, u16::from(b'C'), m).unwrap();
        let k = Font::parse(&out).unwrap();
        assert_eq!(k.glyph(u16::from(b'C')).unwrap().record.advance, 9);
        assert_eq!(k.glyph(u16::from(b'A')).unwrap().record.advance, 3, "A keeps its own");
        // Record 0 (the space here) has no pixels to copy.
        assert!(set_metrics(&f, 0x20, m).is_err());
    }

    #[test]
    fn shear_moves_rows_above_the_baseline_right_and_keeps_the_baseline() {
        // A 1-wide, 4-tall bar, its baseline under the last row.
        let px = vec![0xffffu16; 4];
        let s = shear(1, 4, &px, 4, 0.5).unwrap();
        assert_eq!(s.x_shift, 0);
        assert_eq!(s.height, 4);
        assert!(s.width > 1);
        let w = usize::from(s.width);
        // The bottom row (half a row above the baseline) barely moves; the
        // top row's ink sits right of the bottom row's.
        let ink = |y: usize| -> f32 {
            let row = &s.pixels[y * w..(y + 1) * w];
            let total: f32 = row.iter().map(|p| f32::from(p >> 12)).sum();
            row.iter().enumerate().map(|(x, p)| x as f32 * f32::from(p >> 12)).sum::<f32>() / total
        };
        assert!(ink(0) > ink(3) + 1.0, "top {} bottom {}", ink(0), ink(3));
        // Coverage is kept within the run levels' rounding.
        let sum = |y: usize| s.pixels[y * w..(y + 1) * w].iter().map(|p| u32::from(p >> 12)).sum::<u32>();
        for y in 0..4 {
            assert!((14..=17).contains(&sum(y)), "row {y}: {}", sum(y));
        }
    }

    #[test]
    fn rows_below_the_baseline_move_left() {
        let px = vec![0xffffu16; 4];
        // Baseline at row 2: rows 2 and 3 hang below it.
        let s = shear(1, 4, &px, 2, 1.0).unwrap();
        assert!(s.x_shift < 0);
    }

    #[test]
    fn zero_slant_is_the_input_and_a_wild_one_refused() {
        let px = vec![0xffffu16; 6];
        let s = shear(2, 3, &px, 3, 0.0).unwrap();
        assert_eq!((s.width, s.x_shift, s.pixels.clone()), (2, 0, px.clone()));
        assert!(shear(2, 3, &px, 3, f32::NAN).is_err());
        assert!(shear(2, 3, &px, 3, 3.0).is_err());
        assert!(shear(2, 3, &px[..5], 3, 0.2).is_err());
    }

    #[test]
    fn italic_shears_units_and_keeps_the_pen() {
        let f = font();
        let (out, n) = italic(&f, &[0x20, u16::from(b'A'), u16::from(b'B')], 0.5).unwrap();
        assert_eq!(n, 2, "the space has no pixels");
        let k = Font::parse(&out).unwrap();
        k.validate().unwrap();
        for (u, old) in [(b'A', (3, 0)), (b'B', (3, 1))] {
            let r = k.glyph(u16::from(u)).unwrap().record;
            assert_eq!(r.x_offset + r.advance, old.0 + old.1, "pen step of {}", u as char);
            assert!(r.width > 2);
        }
    }
}
