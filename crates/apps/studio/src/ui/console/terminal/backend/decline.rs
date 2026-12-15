//! Terminal Decline owns the parser, retained history and rendering snapshot.
//! Styles are interned separately on the primary and alternate screens.
#[cfg(target_os = "macos")]
mod keyboard;

use super::{Cell, Cells, CursorShape, TerminalBackend, View};
use crate::theme;
use std::sync::mpsc::SyncSender;
use term_core::{
    Attrs, ColorKind, DynamicColor, HighlightKind, ImagePool, Point, RowFlags, ScreenId, Selection,
    Snapshot, Style, Term, Underline, Width,
};
use vt100::Color;

#[derive(Default)]
struct Styles {
    epoch: Option<u64>,
    entries: Vec<Style>,
}

pub(super) struct Backend {
    term: Term,
    replies: SyncSender<Vec<u8>>,
    frame: Snapshot,
    styles: [Styles; 2],
    revision: Option<u64>,
    // A click clears the visible selection. The core tracks its anchor
    // through incoming PTY output until the first drag event.
    dragging: bool,
    wide_anchor: bool,
}

impl Backend {
    pub(super) fn new(rows: u16, cols: u16, replies: SyncSender<Vec<u8>>) -> Self {
        let images = ImagePool::new(0);
        // Studio's cell renderer has no image surfaces or image-job worker.
        images.set_enabled(false);
        let mut term = Term::new(cols.into(), rows.into(), 2000, images);
        let foreground = theme_rgb(theme::TEXT);
        term.state
            .set_default_colors([foreground, theme_rgb(theme::CANVAS), foreground]);
        Self {
            term,
            replies,
            frame: Snapshot::default(),
            styles: Default::default(),
            revision: None,
            dragging: false,
            wide_anchor: false,
        }
    }

    fn refresh(&mut self) {
        let revision = self.term.state.generation();
        if self.revision == Some(revision) {
            return;
        }
        // A frame owns its compact cell/cluster arrays, including decompressed
        // history. Reuse those buffers when the viewport changes and borrow
        // the same snapshot for every paint between terminal updates.
        self.term.state.snapshot(&mut self.frame, |_| false);
        let mirror = &mut self.styles[screen_index(self.frame.screen)];
        if mirror.epoch != Some(self.frame.styles_epoch) {
            mirror.entries.clear();
            mirror.epoch = Some(self.frame.styles_epoch);
        }
        for &(id, style) in &self.frame.style_updates {
            let id = id as usize;
            if id >= mirror.entries.len() {
                mirror.entries.resize(id + 1, Style::DEFAULT);
            }
            mirror.entries[id] = style;
        }
        self.revision = Some(revision);
    }

    fn glyph_points(&self, (row, col): (u16, u16)) -> (Point, Point) {
        let state = &self.term.state;
        let row = usize::from(row).min(state.lines() - 1);
        let col = usize::from(col).min(state.cols() - 1);
        let (first, last) = match state.visible_row(row).cell(col).width() {
            Width::Spacer => (col.saturating_sub(1), col),
            Width::Wide => (col, (col + 1).min(state.cols() - 1)),
            // An edge spacer precedes a wrap and belongs to neither glyph.
            Width::Narrow | Width::EdgeSpacer => (col, col),
        };
        (state.point_at(row, first), state.point_at(row, last))
    }

    fn colour(&self, colour: term_core::Color, default: DynamicColor) -> Color {
        let state = &self.term.state;
        let rgb = match colour.kind() {
            ColorKind::Default => {
                let value = state.dynamic_color(default);
                if value == state.default_colors()[default as usize] {
                    return Color::Default;
                }
                value
            }
            ColorKind::Indexed(index) => state.palette()[usize::from(index)],
            ColorKind::Rgb(r, g, b) => return Color::Rgb(r, g, b),
        };
        let [_, r, g, b] = rgb.to_be_bytes();
        Color::Rgb(r, g, b)
    }
}

fn theme_rgb([r, g, b, _]: [f32; 4]) -> u32 {
    let byte = |x: f32| (x * 255.0).round() as u8;
    u32::from_be_bytes([0, byte(r), byte(g), byte(b)])
}

fn screen_index(screen: ScreenId) -> usize {
    match screen {
        ScreenId::Primary => 0,
        ScreenId::Alternate => 1,
    }
}

impl TerminalBackend for Backend {
    fn feed(&mut self, bytes: &[u8]) {
        self.term.advance(bytes);
        if !self.term.state.replies().is_empty() {
            let _ = self.replies.try_send(self.term.state.take_replies());
        }
    }

    fn resize(&mut self, rows: u16, cols: u16) {
        self.term.state.resize(cols.into(), rows.into());
    }

    fn scroll(&mut self, lines: isize) {
        self.term.state.scroll_view(lines);
    }

    fn scroll_to_bottom(&mut self) {
        self.term.state.scroll_view_to_bottom();
    }

    fn begin_selection(&mut self, pos: (u16, u16)) {
        let (start, end) = self.glyph_points(pos);
        self.wide_anchor = start != end;
        self.dragging = false;
        self.term
            .state
            .set_selection(Some(Selection::new(start, end)));
        // set_selection doesn't bump the core's redraw generation.
        self.revision = None;
    }

    fn extend_selection(&mut self, pos: (u16, u16)) {
        // The PTY may have moved the selection into history, reflowed it,
        // or cleared it because the text beneath it was overwritten.
        let Some(current) = self.term.state.selection() else {
            return;
        };
        let (first, last) = self.glyph_points(pos);
        let mut left = current.anchor;
        let mut right = current.anchor;
        if self.wide_anchor {
            if current.head >= current.anchor {
                right.col = right.col.saturating_add(1);
            } else {
                left.col = left.col.saturating_sub(1);
            }
        }
        let next = if last < left {
            Selection::new(right, first)
        } else {
            Selection::new(left, last.max(right))
        };
        if !self.dragging || current != next {
            self.term.state.set_selection(Some(next));
            self.revision = None;
        }
        self.dragging = true;
    }

    fn end_selection(&mut self) {
        if !self.dragging && self.term.state.selection().is_some() {
            // A click without a drag leaves no watched cells on the PTY path.
            self.term.state.set_selection(None);
            self.revision = None;
        }
    }

    fn copy_text(&self) -> String {
        let state = &self.term.state;
        if self.dragging
            && let Some(text) = state.selection_text()
        {
            return text;
        }
        let mut text = state.text_between(
            state.point_at(0, 0),
            state.point_at(state.lines() - 1, state.cols() - 1),
        );
        text.truncate(text.trim_end_matches('\n').len());
        text
    }

    #[cfg(target_os = "macos")]
    fn encode_key(&mut self, event: super::KeyStroke<'_>) -> Option<Vec<u8>> {
        Some(keyboard::encode(&self.term.state, event))
    }

    fn view(&mut self) -> View<'_> {
        self.refresh();
        let mode = self.term.state.modes();
        View {
            cells: self,
            rows: self.frame.lines,
            cols: self.frame.cols,
            cursor: self.frame.cursor.at.filter(|_| self.frame.cursor.visible),
            cursor_shape: match self.frame.cursor.shape {
                term_core::CursorShape::Block => CursorShape::Block,
                term_core::CursorShape::Bar => CursorShape::Bar,
                term_core::CursorShape::Underline => CursorShape::Underline,
            },
            cursor_blink: self.frame.cursor.blinking,
            cursor_wide: self.frame.cursor.wide,
            cursor_colour: self.colour(term_core::Color::DEFAULT, DynamicColor::Cursor),
            bracketed_paste: mode.bracketed_paste,
            application_cursor: mode.app_cursor,
        }
    }
}

impl Cells for Backend {
    fn cell(&self, row: u16, col: u16) -> Option<Cell<'_>> {
        if col >= self.frame.cols {
            return None;
        }
        let row = self.frame.rows.get(usize::from(row))?;
        // Stored history rows may end before the viewport's right edge.
        let cell = self
            .frame
            .row_cells(row)?
            .get(usize::from(col))
            .copied()
            .unwrap_or(term_core::Cell::BLANK);
        let styles = if row.flags.contains(RowFlags::HISTORY) {
            &self.frame.history_styles
        } else {
            &self.styles[screen_index(self.frame.screen)].entries
        };
        let style = styles
            .get(cell.style_id() as usize)
            .copied()
            .unwrap_or(Style::DEFAULT);
        let text =
            if cell.is_spacer() || cell.is_placeholder() || style.attrs.contains(Attrs::HIDDEN) {
                "".into()
            } else if cell.is_cluster() {
                self.frame.cluster(row, cell.codepoint()).into()
            } else if cell.codepoint() == 0 {
                "".into()
            } else {
                cell.ch().into()
            };
        Some(Cell {
            text,
            fg: self.colour(style.fg, DynamicColor::Foreground),
            bg: self.colour(style.bg, DynamicColor::Background),
            bold: style.attrs.contains(Attrs::BOLD),
            dim: style.attrs.contains(Attrs::DIM),
            inverse: style.attrs.contains(Attrs::INVERSE),
            underline: style.underline != Underline::None,
            wide_continuation: cell.is_spacer(),
        })
    }

    fn selected_cols(&self, row: u16) -> std::ops::Range<u16> {
        if self.dragging
            && let Some(row) = self.frame.rows.get(usize::from(row))
        {
            for highlight in self.frame.row_highlights(row) {
                if highlight.kind == HighlightKind::Selection {
                    return highlight.cols.clone();
                }
            }
        }
        0..0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn selection_follows_output_into_history_and_back_to_the_view() {
        let (tx, _) = mpsc::sync_channel(1);
        let mut terminal = Backend::new(2, 8, tx);
        terminal.feed("a界b\r\nnext".as_bytes());
        terminal.begin_selection((0, 3));
        terminal.extend_selection((0, 2));
        assert_eq!(terminal.copy_text(), "界b");
        assert_eq!(terminal.view().selected_cols(0), 1..4);

        terminal.end_selection();
        terminal.feed(b"\r\nlast");
        assert_eq!(terminal.copy_text(), "界b");
        assert_eq!(terminal.view().selected_cols(0), 0..0);
        terminal.scroll(1);
        assert_eq!(terminal.view().selected_cols(0), 1..4);
        assert_eq!(terminal.copy_text(), "界b");
        terminal.scroll_to_bottom();
        assert_eq!(terminal.copy_text(), "界b");
    }

    #[test]
    fn a_click_clears_the_old_selection_and_releases_its_anchor() {
        let (tx, _) = mpsc::sync_channel(1);
        let mut terminal = Backend::new(2, 8, tx);
        terminal.feed(b"abc");
        terminal.begin_selection((0, 0));
        terminal.extend_selection((0, 1));
        terminal.end_selection();
        assert_eq!(terminal.copy_text(), "ab");
        terminal.begin_selection((0, 2));
        assert_eq!(terminal.view().selected_cols(0), 0..0);
        terminal.end_selection();
        assert!(terminal.term.state.selection().is_none());
        assert_eq!(terminal.copy_text(), "abc");
    }

    #[test]
    fn edge_spacer_does_not_extend_selection_to_the_preceding_glyph() {
        let (tx, _) = mpsc::sync_channel(1);
        let mut terminal = Backend::new(2, 4, tx);
        terminal.feed("abc界".as_bytes());
        terminal.begin_selection((0, 3)); // edge spacer after c
        terminal.extend_selection((1, 0)); // leading half of 界
        assert_eq!(terminal.view().selected_cols(0), 3..4);
        assert_eq!(terminal.view().selected_cols(1), 0..2);
        assert_eq!(terminal.copy_text(), "界");
    }

    #[test]
    fn alternate_screen_uses_its_own_style_table_and_osc_colours() {
        let (tx, _) = mpsc::sync_channel(1);
        let mut terminal = Backend::new(2, 8, tx);
        terminal.feed(b"\x1b[38;2;11;22;33mP");
        assert_eq!(
            terminal.view().cell(0, 0).unwrap().fg,
            Color::Rgb(11, 22, 33)
        );

        terminal.feed(b"\x1b[?1049h\x1b[H\x1b]4;2;rgb:aa/bb/cc\x07\x1b[32mA");
        let alt = terminal.view();
        assert_eq!(alt.cell(0, 0).unwrap().text.as_str(), "A");
        assert_eq!(alt.cell(0, 0).unwrap().fg, Color::Rgb(170, 187, 204));

        terminal.feed(b"\x1b[?1049l");
        let primary = terminal.view();
        assert_eq!(primary.cell(0, 0).unwrap().text.as_str(), "P");
        assert_eq!(primary.cell(0, 0).unwrap().fg, Color::Rgb(11, 22, 33));
    }
}
