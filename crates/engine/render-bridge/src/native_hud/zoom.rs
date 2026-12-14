//! The HUD's zoom magnification label (docs/dev/cross-game-data.md, "Zoom
//! pieces"): a text widget whose first input byte is
//! [`walk::ZOOM_INPUT`] shows the held weapon's current zoom magnification
//! followed by "x" ("5x", "8x", "2.5x"). The number is the walk's own input
//! (`hud_kit_core::walk::inputs`, [`walk::Session::zoom`]); what is added
//! here is the string, because a text widget draws a number as a whole
//! number with no suffix. The widget's font is the one its own bytes name
//! for the screen mode, as the walk reads it (`0x0022a85b`); the colour is
//! the HUD's.
//!
//! | Question | Widget | Answer |
//! |---|---|---|
//! | `string` | a text widget with [`walk::ZOOM_INPUT`] as input 1 | [`walk::zoom_text`] of `hud_input1`, in the widget's font |

use std::sync::{Arc, Once};

use guest_layout::memory::{GuestMemory, MemFault};
use scene_extract::hud::{self, walk};

use super::seam::{self, At, Seam, Text};

/// The seam's rank and name.
const RANK: u8 = 6;
const NAME: &str = "zoom-label";

/// The engine font a text widget's font byte names (`0x0022a85b`): 0 is
/// font 6, 1 is font 8, any other none.
pub fn engine_font(byte: u8) -> Option<i16> {
    match byte as i8 {
        0 => Some(6),
        1 => Some(8),
        _ => None,
    }
}

/// The string of a widget whose input bytes are `bytes`, given its first
/// input `zoom` and its font byte: `None` when its first input is not the
/// zoom or the font names no text.
pub fn label(bytes: &[u8], zoom: f32, font: u8) -> Option<Text> {
    if bytes.first() != Some(&walk::ZOOM_INPUT) {
        return None;
    }
    let units = walk::zoom_text(zoom).encode_utf16().collect();
    Some(Text { units, font: engine_font(font)? })
}

struct Zoom;

impl Seam for Zoom {
    fn string(&self, mem: &dyn GuestMemory, at: &At, inputs: &[f32; 4]) -> Result<Option<Text>, MemFault> {
        let bytes = mem.bytes(at.widget.wrapping_add(4), 4)?;
        if bytes.first() != Some(&walk::ZOOM_INPUT) {
            return Ok(None);
        }
        let widget = mem.bytes(at.widget, walk::TEXT_SIZE)?;
        let Some(screen) = hud::screen(mem) else { return Ok(None) };
        let anchor = u16::from_le_bytes([widget[0x1c], widget[0x1d]]);
        let font = widget[0x30 + walk::mode(anchor, &screen).index()];
        Ok(label(&bytes, inputs[0], font))
    }
}

/// Registers the seam, once for the process (the walk calls it on entry).
pub fn ensure_registered() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| seam::register(RANK, NAME, Arc::new(Zoom)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(t: Option<Text>) -> Option<(String, i16)> {
        t.map(|t| (String::from_utf16(&t.units).unwrap(), t.font))
    }

    #[test]
    fn a_zoom_widget_shows_the_number_then_x_in_its_font() {
        let zoom = [walk::ZOOM_INPUT, 0, 0, 0];
        assert_eq!(text(label(&zoom, 8.0, 0)), Some(("8x".into(), 6)));
        assert_eq!(text(label(&zoom, 2.5, 1)), Some(("2.5x".into(), 8)));
    }

    #[test]
    fn other_widgets_and_fonts_that_name_no_text_are_left_to_the_walk() {
        assert_eq!(text(label(&[0x31, 0, 0, 0], 8.0, 0)), None, "the input is the zoom's alone");
        assert_eq!(text(label(&[0, walk::ZOOM_INPUT, 0, 0], 8.0, 0)), None, "the first input");
        assert_eq!(text(label(&[walk::ZOOM_INPUT, 0, 0, 0], 8.0, 2)), None, "font 2 draws no text");
        assert_eq!(text(label(&[walk::ZOOM_INPUT, 0, 0, 0], 8.0, 0xff)), None);
    }
}
