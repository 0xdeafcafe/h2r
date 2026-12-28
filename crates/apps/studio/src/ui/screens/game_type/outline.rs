//! Jump to a declaration or fold its body using the language's source
//! ranges. Only the view is shortened. The editor keeps its source bytes,
//! selection, caret, diagnostics and undo history in the original document.

use std::collections::BTreeSet;

use crate::app::rules_edit::{RulesEditor, outline::{self, Item}};
use crate::ui::kit::{field, form, icon::Icon, layout::{Area, Dock}, row::Row, tips::Tip, tokens::{size, space}};
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct Outline {
    search: String,
    shut: BTreeSet<usize>,
    /// Intervals of source bytes, including the declaration line.
    folds: BTreeSet<(usize, usize)>,
    /// Offsets are meaningful only in this revision.
    source: String,
    last: Option<usize>,
    pub(super) changed: bool,
}

const GROUPS: [&str; 8] = ["Handlers", "Functions", "Options", "Map labels", "Variables", "Presets", "Sections", "Other declarations"];
const ICONS: [Icon; GROUPS.len()] = [Icon::Event, Icon::Script, Icon::Settings, Icon::Flag, Icon::Label, Icon::Rules, Icon::Folder, Icon::Script];

fn group(item: &Item) -> usize {
    if item.name.starts_with("on ") { 0 }
    else if item.detail.starts_with("fn ") { 1 }
    else if item.detail.starts_with("option:") { 2 }
    else if item.detail.starts_with("label:") { 3 }
    else if item.detail.contains(" var:") { 4 }
    else if item.name.starts_with("preset \"") { 5 }
    else if item.detail == "section" { 6 }
    else { 7 }
}

/// A declaration ending at the next line's start does not own that line.
fn lines(text: &str, (start, end): (usize, usize)) -> Option<(usize, usize)> {
    let body = text.get(start..end)?.trim_end();
    let extra = body.matches('\n').count();
    if extra == 0 { return None; }
    let first = text[..start].matches('\n').count();
    Some((first, first + extra))
}

impl Outline {
    fn clear(&mut self) {
        self.folds.clear();
        self.source.clear();
        self.changed = false;
    }

    fn set(&mut self, text: &str, span: (usize, usize), open: bool) {
        if open {
            self.folds.remove(&span);
            if self.folds.is_empty() { self.source.clear(); }
        } else {
            if self.folds.is_empty() { self.source = text.to_owned(); }
            self.folds.insert(span);
        }
        self.changed = true;
    }

    pub(super) fn project(&mut self, r: &RulesEditor) -> Option<Projection> {
        if self.folds.is_empty() { return None; }
        if self.source != r.text || r.edit.is_some() || r.want_cursor.is_some() || r.reveal || r.renaming.is_some() {
            self.clear();
            return None;
        }
        Some(Projection::new(&r.text, &self.folds))
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let r = &mut cx.app.rules;
        r.refresh();
        if !self.folds.is_empty() && self.source != r.text { self.clear(); }
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        let items = &r.analysis.outline;
        let tip = Tip::new("Find a name", "Searches declarations and their types. Return goes to the best match");
        let (typed, entered) = dock.gap(space::EDGE).top(size::SEARCH, |area| {
            let typed = field::search(ui, "rules-outline-find", tip, "Find a name", &mut self.search, area.width());
            (typed, field::returned(ui))
        }).unwrap_or_default();
        let mut go = if entered { outline::best(items, &self.search).map(|i| items[i].at) } else { None };
        let current = items.iter().rposition(|s| s.range.0 <= r.cursor && r.cursor < s.range.1);
        let moved = current != self.last;
        self.last = current;
        let mut groups: [Vec<usize>; GROUPS.len()] = Default::default();
        let mut section = 0;
        for i in outline::matching(items, &self.search) {
            let item = &items[i];
            if item.detail.starts_with("rules, version") { continue; }
            if item.depth == 0 { section = group(item); }
            groups[section].push(i);
        }
        let filtering = !self.search.trim().is_empty();
        let mut change = None;
        dock.rest().scroll(ui, "##rules-outline-list", |col| col.put(|_| {
            if typed { ui.set_scroll_y(0.0); }
            if groups.iter().all(Vec::is_empty) {
                field::note(ui, if filtering { "No matching declarations" } else { "No declarations yet" });
            }
            for (g, indices) in groups.iter().enumerate() {
                if indices.is_empty() { continue; }
                let mut open = !self.shut.contains(&g);
                if form::band(ui, &format!("rules-outline-group-{g}"), GROUPS[g], &indices.len().to_string(), &mut open) {
                    if open { self.shut.remove(&g); } else { self.shut.insert(g); }
                }
                if !open { continue; }
                let mut hidden_at = None;
                for &i in indices {
                    let s = &items[i];
                    if !filtering && hidden_at.is_some_and(|depth| s.depth > depth) { continue; }
                    let folded = self.folds.contains(&s.range);
                    hidden_at = folded.then_some(s.depth);
                    let fold = lines(&r.text, s.range).map(|_| !folded);
                    let line = r.text[..s.at].matches('\n').count() + 1;
                    let help = if fold.is_some() {
                        format!("Go to line {line}. Left folds the body and Right opens it. {}", s.detail)
                    } else { format!("Go to line {line}. {}", s.detail) };
                    let selected = current == Some(i);
                    let name = s.name.strip_prefix("on ").unwrap_or(&s.name);
                    let hit = Row::new(&format!("rules-outline-{i}"), name).icon(ICONS[g]).tree(s.depth, fold)
                        .note(&line.to_string()).does(&help).selected(selected, cx.focused).show(ui);
                    if selected && moved && !filtering { ui.set_scroll_here_y(0.5); }
                    if let Some(open) = hit.fold {
                        change = Some((s.range, open));
                    } else if hit.clicked || hit.opened {
                        go = Some(s.at);
                    }
                }
            }
        }));
        if let Some((span, open)) = change {
            self.set(&r.text, span, open);
            if self.folds.is_empty() { r.reveal = true; }
        }
        if let Some(at) = go {
            self.clear();
            r.jump(at);
        }
    }
}

/// A view in original line order. Hidden lines map to the declaration
/// which owns them, so its gutter also reports problems inside the fold.
pub(super) struct Projection {
    pub text: String,
    pub original: Vec<usize>,
    pub starts: Vec<usize>,
    pub hidden: Vec<(usize, usize)>,
}

impl Projection {
    fn new(source: &str, folds: &BTreeSet<(usize, usize)>) -> Self {
        let mut out = Self { text: String::new(), original: vec![], starts: vec![], hidden: vec![] };
        let mut ranges = folds.iter().filter_map(|&span| lines(source, span)).peekable();
        let mut end = 0;
        let mut offset = 0;
        for (i, row) in source.split('\n').enumerate() {
            let start = offset;
            offset += row.len() + 1;
            let visible = i == 0 || i > end;
            while let Some(&(_, last)) = ranges.peek().filter(|(first, _)| *first == i) {
                end = end.max(last);
                ranges.next();
            }
            if !visible { continue; }
            if !out.original.is_empty() { out.text.push('\n'); }
            if end > i { out.hidden.push((out.original.len(), end - i)); }
            out.original.push(i);
            out.starts.push(start);
            out.text.push_str(row);
        }
        out
    }

    pub fn row(&self, line: usize) -> usize {
        self.original.partition_point(|&n| n <= line).saturating_sub(1)
    }

    pub fn visible(&self, line: usize) -> Option<usize> {
        self.original.binary_search(&line).ok()
    }

    pub fn source_byte(&self, byte: usize) -> usize {
        let prefix = &self.text[..byte];
        let row = prefix.matches('\n').count();
        let column = prefix.rsplit('\n').next().unwrap_or("").len();
        self.starts[row] + column
    }

    pub fn shown_byte(&self, source: &str, byte: usize) -> usize {
        let at = &source[..byte];
        let line = at.matches('\n').count();
        let row = self.row(line);
        let offset: usize = self.text.split('\n').take(row).map(|s| s.len() + 1).sum();
        let col = if self.original[row] == line { byte - self.starts[row] } else { 0 };
        offset + col
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Action, App, Doc};
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};

    #[test]
    fn folds_preserve_the_source_lines_and_utf8_columns() {
        let text = "é\nfirst {\n  a\n}\nhello 世界\nlast {\n}\n";
        let a = (text.find("first").unwrap(), text.find("hello").unwrap());
        let b = (text.find("last").unwrap(), text.len());
        let view = Projection::new(text, &[a, b].into());
        assert_eq!(view.text, "é\nfirst {\nhello 世界\nlast {\n");
        assert_eq!(view.original, [0, 1, 4, 5, 7]);
        assert_eq!(view.hidden, [(1, 2), (3, 1)]);
        assert_eq!(view.row(2), 1);
        assert_eq!(view.visible(2), None);
        for (byte, _) in view.text.char_indices().chain([(view.text.len(), ' ')]) {
            assert_eq!(view.shown_byte(text, view.source_byte(byte)), byte);
        }
    }

    #[test]
    fn a_problem_jump_opens_the_original_editor_and_a_new_revision_drops_old_folds() {
        let mut r = RulesEditor::default();
        let mut outline = Outline::default();
        let span = r.refresh().outline.iter().find(|item| item.name == "on kill").unwrap().range;
        outline.set(&r.text, span, false);
        assert!(outline.project(&r).is_some());
        let at = r.text.find("score(").unwrap();
        r.jump(at);
        assert!(outline.project(&r).is_none());
        assert_eq!(r.cursor, at);
        r.want_cursor = None;
        r.reveal = false;
        outline.set(&r.text, span, false);
        r.text.insert_str(0, "// moved\n");
        assert!(outline.project(&r).is_none());
        assert!(outline.folds.is_empty());
    }

    #[test]
    fn folding_a_handler_then_opening_its_name_keeps_every_byte() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::new();
        app.rules.open_starter("Slayer").unwrap();
        app.dispatch(Action::OpenDoc(Doc::Rules));
        let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
        h.frames(&mut app, 4).unwrap();
        let original = app.rules.text.clone();
        let (i, handler) = app.rules.analysis.outline.iter().enumerate()
            .find(|(_, s)| s.name.starts_with("on ") && lines(&original, s.range).is_some()).unwrap();
        let target = handler.at;
        let row = format!("pane-game-type-outline>###rules-outline-{i}");
        h.step(&mut app, &Step::Click(format!("{row}@10,10"), Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert!(h.scene.find("screen-game-type>##rules-folded").is_ok());
        h.step(&mut app, &Step::Click(row, Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert!(h.scene.find("screen-game-type>##rules-text").is_ok());
        assert_eq!(app.rules.text, original);
        assert_eq!(app.rules.cursor, target);
    }
}
