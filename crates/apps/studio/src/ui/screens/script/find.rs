//! The finder over the text, which looks through the script shown or every
//! script of the level, and the Uses pane
//! (docs/apps/studio/design/scripts.md, "Finding").

use std::collections::BTreeMap;
use std::ops::Range;

use dear_imgui_rs::{Key, ListClipper, Ui};
use hs::Item;
use script_steps::Find;

use super::text::Under;
use crate::app::App;
use crate::app::rules_edit::Edit;
use crate::app::scripts::nav::{Draft, Key as DraftKey};
use crate::ui::kit::button::{Button, Tool, check};
use crate::ui::kit::field::{Combo, TextField};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Len};
use crate::ui::kit::row::{self, Column, Rows, TableRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, feedback};
use crate::ui::shell::Cx;

const IN: [&str; 2] = ["This level", "This script"];
const FIELD: f32 = 210.0;

/// One place something was found.
#[derive(Clone, Debug)]
pub(super) struct Place {
    pub item: Item,
    pub key: DraftKey,
    pub at: script_steps::Use,
}

/// What a list of places is of: the words and how they are looked for, the
/// script when only one is, and what the texts were then.
#[derive(Clone, Debug, PartialEq)]
struct Of {
    words: String,
    how: Find,
    only: Option<DraftKey>,
    texts: (String, u64, usize, u64),
}

/// The places of some words in the level's scripts as they are typed.
#[derive(Default)]
pub(super) struct Places {
    of: Option<Of>,
    pub all: Vec<Place>,
    by: BTreeMap<DraftKey, Vec<Range<usize>>>,
}

impl Places {
    fn look(&mut self, app: &App, words: &str, how: Find, only: Option<&DraftKey>) {
        let Ok(l) = app.scripts_loaded() else { return *self = Self::default() };
        let drafts = app.scripts.drafts.borrow();
        let texts = (l.map.clone(), app.scripts.compiles, drafts.len(), drafts.values().map(|d| d.revision + d.widget).sum());
        let of = Of { words: words.to_owned(), how, only: only.cloned(), texts };
        if self.of.as_ref() == Some(&of) {
            return;
        }
        let entries: Vec<_> = l.entries.iter().map(|e| (e.source.item, DraftKey::of(&l.map, e), &e.source.source))
            .filter(|(_, key, _)| only.is_none_or(|one| one == key)).collect();
        let texts = entries.iter().map(|(_, key, source)| drafts.get(key).map_or(source.as_str(), |d| d.text.as_str()));
        let found = script_steps::find(texts, words, how);
        self.all = found.into_iter().map(|at| Place { item: entries[at.text].0, key: entries[at.text].1.clone(), at }).collect();
        self.by.clear();
        for p in &self.all {
            self.by.entry(p.key.clone()).or_default().push(p.at.range.clone());
        }
        self.of = Some(of);
    }

    /// How many scripts and globals they are in.
    fn scripts(&self) -> usize {
        self.by.len()
    }
}

#[derive(Default)]
pub(super) struct Finder {
    pub open: bool,
    words: String,
    into: String,
    how: Find,
    here: bool,
    /// Frames until the field takes the keyboard.
    focus: u8,
    at: usize,
    pub places: Places,
}

/// What the finder asks of the page.
pub(super) enum Ask {
    Go(Place),
    /// These texts, in place of the drafts'.
    Replace(Vec<(DraftKey, Edit)>),
}

impl Finder {
    /// Opens it on `words`, or on what it had.
    pub(super) fn begin(&mut self, words: &str) {
        self.open = true;
        self.focus = 1;
        if !words.is_empty() && !words.contains('\n') {
            words.clone_into(&mut self.words);
            self.at = 0;
        }
    }

    /// Opens it on every whole `name` of the level, to give it another.
    pub(super) fn whole(&mut self, name: &str) {
        self.begin(name);
        (self.how.whole, self.here) = (true, false);
    }

    pub(super) fn ranges(&self, key: &DraftKey) -> &[Range<usize>] {
        if self.open { self.places.by.get(key).map_or(&[], Vec::as_slice) } else { &[] }
    }

    /// The bar, over the text. `shown` is the script in front.
    pub(super) fn draw(&mut self, ui: &Ui, app: &App, shown: Option<&DraftKey>, width: f32) -> Option<Ask> {
        let shut = Tool::new("script-find-close", Icon::Close, "Close the finder", "Goes back to the text").key(Bound::Own("Escape"));
        self.places.look(app, &self.words, self.how, shown.filter(|_| self.here));
        let count = self.places.all.len();
        self.at = self.at.min(count.saturating_sub(1));
        let (mut by, mut one, mut all, mut close) = (None, false, false, false);
        bar::pane_bar(ui, "script-finder", width, size::TOOL, |end, _| {
            if end == bar::End::Right {
                close |= shut.show(ui);
                return;
            }
            if self.focus > 0 {
                self.focus -= 1;
                if self.focus == 0 {
                    ui.set_keyboard_focus_here();
                }
            }
            let tip = Tip::new("Find", "Looks through the scripts as they are typed").key(Bound::Own("Return, Shift+Return"));
            if bar::centred(ui, size::FIELD, || TextField::new("script-find", tip, "Find in the scripts", FIELD).show(ui, &mut self.words)) {
                self.at = 0;
            }
            let typing = ui.is_item_active() || ui.is_item_deactivated();
            if typing && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter)) {
                by = Some(if ui.io().key_shift() { -1 } else { 1 });
                // The place it goes to takes the keyboard first.
                self.focus = 3;
            }
            close |= typing && ui.is_key_pressed(Key::Escape) && self.words.is_empty();
            let off = (count == 0).then_some("There is nothing found to go to");
            bar::next(ui);
            if Tool::new("script-find-prev", Icon::Back, "The one before", "Goes to the place before this").off(off).show(ui) {
                by = Some(-1);
            }
            bar::next(ui);
            if Tool::new("script-find-next", Icon::Forward, "The next one", "Goes to the next place").off(off).show(ui) {
                by = Some(1);
            }
            bar::next(ui);
            bar::said(ui, &match count {
                0 if self.words.is_empty() => String::new(),
                0 => "Nothing found".to_owned(),
                n => format!("{} of {n}", self.at + 1),
            });
            bar::gap(ui);
            for (id, name, does, on) in [
                ("script-find-case", "Aa", "Capitals and small letters have to be the same", &mut self.how.case),
                ("script-find-whole", "Whole name", "Leaves out longer names that have it in them, and comments", &mut self.how.whole),
            ] {
                bar::centred(ui, size::CHECK, || check(ui, id, &Tip::new(name, does), on, false, None));
                bar::next(ui);
            }
            bar::word(ui, "Replace with");
            let tip = Tip::new("Replace with", "What goes in the place of each one found");
            bar::centred(ui, size::FIELD, || TextField::new("script-find-into", tip, "", FIELD).show(ui, &mut self.into));
            bar::next(ui);
            one = bar::centred(ui, size::FIELD, || Button::new("script-replace", "Replace", "Puts it in the place of this one and goes to the next").beside_field().off(off).show(ui));
            bar::next(ui);
            all = bar::centred(ui, size::FIELD, || Button::new("script-replace-all", "Replace all", "Puts it in the place of every one found: a step to undo in each script").beside_field().off(off).show(ui));
            bar::gap(ui);
            bar::word(ui, "In");
            let tip = Tip::new("Look in", "Every script and global of the level, or the one shown");
            let on = usize::from(self.here);
            if let Some(n) = Combo::new("script-find-in", tip, IN[on], size::COMBO_MIN).bar().choose(ui, &IN, on) {
                (self.here, self.at) = (n == 1, 0);
            }
        });
        if close {
            self.open = false;
            return None;
        }
        if one || all {
            return Some(Ask::Replace(self.replaced(app, all)));
        }
        let by = by?;
        if count == 0 {
            return None;
        }
        self.at = (self.at + count).saturating_add_signed(by) % count;
        self.places.all.get(self.at).cloned().map(Ask::Go)
    }

    /// The texts with the words found replaced: every one, or the one the
    /// finder is at.
    fn replaced(&self, app: &App, all: bool) -> Vec<(DraftKey, Edit)> {
        let Ok(l) = app.scripts_loaded() else { return Vec::new() };
        let drafts = app.scripts.drafts.borrow();
        let one = self.places.all.get(self.at).filter(|_| !all);
        let mut out = Vec::new();
        for (key, ranges) in self.places.by.iter().filter(|(key, _)| one.is_none_or(|p| p.key == **key)) {
            let source = l.entries.iter().find(|e| DraftKey::of(&l.map, e) == *key).map(|e| e.source.source.as_str());
            let Some(text) = drafts.get(key).map(|d| d.text.as_str()).or(source) else { continue };
            let (mut new, mut from, mut cursor) = (String::new(), 0, 0);
            for r in ranges.iter().filter(|r| one.is_none_or(|p| p.at.range == **r)) {
                new.push_str(&text[from..r.start]);
                new.push_str(&self.into);
                (from, cursor) = (r.end, new.len());
            }
            new.push_str(&text[from..]);
            out.push((key.clone(), Edit::to(new, cursor)));
        }
        out
    }
}

/// Puts `edits` in the drafts. A script nobody had open gets one.
pub(super) fn put(app: &App, edits: Vec<(DraftKey, Edit)>) {
    let Ok(l) = app.scripts_loaded() else { return };
    let mut drafts = app.scripts.drafts.borrow_mut();
    for (key, edit) in edits {
        let Some(e) = l.entries.iter().find(|e| DraftKey::of(&l.map, e) == key) else { continue };
        drafts.entry(key).or_insert_with(|| Draft::new(&e.source.source)).apply(edit);
    }
}

/// The Uses pane: every place the thing under the cursor is named, or what
/// the finder found while it is open.
#[derive(Default)]
pub(super) struct Uses {
    places: Places,
    /// What the places are of, which stays while the cursor is in a gap.
    word: String,
    thing: Option<script_names::Name>,
}

impl Uses {
    /// Follows the cursor.
    pub(super) fn follow(&mut self, app: &App, under: Option<&Under>) {
        if let Some(under) = under.filter(|u| !u.word.is_empty() && !u.word.starts_with(|c: char| c.is_ascii_digit())) {
            // A place in a squad is a use of the squad.
            under.word.split('/').next().unwrap_or_default().clone_into(&mut self.word);
            self.thing.clone_from(&under.name);
        }
        self.places.look(app, &self.word, Find { case: false, whole: true }, None);
    }

    pub(super) fn count(&self) -> usize {
        if self.word.is_empty() { 0 } else { self.places.all.len() }
    }

    /// `5 uses in 3 scripts`.
    pub(super) fn words(&self) -> String {
        let (uses, scripts) = (self.count(), self.places.scripts());
        let of = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
        format!("{} in {}", of(uses, "use"), of(scripts, "script"))
    }

    pub(super) fn draw(&self, cx: &mut Cx<'_, '_>, finder: &Finder, picture: impl FnOnce(&mut Cx<'_, '_>, &script_names::Name, Area)) -> Option<Place> {
        let (ui, focused) = (cx.ui, cx.focused);
        let places = if finder.open && !finder.words.is_empty() { &finder.places } else { &self.places };
        if places.all.is_empty() {
            let hint = "Put the cursor on a squad, a volume, a script or any name, or find something";
            feedback::empty(ui, "script-uses-none", Icon::Search, "Nothing to list", hint, None, cx.room);
            return None;
        }
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        if let Some(thing) = self.thing.as_ref().filter(|_| !finder.open) {
            let wide = (cx.room[1] * 1.78).min(cx.room[0] * 0.3);
            dock.left(Len::Is(wide), |area| picture(cx, thing, area));
        }
        let mut go = None;
        dock.fill(|area| {
            let columns = [
                Column { title: "Script", width: 210.0, right: false },
                Column { title: "Line", width: 48.0, right: true },
                Column { title: "Text", width: 0.0, right: false },
                Column { title: "What the call does", width: 230.0, right: false },
            ];
            Rows::default().scroll(ui, "##script-uses", area.size(), || {
                row::binding_head(ui, "script-uses-head", &columns, None, area.width() - space::EDGE);
                for n in ListClipper::new(places.all.len()).items_height(size::TABLE_ROW).begin(ui).iter() {
                    let Some(p) = places.all.get(n) else { continue };
                    let does = p.at.call.as_deref().and_then(script_steps::does).unwrap_or_default();
                    let line = (p.at.line + 1).to_string();
                    let on = finder.open && n == finder.at;
                    let cells = [p.key.name.as_str(), &line, &p.at.words, does];
                    if TableRow::Trace.show_with(ui, &format!("script-use-{n}"), Some(Icon::Script), &columns, &cells, on, focused, None).clicked {
                        go = Some(p.clone());
                    }
                }
            });
        });
        go
    }
}
