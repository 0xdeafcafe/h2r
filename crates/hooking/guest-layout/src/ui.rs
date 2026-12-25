//! The shared guest widget header at `0x0022e27b` and its 640 by 480 canvas.
//! See docs/formats/tags/ui.md, "Coordinates".

pub const CANVAS: [u32; 2] = [640, 480];

/// The fields shared by the picker and the renderer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WidgetHeader {
    pub kind: u32,
    pub bias: i16,
    /// Top, left, bottom, right on the centred canvas with Y up.
    pub rect: [i16; 4],
    /// The animated X and Y offset, with Y up.
    pub offset: [f32; 2],
    pub alpha: f32,
}

impl WidgetHeader {
    /// Read the common header through the caller's guest-memory boundary.
    pub fn read(widget: u32, mut read_word: impl FnMut(u32) -> Option<u32>) -> Option<Self> {
        let mut word = |offset| read_word(widget.checked_add(offset)?);
        let halves = |w: u32| [w as i16, (w >> 16) as i16];
        let [top, left] = halves(word(0x20)?);
        let [bottom, right] = halves(word(0x24)?);
        Some(Self {
            kind: word(0x04)?,
            bias: halves(word(0x68)?)[1],
            rect: [top, left, bottom, right],
            offset: [f32::from_bits(word(0x58)?), f32::from_bits(word(0x5c)?)],
            alpha: f32::from_bits(word(0x64)?),
        })
    }

    pub fn canvas_rect(&self) -> [f32; 4] {
        canvas_rect(self.rect, self.offset)
    }
}

/// Convert the signed bounds and animation offset to left, top, right,
/// bottom in guest pixels with Y down.
pub fn canvas_rect(rect: [i16; 4], offset: [f32; 2]) -> [f32; 4] {
    let [top, left, bottom, right] = rect.map(f32::from);
    let [cx, cy] = CANVAS.map(|extent| extent as f32 / 2.0);
    let [dx, dy] = offset;
    [
        left + cx + dx,
        cy - top - dy,
        right + cx + dx,
        cy - bottom - dy,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_signed_widget_fields_and_moves_the_bounds_to_canvas_pixels() {
        let widget = 0x1000;
        let header = WidgetHeader::read(widget, |at| match at - widget {
            0x04 => Some(3),
            0x20 => Some(0xff9c_0028),
            0x24 => Some(0x003c_fff6),
            0x58 => Some(2.5f32.to_bits()),
            0x5c => Some((-3.25f32).to_bits()),
            0x64 => Some(0.75f32.to_bits()),
            0x68 => Some(0xfff9_0055),
            _ => None,
        })
        .unwrap();
        assert_eq!((header.kind, header.bias, header.alpha), (3, -7, 0.75));
        assert_eq!(header.canvas_rect(), [222.5, 203.25, 382.5, 253.25]);
    }
}
