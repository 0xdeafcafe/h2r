use std::ops::Range;

use code_edit::{Buffer, Token, TokenKind};
use dear_imgui_rs::{MouseButton, MouseCursor, Ui};

use super::Fault;
use crate::app::rules_edit::{LensAction, LineNote};
use crate::theme::{self, ink};
use crate::ui::kit::{button::{Button, Tone}, icon::{self, Icon}, tokens};

const NUMBER_W: f32 = 48.0;
const MARK_W: f32 = 24.0;
const OVERVIEW_W: f32 = 12.0;
const INSET: f32 = 8.0;
const ICON: f32 = 14.0;
const TAB: usize = 4;
const ROW_H: f32 = 18.0;
const BAND_H: f32 = 32.0;
const BACKGROUND: [f32; 4] = theme::rgb(30, 30, 30);
const FAULT_ROW: [f32; 4] = theme::rgb(64, 43, 43);
const FAULT_BAND: [f32; 4] = theme::rgb(50, 39, 39);

#[derive(Clone, Copy, Debug)]
enum Row {
    Source(usize),
    Fault(usize, usize),
}

impl Row {
    fn line(self) -> usize {
        match self {
            Self::Source(line) | Self::Fault(line, _) => line,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Rows {
    rows: Vec<Row>,
    tops: Vec<f32>,
    total: f32,
    visible_count: usize,
    faults: Vec<usize>,
    dirty: bool,
}

impl Rows {
    pub fn invalidate(&mut self) {
        self.dirty = true;
    }

    pub fn sync(&mut self, buffer: &Buffer, faults: &[Fault<'_>]) {
        let changed = self.faults.len() != faults.len() || self.faults.iter().zip(faults)
            .any(|(&line, fault)| line != buffer.line_of(fault.range.start));
        let visible = buffer.visible_lines();
        if !self.dirty && self.visible_count == visible.len() && !self.rows.is_empty() && !changed {
            return;
        }
        self.dirty = false;
        self.visible_count = visible.len();
        self.faults = faults.iter().map(|fault| buffer.line_of(fault.range.start)).collect();
        let mut order: Vec<_> = (0..faults.len()).collect();
        order.sort_by_key(|&i| self.faults[i]);
        let mut order = order.into_iter().peekable();
        self.rows.clear();
        self.tops.clear();
        self.total = 0.0;
        for &line in visible {
            self.push(Row::Source(line), ROW_H);
            while let Some(&next) = order.peek() {
                let fault_line = self.faults[next];
                if fault_line > line {
                    break;
                }
                order.next();
                if fault_line == line {
                    self.push(Row::Fault(line, next), BAND_H);
                }
            }
        }
    }

    fn push(&mut self, row: Row, height: f32) {
        self.rows.push(row);
        self.tops.push(self.total);
        self.total += height;
    }

    pub fn offset(&self, row: usize, geometry: &Geometry) -> f32 {
        self.tops.get(row).copied().unwrap_or(self.total) * geometry.lh / ROW_H
    }

    fn row_at(&self, offset: f32, geometry: &Geometry) -> usize {
        let logical = offset * ROW_H / geometry.lh;
        self.tops.partition_point(|&top| top <= logical).saturating_sub(1)
    }

    pub fn source_row(&self, line: usize) -> Option<usize> {
        let n = self.rows.partition_point(|row| row.line() < line);
        matches!(self.rows.get(n), Some(Row::Source(found)) if *found == line).then_some(n)
    }

    fn line_row(&self, line: usize) -> usize {
        // Marks in folded text point to the last visible source row.
        let after = self.rows.partition_point(|row| row.line() < line);
        self.source_row(line).unwrap_or_else(|| after.saturating_sub(1))
    }

    pub fn max_scroll(&self, geometry: &Geometry) -> f32 {
        (self.offset(self.rows.len(), geometry) - geometry.height()).max(0.0)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Geometry {
    pub min: [f32; 2],
    max: [f32; 2],
    pub end: f32,
    pub code: f32,
    number: f32,
    pub lh: f32,
    pub cell: f32,
    pub horizontal: f32,
    pub scroll: [f32; 2],
}

impl Geometry {
    pub fn new(ui: &Ui, buffer: &Buffer, min: [f32; 2], max: [f32; 2], longest: usize) -> Self {
        let cell = ui.calc_text_size("M")[0].max(1.0);
        let number = min[0] + NUMBER_W.max(cell * buffer.line_count().to_string().len() as f32 + INSET * 2.0);
        let end = (max[0] - OVERVIEW_W).max(min[0]);
        let code = (number + MARK_W).min(end);
        let mut geometry = Self {
            min, max, end, number, cell, lh: ROW_H.max(ui.text_line_height()),
            code, horizontal: 0.0,
            scroll: [0.0; 2],
        };
        geometry.measure_width(longest);
        geometry
    }

    pub fn measure_width(&mut self, longest: usize) {
        self.horizontal = ((longest + 1) as f32 * self.cell - (self.end - self.code)).max(0.0);
    }

    pub fn height(&self) -> f32 { (self.max[1] - self.min[1]).max(1.0) }

    pub fn page_lines(&self) -> usize { ((self.height() / self.lh) as usize).max(1) }

    fn row(&self, rows: &Rows, y: f32) -> Option<Row> {
        if rows.rows.is_empty() {
            return None;
        }
        let row = rows.row_at(y.clamp(self.min[1], self.max[1]) - self.min[1] + self.scroll[1], self);
        rows.rows.get(row).copied()
    }

    pub fn line_at(&self, rows: &Rows, y: f32) -> Option<usize> {
        self.row(rows, y).map(Row::line)
    }

    pub fn on_source_row(&self, rows: &Rows, y: f32) -> bool {
        matches!(self.row(rows, y), Some(Row::Source(_)))
    }

    pub fn over_source(&self, mouse: [f32; 2]) -> bool {
        mouse[0] >= self.code && mouse[0] < self.end
    }

    pub fn over_fold(&self, mouse: [f32; 2]) -> bool {
        mouse[0] >= self.number && mouse[0] < self.code
    }

    pub fn mouse_column(&self, x: f32) -> usize {
        ((x - self.code + self.scroll[0]) / self.cell + 0.5).max(0.0) as usize
    }

    pub fn byte(&self, rows: &Rows, buffer: &Buffer, mouse: [f32; 2]) -> usize {
        let line = self.line_at(rows, mouse[1]).unwrap_or_default();
        byte_at_column(buffer, line, self.mouse_column(mouse[0]))
    }

    pub fn symbol_byte(&self, rows: &Rows, buffer: &Buffer, mouse: [f32; 2]) -> usize {
        let line = self.line_at(rows, mouse[1]).unwrap_or_default();
        let col = ((mouse[0] - self.code + self.scroll[0]) / self.cell).max(0.0) as usize;
        byte_at_column(buffer, line, col)
    }

    pub fn caret(&self, rows: &Rows, buffer: &Buffer, at: usize) -> [f32; 2] {
        let line = buffer.line_of(at);
        let row = rows.line_row(line);
        let col = column(buffer.line(line), at - buffer.line_start(line));
        [self.x(col), self.y(rows, row) + self.lh]
    }

    pub fn contains_caret(&self, caret: [f32; 2]) -> bool {
        caret[0] >= self.code && caret[0] < self.end && caret[1] > self.min[1] && caret[1] <= self.max[1] + self.lh
    }

    fn x(&self, col: usize) -> f32 { self.code + col as f32 * self.cell - self.scroll[0] }

    fn y(&self, rows: &Rows, row: usize) -> f32 { self.min[1] + rows.offset(row, self) - self.scroll[1] }
}

fn advance(col: usize, ch: char) -> usize {
    if ch == '\t' { col + TAB - col % TAB } else { col + 1 }
}

pub(super) fn column(text: &str, at: usize) -> usize {
    text.char_indices().take_while(|&(byte, _)| byte < at).fold(0, |col, (_, ch)| advance(col, ch))
}

pub(super) fn byte_at_column(buffer: &Buffer, line: usize, at: usize) -> usize {
    let source = buffer.line(line);
    let mut col = 0;
    for (byte, ch) in source.char_indices() {
        let next = advance(col, ch);
        if at < col + (next - col).div_ceil(2) {
            return buffer.line_start(line) + byte;
        }
        col = next;
    }
    buffer.line_start(line) + source.len()
}

#[derive(Default)]
pub(super) struct Hits {
    pub lens: Option<LensAction>,
    pub fault: Option<usize>,
}

pub(super) fn draw(
    ui: &Ui,
    fonts: &theme::Fonts,
    geometry: &Geometry,
    rows: &Rows,
    buffer: &Buffer,
    tokens: &[Token],
    faults: &[Fault<'_>],
    notes: &[LineNote],
    uses: &[Range<usize>],
    finds: &[Range<usize>],
    matched: Option<(usize, usize)>,
    active: bool,
    hover: bool,
) -> Hits {
    let g = geometry;
    let list = ui.get_window_draw_list();
    let light = theme::is_light();
    let background = if light { theme::SCRIPT_FRAME } else { BACKGROUND };
    list.add_rect(g.min, g.max, ink(background)).filled(true).build();
    let first = rows.row_at(g.scroll[1], g);
    let last = (rows.row_at(g.scroll[1] + g.height(), g) + 1).min(rows.rows.len());
    let cursor = buffer.primary().head;
    let cursor_line = buffer.line_of(cursor);
    let mut hits = Hits::default();
    for row in first..last {
        let y = g.y(rows, row);
        let line = rows.rows[row].line();
        let text_y = y + (g.lh - ui.text_line_height()) * 0.5;
        let line_clip = [g.end, (y + g.lh).min(g.max[1])];

        if let Row::Fault(_, index) = rows.rows[row] {
            let fault = &faults[index];
            let colour = theme::severity_colour(fault.severity);
            let bottom = g.y(rows, row + 1);
            let band = match fault.severity {
                "error" if light => theme::ERROR_SOFT,
                "error" => FAULT_BAND,
                "warning" => theme::WARN_SOFT,
                _ => theme::SCRIPT_LINE,
            };
            list.add_rect([g.min[0], y], [g.end, bottom], ink(band)).filled(true).build();
            list.add_line([g.min[0], bottom - 1.0], [g.end, bottom - 1.0], ink(theme::ERROR_SOFT)).build();
            let centre = (y + bottom) * 0.5;
            let label_x = g.code + ICON + INSET;
            let mut label_right = (g.end - INSET).max(label_x);
            icon::draw_on(ui, &theme::paint(), fault_icon(fault.severity), [g.code, centre - ICON * 0.5], ICON, 1.0);
            if let Some(action) = &fault.action {
                let font = ui.push_font(fonts.regular);
                let button = Button::new(action.id, action.label, action.help).tone(Tone::Primary);
                let width = button.natural(ui);
                let at = g.end - width - INSET;
                let height = ui.frame_height();
                if at >= g.code {
                    let old = ui.cursor_screen_pos();
                    let _clip = ui.push_clip_rect(g.min, g.max, true);
                    ui.set_cursor_screen_pos([at, centre - height * 0.5]);
                    if button.show(ui) {
                        hits.fault = Some(index);
                    }
                    ui.set_cursor_screen_pos(old);
                    label_right = (at - INSET).max(label_x);
                    drop(font);
                    let preview_x = label_right - ui.calc_text_size(action.preview)[0];
                    if preview_x >= label_x + INSET && !action.preview.is_empty() {
                        list.add_text([preview_x, centre - ui.text_line_height() * 0.5], ink(theme::TEXT), action.preview);
                        label_right = preview_x - INSET;
                    }
                }
            }
            let _regular = ui.push_font(fonts.regular);
            ui.with_clip_rect([label_x, y.max(g.min[1])], [label_right, bottom.min(g.max[1])], true, || {
                list.add_text([label_x, centre - ui.text_line_height() * 0.5], ink(theme::TEXT), fault.message);
            });
            if hover && ui.is_mouse_hovering_rect([g.min[0], y], [label_right, bottom.min(g.max[1])]) {
                ui.tooltip(|| {
                    crate::ui::kit::words::paragraph(ui, fault.message, colour, super::popup_width(ui));
                });
            }
            continue;
        }

        let source = buffer.line(line);
        let start = buffer.line_start(line);
        let end = start + source.len();
        let fault = if let Some(Row::Fault(_, index)) = rows.rows.get(row + 1).filter(|r| r.line() == line) {
            Some(&faults[*index])
        } else {
            None
        };
        if fault.is_some() || line == cursor_line {
            let colour = if fault.is_some_and(|f| f.severity == "error") {
                if light { theme::ERROR_SOFT } else { FAULT_ROW }
            } else {
                theme::SCRIPT_LINE
            };
            list.add_rect([g.min[0], y], [g.end, y + g.lh], ink(colour)).filled(true).build();
        }
        let number = (line + 1).to_string();
        let x = g.number - INSET - ui.calc_text_size(&number)[0];
        let number_colour = if line == cursor_line { theme::TEXT } else { tokens::LINE_NUMBER };
        list.add_text([x, text_y], ink(number_colour), &number);
        let centre = y + g.lh * 0.5;
        if buffer.is_foldable(line) && g.code - g.number >= MARK_W {
            let x = g.number + 5.0;
            let (a, b, c) = if buffer.is_folded(line) {
                ([x, centre - 4.0], [x, centre + 4.0], [x + 5.0, centre])
            } else {
                ([x - 1.0, centre - 2.0], [x + 7.0, centre - 2.0], [x + 3.0, centre + 3.0])
            };
            list.add_triangle(a, b, c, ink(theme::DIM)).filled(true).build();
            if hover && ui.is_mouse_hovering_rect([g.number, y], [g.code, y + g.lh]) {
                ui.tooltip(|| ui.text(if buffer.is_folded(line) { "Expand this block" } else { "Collapse this block" }));
            }
        }
        if let Some(fault) = fault {
            icon::draw_on(ui, &theme::paint(), fault_icon(fault.severity), [g.code - ICON, centre - ICON * 0.5], ICON, 1.0);
        }

        ui.with_clip_rect([g.code, y.max(g.min[1])], line_clip, true, || {
            let x = |byte: usize| g.x(column(source, byte.saturating_sub(start)));
            let rectangle = |r: Range<usize>, colour, including_newline: bool| {
                if r.start >= r.end || r.end <= start || r.start > end || (!including_newline && r.start == end) {
                    return;
                }
                let after = if including_newline && r.end > end { g.cell } else { 0.0 };
                list.add_rect([x(r.start.max(start)), y], [x(r.end.min(end)) + after, y + g.lh], ink(colour))
                    .filled(true).build();
            };
            let first_col = (g.scroll[0] / g.cell) as usize;
            let last_col = ((g.scroll[0] + g.end - g.code) / g.cell).ceil() as usize;
            let indent = source.chars().take_while(|ch| ch.is_whitespace()).fold(0, advance);
            let first_guide = TAB.max(first_col.div_ceil(TAB) * TAB);
            for col in (first_guide..=indent.min(last_col)).step_by(TAB) {
                list.add_line([g.x(col), y], [g.x(col), y + g.lh], ink(theme::SCRIPT_MARK)).build();
            }
            for r in uses.iter().filter(|r| uses.len() > 1 && r.end > start && r.start < end) {
                rectangle(r.clone(), theme::SCRIPT_MARK, false);
            }
            let find_first = finds.partition_point(|r| r.end <= start);
            for r in finds[find_first..].iter().take_while(|r| r.start < end) {
                rectangle(r.clone(), theme::ACCENT_SOFT, false);
            }
            for selection in buffer.cursors() {
                rectangle(selection.range(), theme::ACCENT_SOFT, true);
            }
            if let Some((a, b)) = matched {
                for byte in [a, b] {
                    if byte >= start && byte < end {
                        list.add_rect([x(byte), y], [x(byte) + g.cell, y + g.lh], ink(theme::ACCENT_BRIGHT)).build();
                    }
                }
            }

            let draw_start = byte_at_column(buffer, line, first_col);
            let draw_end = byte_at_column(buffer, line, last_col).min(end);
            let first_token = tokens.partition_point(|token| token.range.end <= draw_start);
            let mut at = draw_start;
            let draw = |range: Range<usize>, colour| {
                if range.is_empty() {
                    return;
                }
                let mut col = column(source, range.start - start);
                let mut x = g.x(col);
                let mut segment = range.start;
                for (offset, _) in buffer.text()[range.clone()].match_indices('\t') {
                    let tab = range.start + offset;
                    let prefix = &buffer.text()[segment..tab];
                    if !prefix.is_empty() {
                        list.add_text([x, text_y], ink(colour), prefix);
                    }
                    col += prefix.chars().count();
                    col = advance(col, '\t');
                    x = g.x(col);
                    segment = tab + 1;
                }
                if segment < range.end {
                    list.add_text([x, text_y], ink(colour), &buffer.text()[segment..range.end]);
                }
            };
            for token in tokens[first_token..].iter().take_while(|token| token.range.start < draw_end) {
                let from = at.max(token.range.start);
                let to = draw_end.min(token.range.end);
                if from >= to { continue; }
                draw(at..from, theme::TEXT);
                draw(from..to, colour(token.kind, light));
                at = to;
            }
            draw(at..draw_end, theme::TEXT);

            if buffer.is_folded(line) {
                let left = x(end) + g.cell;
                list.add_rect([left, y + 2.0], [left + 3.0 * g.cell, y + g.lh - 2.0], ink(theme::LINE_STRONG)).build();
                list.add_text([left + g.cell, text_y], ink(theme::DIM), "…");
            }
            let mut next = row + 1;
            while let Some(Row::Fault(fault_line, n)) = rows.rows.get(next).copied() {
                if fault_line != line { break; }
                let fault = &faults[n];
                let left = x(fault.range.start.clamp(start, end));
                let lo = left.max(g.code);
                let hi = x(fault.range.end.clamp(start, end)).max(left + g.cell).min(g.end);
                let colour = ink(theme::severity_colour(fault.severity));
                let base = y + g.lh - 2.0;
                let mut px = lo;
                while px < hi {
                    let mid = (px + 2.0).min(hi);
                    let end = (px + 4.0).min(hi);
                    list.add_line([px, base], [mid, base - 1.5], colour).build();
                    list.add_line([mid, base - 1.5], [end, base], colour).build();
                    px = end;
                }
                next += 1;
            }
            if active {
                for selection in buffer.cursors().iter().filter(|s| buffer.line_of(s.head) == line) {
                    let x = x(selection.head);
                    list.add_line([x, y + 1.0], [x, y + g.lh - 1.0], ink(theme::TEXT)).build();
                }
            }
            let first_note = notes.partition_point(|note| note.line < line);
            for note in notes[first_note..].iter().take_while(|n| n.line == line) {
                let mut left = x(end) + 2.0 * g.cell;
                list.add_text([left, text_y], ink(theme::FAINT), &note.text);
                left += ui.calc_text_size(&note.text)[0];
                for (i, (title, action)) in note.links.iter().enumerate() {
                    if i > 0 || !note.text.is_empty() {
                        left += 2.0 * g.cell;
                    }
                    let right = left + ui.calc_text_size(title)[0];
                    let over = hover && ui.is_mouse_hovering_rect([left.max(g.code), y], [right.min(g.end), y + g.lh]);
                    if over {
                        ui.set_mouse_cursor(Some(MouseCursor::Hand));
                        if ui.is_mouse_clicked(MouseButton::Left) {
                            hits.lens = Some(*action);
                        }
                    }
                    list.add_text([left, text_y], ink(if over { theme::TEXT } else { theme::ACCENT_BRIGHT }), title);
                    left = right;
                }
            }
        });
    }

    list.add_rect([g.end, g.min[1]], g.max, ink(theme::SCRIPT_MARK)).filled(true).build();
    let total = rows.offset(rows.rows.len(), g).max(1.0);
    let height = g.height();
    let mark_y = |row: usize| g.min[1] + height * rows.offset(row, g) / total;
    if rows.max_scroll(g) > 0.0 {
        let thumb_y = mark_y(first);
        let thumb_h = (height * height / total).max(4.0);
        list.add_rect([g.end + 1.0, thumb_y], [g.max[0] - 1.0, (thumb_y + thumb_h).min(g.max[1])], ink(theme::SCRIPT_MARK))
            .filled(true).build();
    }
    let marker = |line: usize, colour| {
        let y = mark_y(rows.line_row(line));
        list.add_line([g.end + 2.0, y], [g.max[0] - 2.0, y], ink(colour)).thickness(2.0).build();
    };
    // Coalesce markers into pixels so 20,000 matches still draw a bounded
    // number of marks. Range starts are in source order.
    let mut last_pixel = None;
    for found in finds {
        let line = buffer.line_of(found.start);
        let pixel = mark_y(rows.line_row(line)) as i32;
        if last_pixel != Some(pixel) {
            marker(line, theme::ACCENT_BRIGHT);
            last_pixel = Some(pixel);
        }
    }
    for fault in faults {
        marker(buffer.line_of(fault.range.start), theme::severity_colour(fault.severity));
    }
    hits
}

fn fault_icon(severity: &str) -> Icon {
    match severity {
        "error" => Icon::Error,
        "warning" => Icon::Warning,
        _ => Icon::Info,
    }
}

fn colour(kind: TokenKind, light: bool) -> [f32; 4] {
    use TokenKind as K;
    match kind {
        K::Keyword | K::Type if light => theme::rgb(0, 90, 150),
        K::Function | K::Event | K::Api if light => theme::rgb(112, 78, 20),
        K::Variable | K::Parameter | K::Property | K::Label | K::Namespace if light => theme::rgb(18, 83, 117),
        K::Enum | K::EnumMember | K::Constant | K::String | K::Number | K::Capability if light => theme::rgb(62, 94, 31),
        K::Keyword | K::Type => theme::rgb(114, 185, 235),
        K::Function | K::Event | K::Api => theme::rgb(230, 211, 154),
        K::Variable | K::Parameter | K::Property | K::Label | K::Namespace => theme::rgb(153, 207, 237),
        K::Enum | K::EnumMember | K::Constant | K::String | K::Number | K::Capability => theme::rgb(180, 214, 158),
        K::Comment => theme::DIM,
        K::Error => theme::ERROR,
        _ => theme::TEXT,
    }
}
