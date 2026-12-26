//! The page's bytes, a few that can be typed over.

use std::cell::Cell;

use dear_imgui_rs::Ui;

use crate::theme;
use crate::ui::kit::hex::{self, Caret, HexGrid, HexHit, Look};
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::tokens::{self as t, size, space};

/// Where its fields start.
const FIELDS: [u32; 3] = [0, 4, 8];

/// What it holds: 64 bytes, each its own number to begin with.
pub(in crate::ui::kit) struct Bytes {
    pub(in crate::ui::kit) caret: Caret,
    pub(in crate::ui::kit) bytes: Vec<u8>,
}

impl Default for Bytes {
    fn default() -> Self {
        let mut caret = Caret::default();
        caret.pick(0, 4);
        Self { caret, bytes: (0..64).collect() }
    }
}

impl Bytes {
    /// The field byte `at` is in: where it starts, and its length.
    fn field(&self, at: u32) -> (u32, u32) {
        let n = FIELDS.iter().rposition(|f| *f <= at).unwrap_or(0);
        (FIELDS[n], FIELDS.get(n + 1).map_or(self.bytes.len() as u32, |next| *next) - FIELDS[n])
    }

    fn act(&mut self, hit: HexHit) {
        match hit {
            HexHit::Moved { grew: false } => {
                let (from, len) = self.field(self.caret.at());
                self.caret.about(from, len);
            }
            HexHit::Digits(digits) => {
                for d in digits {
                    let b = &mut self.bytes[self.caret.at() as usize];
                    *b = if self.caret.low() { (*b & 0xf0) | d } else { (*b & 0x0f) | (d << 4) };
                    self.caret.typed(self.bytes.len() as u32);
                }
            }
            HexHit::Field { back } => {
                let now = self.caret.span();
                let to = if back { FIELDS.iter().rev().find(|f| **f < now.0) } else { FIELDS.iter().find(|f| **f > now.1) };
                if let Some(to) = to {
                    self.caret.pick(*to, self.field(*to).1);
                }
            }
            _ => {}
        }
    }
}

pub(super) fn draw(ui: &Ui, b: &mut Bytes) {
    super::heading(ui, "Bytes: arrows and Shift pick them, digits type over, Tab goes by field");
    let mut caret = b.caret;
    let (from, to) = caret.span();
    let look = |at: u32, byte: u8| {
        let ink = match at {
            _ if byte == 0 => t::DISABLED,
            0..4 => theme::BYTES_NUMBER,
            4..8 => theme::BYTES_CHOICE,
            _ => theme::BYTES_TEXT,
        };
        Look { ink, changed: u32::from(byte) != at, found: byte == 0x20 }
    };
    let names = |at: Option<u32>| match at {
        Some(at) => (format!("Byte {at}"), "One of the page's bytes".to_owned()),
        None => ("Bytes".to_owned(), "Click a byte and type over it".to_owned()),
    };
    let read = |from: u32, len: u32| b.bytes[from as usize..(from + len) as usize].to_vec();
    let grid = HexGrid {
        id: "kit-hex",
        bytes: b.bytes.len() as u32,
        cols: 16,
        read: &read,
        look: &look,
        names: &names,
        fields: [FIELDS.iter().any(|f| *f > to), FIELDS.iter().any(|f| *f < from)],
    };
    let room = [hex::width(ui, 64, 16), size::BAND + space::ICON + 4.0 * size::ROW];
    let cleared = Cell::new(false);
    let hit = grid.show(ui, &mut caret, room, || {
        cleared.set(MenuRow::new("kit-hex-clear", "Clear").does("Makes them nought").show(ui));
    });
    b.caret = caret;
    if cleared.get() {
        b.bytes[from as usize..=to as usize].fill(0);
    }
    if let Some(hit) = hit {
        b.act(hit);
    }
    ui.dummy([1.0, space::EDGE]);
    hex::colours(ui, &[(theme::BYTES_NUMBER, "Number"), (theme::BYTES_CHOICE, "Choice or flags"), (theme::BYTES_TEXT, "Name"), (theme::BYTES_PAD, "Padding")]);
}
