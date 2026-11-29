use super::{Cell, Cells, CursorShape, TerminalBackend, View};
use std::sync::mpsc::SyncSender;
use vt100::{Callbacks, Parser, Screen};

pub(super) struct Backend {
    parser: Parser<Reports>,
    anchor: Option<(u16, u16)>,
    selected: Option<Span>,
}

/// vt100 exposes selection text in viewport coordinates, with the last
/// column exclusive. Drop these coordinates when the viewport changes.
#[derive(Clone, Copy)]
struct Span {
    first: (u16, u16),
    last: (u16, u16),
}

impl Backend {
    pub(super) fn new(rows: u16, cols: u16, replies: SyncSender<Vec<u8>>) -> Self {
        Self {
            parser: Parser::new_with_callbacks(rows, cols, 2000, Reports(replies)),
            anchor: None,
            selected: None,
        }
    }

    fn clear_selection(&mut self) {
        self.anchor = None;
        self.selected = None;
    }

    fn set_scrollback(&mut self, offset: usize) {
        let screen = self.parser.screen_mut();
        let old = screen.scrollback();
        screen.set_scrollback(offset);
        if screen.scrollback() != old {
            self.clear_selection();
        }
    }
}

impl TerminalBackend for Backend {
    fn feed(&mut self, bytes: &[u8]) {
        self.parser.process(bytes);
        self.clear_selection();
    }

    fn resize(&mut self, rows: u16, cols: u16) {
        self.parser.screen_mut().set_size(rows, cols);
        self.clear_selection();
    }

    fn scroll(&mut self, lines: isize) {
        self.set_scrollback(
            self.parser
                .screen()
                .scrollback()
                .saturating_add_signed(lines),
        );
    }

    fn scroll_to_bottom(&mut self) {
        self.set_scrollback(0);
    }

    fn begin_selection(&mut self, pos: (u16, u16)) {
        self.selected = None;
        self.anchor = Some(pos);
    }

    fn extend_selection(&mut self, pos: (u16, u16)) {
        let Some(anchor) = self.anchor else {
            return;
        };
        let screen = self.parser.screen();
        let (mut first, mut last) = (anchor.min(pos), anchor.max(pos));
        if screen
            .cell(first.0, first.1)
            .is_some_and(vt100::Cell::is_wide_continuation)
        {
            first.1 = first.1.saturating_sub(1);
        }
        if screen
            .cell(last.0, last.1)
            .is_some_and(vt100::Cell::is_wide)
        {
            last.1 += 1;
        }
        self.selected = Some(Span { first, last });
    }

    fn end_selection(&mut self) {
        self.anchor = None;
    }

    fn copy_text(&self) -> String {
        let screen = self.parser.screen();
        match self.selected {
            Some(Span { first, last }) => {
                screen.contents_between(first.0, first.1, last.0, last.1 + 1)
            }
            None => screen.contents(),
        }
    }

    fn view(&mut self) -> View<'_> {
        let screen = self.parser.screen();
        let (rows, cols) = screen.size();
        let cursor =
            (!screen.hide_cursor() && screen.scrollback() == 0).then(|| screen.cursor_position());
        View {
            cells: self,
            rows,
            cols,
            cursor,
            cursor_shape: CursorShape::Underline,
            cursor_blink: false,
            cursor_wide: cursor
                .and_then(|(row, col)| screen.cell(row, col))
                .is_some_and(vt100::Cell::is_wide),
            cursor_colour: vt100::Color::Default,
            bracketed_paste: screen.bracketed_paste(),
            application_cursor: screen.application_cursor(),
        }
    }
}

impl Cells for Backend {
    fn cell(&self, row: u16, col: u16) -> Option<Cell<'_>> {
        let cell = self.parser.screen().cell(row, col)?;
        Some(Cell {
            text: cell.contents().into(),
            fg: cell.fgcolor(),
            bg: cell.bgcolor(),
            bold: cell.bold(),
            dim: cell.dim(),
            inverse: cell.inverse(),
            underline: cell.underline(),
            wide_continuation: cell.is_wide_continuation(),
        })
    }

    fn selected_cols(&self, row: u16) -> std::ops::Range<u16> {
        let Some(Span { first, last }) = self.selected else {
            return 0..0;
        };
        if row < first.0 || row > last.0 {
            return 0..0;
        }
        let start = if row == first.0 { first.1 } else { 0 };
        let end = if row == last.0 {
            last.1 + 1
        } else {
            self.parser.screen().size().1
        };
        start..end
    }
}

/// Replies to status queries from the foreground program on the PTY.
struct Reports(SyncSender<Vec<u8>>);

impl Callbacks for Reports {
    fn unhandled_csi(
        &mut self,
        screen: &mut Screen,
        first: Option<u8>,
        _: Option<u8>,
        params: &[&[u16]],
        action: char,
    ) {
        let n = params.first().and_then(|p| p.first()).copied().unwrap_or(0);
        let response = match (first, action, n) {
            (None, 'n', 5) => "\x1b[0n".into(),
            (None, 'n', 6) => {
                let (row, col) = screen.cursor_position();
                format!("\x1b[{};{}R", row + 1, col + 1)
            }
            (None, 'c', 0) => "\x1b[?1;2c".into(),
            _ => return,
        };
        let _ = self.0.try_send(response.into_bytes());
    }
}
