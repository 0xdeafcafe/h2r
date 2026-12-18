//! Shapes menu labels from the same font records their overlay pages contain.
use std::collections::HashMap;
use std::sync::Arc;

use font::Font;
use frame_scene::OverlayGlyph;
use render_bridge::native_hud::ui_overlay::{BUTTON_GLYPHS, Justify, TextLayout, UiGlyph, UiText};

use super::map_glyphs::{self, Glyphs};
use crate::ui_kit::preview::text_layout;

pub(crate) struct MenuText {
    pub(crate) fonts: Arc<hud_edit::render::Fonts>,
    pub(crate) sprites: Option<Arc<Glyphs>>,
}

impl MenuText {
    fn shape_hud(
        &self,
        font: u16,
        units: &[u16],
        rect: [f32; 4],
        alignment: Justify,
        wrap: bool,
    ) -> Option<Vec<OverlayGlyph>> {
        let face = self.fonts.font(i16::try_from(font).ok()?)?;
        let laid = shape_label_wrap(
            &face, units, rect, alignment, true, &TextLayout::default(),
            &crate::icons::shown_unit_now, wrap, self.sprites.as_deref(), true,
        )?;
        Some(laid.into_iter().map(|g| g.glyph).collect())
    }
}

impl UiText for MenuText {
    fn shape(
        &self,
        font: u16,
        units: &[u16],
        rect: [f32; 4],
        alignment: Justify,
    ) -> Option<Vec<OverlayGlyph>> {
        let face = self.fonts.font(i16::try_from(font).ok()?)?;
        shape(&face, units, rect, alignment, false, &TextLayout::default(), &crate::icons::shown_unit_now)
    }

    fn shape_buttons(
        &self,
        font: u16,
        units: &[u16],
        rect: [f32; 4],
        alignment: Justify,
    ) -> Option<Vec<OverlayGlyph>> {
        self.shape_hud(font, units, rect, alignment, true)
    }

    fn shape_layout(
        &self,
        font: u16,
        units: &[u16],
        rect: [f32; 4],
        alignment: Justify,
        layout: &TextLayout,
    ) -> Option<Vec<UiGlyph>> {
        let face = self.fonts.font(i16::try_from(font).ok()?)?;
        shape_label(&face, units, rect, alignment, true, layout, &crate::icons::shown_unit_now)
    }

    fn shape_unwrapped(
        &self,
        font: u16,
        units: &[u16],
        rect: [f32; 4],
        alignment: Justify,
    ) -> Option<Vec<OverlayGlyph>> {
        self.shape_hud(font, units, rect, alignment, false)
    }

    fn unlaid(&self, font: u16, units: &[u16], rect: [f32; 4], layout: &TextLayout) -> &'static str {
        let Some(face) = i16::try_from(font).ok().and_then(|f| self.fonts.font(f)) else {
            return "no_font";
        };
        unlaid(&face, units, rect, true, layout)
    }

    fn glyph(&self, font: u16, unit: u16) -> Option<u32> {
        let face = self.fonts.font(i16::try_from(font).ok()?)?;
        if self.sprites.as_ref().is_some_and(|m| m.contains_key(&unit)) {
            return Some(map_glyphs::index(unit));
        }
        Some(face.glyph_index(crate::icons::shown_unit_now(unit)))
    }
}

fn shape(
    font: &Font<'_>,
    units: &[u16],
    rect: [f32; 4],
    alignment: Justify,
    buttons: bool,
    layout: &TextLayout,
    shown: &dyn Fn(u16) -> u16,
) -> Option<Vec<OverlayGlyph>> {
    Some(shape_label(font, units, rect, alignment, buttons, layout, shown)?
        .into_iter().map(|g| g.glyph).collect())
}

/// The line renderer `0x0013f0e0` over one font: the scanner's
/// characters (basic Latin and alphabetic European text), its line
/// separator in its CRLF spelling too, tabs and the alignment units
/// (`text_layout::segments`); inline markup (`|`, `0x0013fbd0`) and other
/// controls are not laid out. The Clanker gear is a character from the
/// glyph kit. With `buttons`, a button glyph is a
/// character too: the scanner takes it as any other (`0x0013f5a0`: type
/// 4).
///
/// Every metric is times the layout's scale (`0x0013ef40`, `0x0013f700`):
/// a glyph's place is the pen plus its x offset and kerning, its top the
/// baseline less its y offset, its quad its size times the scale
/// (`0x0001f3a0`), and the pen moves on by its advance, x offset and
/// kerning. Row `n`'s baseline is the rectangle's top plus `n` line
/// heights and the ascent, times the scale; a row is drawn while the
/// rectangle's bottom is below it (`0x0013f331`).
fn shape_label(
    font: &Font<'_>,
    units: &[u16],
    rect: [f32; 4],
    alignment: Justify,
    buttons: bool,
    layout: &TextLayout,
    shown: &dyn Fn(u16) -> u16,
) -> Option<Vec<UiGlyph>> {
    shape_label_wrap(font, units, rect, alignment, buttons, layout, shown, true, None, false)
}

/// What stops a label before its glyph metrics are read. The font's
/// pictures (swatches, medals) are characters too, drawn as they are: no
/// active-device replacement.
///
/// With `scanner` (the string draw `0x0001f070`, and the HUD text that
/// draws through it) every unit is a character, as the line scanner
/// `0x0013f5a0` takes it: only the end (0), a tab (9), a line feed (10,
/// skipped), a return (13) and the alignment units (`0xe405`..`0xe407`)
/// are its own, and any other unit draws the glyph the font's character
/// map gives it (record 0, the font's stand-in, for a unit it lacks).
#[allow(clippy::too_many_arguments)]
fn unlaid_before_metrics(
    font: &Font<'_>,
    units: &[u16],
    rect: [f32; 4],
    buttons: bool,
    layout: &TextLayout,
    sprites: Option<&Glyphs>,
    scanner: bool,
) -> Option<&'static str> {
    let button = |u: &u16| buttons && BUTTON_GLYPHS.contains(u);
    let icon = |u: &u16| buttons && scene_extract::ui::is_icon(*u);
    // Beyond the scanner's E4xx controls, private pictures can come
    // from a map or from a kit that patched the served font itself.
    let picture = |u: &u16| {
        sprites.is_some_and(|m| m.contains_key(u))
            || (buttons && (0xe500..=0xf8ff).contains(u) && font.has_glyph(*u))
    };
    let laid = |u: &u16| {
        matches!(*u, 9 | 10 | 13 | 32..=123 | 125..=126 | 0x00a0..=0x052f | 0xe405..=0xe407 | font::gear::GEAR)
    };
    if font.header.unknown[0] != 0 {
        Some("font_header")
    } else if !scanner && !units.iter().all(|u| laid(u) || button(u) || icon(u) || picture(u)) {
        Some("text_unit")
    } else if !rect.iter().all(|v| v.is_finite() && v.fract() == 0.0 && v.abs() < 65536.0) || !layout.scale.is_finite() {
        Some("rect")
    } else {
        None
    }
}

/// Why [`shape_label`] gave `None`, as a `scene_extract::ui::UNLAID` name.
fn unlaid(font: &Font<'_>, units: &[u16], rect: [f32; 4], buttons: bool, layout: &TextLayout) -> &'static str {
    unlaid_before_metrics(font, units, rect, buttons, layout, None, false).unwrap_or("metrics")
}

/// [`shape_label`] with the font state's wrap bit: clear, a line never
/// breaks (`text_layout::Frame::wrap`).
#[allow(clippy::too_many_arguments)]
fn shape_label_wrap(
    font: &Font<'_>,
    units: &[u16],
    rect: [f32; 4],
    alignment: Justify,
    buttons: bool,
    layout: &TextLayout,
    shown: &dyn Fn(u16) -> u16,
    wrap: bool,
    sprites: Option<&Glyphs>,
    scanner: bool,
) -> Option<Vec<UiGlyph>> {
    let button = |u: &u16| buttons && BUTTON_GLYPHS.contains(u);
    if unlaid_before_metrics(font, units, rect, buttons, layout, sprites, scanner).is_some() {
        return None;
    }
    let [left, top, right, bottom] = rect;
    // The scanner uses the string's code unit for colour (`0x0013f9c2`).
    // Metrics and texture come from the unit the active device shows.
    let string = String::from_utf16(units).ok()?;
    let mut replacement = HashMap::new();
    for unit in units.iter().copied().filter(button) {
        replacement.entry(unit).or_insert_with(|| shown(unit));
    }
    let shown = |c: char| replacement.get(&(c as u16)).copied().unwrap_or(c as u16);
    let drawn = |c: char| !matches!(c, '\r' | '\n' | '\t' | '\u{e405}'..='\u{e407}');
    let record = |c: char| {
        let unit = shown(c);
        if let Some(sprite) = sprites.and_then(|m| m.get(&unit)) {
            return Some((map_glyphs::index(unit), sprite.record));
        }
        let index = font.glyph_index(unit);
        Some((index, font.record(index).ok()?))
    };
    // Prove the metrics before entering the scanner's infallible callback.
    for c in string.chars().filter(|&c| drawn(c)) {
        record(c)?;
    }
    let s = layout.scale;
    let kern = |prev: Option<char>, c: char| prev.map_or(0, |p| font.kerning(shown(p), shown(c)));
    let parts = |prev: Option<char>, c: char| {
        let (_, r) = record(c).expect("validated label record");
        [f32::from(r.advance) * s, f32::from(r.x_offset) * s, f32::from(kern(prev, c)) * s]
    };
    let frame = text_layout::Frame {
        left,
        right,
        stops: &layout.stops,
        indents: layout.indents,
        scale: s,
        wrap,
        align: match alignment {
            Justify::Left => text_layout::Align::Left,
            Justify::Right => text_layout::Align::Right,
            Justify::Centre => text_layout::Align::Centre,
        },
    };
    let ascent = i32::from(font.header.ascent);
    let mut glyphs = Vec::new();
    for segment in text_layout::segments(&string, &frame, &parts) {
        let baseline = (font.line_height() * segment.row + ascent) as f32 * s + top;
        // `comiss; jbe`: unordered is not drawn.
        let visible = bottom > baseline;
        if !visible {
            continue;
        }
        let mut x = segment.x;
        let mut prev = None;
        for c in segment.text.chars().filter(|&c| drawn(c)) {
            let (index, r) = record(c)?;
            let [advance, offset, kerning] = parts(prev, c);
            let gx = x + offset + kerning;
            let y = baseline - f32::from(r.y_offset) * s;
            if r.width != 0 && r.height != 0 {
                glyphs.push(UiGlyph {
                    glyph: OverlayGlyph {
                        index,
                        rect: [gx, y, gx + f32::from(r.width) * s, y + f32::from(r.height) * s],
                    },
                    untinted: hud_kit_core::walk::untinted(c as u16),
                });
            }
            prev = Some(c);
            x = advance + x + offset + kerning;
        }
    }
    Some(glyphs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_a_label_and_omits_lines_whose_baseline_reaches_the_bottom() {
        let data = font::RECORDS_OFFSET + 2 * font::RECORD_LEN;
        let mut bytes = vec![0; data + 1];
        let h = font::HEADER_OFFSET;
        bytes[h..h + 4].copy_from_slice(&font::MAGIC.to_le_bytes());
        bytes[h + 4] = 3; // ascent
        bytes[h + 6] = 1; // descent
        bytes[h + 12] = 2; // records
        bytes[h + 24] = 1; // pixel stream bytes
        bytes[font::CHARMAP_OFFSET + usize::from(b'x') * 4] = 1;
        bytes[font::RECORDS_OFFSET] = 1; // space advances one pixel
        let r = font::RECORDS_OFFSET + font::RECORD_LEN;
        bytes[r] = 2; // advance
        bytes[r + 2] = 1; // stream length
        bytes[r + 4] = 1; // width
        bytes[r + 6] = 1; // height
        bytes[r + 10] = 2; // distance above baseline
        bytes[r + 12..r + 16].copy_from_slice(&(data as u32).to_le_bytes());
        let face = Font::parse(&bytes).unwrap();
        let plain = TextLayout::default();
        let label: Vec<u16> = "x x".encode_utf16().collect();
        let run = shape(&face, &label, [10., 20., 14., 27.], Justify::Right, false, &plain, &|u| u).unwrap();
        assert_eq!(
            run,
            [OverlayGlyph {
                index: 1,
                rect: [11., 21., 12., 22.]
            }]
        );
        let run = shape(&face, &label, [10., 20., 14., 28.], Justify::Right, false, &plain, &|u| u).unwrap();
        assert_eq!(run[1].rect, [12., 25., 13., 26.]);
        assert!(shape(&face, &[0xe501], [0.; 4], Justify::Left, false, &plain, &|u| u).is_none());
        // A button glyph is a character only where the caller checks the result.
        assert!(shape(&face, &[0xe100], [0.; 4], Justify::Left, false, &plain, &|u| u).is_none());
        assert_eq!(shape(&face, &[0xe100], [0.; 4], Justify::Left, true, &plain, &|u| u), Some(Vec::new()), "the font's empty glyph");
        assert!(shape(&face, &[0xe501], [0.; 4], Justify::Left, true, &plain, &|u| u).is_none(), "not a button");
        for (medal, _) in font::medals::MEDALS {
            assert_eq!(unlaid_before_metrics(&face, &[medal], [0.; 4], true, &plain, None, false), None);
        }
        // A refused label names why: the unit, a fractional rectangle.
        assert_eq!(unlaid(&face, &[0xe501], [0.; 4], true, &plain), "text_unit");
        assert_eq!(unlaid(&face, &[u16::from(b'x')], [0.5, 0., 1., 1.], true, &plain), "rect");
    }

    /// The string draw's scanner (`0x0013f5a0`) takes every unit but its
    /// own controls as a character: a bar, a dash past the menus' range, a
    /// private unit past the buttons each draw the
    /// glyph the character map gives them (here the stand-in, record 0,
    /// with no pixels), so the line around them still lays out. A menu
    /// label keeps refusing them by name.
    #[test]
    fn the_string_scanner_lays_out_every_unit_but_its_controls() {
        let data = font::RECORDS_OFFSET + 2 * font::RECORD_LEN;
        let mut bytes = vec![0; data + 1];
        let h = font::HEADER_OFFSET;
        bytes[h..h + 4].copy_from_slice(&font::MAGIC.to_le_bytes());
        bytes[h + 4] = 3; // ascent
        bytes[h + 6] = 1; // descent
        bytes[h + 12] = 2; // records
        bytes[h + 24] = 1; // pixel stream bytes
        bytes[font::CHARMAP_OFFSET + usize::from(b'x') * 4] = 1;
        bytes[font::RECORDS_OFFSET] = 1; // the stand-in advances one pixel
        let r = font::RECORDS_OFFSET + font::RECORD_LEN;
        bytes[r] = 2; // advance
        bytes[r + 2] = 1; // stream length
        bytes[r + 4] = 1; // width
        bytes[r + 6] = 1; // height
        bytes[r + 10] = 2; // distance above baseline
        bytes[r + 12..r + 16].copy_from_slice(&(data as u32).to_le_bytes());
        let face = Font::parse(&bytes).unwrap();
        let plain = TextLayout::default();
        let rect = [10., 20., 100., 40.];
        for odd in [u16::from(b'|'), 0x2014, 0xe417] {
            let units = [u16::from(b'x'), odd, u16::from(b'x')];
            let laid = shape_label_wrap(&face, &units, rect, Justify::Left, true, &plain, &|u| u, false, None, true)
                .unwrap_or_else(|| panic!("{odd:#x} is a character of the scanner"));
            let at: Vec<f32> = laid.iter().map(|g| g.glyph.rect[0]).collect();
            // The stand-in moves the pen one pixel between the two x's.
            assert_eq!(at, [10., 13.], "{odd:#x}");
            assert!(shape_label_wrap(&face, &units, rect, Justify::Left, true, &plain, &|u| u, false, None, false).is_none());
            assert_eq!(unlaid(&face, &units, rect, true, &plain), "text_unit");
        }
    }

    #[test]
    fn a_colour_swatch_starts_a_row_laid_out_with_its_own_record() {
        // The Choose Color rows are U+E010 to U+E027, three spaces, a name:
        // the whole string was left out while the swatch was not a character.
        let data = font::RECORDS_OFFSET + 2 * font::RECORD_LEN;
        let mut bytes = vec![0; data + 1];
        let h = font::HEADER_OFFSET;
        bytes[h..h + 4].copy_from_slice(&font::MAGIC.to_le_bytes());
        bytes[h + 4] = 12;
        bytes[h + 6] = 3;
        bytes[h + 12] = 2;
        bytes[h + 24] = 1;
        for unit in [0xe010u16, u16::from(b'x')] {
            bytes[font::CHARMAP_OFFSET + usize::from(unit) * 4] = 1;
        }
        let r = font::RECORDS_OFFSET + font::RECORD_LEN;
        bytes[r] = 16;
        bytes[r + 2] = 1;
        bytes[r + 4] = 16;
        bytes[r + 6] = 18;
        bytes[r + 10] = 12;
        bytes[r + 12..r + 16].copy_from_slice(&(data as u32).to_le_bytes());
        let face = Font::parse(&bytes).unwrap();
        let units = [0xe010u16, u16::from(b'x')];
        let rect = [10., 20., 100., 60.];
        let laid = shape(&face, &units, rect, Justify::Left, true, &TextLayout::default(), &|u| u).unwrap();
        assert_eq!(laid.len(), 2);
        assert_eq!(laid[0], OverlayGlyph { index: 1, rect: [10., 20., 26., 38.] });
        assert!(shape(&face, &units, rect, Justify::Left, false, &TextLayout::default(), &|u| u).is_none());
        assert!(hud_kit_core::walk::untinted(0xe010), "the swatch keeps its own colours");
    }

    #[test]
    fn a_clanker_name_draws_its_gear_and_gamertag() {
        let mut bytes = vec![0; font::RECORDS_OFFSET + font::RECORD_LEN];
        let h = font::HEADER_OFFSET;
        bytes[h..h + 4].copy_from_slice(&font::MAGIC.to_le_bytes());
        bytes[h + 4] = 12; // ascent
        bytes[h + 12] = 1; // empty record
        let initial = Font::parse(&bytes).unwrap();
        let gear = font::gear::replacement(&initial).unwrap();
        let mark = gear.unit;
        let tag_unit = u16::from(b'B');
        let letter = font::patch::Replacement {
            unit: tag_unit,
            width: 4,
            height: 5,
            advance: 4,
            x_offset: 0,
            y_offset: None,
            pixels: vec![0xffff; 20],
        };
        let bytes = font::patch::apply(&bytes, &[gear, letter]).unwrap();
        let face = Font::parse(&bytes).unwrap();
        let units = bots::phantom::session::marked_name("B");
        let run = shape_label(
            &face,
            &units,
            [0., 0., 216., 20.],
            Justify::Left,
            true,
            &TextLayout::default(),
            &|u| u,
        )
        .unwrap();
        let indices: Vec<_> = run.iter().map(|g| g.glyph.index).collect();
        assert_eq!(indices, [face.glyph_index(mark), face.glyph_index(tag_unit)]);
        assert!(run.iter().all(|g| !g.untinted));
    }

    #[test]
    fn a_button_glyph_is_laid_out_with_its_own_record() {
        let data = font::RECORDS_OFFSET + 2 * font::RECORD_LEN;
        let mut bytes = vec![0; data + 1];
        let h = font::HEADER_OFFSET;
        bytes[h..h + 4].copy_from_slice(&font::MAGIC.to_le_bytes());
        bytes[h + 4] = 12; // ascent
        bytes[h + 6] = 3; // descent
        bytes[h + 12] = 2; // records
        bytes[h + 24] = 1;
        for unit in [0xe100u16, 0xe101] {
            bytes[font::CHARMAP_OFFSET + usize::from(unit) * 4] = 1;
        }
        let r = font::RECORDS_OFFSET + font::RECORD_LEN;
        bytes[r] = 16; // advance
        bytes[r + 2] = 1;
        bytes[r + 4] = 16; // width
        bytes[r + 6] = 18; // height
        bytes[r + 10] = 12; // distance above baseline
        bytes[r + 12..r + 16].copy_from_slice(&(data as u32).to_le_bytes());
        let face = Font::parse(&bytes).unwrap();
        let units = [0xe100u16, 0xe101];
        let run = shape(&face, &units, [10., 20., 100., 60.], Justify::Left, true, &TextLayout::default(), &|u| u).unwrap();
        // A and B are laid side by side, the top of each on the ascent line.
        assert_eq!(run.len(), 2);
        assert_eq!(run[0], OverlayGlyph { index: 1, rect: [10., 20., 26., 38.] });
        assert_eq!(run[1], OverlayGlyph { index: 1, rect: [26., 20., 42., 38.] });
        assert!(BUTTON_GLYPHS.contains(&0xe100) && BUTTON_GLYPHS.contains(&0xe101) && !BUTTON_GLYPHS.contains(&0xe132));
    }

    #[test]
    fn the_face_tint_follows_the_logical_unit_even_when_two_buttons_share_a_record() {
        let data = font::RECORDS_OFFSET + 2 * font::RECORD_LEN;
        let mut bytes = vec![0; data + 1];
        let h = font::HEADER_OFFSET;
        bytes[h..h + 4].copy_from_slice(&font::MAGIC.to_le_bytes());
        bytes[h + 4] = 4;
        bytes[h + 6] = 1;
        bytes[h + 12] = 2;
        bytes[h + 24] = 1;
        bytes[font::CHARMAP_OFFSET + usize::from(0xe240u16) * 4] = 1;
        let r = font::RECORDS_OFFSET + font::RECORD_LEN;
        bytes[r] = 2;
        bytes[r + 2] = 1;
        bytes[r + 4] = 1;
        bytes[r + 6] = 1;
        bytes[r + 10] = 2;
        bytes[r + 12..r + 16].copy_from_slice(&(data as u32).to_le_bytes());
        let font = Font::parse(&bytes).unwrap();

        // The active keycap supplies the same bitmap for X and the left trigger.
        let run = shape_label(
            &font, &[0xe102, 0xe106], [0., 0., 10., 10.], Justify::Left,
            true, &TextLayout::default(), &|_| 0xe240,
        ).unwrap();
        assert_eq!(run.iter().map(|g| g.glyph.index).collect::<Vec<_>>(), [1, 1]);
        assert_eq!(run.iter().map(|g| g.untinted).collect::<Vec<_>>(), [true, false]);
    }

    #[test]
    fn a_tab_moves_to_its_stop_and_the_scale_multiplies_every_metric() {
        let data = font::RECORDS_OFFSET + 2 * font::RECORD_LEN;
        let mut bytes = vec![0; data + 1];
        let h = font::HEADER_OFFSET;
        bytes[h..h + 4].copy_from_slice(&font::MAGIC.to_le_bytes());
        bytes[h + 4] = 4; // ascent
        bytes[h + 6] = 2; // descent
        bytes[h + 12] = 2; // records
        bytes[h + 24] = 1;
        bytes[font::CHARMAP_OFFSET + usize::from(b'x') * 4] = 1;
        let r = font::RECORDS_OFFSET + font::RECORD_LEN;
        bytes[r] = 4; // advance
        bytes[r + 2] = 1;
        bytes[r + 4] = 2; // width
        bytes[r + 6] = 2; // height
        bytes[r + 8] = 2; // x offset
        bytes[r + 10] = 4; // distance above baseline
        bytes[r + 12..r + 16].copy_from_slice(&(data as u32).to_le_bytes());
        let face = Font::parse(&bytes).unwrap();
        let units: Vec<u16> = "x\tx".encode_utf16().collect();
        let layout = TextLayout { scale: 0.5, stops: vec![200], indents: [0; 2] };
        let run = shape(&face, &units, [10., 20., 300., 60.], Justify::Left, false, &layout, &|u| u).unwrap();
        // Column 0 at the left; column 1 at the stop times the scale. The
        // baseline is the top plus the ascent times the scale.
        assert_eq!(run.iter().map(|g| g.rect).collect::<Vec<_>>(), [[11., 20., 12., 21.], [101., 20., 102., 21.]]);
        assert!(shape(&face, &units, [10., 20., 300., 60.], Justify::Left, false, &TextLayout::default(), &|u| u).is_some(),
            "a tab with no stops ends a segment in the one column");
        let aligned: Vec<u16> = "x\u{e406}x".encode_utf16().collect();
        let run = shape(&face, &aligned, [10., 20., 300., 60.], Justify::Left, false, &TextLayout::default(), &|u| u).unwrap();
        // Right-justified: the pen at 300 less the measured 6, plus the x offset.
        assert_eq!(run[1].rect[0], 296.0);
    }

    /// A button prompt follows the device in use: one string lays out and
    /// draws the keyboard set's glyph (its own record and width) on the
    /// keyboard and the pad's glyph on a controller
    /// (`docs/platform/input/button-icons.md`).
    #[test]
    fn a_button_prompt_follows_the_input_in_use() {
        use font::icons::IconChoice;
        use input::active::{ActiveDevice, DeviceKind};
        let data = font::RECORDS_OFFSET + 3 * font::RECORD_LEN;
        let mut bytes = vec![0; data + 1];
        let h = font::HEADER_OFFSET;
        bytes[h..h + 4].copy_from_slice(&font::MAGIC.to_le_bytes());
        bytes[h + 4] = 12; // ascent
        bytes[h + 6] = 3; // descent
        bytes[h + 12] = 3; // records
        bytes[h + 24] = 1;
        // Record 1: the pad's A, 16 wide. Record 2: the keycap, 30 wide.
        for (unit, record) in [(0xe100u16, 1u8), (0xe200, 1), (0xe240, 2)] {
            bytes[font::CHARMAP_OFFSET + usize::from(unit) * 4] = record;
        }
        for (record, width) in [(1usize, 16u8), (2, 30)] {
            let r = font::RECORDS_OFFSET + record * font::RECORD_LEN;
            bytes[r] = width; // advance
            bytes[r + 2] = 1;
            bytes[r + 4] = width;
            bytes[r + 6] = 18;
            bytes[r + 10] = 12;
            bytes[r + 12..r + 16].copy_from_slice(&(data as u32).to_le_bytes());
        }
        let face = Font::parse(&bytes).unwrap();
        let active = ActiveDevice::default();
        let icons = crate::icons::Icons::with_parts(
            crate::icons::IconOptions { choice: IconChoice::Auto, gamepads: true },
            Some(&input::bindings::Bindings::default()),
            Some(active.clone()),
        );
        let shown = |u: u16| icons.shown(u);
        let units = [0xe100u16];
        let lay = || shape(&face, &units, [10., 20., 100., 60.], Justify::Left, true, &TextLayout::default(), &shown).unwrap();
        active.set(DeviceKind::Keyboard);
        let key = lay();
        assert_eq!((key[0].index, key[0].rect[2] - key[0].rect[0]), (2, 30.0), "the keycap");
        active.set(DeviceKind::Xbox);
        let pad = lay();
        assert_eq!((pad[0].index, pad[0].rect[2] - pad[0].rect[0]), (1, 16.0), "the controller's A");
    }
}
