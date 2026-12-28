//! Package button art. Keep the final filler code point free for readers
//! that compare against the font's missing-glyph record.
use super::{BUTTON_UNITS, Font, Icon, Replacement, units_free};
use crate::{MAX_GLYPH_BYTES, MAX_GLYPH_EDGE};

pub const PICTURE_UNITS: std::ops::Range<u16> = 0xe300..0xe3ff;

/// Fit straight RGBA8 to the button's height, preserving the aspect ratio.
/// Average the covered area in premultiplied colour so transparent borders
/// cannot tint the tiny glyph. The font stores straight ARGB4444.
pub fn picture(rgba: &[u8], width: u32, height: u32, cell_height: u16) -> Option<Icon> {
    let (w, h) = (u64::from(width), u64::from(height));
    if w == 0 || h == 0 || w.max(h) > u64::from(u16::MAX)
        || w * h * 4 != rgba.len() as u64 || cell_height == 0
    {
        return None;
    }
    let edge = u64::from(MAX_GLYPH_EDGE);
    // A literal costs three bytes. Even a noisy, wide photograph must
    // fit the glyph stream, so reduce height and width together if needed.
    let mut oh = u64::from(cell_height).min(edge).min((edge * h / w).max(1));
    let width_at = |rows: u64| ((w * rows + h / 2) / h).clamp(1, edge);
    while width_at(oh) * oh * 3 > u64::from(MAX_GLYPH_BYTES) {
        oh -= 1;
    }
    let ow = width_at(oh);
    let mut pixels = Vec::with_capacity((ow * oh) as usize);
    // Integer coordinates in units of 1/ow by 1/oh of a source pixel.
    for y in 0..oh {
        let (top, bottom) = (y * h, (y + 1) * h);
        for x in 0..ow {
            let (left, right) = (x * w, (x + 1) * w);
            let mut rgb = [0u64; 3];
            let mut alpha = 0;
            for sy in top / oh..bottom.div_ceil(oh) {
                let dy = bottom.min((sy + 1) * oh) - top.max(sy * oh);
                for sx in left / ow..right.div_ceil(ow) {
                    let dx = right.min((sx + 1) * ow) - left.max(sx * ow);
                    let at = ((sy * w + sx) * 4) as usize;
                    let a = u64::from(rgba[at + 3]) * dx * dy;
                    alpha += a;
                    for k in 0..3 {
                        rgb[k] += u64::from(rgba[at + k]) * a;
                    }
                }
            }
            let nibble = |v: u64, weight: u64| ((v + weight * 17 / 2) / (weight * 17)) as u16;
            let a = nibble(alpha, w * h);
            pixels.push(if a == 0 {
                0x0fff
            } else {
                (a << 12) | (nibble(rgb[0], alpha) << 8)
                    | (nibble(rgb[1], alpha) << 4) | nibble(rgb[2], alpha)
            });
        }
    }
    pixels.iter().any(|p| p >> 12 != 0).then_some(Icon {
        width: ow as u16,
        height: oh as u16,
        pixels,
    })
}

/// Check the slot on the original font before any patch changes the filler
/// tail. A malformed or oversized picture must not break the other aliases.
pub fn picture_replacement(
    font: &Font<'_>,
    button: usize,
    unit: u16,
    draw: impl FnOnce(u16) -> Option<Icon>,
) -> Option<Replacement> {
    if !PICTURE_UNITS.contains(&unit) || !units_free(font, std::iter::once(unit)) {
        return None;
    }
    let index = font.glyph_index(BUTTON_UNITS.get(button)?.0);
    let record = font.record(index).ok()?;
    if index == 0 || record.width == 0 || record.height == 0 {
        return None;
    }
    let icon = draw(record.height)?;
    if !(1..=MAX_GLYPH_EDGE).contains(&icon.width)
        || !(1..=record.height).contains(&icon.height)
        || icon.pixels.len() != usize::from(icon.width) * usize::from(icon.height)
        || crate::encode::encode_pixels(&icon.pixels).len() > usize::from(MAX_GLYPH_BYTES)
    {
        return None;
    }
    let inset = ((record.height - icon.height) / 2) as i16;
    Some(Replacement {
        unit,
        width: icon.width,
        height: icon.height,
        advance: icon.width as i16,
        x_offset: record.x_offset,
        y_offset: Some(record.y_offset.checked_sub(inset)?),
        pixels: icon.pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picture_preserves_colour_at_transparent_edges() {
        let rgba = [255, 0, 0, 255, 0, 255, 0, 0].repeat(2);
        let icon = picture(&rgba, 2, 2, 1).unwrap();
        assert_eq!(icon.pixels, [0x8f00]);
        assert!(picture(&[0; 4], 1, 1, 18).is_none());
        assert!(picture(&[0; 3], 1, 1, 18).is_none());
        assert!(picture(&rgba, u32::MAX, u32::MAX, 18).is_none());
        let wide = picture(&[255; 512 * 32 * 4], 512, 32, 18).unwrap();
        assert_eq!((wide.width, wide.height), (128, 8));
    }
}
