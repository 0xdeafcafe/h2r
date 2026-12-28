use std::collections::{BTreeMap, VecDeque};
use std::ops::Range;

const INDENT: &str = "    ";
const TYPING_INTERVAL_MS: u64 = 750;
const HISTORY_LIMIT: usize = 256;

/// A directed selection in UTF-8 bytes. The head is the moving end.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub const fn at(byte: usize) -> Self {
        Self {
            anchor: byte,
            head: byte,
        }
    }

    pub fn range(self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    pub fn is_empty(self) -> bool {
        self.anchor == self.head
    }

    fn map(self, mut map: impl FnMut(usize) -> usize) -> Self {
        Self {
            anchor: map(self.anchor),
            head: map(self.head),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    LineStart,
    LineEnd,
    Start,
    End,
}

#[derive(Clone, Debug)]
struct Change {
    before: Range<usize>,
    after: Range<usize>,
    removed: String,
    added: String,
}

impl Change {
    fn range(&self, forward: bool) -> &Range<usize> {
        if forward { &self.before } else { &self.after }
    }

    fn replacement(&self, forward: bool) -> &str {
        if forward { &self.added } else { &self.removed }
    }
}

#[derive(Clone, Debug)]
struct Action {
    changes: Vec<Vec<Change>>,
    transaction: Option<u64>,
    before: Vec<Selection>,
    after: Vec<Selection>,
    marks_before: BTreeMap<u64, usize>,
    marks_after: BTreeMap<u64, usize>,
}

#[derive(Clone, Debug)]
struct Fold {
    span: Range<usize>,
    collapsed: bool,
}

#[derive(Clone, Debug)]
struct FoldHeader {
    line: usize,
    end: usize,
    index: usize,
    collapsed: bool,
}

#[derive(Clone, Debug)]
struct CursorEdit {
    range: Range<usize>,
    replacement: Option<String>,
    anchor: usize,
    head: usize,
}

/// The source, selections and edit history for one document.
#[derive(Clone, Debug)]
pub struct Buffer {
    text: String,
    revision: u64,
    cursors: Vec<Selection>,
    vertical_columns: Option<Vec<usize>>,
    lines: Vec<usize>,
    visible: Vec<usize>,
    folds: Vec<Fold>,
    fold_headers: Vec<FoldHeader>,
    marks: BTreeMap<u64, usize>,
    pub(crate) find_scope: Option<Vec<Range<usize>>>,
    pub(crate) find_scope_pinned: bool,
    undo: VecDeque<Action>,
    redo: Vec<Action>,
    last_typing: Option<u64>,
}

impl Default for Buffer {
    fn default() -> Self {
        Self::new("")
    }
}

impl Buffer {
    pub fn new(text: &str) -> Self {
        let mut buffer = Self {
            text: text.to_owned(),
            revision: 0,
            cursors: vec![Selection::at(0)],
            vertical_columns: None,
            lines: Vec::new(),
            visible: Vec::new(),
            folds: Vec::new(),
            fold_headers: Vec::new(),
            marks: BTreeMap::new(),
            find_scope: None,
            find_scope_pinned: false,
            undo: VecDeque::new(),
            redo: Vec::new(),
            last_typing: None,
        };
        buffer.refresh_lines();
        buffer
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Changes on every text edit, including syncing, undoing and redoing.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Adopt source supplied by the owning document and clear obsolete history.
    pub fn sync(&mut self, text: &str) -> bool {
        if self.text == text {
            return false;
        }
        let prefix = self
            .text
            .chars()
            .zip(text.chars())
            .take_while(|(old, new)| old == new)
            .map(|(ch, _)| ch.len_utf8())
            .sum::<usize>();
        let suffix = self.text[prefix..]
            .chars()
            .rev()
            .zip(text[prefix..].chars().rev())
            .take_while(|(old, new)| old == new)
            .map(|(ch, _)| ch.len_utf8())
            .sum::<usize>();
        let edits = vec![(
            prefix..self.text.len() - suffix,
            text[prefix..text.len() - suffix].to_owned(),
        )];
        let changes = self.prepare_changes(edits).unwrap_or_default();
        let cursors = self
            .cursors
            .iter()
            .map(|cursor| cursor.map(|byte| translate(&changes, byte, true, true)))
            .collect();
        self.apply_changes(&changes, true);
        self.finish_change(cursors);
        self.undo.clear();
        self.redo.clear();
        self.last_typing = None;
        true
    }

    pub fn cursors(&self) -> &[Selection] {
        &self.cursors
    }

    pub fn primary(&self) -> Selection {
        self.cursors[0]
    }

    pub fn set_cursors(&mut self, cursors: Vec<Selection>) {
        if !self.find_scope_pinned {
            self.find_scope = None;
        }
        self.set_cursors_for_search(cursors);
    }

    pub(crate) fn set_cursors_for_search(&mut self, cursors: Vec<Selection>) {
        self.last_typing = None;
        self.vertical_columns = None;
        self.update_cursors(cursors);
    }

    pub fn jump(&mut self, byte: usize) {
        self.set_cursors(vec![Selection::at(byte)]);
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    pub fn line(&self, line: usize) -> &str {
        &self.text[self.line_start(line)..self.line_end(line)]
    }

    pub fn line_start(&self, line: usize) -> usize {
        self.lines.get(line).copied().unwrap_or(self.text.len())
    }

    pub fn line_of(&self, byte: usize) -> usize {
        self.lines.partition_point(|start| *start <= byte) - 1
    }

    fn line_end(&self, line: usize) -> usize {
        let Some(next) = self.lines.get(line.saturating_add(1)) else {
            return self.text.len();
        };
        let before_newline = *next - 1;
        if before_newline > self.line_start(line)
            && self.text.as_bytes()[before_newline - 1] == b'\r'
        {
            before_newline - 1
        } else {
            before_newline
        }
    }

    fn line_ending(&self, line: usize) -> &str {
        let ending = &self.text[self.line_end(line)..self.line_start(line.saturating_add(1))];
        if !ending.is_empty() {
            ending
        } else if line > 0 {
            &self.text[self.line_end(line - 1)..self.line_start(line)]
        } else {
            "\n"
        }
    }

    pub fn word_at(&self, byte: usize) -> Range<usize> {
        let byte = self.text.floor_char_boundary(byte.min(self.text.len()));
        let mut start = byte;
        let mut end = byte;
        while let Some(ch) = self.text[..start]
            .chars()
            .next_back()
            .filter(|ch| is_word(*ch))
        {
            start -= ch.len_utf8();
        }
        while let Some(ch) = self.text[end..].chars().next().filter(|ch| is_word(*ch)) {
            end += ch.len_utf8();
        }
        start..end
    }

    /// Replace one valid range. Invalid UTF-8 offsets leave the document untouched.
    pub fn replace(&mut self, range: Range<usize>, text: &str) -> bool {
        self.edit_many(vec![(range, text.to_owned())])
    }

    /// Apply non-overlapping edits in source coordinates as one undo step.
    pub fn edit_many(&mut self, edits: Vec<(Range<usize>, String)>) -> bool {
        self.edit_with(edits, None, |this, changes| {
            this.cursors
                .iter()
                .map(|cursor| cursor.map(|byte| translate(changes, byte, true, true)))
                .collect()
        })
    }

    pub fn insert(&mut self, text: &str) -> bool {
        let edits = self
            .cursors
            .iter()
            .map(|cursor| CursorEdit {
                range: cursor.range(),
                replacement: Some(text.to_owned()),
                anchor: text.len(),
                head: text.len(),
            })
            .collect();
        self.edit_cursors(edits, None)
    }

    pub fn type_text(&mut self, text: &str, pairs: &[(char, char)], now_ms: u64) -> bool {
        let mut chars = text.chars();
        let (Some(typed), None) = (chars.next(), chars.next()) else {
            return !text.is_empty() && self.insert(text);
        };
        let closing = pairs.iter().any(|&(_, close)| close == typed);
        let matching = pairs.iter().find(|&&(open, _)| open == typed);
        let mut structural = false;
        let edits = self
            .cursors
            .iter()
            .map(|cursor| {
                let range = cursor.range();
                let next = self.text[range.end..].chars().next();
                if range.is_empty() && closing && next == Some(typed) {
                    structural = true;
                    return CursorEdit {
                        range,
                        replacement: None,
                        anchor: typed.len_utf8(),
                        head: typed.len_utf8(),
                    };
                }
                if let Some(&(_, close)) = matching
                    && (!range.is_empty() || next.is_none_or(|next| !is_word(next)))
                    && (typed != close || !is_escaped(&self.text, range.start))
                {
                    structural = true;
                    let content = &self.text[range.clone()];
                    let start = typed.len_utf8();
                    let end = start + content.len();
                    return CursorEdit {
                        range,
                        replacement: Some(format!("{typed}{content}{close}")),
                        anchor: if cursor.anchor <= cursor.head {
                            start
                        } else {
                            end
                        },
                        head: if cursor.anchor <= cursor.head {
                            end
                        } else {
                            start
                        },
                    };
                }
                CursorEdit {
                    range,
                    replacement: Some(text.to_owned()),
                    anchor: text.len(),
                    head: text.len(),
                }
            })
            .collect();
        self.edit_cursors(edits, (!structural).then_some(now_ms))
    }

    pub fn newline(&mut self, pairs: &[(char, char)]) -> bool {
        let edits = self
            .cursors
            .iter()
            .map(|cursor| {
                let range = cursor.range();
                let line = self.line_of(range.start);
                let before = &self.text[self.line_start(line)..range.start];
                let end_line = self.line_of(range.end);
                let after = &self.text[range.end..self.line_start(end_line + 1)];
                let indent = leading_whitespace(before);
                let ending = self.line_ending(line);
                let opening = before.trim_end().chars().next_back();
                let matching = pairs
                    .iter()
                    .find(|&&(left, right)| left != right && Some(left) == opening);
                let mut replacement = format!("{ending}{indent}");
                if matching.is_some() {
                    replacement.push_str(INDENT);
                }
                let caret = replacement.len();
                if let Some(&(_, close)) = matching
                    && after.starts_with(close)
                {
                    replacement.push_str(ending);
                    replacement.push_str(indent);
                }
                CursorEdit {
                    range,
                    replacement: Some(replacement),
                    anchor: caret,
                    head: caret,
                }
            })
            .collect();
        self.edit_cursors(edits, None)
    }

    pub fn delete(&mut self, backwards: bool, word: bool) -> bool {
        let mut ranges: Vec<_> = self
            .cursors
            .iter()
            .map(|cursor| {
                if !cursor.is_empty() {
                    return cursor.range();
                }
                let byte = cursor.head;
                if backwards {
                    (if word {
                        word_left(&self.text, byte)
                    } else {
                        left(&self.text, byte)
                    })..byte
                } else {
                    byte..if word {
                        word_right(&self.text, byte)
                    } else {
                        right(&self.text, byte)
                    }
                }
            })
            .filter(|range| !range.is_empty())
            .collect();
        ranges.sort_unstable_by_key(|range| range.start);
        self.edit_many(
            merge_ranges(ranges)
                .into_iter()
                .map(|range| (range, String::new()))
                .collect(),
        )
    }

    pub fn move_cursors(&mut self, motion: Motion, extend: bool) {
        let vertical = matches!(motion, Motion::Up | Motion::Down);
        let columns = if vertical {
            self.vertical_columns.take().unwrap_or_else(|| {
                self.cursors
                    .iter()
                    .map(|cursor| {
                        self.text[self.line_start(self.line_of(cursor.head))..cursor.head]
                            .chars()
                            .count()
                    })
                    .collect()
            })
        } else {
            Vec::new()
        };
        let cursors = self
            .cursors
            .iter()
            .enumerate()
            .map(|(index, cursor)| {
                let byte = cursor.head;
                let range = cursor.range();
                let line = self.line_of(byte);
                let head = match motion {
                    Motion::Left if !extend && !range.is_empty() => range.start,
                    Motion::Right if !extend && !range.is_empty() => range.end,
                    Motion::Left => left(&self.text, byte),
                    Motion::Right => right(&self.text, byte),
                    Motion::WordLeft => word_left(&self.text, byte),
                    Motion::WordRight => word_right(&self.text, byte),
                    Motion::Up | Motion::Down => {
                        let visible = self.visible.partition_point(|row| *row < line);
                        let target = match motion {
                            Motion::Up => visible.checked_sub(1),
                            _ => Some(visible + 1),
                        };
                        target
                            .and_then(|row| self.visible.get(row))
                            .map_or(byte, |&line| self.byte_at_column(line, columns[index]))
                    }
                    Motion::LineStart => self.line_start(line),
                    Motion::LineEnd => self.line_end(line),
                    Motion::Start => 0,
                    Motion::End => self.text.len(),
                };
                Selection {
                    anchor: if extend { cursor.anchor } else { head },
                    head,
                }
            })
            .collect::<Vec<_>>();
        let count = cursors.len();
        self.set_cursors(cursors);
        if vertical && count == self.cursors.len() {
            self.vertical_columns = Some(columns);
        }
    }

    fn byte_at_column(&self, line: usize, column: usize) -> usize {
        let start = self.line_start(line);
        self.line(line)
            .char_indices()
            .nth(column)
            .map_or_else(|| self.line_end(line), |(offset, _)| start + offset)
    }

    pub fn indent(&mut self, out: bool) -> bool {
        let edits = self
            .selected_line_groups()
            .into_iter()
            .flatten()
            .filter_map(|line| {
                let start = self.line_start(line);
                if out {
                    let text = self.line(line);
                    let width = if text.starts_with('\t') {
                        1
                    } else {
                        text.bytes()
                            .take(INDENT.len())
                            .take_while(|&ch| ch == b' ')
                            .count()
                    };
                    (width > 0).then_some((start..start + width, String::new()))
                } else {
                    Some((start..start, INDENT.to_owned()))
                }
            })
            .collect();
        self.edit_many(edits)
    }

    pub fn comment(&mut self, prefix: &str) -> bool {
        if prefix.is_empty() || prefix.contains(['\n', '\r']) {
            return false;
        }
        let mut lines: Vec<_> = self.selected_line_groups().into_iter().flatten().collect();
        if lines.iter().any(|&line| !self.line(line).trim().is_empty()) {
            lines.retain(|&line| !self.line(line).trim().is_empty());
        }
        let remove = lines
            .iter()
            .all(|&line| self.line(line).trim_start().starts_with(prefix));
        let edits = lines
            .into_iter()
            .map(|line| {
                let text = self.line(line);
                let indent = leading_whitespace(text).len();
                let point = self.line_start(line) + indent;
                if remove {
                    let trailing = &text[indent + prefix.len()..];
                    let space = usize::from(trailing.starts_with(' '));
                    (point..point + prefix.len() + space, String::new())
                } else {
                    let spacing = if text.len() == indent { "" } else { " " };
                    (point..point, format!("{prefix}{spacing}"))
                }
            })
            .collect();
        self.edit_many(edits)
    }

    pub fn duplicate_lines(&mut self) -> bool {
        let groups = self.selected_line_groups();
        let edits = groups
            .iter()
            .map(|group| {
                let at = self.line_start(group.end);
                let start = self.line_start(group.start);
                let prefix = if group.end == self.line_count() {
                    self.line_ending(group.end - 1)
                } else {
                    ""
                };
                (at..at, format!("{prefix}{}", &self.text[start..at]))
            })
            .collect();
        self.edit_with(edits, None, |this, changes| {
            this.cursors
                .iter()
                .map(|cursor| {
                    let group = groups
                        .iter()
                        .find(|group| group.contains(&this.line_of(cursor.range().start)))
                        .expect("every cursor has a selected line group");
                    let at = this.line_start(group.end);
                    let prefix = if group.end == this.line_count() {
                        this.line_ending(group.end - 1).len()
                    } else {
                        0
                    };
                    let start = this.line_start(group.start);
                    cursor.map(|byte| translate(changes, at, true, false) + prefix + byte - start)
                })
                .collect()
        })
    }

    pub fn delete_lines(&mut self) -> bool {
        let edits = self
            .selected_line_groups()
            .into_iter()
            .map(|group| {
                let start = if group.end == self.line_count() && group.start > 0 {
                    self.line_end(group.start - 1)
                } else {
                    self.line_start(group.start)
                };
                (start..self.line_start(group.end), String::new())
            })
            .collect();
        self.edit_many(edits)
    }

    pub fn move_lines(&mut self, up: bool) -> bool {
        let mut edits = Vec::new();
        let mut line_moves = BTreeMap::new();
        for group in self.selected_line_groups() {
            let swap = if up && group.start > 0 {
                group.start - 1..group.end
            } else if !up && group.end < self.line_count() {
                group.start..group.end + 1
            } else {
                continue;
            };
            let mut rows: Vec<_> = swap.clone().collect();
            if up {
                rows.rotate_left(1);
            } else {
                rows.rotate_right(1);
            }
            let start = self.line_start(swap.start);
            let mut text = String::new();
            for (position, row) in swap.clone().zip(rows) {
                let new_start = start + text.len();
                text.push_str(self.line(row));
                if position + 1 < self.line_count() {
                    text.push_str(self.line_ending(position));
                }
                line_moves.insert(row, new_start..start + text.len());
            }
            edits.push((start..self.line_start(swap.end), text));
        }
        let moved_offset = |buffer: &Self, byte| {
            let line = buffer.line_of(byte);
            line_moves.get(&line).map_or(byte, |moved| {
                (moved.start + byte - buffer.line_start(line)).min(moved.end)
            })
        };
        let marks = self
            .marks
            .iter()
            .map(|(&id, &byte)| (id, moved_offset(self, byte)))
            .collect();
        let changed = self.edit_with(edits, None, |this, _| {
            this.cursors
                .iter()
                .map(|cursor| {
                    let range = cursor.range();
                    cursor.map(|byte| {
                        let line = this.line_of(byte);
                        if !range.is_empty()
                            && byte == range.end
                            && byte == this.line_start(line)
                            && let Some(moved) =
                                line.checked_sub(1).and_then(|row| line_moves.get(&row))
                        {
                            return moved.end;
                        }
                        moved_offset(this, byte)
                    })
                })
                .collect()
        });
        if changed {
            self.marks = marks;
            if let Some(action) = self.undo.back_mut() {
                action.marks_after.clone_from(&self.marks);
            }
        }
        changed
    }

    pub fn select_next(&mut self) -> bool {
        let primary = self.primary();
        if primary.is_empty() {
            let range = self.word_at(primary.head);
            if range.is_empty() {
                return false;
            }
            let mut cursors = self.cursors.clone();
            cursors[0] = Selection {
                anchor: range.start,
                head: range.end,
            };
            self.set_cursors(cursors);
            return true;
        }
        let last = self.cursors.last().unwrap_or(&primary).range().end;
        let needle = &self.text[primary.range()];
        let in_use = |start, end| {
            self.cursors.iter().any(|cursor| {
                let range = cursor.range();
                start < range.end && range.start < end
            })
        };
        let mut matches = self
            .text
            .match_indices(needle)
            .filter(|(start, _)| !in_use(*start, *start + needle.len()));
        let Some((start, _)) = matches
            .clone()
            .find(|(start, _)| *start >= last)
            .or_else(|| matches.next())
        else {
            return false;
        };
        let mut cursors = self.cursors.clone();
        cursors.push(Selection {
            anchor: start,
            head: start + needle.len(),
        });
        self.set_cursors(cursors);
        true
    }

    fn selected_line_groups(&self) -> Vec<Range<usize>> {
        let mut ranges: Vec<_> = self
            .cursors
            .iter()
            .map(|cursor| {
                let range = cursor.range();
                let start = self.line_of(range.start);
                let end = self.line_of(range.end);
                let end = if end > start && range.end == self.line_start(end) {
                    end
                } else {
                    end + 1
                };
                start..end
            })
            .collect();
        ranges.sort_unstable_by_key(|range| range.start);
        merge_ranges(ranges)
    }

    pub fn can_undo(&self) -> bool {
        self.undo.back().is_some_and(|action| action.transaction.is_none())
    }

    pub fn can_redo(&self) -> bool {
        self.redo.last().is_some_and(|action| action.transaction.is_none())
    }

    /// The next step back (`undo`) or on is part of a change to several
    /// buffers, which its owner steps.
    pub fn owner_steps(&self, undo: bool) -> bool {
        let next = if undo { self.undo.back() } else { self.redo.last() };
        next.is_some_and(|action| action.transaction.is_some())
    }

    pub fn undo(&mut self) -> bool {
        self.can_undo() && self.undo_action()
    }

    fn undo_action(&mut self) -> bool {
        let Some(action) = self.undo.pop_back() else {
            return false;
        };
        self.restore_action(&action, false);
        self.redo.push(action);
        true
    }

    pub fn redo(&mut self) -> bool {
        self.can_redo() && self.redo_action()
    }

    fn redo_action(&mut self) -> bool {
        let Some(action) = self.redo.pop() else {
            return false;
        };
        self.restore_action(&action, true);
        self.undo.push_back(action);
        true
    }

    /// Leave the latest edit to the owner of a transaction spanning buffers.
    pub fn own_last_edit(&mut self, transaction: u64) {
        if let Some(action) = self.undo.back_mut() {
            action.transaction = Some(transaction);
            self.last_typing = None;
        }
    }

    /// Step the owner's transaction once it reaches the edge of local history.
    pub fn step_owned_edit(&mut self, transaction: u64, undo: bool) -> bool {
        if undo {
            self.undo.back().and_then(|action| action.transaction) == Some(transaction)
                && self.undo_action()
        } else {
            self.redo.last().and_then(|action| action.transaction) == Some(transaction)
                && self.redo_action()
        }
    }

    fn restore_action(&mut self, action: &Action, forward: bool) {
        let (old_marks, new_marks) = if forward {
            (&action.marks_before, &action.marks_after)
        } else {
            (&action.marks_after, &action.marks_before)
        };
        let matching_marks: Vec<_> = self
            .marks
            .iter()
            .filter_map(|(&id, &byte)| {
                (old_marks.get(&id) == Some(&byte))
                    .then(|| new_marks.get(&id).map(|&new| (id, new)))
                    .flatten()
            })
            .collect();
        if forward {
            for changes in &action.changes {
                self.apply_changes(changes, true);
            }
        } else {
            for changes in action.changes.iter().rev() {
                self.apply_changes(changes, false);
            }
        }
        self.marks.extend(matching_marks);
        let cursors = if forward {
            &action.after
        } else {
            &action.before
        };
        self.finish_change(cursors.clone());
        self.last_typing = None;
    }

    pub fn set_folds(&mut self, ranges: Vec<Range<usize>>) {
        let collapsed: Vec<_> = self
            .folds
            .iter()
            .filter(|fold| fold.collapsed)
            .map(|fold| fold.span.start)
            .collect();
        let mut folds: Vec<_> = ranges
            .into_iter()
            .filter(|range| self.valid_range(range) && self.fold_lines(range).is_some())
            .map(|span| Fold {
                collapsed: collapsed.binary_search(&span.start).is_ok(),
                span,
            })
            .collect();
        folds.sort_unstable_by_key(|fold| (fold.span.start, fold.span.end));
        folds.dedup_by(|a, b| a.span == b.span);
        self.folds = folds;
        self.refresh_visible();
    }

    pub fn toggle_fold(&mut self, line: usize) -> bool {
        let Some(header) = self.fold_header(line) else {
            return false;
        };
        let (index, end, collapsed) = (header.index, header.end, !header.collapsed);
        if collapsed {
            self.folds[index].collapsed = true;
        } else {
            let first = self
                .folds
                .partition_point(|fold| fold.span.start < self.line_start(line));
            let after = self
                .folds
                .partition_point(|fold| fold.span.start < self.line_start(line + 1));
            for fold in &mut self.folds[first..after] {
                fold.collapsed = false;
            }
        }
        if collapsed {
            let at = self.line_end(line);
            let cursors = self
                .cursors
                .iter()
                .map(|cursor| {
                    cursor.map(|byte| {
                        let row = self.line_of(byte);
                        if row > line && row < end { at } else { byte }
                    })
                })
                .collect();
            self.set_cursors(cursors);
        }
        self.refresh_visible();
        true
    }

    pub fn is_folded(&self, line: usize) -> bool {
        self.fold_header(line)
            .is_some_and(|header| header.collapsed)
    }

    pub fn is_foldable(&self, line: usize) -> bool {
        self.fold_header(line).is_some()
    }

    fn fold_header(&self, line: usize) -> Option<&FoldHeader> {
        self.fold_headers
            .binary_search_by_key(&line, |header| header.line)
            .ok()
            .map(|index| &self.fold_headers[index])
    }

    pub fn visible_lines(&self) -> &[usize] {
        &self.visible
    }

    pub fn reveal(&mut self, line: usize) -> bool {
        let expanded = self.reveal_lines(&[line]);
        if expanded {
            self.refresh_visible();
        }
        expanded
    }

    fn reveal_lines(&mut self, lines: &[usize]) -> bool {
        let positions = &self.lines;
        if lines
            .iter()
            .all(|line| *line >= positions.len() || self.visible.binary_search(line).is_ok())
        {
            return false;
        }
        let mut expanded = false;
        for fold in &mut self.folds {
            if fold.collapsed
                && lines.iter().any(|&line| {
                    let Some(&start) = positions.get(line) else {
                        return false;
                    };
                    fold.span.start < start && start < fold.span.end
                })
            {
                fold.collapsed = false;
                expanded = true;
            }
        }
        expanded
    }

    fn fold_lines(&self, span: &Range<usize>) -> Option<Range<usize>> {
        if span.is_empty() {
            return None;
        }
        let start = self.line_of(span.start);
        let last = self.line_of(span.end - 1);
        (start < last).then_some(start..last + 1)
    }

    /// Retain a caller-owned point as edits shift its position. Insertions at the point move it right.
    pub fn mark(&mut self, id: u64, byte: usize) {
        self.marks
            .insert(id, self.text.floor_char_boundary(byte.min(self.text.len())));
    }

    pub fn mark_offset(&self, id: u64) -> Option<usize> {
        self.marks.get(&id).copied()
    }

    pub fn remove_mark(&mut self, id: u64) -> Option<usize> {
        self.marks.remove(&id)
    }

    /// Find a pair at or immediately before the cursor. Both returned offsets are in source order.
    pub fn matching_bracket(&self, byte: usize, pairs: &[(char, char)]) -> Option<(usize, usize)> {
        if !self.text.is_char_boundary(byte) {
            return None;
        }
        let is_bracket = |ch| pairs.iter().any(|&(open, close)| ch == open || ch == close);
        let before = self.text[..byte]
            .char_indices()
            .next_back()
            .filter(|&(_, ch)| is_bracket(ch))
            .map(|(index, _)| index);
        let at = self.text[byte..].chars().next().is_some_and(is_bracket);
        if !at && before.is_none() {
            return None;
        }
        let mut stack = Vec::new();
        let mut quote: Option<(usize, char)> = None;
        let mut preceding_match = None;
        for (index, ch) in self.text.char_indices() {
            let matched = if let Some((start, delimiter)) = quote {
                if ch == delimiter && !is_escaped(&self.text, index) {
                    quote = None;
                    Some(start)
                } else {
                    None
                }
            } else if let Some(&(_, close)) = pairs.iter().find(|&&(open, _)| open == ch) {
                if ch == close {
                    if !is_escaped(&self.text, index) {
                        quote = Some((index, close));
                    }
                } else {
                    stack.push((index, close));
                }
                None
            } else if stack.last().is_some_and(|&(_, close)| close == ch) {
                stack.pop().map(|(start, _)| start)
            } else {
                if pairs.iter().any(|&(_, close)| close == ch) {
                    stack.clear();
                }
                None
            };
            if let Some(start) = matched {
                if byte == start || byte == index {
                    return Some((start, index));
                }
                if before == Some(start) || before == Some(index) {
                    preceding_match = Some((start, index));
                }
            }
        }
        preceding_match
    }

    /// Apply a replacement and store the resulting selections in the same undo step.
    pub fn replace_with_cursors(
        &mut self,
        range: Range<usize>,
        text: &str,
        cursors: Vec<Selection>,
    ) -> bool {
        self.edit_with(vec![(range, text.to_owned())], None, |_, _| cursors)
    }

    fn edit_cursors(&mut self, edits: Vec<CursorEdit>, typing: Option<u64>) -> bool {
        let replacements = edits
            .iter()
            .filter_map(|edit| Some((edit.range.clone(), edit.replacement.clone()?)))
            .collect();
        let before = self.cursors.clone();
        let changed = self.edit_with(replacements, typing, |_, changes| {
            edits
                .iter()
                .map(|edit| {
                    let base =
                        translate(changes, edit.range.start, true, edit.replacement.is_none());
                    Selection {
                        anchor: base + edit.anchor,
                        head: base + edit.head,
                    }
                })
                .collect()
        });
        changed || self.cursors != before
    }

    fn edit_with(
        &mut self,
        edits: Vec<(Range<usize>, String)>,
        typing: Option<u64>,
        after: impl FnOnce(&Self, &[Change]) -> Vec<Selection>,
    ) -> bool {
        let Some(changes) = self.prepare_changes(edits) else {
            return false;
        };
        let cursors = after(self, &changes);
        if changes.is_empty() {
            if cursors != self.cursors {
                self.set_cursors_for_search(cursors);
            }
            return false;
        }
        let mut group = typing.zip(self.last_typing).is_some_and(|(now, last)| {
            now.checked_sub(last)
                .is_some_and(|gap| gap <= TYPING_INTERVAL_MS)
        });
        let before = self.cursors.clone();
        group &= self
            .undo
            .back()
            .is_some_and(|action| action.after == before);
        let marks_before = (!group).then(|| self.marks.clone());
        self.apply_changes(&changes, true);
        self.finish_change(cursors);
        if group && let Some(action) = self.undo.back_mut() {
            action.changes.push(changes);
            action.after.clone_from(&self.cursors);
            action.marks_after.clone_from(&self.marks);
        } else {
            if self.undo.len() == HISTORY_LIMIT {
                self.undo.pop_front();
            }
            self.undo.push_back(Action {
                changes: vec![changes],
                transaction: None,
                before,
                after: self.cursors.clone(),
                marks_before: marks_before.unwrap_or_default(),
                marks_after: self.marks.clone(),
            });
        }
        self.redo.clear();
        self.last_typing = typing;
        true
    }

    fn prepare_changes(&self, mut edits: Vec<(Range<usize>, String)>) -> Option<Vec<Change>> {
        edits.sort_unstable_by_key(|(range, _)| (range.start, range.end));
        let mut changes = Vec::<Change>::with_capacity(edits.len());
        let mut prior = None::<Range<usize>>;
        for (range, added) in edits {
            if !self.valid_range(&range)
                || prior
                    .as_ref()
                    .is_some_and(|prior| prior.end > range.start || prior.start == range.start)
            {
                return None;
            }
            prior = Some(range.clone());
            let removed = &self.text[range.clone()];
            if removed == added {
                continue;
            }
            let start = changes.last().map_or(range.start, |change| {
                change.after.end + range.start - change.before.end
            });
            changes.push(Change {
                before: range,
                after: start..start + added.len(),
                removed: removed.to_owned(),
                added,
            });
        }
        Some(changes)
    }

    fn valid_range(&self, range: &Range<usize>) -> bool {
        range.start <= range.end
            && self.text.is_char_boundary(range.start)
            && self.text.is_char_boundary(range.end)
    }

    fn apply_changes(&mut self, changes: &[Change], forward: bool) {
        for byte in self.marks.values_mut() {
            *byte = translate(changes, *byte, forward, true);
        }
        for fold in &mut self.folds {
            fold.span.start = translate(changes, fold.span.start, forward, true);
            fold.span.end = translate(changes, fold.span.end, forward, false).max(fold.span.start);
        }
        if let Some(scopes) = &mut self.find_scope {
            for span in scopes {
                span.start = translate(changes, span.start, forward, false);
                span.end = translate(changes, span.end, forward, true);
            }
        }
        if let [change] = changes {
            self.text
                .replace_range(change.range(forward).clone(), change.replacement(forward));
        } else {
            let mut next = String::new();
            let mut from = 0;
            for change in changes {
                let range = change.range(forward);
                next.push_str(&self.text[from..range.start]);
                next.push_str(change.replacement(forward));
                from = range.end;
            }
            next.push_str(&self.text[from..]);
            self.text = next;
        }
    }

    fn finish_change(&mut self, cursors: Vec<Selection>) {
        self.revision = self.revision.wrapping_add(1);
        self.vertical_columns = None;
        self.refresh_lines();
        self.update_cursors(cursors);
    }

    fn update_cursors(&mut self, cursors: Vec<Selection>) {
        self.cursors = normalise_cursors(&self.text, cursors);
        let lines: Vec<_> = self
            .cursors
            .iter()
            .map(|cursor| self.line_of(cursor.head))
            .collect();
        if self.reveal_lines(&lines) {
            self.refresh_visible();
        }
    }

    fn refresh_lines(&mut self) {
        self.lines.clear();
        self.lines.push(0);
        self.lines.extend(
            self.text
                .bytes()
                .enumerate()
                .filter_map(|(byte, value)| (value == b'\n').then_some(byte + 1)),
        );
        self.refresh_visible();
    }

    fn refresh_visible(&mut self) {
        self.visible.clear();
        self.fold_headers.clear();
        let mut cursor = 0;
        for (index, fold) in self.folds.iter().enumerate() {
            let Some(rows) = self.fold_lines(&fold.span) else {
                continue;
            };
            if let Some(header) = self.fold_headers.last_mut()
                && header.line == rows.start
            {
                if rows.end > header.end {
                    header.index = index;
                    header.end = rows.end;
                }
                header.collapsed |= fold.collapsed;
            } else {
                self.fold_headers.push(FoldHeader {
                    line: rows.start,
                    end: rows.end,
                    index,
                    collapsed: fold.collapsed,
                });
            }
            if fold.collapsed {
                self.visible.extend(cursor..rows.start + 1);
                cursor = cursor.max(rows.end);
            }
        }
        self.visible.extend(cursor..self.lines.len());
    }
}

pub(crate) fn is_word(ch: char) -> bool {
    ch == '_' || ch.is_alphanumeric()
}

fn merge_ranges(ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    let mut merged: Vec<Range<usize>> = Vec::new();
    for range in ranges {
        if let Some(last) = merged.last_mut()
            && range.start <= last.end
        {
            last.end = last.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    merged
}

fn normalise_cursors(text: &str, cursors: Vec<Selection>) -> Vec<Selection> {
    let mut indexed: Vec<_> = cursors
        .into_iter()
        .enumerate()
        .map(|(index, cursor)| {
            (
                index,
                cursor.map(|byte| text.floor_char_boundary(byte.min(text.len()))),
            )
        })
        .collect();
    indexed.sort_unstable_by_key(|(_, cursor)| {
        let range = cursor.range();
        (range.start, range.end)
    });
    let mut merged = Vec::<(usize, Selection)>::new();
    for (index, cursor) in indexed {
        let range = cursor.range();
        if let Some((last_index, last)) = merged.last_mut() {
            let last_range = last.range();
            if range.start < last_range.end
                || (range.start == last_range.end && (cursor.is_empty() || last.is_empty()))
            {
                let start = last_range.start;
                let end = last_range.end.max(range.end);
                let backwards = if index < *last_index {
                    cursor.head < cursor.anchor
                } else {
                    last.head < last.anchor
                };
                *last_index = (*last_index).min(index);
                *last = if backwards {
                    Selection {
                        anchor: end,
                        head: start,
                    }
                } else {
                    Selection {
                        anchor: start,
                        head: end,
                    }
                };
                continue;
            }
        }
        merged.push((index, cursor));
    }
    merged.sort_unstable_by_key(|(index, _)| *index);
    if merged.is_empty() {
        vec![Selection::at(0)]
    } else {
        merged.into_iter().map(|(_, cursor)| cursor).collect()
    }
}

fn translate(changes: &[Change], byte: usize, forward: bool, right_bias: bool) -> usize {
    let index = changes.partition_point(|change| change.range(forward).start <= byte);
    let Some(change) = index.checked_sub(1).and_then(|index| changes.get(index)) else {
        return byte;
    };
    let from = change.range(forward);
    let to = change.range(!forward);
    if byte < from.end || from.is_empty() && byte == from.start {
        if right_bias { to.end } else { to.start }
    } else {
        to.end + byte - from.end
    }
}

fn left(text: &str, byte: usize) -> usize {
    let before = &text[..byte];
    if before.ends_with("\r\n") {
        byte - 2
    } else {
        before
            .char_indices()
            .next_back()
            .map_or(byte, |(start, _)| start)
    }
}

fn right(text: &str, byte: usize) -> usize {
    let after = &text[byte..];
    if after.starts_with("\r\n") {
        byte + 2
    } else {
        byte + after.chars().next().map_or(0, char::len_utf8)
    }
}

fn word_left(text: &str, byte: usize) -> usize {
    let mut chars = text[..byte].char_indices().rev().peekable();
    let mut start = byte;
    while let Some(&(index, ch)) = chars.peek() {
        if is_word(ch) {
            break;
        }
        chars.next();
        start = index;
    }
    while let Some((index, ch)) = chars.next() {
        if !is_word(ch) {
            break;
        }
        start = index;
    }
    start
}

fn word_right(text: &str, byte: usize) -> usize {
    let mut chars = text[byte..].chars().peekable();
    let mut end = byte;
    while let Some(&ch) = chars.peek() {
        if !is_word(ch) {
            break;
        }
        chars.next();
        end += ch.len_utf8();
    }
    for ch in chars {
        if is_word(ch) {
            break;
        }
        end += ch.len_utf8();
    }
    end
}

fn leading_whitespace(text: &str) -> &str {
    let end = text
        .bytes()
        .take_while(|ch| matches!(ch, b' ' | b'\t'))
        .count();
    &text[..end]
}

fn is_escaped(text: &str, byte: usize) -> bool {
    text.as_bytes()[..byte]
        .iter()
        .rev()
        .take_while(|&&ch| ch == b'\\')
        .count()
        % 2
        == 1
}
