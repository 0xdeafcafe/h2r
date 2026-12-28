//! An editable source canvas. The document owns its source, and the canvas
//! keeps the working buffer, selection, folds and history for that document.

mod input;
mod paint;
mod search;

use std::ops::Range;

use code_edit::{Buffer, Completion, FindOptions, Language, Selection, Token};
use dear_imgui_rs::{ButtonFlags, InvisibleButtonOptions, MouseButton, Ui};
use input::Modifiers;

use super::{MenuAction, MenuChoice, NameFilter, caret_menu, completion_window_active, doc_blocks, popup_width};
use crate::app::rules_edit::{self, Choice, Edit, LensAction, LineNote};
use crate::theme::{self, Fonts};
use crate::ui::kit::focus;

pub(crate) use input::{end_frame, menu_edit, text_owner};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Fault<'a> {
    pub range: Range<usize>,
    pub severity: &'a str,
    pub message: &'a str,
    pub action: Option<FaultAction<'a>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FaultAction<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub preview: &'a str,
    pub help: &'a str,
}

/// Where the running game is on a line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Went {
    #[default]
    Quiet,
    /// It has gone past this line: a bar beside the text.
    Past,
    /// It ran a moment ago.
    Ran,
    /// A script waits here.
    Waits,
    /// The game is held here.
    Held,
}

/// What the running game says of one line, and the stop set on it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LineMark {
    /// 0-based.
    pub line: usize,
    pub went: Went,
    /// Said at the line's end, right-aligned: "Ran 3 s ago".
    pub words: String,
    /// What the line's value is in the game: `5 alive`.
    pub value: String,
    /// A stop is set on the line.
    pub stop: bool,
}

#[derive(Default)]
pub(crate) struct View<'a> {
    pub cursor: Option<usize>,
    pub edit: Option<Edit>,
    pub reveal: bool,
    /// The cursor or the edit asked for leaves the keyboard where it is.
    pub quiet: bool,
    pub faults: &'a [Fault<'a>],
    pub notes: &'a [LineNote],
    pub fixes: &'a [Choice],
    pub fold: Option<usize>,
    pub diagnostic_stamp: u64,
    /// What the running game says, in line order.
    pub lines: &'a [LineMark],
    /// Draw the whole text small at the right edge, in place of the bar.
    pub overview: bool,
    /// Whether a press left of a line's number sets a stop there. Why not,
    /// when it can not.
    pub stops: Option<Result<(), &'a str>>,
    /// The page has a finder of its own, and these are what it found here:
    /// the find keys are the page's ([`Response::find`]).
    pub finder: Option<&'a [Range<usize>]>,
}

#[derive(Default)]
pub(crate) struct Response {
    /// The page's finder was asked for, with its replacement or without.
    pub find: Option<bool>,
    /// Undo (or, `false`, Redo) reached a change made to several texts at
    /// once, which the page steps.
    pub beyond: Option<bool>,
    pub focused: bool,
    pub changed: bool,
    pub cursor: usize,
    pub hovered: Option<usize>,
    pub definition: Option<usize>,
    pub signature: Option<String>,
    pub lens: Option<LensAction>,
    pub fault_action: Option<usize>,
    /// The line whose stop was pressed, 0-based.
    pub stop: Option<usize>,
    pub rect: [f32; 4],
    /// Where the cursor's line starts under the cursor, on the screen.
    pub caret: [f32; 2],
    pub fixes: bool,
    pub close_fixes: bool,
    pub rename: bool,
    pub format: bool,
    pub check: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Editor {
    pub(crate) buffer: Buffer,
    layout: paint::Rows,
    painted: Option<((u64, u64), Vec<Token>)>,
    search: search::Search,
    lookup: Option<Query>,
    over: Option<Query>,
    completions: Vec<Completion>,
    completion_manual: bool,
    completion_filter: Option<NameFilter>,
    completion_window: u32,
    choice: usize,
    follow_choice: bool,
    longest_line: usize,
    scroll: [f32; 2],
    focus_next: bool,
    keyboard: bool,
    nav: bool,
    drag: Option<input::Drag>,
    /// Stops can be set in the text shown.
    stops: bool,
    /// The page has a finder of its own, and what it was asked for.
    finder: bool,
    asked: Option<bool>,
    /// Undo or Redo of a step that is the page's.
    beyond: Option<bool>,
}

#[derive(Clone, Debug)]
struct Query {
    revision: u64,
    at: usize,
    signature: Option<String>,
    documentation: Option<String>,
    link: bool,
    uses: Vec<Range<usize>>,
    brackets: Option<(usize, usize)>,
}

impl Editor {
    /// The finder over the text is open.
    pub(crate) fn finds(&self) -> bool {
        self.search.open
    }

    /// Opens the finder over the text, or shuts it.
    pub(crate) fn toggle_find(&mut self) {
        if self.search.open {
            self.search.open = false;
        } else {
            self.search.begin(&self.buffer, false);
        }
    }

    /// Trades places with a second view of the same text: the cursors and how
    /// far each is scrolled. What can be undone stays here.
    pub(crate) fn trade(&mut self, other: &mut Self) {
        let (mine, theirs) = (self.buffer.cursors().to_vec(), other.buffer.cursors().to_vec());
        self.buffer.set_cursors(theirs);
        other.buffer.set_cursors(mine);
        std::mem::swap(&mut self.scroll, &mut other.scroll);
        self.focus_next = true;
    }

    /// Apply a caller's format, quick fix, or snippet as one transaction.
    pub(crate) fn apply(&mut self, edit: Edit) {
        // Keep the unchanged ends so byte anchors outside the edit survive.
        let (old, new) = (self.buffer.text(), edit.text.as_str());
        let mut start = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
        while !old.is_char_boundary(start) {
            start -= 1;
        }
        let mut tail = old[start..].bytes().rev().zip(new[start..].bytes().rev())
            .take_while(|(a, b)| a == b).count();
        while !old.is_char_boundary(old.len() - tail) {
            tail -= 1;
        }
        let end = old.len() - tail;
        let cursors = vec![match edit.select {
            Some((anchor, head)) => Selection { anchor, head },
            None => Selection::at(edit.cursor),
        }];
        if old == new {
            self.buffer.set_cursors(cursors);
        } else {
            self.buffer.replace_with_cursors(start..end, &new[start..new.len() - tail], cursors);
        }
    }

    pub(crate) fn show(
        &mut self,
        ui: &Ui,
        fonts: &Fonts,
        id: &str,
        text: &mut String,
        language: &dyn Language,
        view: View<'_>,
    ) -> Response {
        let _id = ui.push_id(id);
        let handed = view.edit.is_some() || view.cursor.is_some();
        let mut reveal = self.focus_next || view.reveal || view.cursor.is_some() || view.edit.is_some();
        if self.buffer.sync(text) {
            self.completions.clear();
        }
        let revision = self.buffer.revision();
        if let Some(edit) = view.edit {
            self.apply(edit);
            self.focus_next = !view.quiet;
        }
        if let Some(cursor) = view.cursor {
            self.buffer.jump(cursor);
            self.focus_next = !view.quiet;
        }
        if self.search.open {
            reveal |= self.search.draw(ui, &mut self.buffer, &mut self.focus_next);
        }
        if self.painted.as_ref().is_some_and(|((revision, _), _)| *revision != self.buffer.revision()) {
            self.completions.clear();
        }
        self.refresh(language, view.diagnostic_stamp);
        if let Some(line) = view.fold {
            self.buffer.toggle_fold(line);
            self.layout.invalidate();
        }

        let mut response = Response::default();
        self.stops = matches!(view.stops, Some(Ok(())));
        self.finder = view.finder.is_some();
        if self.finder {
            self.search.open = false;
        }
        // Keys pressed in the frame a page hands the text over were meant for
        // what handed it over: a Return on a list is no line of the text.
        let handed = !self.keyboard && handed;
        let [width, height] = ui.content_region_avail();
        let canvas = ui.get_id(id).raw();
        if std::mem::take(&mut self.focus_next) {
            input::focus(canvas);
            self.keyboard = true;
        }
        // The canvas owns its left-click selection. Let kit buttons in
        // diagnostic bands take left clicks through ImGui normally.
        ui.invisible_button_options(id, [width.max(1.0), height.max(1.0)],
            InvisibleButtonOptions::new().flags(ButtonFlags::ENABLE_NAV | ButtonFlags::ALLOW_OVERLAP)
                .mouse_button(MouseButton::Right));
        let (min, max) = ui.item_rect();
        let hover = ui.is_item_hovered();
        let mut faults = view.faults;
        let mut notes = view.notes;
        let mut lines = view.lines;
        if self.buffer.revision() != revision {
            faults = &[];
            notes = &[];
            lines = &[];
        }
        self.layout.sync(&self.buffer, faults);
        let font = ui.push_font(fonts.editor_code);
        let mut geometry = paint::Geometry::new(ui, &self.buffer, min, max, self.longest_line, view.overview);
        self.clamp_scroll(&geometry);
        geometry.scroll = self.scroll;
        let before = self.buffer.primary().head;
        let modifiers = Modifiers::read(ui);
        let mouse = ui.io().mouse_pos();
        let click = hover && ui.is_mouse_clicked(MouseButton::Left)
            && (mouse[0] >= geometry.end || geometry.on_source_row(&self.layout, mouse[1]));
        if click {
            input::focus(canvas);
        }
        let nav = focus::owns(ui, canvas);
        let menu_pointer = !click && completion_window_active(std::mem::take(&mut self.completion_window));
        if click || (nav && (!self.nav || ui.is_item_activated())) {
            self.keyboard = true;
        }
        self.nav = nav;
        if !nav || input::another_item_active(canvas) {
            self.keyboard = false;
        }
        let menu = input::take_menu(canvas);
        if menu.is_some() {
            input::focus(canvas);
            self.keyboard = true;
        }
        response.rect = [min[0], min[1], max[0] - min[0], max[1] - min[1]];

        self.mouse(ui, &geometry, hover, click, mouse, modifiers, &mut response);

        if self.keyboard {
            input::claim(canvas, self.drag.is_none());
            if !handed {
                let mut keys = input::Keys::new(ui, modifiers, menu);
                reveal |= self.keys(ui, &mut keys, language, view.fixes, geometry.page_lines(), &mut response);
            }
        }
        if self.buffer.revision() != revision {
            faults = &[];
            notes = &[];
            lines = &[];
        }
        self.refresh(language, view.diagnostic_stamp);
        geometry.measure_width(self.longest_line);
        let head = self.buffer.primary().head;
        if reveal || (self.keyboard && before != head) {
            let line = self.buffer.line_of(head);
            if self.buffer.reveal(line) { self.layout.invalidate(); }
            self.layout.sync(&self.buffer, faults);
            if self.drag.is_none() { self.follow(&geometry, head); }
        } else {
            self.layout.sync(&self.buffer, faults);
        }
        self.clamp_scroll(&geometry);
        geometry.scroll = self.scroll;

        let revision_now = self.buffer.revision();
        if self.keyboard && self.lookup.as_ref().is_none_or(|q| q.revision != revision_now || q.at != head) {
            self.lookup = Some(Query {
                revision: revision_now,
                at: head,
                signature: language.signature(self.buffer.text(), head),
                uses: self.uses(language, head),
                brackets: self.buffer.matching_bracket(head, language.pairs()),
                documentation: None,
                link: false,
            });
        }
        response.signature = self.lookup.as_ref().filter(|_| self.keyboard || menu_pointer).and_then(|q| q.signature.clone());
        let query = self.lookup.as_ref().filter(|_| self.keyboard);
        let uses = query.map_or(&[][..], |q| q.uses.as_slice());
        let brackets = query.and_then(|q| q.brackets);
        let finds = match view.finder {
            // The page found them in the text as it was before this frame.
            Some(finds) if self.buffer.revision() == revision => finds,
            Some(_) => &[],
            None => self.search.matches(&self.buffer),
        };
        let tokens = self.painted.as_ref().map_or(&[][..], |(_, tokens)| tokens.as_slice());
        let hits = paint::draw(
            ui, fonts, &geometry, &self.layout, &self.buffer, tokens, faults, notes, lines, view.stops, view.overview, uses, finds,
            brackets, self.keyboard, hover,
        );
        response.lens = hits.lens;
        response.fault_action = hits.fault;
        response.stop = response.stop.or(hits.stop);
        let at = geometry.caret(&self.layout, &self.buffer, head);
        response.caret = at;
        if self.keyboard {
            input::ime(at, geometry.lh);
        }
        if hover && geometry.over_source(mouse) && geometry.on_source_row(&self.layout, mouse[1])
            && !ui.is_mouse_down(MouseButton::Left)
        {
            response.hovered = Some(geometry.symbol_byte(&self.layout, &self.buffer, mouse));
        }
        drop(font);
        self.context_menu(ui, language, hover, at, &mut response);
        let fixes = if response.close_fixes { &[][..] } else { view.fixes };
        if (self.keyboard || menu_pointer) && (!fixes.is_empty() || !self.completions.is_empty()) && geometry.contains_caret(at) {
            self.popup(ui, fonts, &format!("{id}-choices"), at, fixes, &mut response);
            if menu_pointer && !ui.is_mouse_down(MouseButton::Left) {
                self.focus_next = true;
            }
        } else if let Some(byte) = response.hovered {
            self.hover(ui, fonts, byte, modifiers.command, language, faults);
        }

        response.find = self.asked.take();
        response.beyond = self.beyond.take();
        response.cursor = self.buffer.primary().head;
        response.changed = revision != self.buffer.revision() && self.buffer.text() != text;
        if response.changed {
            text.clear();
            text.push_str(self.buffer.text());
        }
        response.focused = self.keyboard || menu_pointer;
        if self.keyboard {
            input::register(ui, canvas, &self.buffer);
        }
        crate::ui::interact::document_text(self.keyboard);
        response
    }

    fn refresh(&mut self, language: &dyn Language, diagnostic_stamp: u64) {
        let revision = (self.buffer.revision(), diagnostic_stamp);
        if self.painted.as_ref().is_some_and(|(stamp, _)| *stamp == revision) {
            return;
        }
        if self.painted.as_ref().is_some_and(|((_, stamp), _)| *stamp != diagnostic_stamp)
            && !self.completions.is_empty()
        {
            self.complete(language, None, self.completion_manual);
        }
        let text = self.buffer.text();
        self.longest_line = text.split('\n').map(|line| paint::column(line, line.len())).max().unwrap_or_default();
        let mut tokens = language.tokens(text);
        tokens.retain(|t| t.range.start < t.range.end && text.get(t.range.clone()).is_some());
        tokens.sort_by_key(|t| t.range.start);
        let mut end = 0;
        tokens.retain(|token| {
            if token.range.start < end {
                return false;
            }
            end = token.range.end;
            true
        });
        self.buffer.set_folds(language.folds(text));
        self.painted = Some((revision, tokens));
        self.lookup = None;
        self.over = None;
        self.layout.invalidate();
    }

    fn uses(&self, language: &dyn Language, head: usize) -> Vec<Range<usize>> {
        let uses = language.uses(self.buffer.text(), head);
        if !uses.is_empty() {
            return uses;
        }
        let word = &self.buffer.text()[self.buffer.word_at(head)];
        if word.is_empty() || !word.chars().any(|ch| ch.is_alphanumeric() || ch == '_') {
            return Vec::new();
        }
        self.buffer.find_all(word, FindOptions { case_sensitive: true, whole_word: true, ..Default::default() })
            .unwrap_or_default()
    }

    fn popup(&mut self, ui: &Ui, fonts: &Fonts, id: &str, at: [f32; 2], fixes: &[Choice], response: &mut Response) {
        let is_fix = !fixes.is_empty();
        let visible = self.visible_completions();
        let rows: Vec<_> = if is_fix {
            fixes.iter().map(|c| MenuChoice {
                label: &c.label, detail: &c.detail, kind: None, secondary: None,
            }).collect()
        } else {
            visible.iter().map(|&i| {
                let c = &self.completions[i];
                MenuChoice { label: &c.label, detail: &c.detail, kind: c.kind.as_deref(), secondary: c.secondary.as_deref() }
            }).collect()
        };
        if rows.is_empty() {
            return;
        }
        self.choice = self.choice.min(rows.len() - 1);
        let details = if is_fix {
            fixes.get(self.choice).map_or("", |c| c.doc.as_str())
        } else {
            self.completions[visible[self.choice]].documentation.as_str()
        };
        let signature = if is_fix { Some("Quick fixes") } else { response.signature.as_deref() };
        let available: Vec<_> = self.completions.iter().map(|c| NameFilter::for_kind(c.kind.as_deref())).collect();
        let filters = (!is_fix).then_some((self.completion_filter, available.as_slice()));
        let follow = std::mem::take(&mut self.follow_choice);
        let (action, window) = caret_menu(ui, fonts, id, at, signature, &rows, self.choice, follow, details, filters);
        self.completion_window = window;
        match action {
            Some(MenuAction::Pick(which)) => {
                self.accept(if is_fix { which } else { visible[which] }, fixes, response);
                self.focus_next = true;
            }
            Some(MenuAction::Filter(filter)) => {
                self.completion_filter = filter;
                self.choice = 0;
                self.follow_choice = true;
                self.focus_next = true;
            }
            None => {}
        }
    }

    fn visible_completions(&mut self) -> Vec<usize> {
        let Some(filter) = self.completion_filter else {
            return (0..self.completions.len()).collect();
        };
        let visible: Vec<_> = self.completions.iter().enumerate()
            .filter_map(|(i, c)| (NameFilter::for_kind(c.kind.as_deref()) == filter).then_some(i))
            .collect();
        if visible.is_empty() {
            self.completion_filter = None;
            return (0..self.completions.len()).collect();
        }
        visible
    }

    fn accept(&mut self, which: usize, fixes: &[Choice], response: &mut Response) {
        if let Some(fix) = fixes.get(which) {
            self.apply(fix.edit.clone());
            response.close_fixes = true;
        } else if let Some(item) = self.completions.get(which) {
            self.buffer.replace_with_cursors(item.edit.0.clone(), &item.edit.1, vec![item.selection.as_ref().map_or_else(
                    || Selection::at(item.cursor),
                    |selection| Selection { anchor: selection.start, head: selection.end },
                )]);
        }
        self.completions.clear();
        self.choice = 0;
    }

    fn hover(&mut self, ui: &Ui, fonts: &Fonts, at: usize, command: bool, language: &dyn Language, faults: &[Fault<'_>]) {
        let revision = self.buffer.revision();
        if self.over.as_ref().is_none_or(|q| q.revision != revision || q.at != at) {
            self.over = Some(Query {
                revision,
                at,
                signature: None,
                uses: Vec::new(),
                brackets: None,
                documentation: language.hover(self.buffer.text(), at),
                link: language.is_link(self.buffer.text(), at),
            });
        }
        let over = self.over.as_ref().expect("query at pointer");
        if command && over.link {
            ui.set_mouse_cursor(Some(dear_imgui_rs::MouseCursor::Hand));
        }
        let faults: Vec<_> = faults.iter().filter(|f| f.range.start <= at && at <= f.range.end).collect();
        if over.documentation.is_none() && faults.is_empty() {
            return;
        }
        ui.tooltip(|| {
            let width = popup_width(ui);
            for fault in faults {
                crate::ui::kit::words::paragraph(ui, fault.message, theme::severity_colour(fault.severity), width);
            }
            if let Some(doc) = &over.documentation {
                doc_blocks(ui, fonts, &rules_edit::hover_blocks(doc), width);
            }
        });
    }

    fn clamp_scroll(&mut self, geometry: &paint::Geometry) {
        self.scroll[1] = self.scroll[1].clamp(0.0, self.layout.max_scroll(geometry));
        self.scroll[0] = self.scroll[0].clamp(0.0, geometry.horizontal);
    }

    fn follow(&mut self, geometry: &paint::Geometry, head: usize) {
        let line = self.buffer.line_of(head);
        let Some(row) = self.layout.source_row(line) else { return };
        let y = self.layout.offset(row, geometry);
        // What is wrong with the line is said under it, and comes along.
        let foot = self.layout.offset(self.layout.after(row), geometry);
        let visible = geometry.height();
        if y < self.scroll[1] {
            self.scroll[1] = y;
        } else if foot > self.scroll[1] + visible {
            self.scroll[1] = (foot - visible).clamp(0.0, y);
        }
        let x = paint::column(self.buffer.line(line), head - self.buffer.line_start(line)) as f32 * geometry.cell;
        let width = (geometry.end - geometry.code).max(geometry.cell);
        if x < self.scroll[0] {
            self.scroll[0] = x;
        } else if x + geometry.cell > self.scroll[0] + width {
            self.scroll[0] = (x + geometry.cell - width).max(0.0);
        }
    }
}

/// A line command is handled by the canvas even if the Edit menu was
/// opened with the mouse and has temporarily taken ImGui's window focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Find,
}
