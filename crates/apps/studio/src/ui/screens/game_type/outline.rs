//! Jump to a declaration or fold its body in the source editor.

use std::collections::BTreeSet;

use crate::app::rules_edit::outline::{self, Item};
use crate::ui::kit::{field, form, icon::Icon, layout::{Area, Dock}, row::Row, tips::Tip, tokens::space};
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct Outline {
    search: String,
    shut: BTreeSet<usize>,
    last: Option<usize>,
    /// The source line whose fold the editor should toggle.
    pub(super) fold: Option<usize>,
}

const GROUPS: [&str; 9] = ["Handlers", "Functions", "Options", "Map labels", "Variables", "HUD and waypoints", "Presets", "Sections", "Other declarations"];
const ICONS: [Icon; GROUPS.len()] = [Icon::Event, Icon::Script, Icon::Settings, Icon::Flag, Icon::Label, Icon::Show, Icon::Rules, Icon::Folder, Icon::Script];

fn group(item: &Item) -> usize {
    if item.name.starts_with("on ") { 0 }
    else if item.detail.starts_with("fn ") { 1 }
    else if item.detail.starts_with("option:") { 2 }
    else if item.detail.starts_with("label:") { 3 }
    else if item.detail.contains(" var:") { 4 }
    else if item.detail.starts_with("hud:") || item.detail == "waypoint" { 5 }
    else if item.name.starts_with("preset \"") { 6 }
    else if item.detail == "section" { 7 }
    else { 8 }
}

impl Outline {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let r = &mut cx.app.rules;
        r.refresh();
        let buffer = &r.code_editor.buffer;
        let current_source = buffer.text() == r.text;
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        let items = &r.analysis.outline;
        let tip = Tip::new("Find a name", "Searches declarations and their types. Return goes to the best match");
        let (typed, entered) = dock.gap(space::EDGE).search(|area| {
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
                    let start_line = buffer.line_of(s.range.0);
                    let foldable = current_source && buffer.is_foldable(start_line);
                    let folded = foldable && buffer.is_folded(start_line);
                    hidden_at = folded.then_some(s.depth);
                    let fold = foldable.then_some(!folded);
                    let line = if current_source { buffer.line_of(s.at) } else { r.text[..s.at].matches('\n').count() } + 1;
                    let help = if fold.is_some() {
                        format!("Go to line {line}. Left folds the body and Right opens it. {}", s.detail)
                    } else { format!("Go to line {line}. {}", s.detail) };
                    let selected = current == Some(i);
                    let name = s.name.strip_prefix("on ").unwrap_or(&s.name);
                    let hit = Row::new(&format!("rules-outline-{i}"), name).icon(ICONS[g]).tree(s.depth, fold)
                        .note(&line.to_string()).does(&help).selected(selected, cx.focused).show(ui);
                    if selected && moved && !filtering { ui.set_scroll_here_y(0.5); }
                    if hit.fold.is_some_and(|open| open == folded) {
                        change = Some(start_line);
                    } else if hit.clicked || hit.opened {
                        go = Some(s.at);
                    }
                }
            }
        }));
        if let Some(line) = change {
            self.fold = Some(line);
        }
        if let Some(at) = go {
            let line = buffer.line_of(at);
            if current_source && buffer.is_folded(line) {
                self.fold = Some(line);
            }
            r.jump(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Action, App, Doc};
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};

    #[test]
    fn a_fold_keeps_the_source_editable_and_opening_its_name_reveals_it() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::new();
        app.rules.open_starter("Slayer").unwrap();
        app.dispatch(Action::OpenDoc(Doc::Rules));
        let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
        h.frames(&mut app, 4).unwrap();
        let original = app.rules.text.clone();
        let buffer = &app.rules.code_editor.buffer;
        let (i, handler) = app.rules.analysis.outline.iter().enumerate()
            .find(|(_, s)| s.name.starts_with("on ") && buffer.is_foldable(buffer.line_of(s.range.0))).unwrap();
        let line = buffer.line_of(handler.range.0);
        let row = format!("pane-game-type-outline>###rules-outline-{i}");
        h.step(&mut app, &Step::Click(format!("{row}@10,10"), Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert!(app.rules.code_editor.buffer.is_folded(line));
        assert_eq!(app.rules.text, original);

        app.rules.want_cursor = Some(0);
        h.frames(&mut app, 3).unwrap();
        h.step(&mut app, &Step::Type(" ".into())).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert_eq!(app.rules.text, format!(" {original}"));
        assert!(app.rules.code_editor.buffer.is_folded(line));
        let target = app.rules.analysis.outline[i].at;

        h.step(&mut app, &Step::Click(row, Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert!(h.scene.find("screen-game-type>##rules-text").is_ok());
        assert!(!app.rules.code_editor.buffer.is_folded(line));
        assert_eq!(app.rules.text, format!(" {original}"));
        assert_eq!(app.rules.cursor, target);
    }
}
