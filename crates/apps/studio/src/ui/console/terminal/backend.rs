//! The PTY reader owns writes to the screen. The UI borrows one viewport
//! under the session lock, including the modes used to encode keyboard input.

#[cfg(feature = "decline")]
mod decline;
#[cfg(any(not(feature = "decline"), test))]
mod fallback;

use std::sync::mpsc::SyncSender;
use vt100::Color;

/// An ImGui key press or repeat with the text produced by the platform IME.
// Only Decline's macOS key encoder reads the native event fields.
#[cfg_attr(not(all(feature = "decline", target_os = "macos")), allow(dead_code))]
#[derive(Clone, Copy)]
pub(super) struct KeyStroke<'a> {
    pub keycode: Option<u16>,
    pub plain: Option<char>,
    pub text: &'a str,
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
    pub repeat: bool,
}

pub(super) trait TerminalBackend: Send {
    fn feed(&mut self, bytes: &[u8]);
    fn resize(&mut self, rows: u16, cols: u16);
    /// Positive lines move towards older output.
    fn scroll(&mut self, lines: isize);
    fn scroll_to_bottom(&mut self);
    /// Start a new drag at a viewport (row, column), clearing any old selection.
    fn begin_selection(&mut self, pos: (u16, u16));
    fn extend_selection(&mut self, pos: (u16, u16));
    fn end_selection(&mut self);
    /// The selected buffer text, or the visible viewport when nothing is selected.
    fn copy_text(&self) -> String;
    /// The fallback leaves key encoding to the Console's xterm input handler.
    fn encode_key(&mut self, _: KeyStroke<'_>) -> Option<Vec<u8>> {
        None
    }
    fn view(&mut self) -> View<'_>;
}

pub(super) fn open(rows: u16, cols: u16, replies: SyncSender<Vec<u8>>) -> Box<dyn TerminalBackend> {
    #[cfg(feature = "decline")]
    let backend = decline::Backend::new(rows, cols, replies);
    #[cfg(not(feature = "decline"))]
    let backend = fallback::Backend::new(rows, cols, replies);
    Box::new(backend)
}

/// Decline stores a single scalar inline and borrows longer graphemes from
/// its cluster table. Expose both as UTF-8 without allocating while painting.
pub(super) enum CellText<'a> {
    Borrowed(&'a str),
    #[cfg(feature = "decline")]
    Scalar {
        utf8: [u8; 4],
        len: usize,
    },
}

impl CellText<'_> {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Borrowed(text) => text,
            #[cfg(feature = "decline")]
            Self::Scalar { utf8, len } => {
                std::str::from_utf8(&utf8[..*len]).expect("encoded scalar")
            }
        }
    }
}

#[cfg(feature = "decline")]
impl From<char> for CellText<'_> {
    fn from(ch: char) -> Self {
        let mut utf8 = [0; 4];
        let len = ch.encode_utf8(&mut utf8).len();
        Self::Scalar { utf8, len }
    }
}

impl<'a> From<&'a str> for CellText<'a> {
    fn from(text: &'a str) -> Self {
        Self::Borrowed(text)
    }
}

pub(super) struct Cell<'a> {
    pub text: CellText<'a>,
    pub fg: Color,
    pub bg: Color,
    pub bold: bool,
    pub dim: bool,
    pub inverse: bool,
    pub underline: bool,
    pub wide_continuation: bool,
}

trait Cells {
    fn cell(&self, row: u16, col: u16) -> Option<Cell<'_>>;
    fn selected_cols(&self, row: u16) -> std::ops::Range<u16>;
}

#[cfg_attr(not(feature = "decline"), allow(dead_code))]
#[derive(Clone, Copy)]
pub(super) enum CursorShape {
    Block,
    Underline,
    Bar,
}

pub(super) struct View<'a> {
    cells: &'a dyn Cells,
    pub rows: u16,
    pub cols: u16,
    /// Visible cursor in viewport coordinates (row, column).
    pub cursor: Option<(u16, u16)>,
    pub cursor_shape: CursorShape,
    pub cursor_blink: bool,
    pub cursor_wide: bool,
    pub cursor_colour: Color,
    pub bracketed_paste: bool,
    pub application_cursor: bool,
}

impl View<'_> {
    pub fn cell(&self, row: u16, col: u16) -> Option<Cell<'_>> {
        self.cells.cell(row, col)
    }

    pub fn selected_cols(&self, row: u16) -> std::ops::Range<u16> {
        self.cells.selected_cols(row)
    }
}

#[cfg(test)]
mod tests;
