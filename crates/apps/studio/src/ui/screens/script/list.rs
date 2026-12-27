//! The list at the left: the level's scripts, then its globals, under a
//! search over their names and their text. Up, Down and Return move
//! through what it finds.

use std::collections::BTreeMap;

use dear_imgui_rs::{Key, ListClipper, Ui};
use hs::Item;

use crate::app::scripts::nav::{self, Draft, Filter, Hit, Key as DraftKey};
use crate::app::scripts::{Entry, Loaded};
use crate::app::{Action, App, ScriptAction};
use crate::ui::interact;
use crate::ui::kit::feedback;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::shell::Cx;

/// The two groups, by whether they are of globals.
const GROUPS: [(bool, &str, &str); 2] = [(false, "Scripts", "What the level does by itself"), (true, "Globals", "The values its scripts share")];

#[derive(Default)]
pub(super) struct List {
    pub find: String,
    /// The groups folded away, as [`GROUPS`] has them.
    shut: [bool; 2],
    /// The row to bring into view.
    pub follow: Option<Item>,
    /// The line a hit is on, for the text to show.
    pub line: Option<(Item, usize)>,
}

/// A row of the list.
enum At {
    /// A group, how many it has and whether it is open.
    Group(usize, usize, bool),
    /// A definition, and how deep it is.
    Def(Hit, usize),
    /// The line of the definition over it that the search found.
    Line(Hit),
    /// A draft of a definition the level no longer has.
    Gone(DraftKey),
    GoneHead,
}

pub(super) fn icon(item: Item) -> Icon {
    if matches!(item, Item::Global(_)) { Icon::Label } else { Icon::Script }
}

/// What a definition is, in a few words: `startup`, `short`.
fn note(e: &Entry) -> &str {
    if matches!(e.source.item, Item::Global(_)) { &e.type_name } else { &e.kind }
}

/// Drafts with changes whose definition the level no longer has.
fn gone(l: &Loaded, drafts: &BTreeMap<DraftKey, Draft>) -> Vec<DraftKey> {
    let here = |k: &DraftKey| l.entries.iter().any(|e| DraftKey::of(&l.map, e) == *k);
    drafts.iter().filter(|(k, d)| k.map == l.map && d.changed() && !here(k)).map(|(k, _)| k.clone()).collect()
}

impl List {
    /// The rows: by group with nothing searched for, else the hits as they
    /// match, each with its line.
    fn rows(&self, l: &Loaded, gone: Vec<DraftKey>) -> Vec<At> {
        let hits = nav::search(&l.entries, &self.find, Filter::All);
        let mut rows = Vec::new();
        if self.find.trim().is_empty() {
            for (n, (global, ..)) in GROUPS.iter().enumerate() {
                let of: Vec<&Hit> = hits.iter().filter(|h| matches!(h.item, Item::Global(_)) == *global).collect();
                if of.is_empty() {
                    continue;
                }
                rows.push(At::Group(n, of.len(), !self.shut[n]));
                if !self.shut[n] {
                    rows.extend(of.into_iter().map(|h| At::Def(h.clone(), 1)));
                }
            }
        } else {
            for h in hits {
                let line = h.line.is_some().then(|| At::Line(h.clone()));
                rows.push(At::Def(h, 0));
                rows.extend(line);
            }
        }
        if !gone.is_empty() {
            rows.push(At::GoneHead);
            rows.extend(gone.into_iter().map(At::Gone));
        }
        rows
    }

    /// The definition the keys move to from the search.
    fn keyed(&self, ui: &Ui, app: &App, l: &Loaded, focused: bool) -> Option<Item> {
        if !focused || !ui.io().want_text_input() {
            return None;
        }
        let io = ui.io();
        if io.key_shift() || io.key_alt() || io.key_ctrl() || io.key_super() {
            return None;
        }
        let page = (ui.content_region_avail()[1] / size::ROW).max(1.0) as i32;
        let by = [(Key::DownArrow, 1), (Key::UpArrow, -1), (Key::PageDown, page), (Key::PageUp, -page), (Key::Enter, 0)];
        let by = by.into_iter().find(|(key, _)| ui.is_key_pressed(*key))?.1;
        nav::step(&nav::search(&l.entries, &self.find, Filter::All), app.scripts.selected, by)
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room, focused) = (cx.ui, cx.room, cx.focused);
        interact::panel(ui, interact::Panel::Scripts);
        let app = &*cx.app;
        let Ok(l) = app.scripts_loaded() else { return };
        interact::find_here(ui, interact::Panel::Scripts);
        let tip = Tip::new("Search the scripts", "Finds names first, then lines of their text").key(Bound::Own("Up, Down, Return"));
        search(ui, "scripts-find", tip, "Search names and text", &mut self.find, room[0]);
        let mut go = self.keyed(ui, app, l, focused);
        self.follow = go.or(self.follow);

        let [x, y] = ui.cursor_screen_pos();
        let h = (room[1] - size::SEARCH).max(size::ROW);
        let mut drafts = app.scripts.drafts.borrow_mut();
        let rows = self.rows(l, gone(l, &drafts));
        if rows.is_empty() {
            let act = ("Clear the search", "Lists every script and global again");
            if feedback::empty(ui, "scripts-no-match", Icon::Search, "Nothing has that in it", "", Some(act), [room[0], h]) {
                self.find.clear();
            }
            return;
        }
        let selected = app.scripts.selected;
        let (mut fold, mut drop) = (None, None);
        scroll(ui, "##scripts-list", [room[0], h], || {
            if let Some(at) = self.follow.take().and_then(|item| rows.iter().position(|r| matches!(r, At::Def(h, _) if h.item == item))) {
                let (row, top) = (at as f32 * size::ROW, ui.scroll_y());
                if row < top || row + size::ROW > top + h {
                    ui.set_scroll_y((row - h * 0.5).max(0.0));
                }
            }
            let seen = ListClipper::new(rows.len()).items_height(size::ROW).begin(ui);
            for row in seen.iter().filter_map(|n| rows.get(n)) {
                match row {
                    At::Group(n, many, open) => {
                        let (global, words, does) = GROUPS[*n];
                        let id = if global { "scripts-globals" } else { "scripts-scripts" };
                        let hit = Row::new(id, words).tree(0, Some(*open)).note(&many.to_string()).does(does).show(ui);
                        if hit.clicked || hit.fold.is_some() {
                            fold = Some((*n, hit.fold.unwrap_or(!open)));
                        }
                    }
                    At::Def(hit, depth) => {
                        let e = &l.entries[hit.entry];
                        let changed = drafts.get(&DraftKey::of(&l.map, e)).is_some_and(Draft::changed);
                        let id = format!("script-{:?}", hit.item);
                        let does = if changed { "Has changes that are not in the level yet" } else { "Shows its text" };
                        let line = Row::new(&id, &e.source.name).tree(*depth, None).icon(icon(hit.item)).note(note(e)).changed(changed).does(does);
                        if line.selected(selected == Some(hit.item), focused).show(ui).clicked {
                            go = Some(hit.item);
                        }
                    }
                    At::Line(hit) => {
                        let Some((n, words)) = &hit.line else { continue };
                        let id = format!("script-line-{:?}", hit.item);
                        let line = Row::new(&id, words).tree(1, None).note(&format!("line {}", n + 1)).dim(true).does("Goes to the line").show(ui);
                        if line.clicked {
                            go = Some(hit.item);
                        }
                    }
                    At::GoneHead => {
                        let does = "Drafts of what the level no longer has: another version of it was opened";
                        Row::new("scripts-gone", "Not in the level").tree(0, None).icon(Icon::Warning).does(does).show(ui);
                    }
                    At::Gone(key) => {
                        let id = format!("script-gone-{}-{}", key.global, key.name);
                        let line = Row::new(&id, &key.name).tree(1, None).changed(true).does("Press to copy its text");
                        let hit = line.trail(Icon::Delete, "Let it go", "Lets the draft go for good").show(ui);
                        if hit.trail {
                            drop = Some(key.clone());
                        } else if hit.clicked
                            && let Some(d) = drafts.get(key)
                        {
                            interact::set_system_text(ui, &d.text);
                        }
                    }
                }
            }
        });
        end_at(ui, [x, y + h]);
        if let Some(key) = drop {
            drafts.remove(&key);
        }
        if let Some((n, open)) = fold {
            self.shut[n] = !open;
        }
        if let Some(item) = go {
            let hits = nav::search(&l.entries, &self.find, Filter::All);
            let line = hits.into_iter().find(|h| h.item == item).and_then(|h| h.line);
            self.line = line.map(|(n, _)| (item, n));
            if selected != Some(item) {
                cx.actions.push(Action::Script(ScriptAction::Select(item)));
            }
        }
    }
}
