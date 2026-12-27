//! The letters the text tool writes: Studio's own, drawn at any size.

use ab_glyph::{Font, FontRef, Point, PxScale, ScaleFont};
use bitmap_edit::{Glyph, GlyphSource};

pub(super) struct Inter(FontRef<'static>);

impl Inter {
    pub(super) fn new() -> Result<Self, String> {
        FontRef::try_from_slice(crate::theme::INTER_REGULAR).map(Self).map_err(|e| e.to_string())
    }
}

impl GlyphSource for Inter {
    fn glyph(&self, c: char, size: f32) -> Option<Glyph> {
        let id = self.0.glyph_id(c);
        if id.0 == 0 {
            return None;
        }
        let scale = PxScale::from(size);
        let advance = self.0.as_scaled(scale).h_advance(id);
        let Some(outline) = self.0.outline_glyph(id.with_scale_and_position(scale, Point::default())) else {
            return Some(Glyph { advance, ..Glyph::default() });
        };
        let b = outline.px_bounds();
        let (width, height) = (b.width().ceil() as u32, b.height().ceil() as u32);
        let mut cover = vec![0; (width * height) as usize];
        outline.draw(|x, y, c| {
            if let Some(p) = cover.get_mut((y * width + x) as usize).filter(|_| x < width) {
                *p = (c * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        });
        Some(Glyph { left: b.min.x.floor() as i32, top: b.min.y.floor() as i32, width, height, cover, advance })
    }

    fn line_height(&self, size: f32) -> f32 {
        let font = self.0.as_scaled(PxScale::from(size));
        font.height() + font.line_gap()
    }

    fn kern(&self, before: char, after: char, size: f32) -> f32 {
        self.0.as_scaled(PxScale::from(size)).kern(self.0.glyph_id(before), self.0.glyph_id(after))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_stand_on_the_line_and_a_space_only_goes_on() {
        let inter = Inter::new().unwrap();
        let h = inter.glyph('H', 32.0).unwrap();
        assert!(h.top < 0 && h.top + h.height as i32 <= 1, "{h:?}");
        assert!(h.cover.iter().any(|c| *c == 255));
        let space = inter.glyph(' ', 32.0).unwrap();
        assert!(space.cover.is_empty() && space.advance > 4.0);
        assert!(inter.glyph('\u{e000}', 32.0).is_none());
        assert!(inter.line_height(32.0) > 32.0 * 0.9);
    }
}
