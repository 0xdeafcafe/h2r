//! The level's scripts by purpose or kind, then its globals, under a
//! search over their names and their text. Up, Down and Return move
//! through what it finds.

use std::collections::{BTreeMap, BTreeSet};

use dear_imgui_rs::{Key, MouseButton, Ui};
use hs::Item;

use crate::app::scripts::nav::{self, Draft, Filter, Hit, Key as DraftKey};
use crate::app::scripts::{Entry, Loaded};
use crate::app::{Action, App, ScriptAction};
use crate::ui::interact;
use crate::ui::kit::{bar, feedback};
use crate::ui::kit::field::{Combo, search};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::row::{Row, Rows};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::shell::Cx;

const GROUPING: [(&str, &str); 2] = [
    ("Purpose", "Group scripts by the names the level uses, then by how they run"),
    ("Kind", "Group all scripts by how they run"),
];

/// The order in the dock. Encounter numbers sort as numbers, not text.
/// A prefix identifies a set of scripts, not a place on the map.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Group {
    Mission,
    Encounter(u16, Option<char>),
    Cinematics,
    Objectives,
    Dialogue,
    Music,
    Start,
    Dormant,
    Continuous,
    Function,
    Command,
    Stub,
    Other,
    Globals,
}

impl Group {
    fn purpose(name: &str) -> Option<Self> {
        let (prefix, _) = name.split_once('_')?;
        let prefix = prefix.to_ascii_lowercase();
        Some(match prefix.as_str() {
            "mission" => Self::Mission,
            "cin" | "cinematic" | "cutscene" => Self::Cinematics,
            "obj" | "objective" => Self::Objectives,
            "dialog" | "dialogue" | "dlg" => Self::Dialogue,
            "music" => Self::Music,
            _ => {
                let (letter, number) = prefix.split_at_checked(1)?;
                let digits = number.bytes().take_while(u8::is_ascii_digit).count();
                if digits == 0 {
                    return None;
                }
                let (number, suffix) = number.split_at(digits);
                match (letter, suffix.as_bytes()) {
                    ("c", []) => Self::Cinematics,
                    ("e", []) => Self::Encounter(number.parse().ok()?, None),
                    ("e", [part]) if part.is_ascii_alphabetic() => Self::Encounter(number.parse().ok()?, Some(part.to_ascii_uppercase() as char)),
                    _ => return None,
                }
            }
        })
    }

    fn of(e: &Entry, by_kind: bool) -> Self {
        if matches!(e.source.item, Item::Global(_)) {
            return Self::Globals;
        }
        if !by_kind && let Some(group) = Self::purpose(&e.source.name) {
            return group;
        }
        match e.kind.as_str() {
            "startup" => Self::Start,
            "dormant" => Self::Dormant,
            "continuous" => Self::Continuous,
            "static" => Self::Function,
            "command_script" => Self::Command,
            "stub" => Self::Stub,
            _ => Self::Other,
        }
    }

    fn title(self) -> String {
        match self {
            Self::Mission => "Mission",
            Self::Encounter(n, None) => return format!("Encounter {n}"),
            Self::Encounter(n, Some(part)) => return format!("Encounter {n}{part}"),
            Self::Cinematics => "Cinematics",
            Self::Objectives => "Objectives",
            Self::Dialogue => "Dialogue",
            Self::Music => "Music",
            Self::Start => "At level start",
            Self::Dormant => "When woken",
            Self::Continuous => "Repeating",
            Self::Function => "Functions",
            Self::Command => "Character orders",
            Self::Stub => "Stubs",
            Self::Other => "Other scripts",
            Self::Globals => "Globals",
        }.into()
    }

    fn id(self) -> String {
        match self {
            Self::Globals => "scripts-globals".into(),
            Self::Other => "scripts-scripts".into(),
            Self::Encounter(n, part) => format!("scripts-group-e{n}{}", part.map_or_else(String::new, |c| c.to_ascii_lowercase().to_string())),
            _ => format!("scripts-group-{self:?}").to_ascii_lowercase(),
        }
    }
}

/// A level with more definitions than this has its groups folded at first.
const FEW: usize = 60;
/// This many static scripts of a group are a row of their own.
const STATICS: usize = 3;

#[derive(Default)]
pub(super) struct List {
    pub find: String,
    by_kind: bool,
    /// The groups folded, or opened where they start folded.
    turned: BTreeSet<Group>,
    /// The groups whose static scripts are listed.
    statics: BTreeSet<Group>,
    /// The search takes the keyboard when it is next drawn.
    asked: bool,
    /// The row to bring into view.
    pub follow: Option<Item>,
    /// The line a hit is on, for the text to show.
    pub line: Option<(Item, usize)>,
}

/// A row of the list.
enum At {
    /// A group, how many it has and whether it is open.
    Group(Group, usize, bool),
    /// The static scripts of a group, how many and whether they are listed.
    Statics(Group, usize, bool),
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

/// Drafts with changes whose definition the level no longer has.
fn gone(l: &Loaded, drafts: &BTreeMap<DraftKey, Draft>) -> Vec<DraftKey> {
    let here = |k: &DraftKey| l.entries.iter().any(|e| DraftKey::of(&l.map, e) == *k);
    drafts.iter().filter(|(k, d)| k.map == l.map && d.changed() && !here(k)).map(|(k, _)| k.clone()).collect()
}

/// What the running level's scripts are doing, by name: the icon, and the
/// line where one is on one.
#[cfg(feature = "native")]
fn running(app: &App) -> BTreeMap<String, (Icon, String)> {
    let live = &app.scripts.live;
    if live.tick.is_none() || live.stale {
        return BTreeMap::new();
    }
    live.threads.iter().filter(|t| t.wake >= 0 || t.held).map(|t| {
        let line = t.at.as_ref().and_then(|at| super::marks::place(app, at)).filter(|_| t.at.as_ref().is_some_and(|at| at.within == t.name));
        let icon = if t.held { Icon::Pause } else { Icon::Play };
        let words = line.and_then(|at| at.line).map_or_else(|| "Running".to_owned(), |n| format!("Line {n}"));
        (t.name.clone(), (icon, words))
    }).collect()
}

/// A page has no running game to hear from.
#[cfg(not(feature = "native"))]
fn running(_: &App) -> BTreeMap<String, (Icon, String)> {
    BTreeMap::new()
}

impl List {
    pub(super) fn reveal(&mut self, item: Item) {
        self.find.clear();
        self.follow = Some(item);
    }

    /// Puts the keyboard in the search.
    pub(super) fn search(&mut self) {
        self.asked = true;
    }

    fn open(&self, l: &Loaded, group: Group) -> bool {
        (l.entries.len() > FEW) == self.turned.contains(&group)
    }

    fn set_open(&mut self, l: &Loaded, group: Group, open: bool) {
        if (l.entries.len() > FEW) == open {
            self.turned.insert(group);
        } else {
            self.turned.remove(&group);
        }
    }

    /// Whether the static scripts of `group` have a row of their own.
    fn nests(&self, l: &Loaded, group: Group) -> bool {
        !self.by_kind && !matches!(group, Group::Function | Group::Globals)
            && l.entries.iter().filter(|e| e.kind == "static" && Group::of(e, false) == group).count() >= STATICS
    }

    /// The rows: by group with nothing searched for, else the hits as they
    /// match, each with its line.
    fn rows(&self, l: &Loaded, gone: Vec<DraftKey>) -> Vec<At> {
        let mut rows = Vec::new();
        if self.find.trim().is_empty() {
            let mut groups = BTreeMap::<Group, Vec<Hit>>::new();
            for (entry, e) in l.entries.iter().enumerate() {
                let hit = Hit { entry, item: e.source.item, line: None };
                let group = Group::of(e, self.by_kind);
                groups.entry(group).or_default().push(hit);
            }
            for (group, hits) in groups {
                let open = self.open(l, group);
                rows.push(At::Group(group, hits.len(), open));
                if !open {
                    continue;
                }
                let nests = self.nests(l, group);
                let (statics, own): (Vec<_>, Vec<_>) = hits.into_iter().partition(|h| nests && l.entries[h.entry].kind == "static");
                rows.extend(own.into_iter().map(|h| At::Def(h, 1)));
                if nests {
                    let open = self.statics.contains(&group);
                    rows.push(At::Statics(group, statics.len(), open));
                    rows.extend(statics.into_iter().filter(|_| open).map(|h| At::Def(h, 2)));
                }
            }
        } else {
            for h in nav::search(&l.entries, &self.find, Filter::All) {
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
    fn keyed(&self, ui: &Ui, app: &App, rows: &[At], focused: bool) -> Option<Item> {
        if !focused || !ui.io().want_text_input() {
            return None;
        }
        let io = ui.io();
        if io.key_shift() || io.key_alt() || io.key_ctrl() || io.key_super() {
            return None;
        }
        let page = (ui.content_region_avail()[1] / size::TREE_ROW).max(1.0) as i32;
        let by = [(Key::DownArrow, 1), (Key::UpArrow, -1), (Key::PageDown, page), (Key::PageUp, -page), (Key::Enter, 0)];
        let by = by.into_iter().find(|(key, _)| ui.is_key_pressed(*key))?.1;
        let visible: Vec<_> = rows.iter().filter_map(|row| match row {
            At::Def(hit, _) => Some(hit.clone()),
            _ => None,
        }).collect();
        nav::step(&visible, app.scripts.selected, by)
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room, focused) = (cx.ui, cx.room, cx.focused);
        interact::panel(ui, interact::Panel::Scripts);
        let app = &*cx.app;
        interact::find_here(ui, interact::Panel::Scripts);
        let mut dock = Dock::new(ui, Area::here(ui, room));
        let tip = Tip::new("Search the scripts", "Finds names first, then lines of their text").key(Bound::Own("Up, Down, Return"));
        if std::mem::take(&mut self.asked) {
            ui.set_keyboard_focus_here();
        }
        let changed = dock.search(|area| search(ui, "scripts-find", tip, "Search names and text", &mut self.find, area.width())).unwrap_or(false);
        let grouped = self.find.trim().is_empty();
        let current = usize::from(self.by_kind);
        let mut mode = None;
        let sorted = (!grouped).then_some("A search lists every match. Clear it to group the scripts");
        dock.top(size::PANE_TOOLS, |area| bar::pane_bar(ui, "scripts-group-bar", area.width(), 0.0, |end, w| {
            if end == bar::End::Left {
                bar::word(ui, "Group by");
                let tip = Tip::new("Group by", "Choose how the script list is grouped");
                let width = w.min(size::SCRIPT_GROUP_BY);
                Combo::new("scripts-group", tip, GROUPING[current].0, width).off(sorted).list(ui, || {
                    for (i, (words, help)) in GROUPING.into_iter().enumerate() {
                        if MenuRow::new(&format!("scripts-group-{i}"), words).does(help).radio(i == current).show(ui) {
                            mode = Some(i);
                        }
                    }
                });
            }
        }));
        let Ok(l) = app.scripts_loaded() else { return };
        if grouped {
            if let Some(mode) = mode {
                self.by_kind = mode == 1;
                self.follow = app.scripts.selected;
            }
            if changed {
                self.follow = app.scripts.selected;
            }
            // Following a call, Back, or clearing search may reveal a
            // definition hidden in a folded group. Open only that group.
            if let Some(e) = self.follow.and_then(|item| l.entry(item)) {
                let group = Group::of(e, self.by_kind);
                self.set_open(l, group, true);
                if e.kind == "static" {
                    self.statics.insert(group);
                }
            }
        }
        let area = dock.rest();
        let live = running(app);
        let mut drafts = app.scripts.drafts.borrow_mut();
        let rows = self.rows(l, gone(l, &drafts));
        let mut go = self.keyed(ui, app, &rows, focused);
        self.follow = go.or(self.follow);
        if rows.is_empty() {
            let act = ("Clear the search", "Lists every script and global again");
            if area.draw(ui, |area| feedback::empty(ui, "scripts-no-match", Icon::Search, "Nothing has that in it", "", Some(act), area.size())).unwrap_or(false) {
                self.find.clear();
                self.follow = app.scripts.selected;
            }
            return;
        }
        let selected = app.scripts.selected;
        let (mut fold, mut listed, mut drop) = (None, None, None);
        area.draw(ui, |area| Rows::default().scroll(ui, "##scripts-list", area.size(), || {
            if changed && !grouped {
                ui.set_scroll_y(0.0);
            }
            let reveal = self.follow.take().and_then(|item| rows.iter().position(|r| matches!(r, At::Def(h, _) if h.item == item)));
            let mut draw = |n: usize| {
                let Some(row) = rows.get(n) else { return };
                match row {
                    At::Group(group, many, open) => {
                        let title = group.title();
                        let hit = Row::new(&group.id(), &title).tree(0, Some(*open)).icon(Icon::Folder)
                            .note(&many.to_string()).does("Folds and opens these definitions").show(ui);
                        // Each press of two folds it once: the second is a press too.
                        let entered = hit.opened && !ui.is_mouse_double_clicked(MouseButton::Left);
                        if hit.clicked || entered || hit.fold.is_some() {
                            fold = Some((*group, hit.fold.unwrap_or(!open)));
                        }
                    }
                    At::Statics(group, many, open) => {
                        let id = format!("{}-statics", group.id());
                        let line = Row::new(&id, &format!("{many} static scripts")).tree(1, Some(*open)).dim(true).does("Scripts the others call").show(ui);
                        if line.clicked || line.opened || line.fold.is_some() {
                            listed = Some((*group, line.fold.unwrap_or(!open)));
                        }
                    }
                    At::Def(hit, depth) => {
                        let e = &l.entries[hit.entry];
                        let changed = drafts.get(&DraftKey::of(&l.map, e)).is_some_and(Draft::changed);
                        let id = format!("script-{:?}", hit.item);
                        let note = if matches!(hit.item, Item::Global(_)) {
                            e.type_name.replace('_', " ")
                        } else if grouped && (self.by_kind || Group::purpose(&e.source.name).is_none()) {
                            String::new()
                        } else {
                            e.kind.replace('_', " ")
                        };
                        let does = if changed { "Has changes that are not in the level yet" } else { super::side::kind_words(&e.kind) };
                        let runs = live.get(&e.source.name).filter(|_| matches!(hit.item, Item::Script(_)));
                        let note = runs.map_or(note, |(_, words)| words.clone());
                        let mark = match Group::of(e, false) {
                            _ if runs.is_some() => runs.map_or(Icon::Play, |(icon, _)| *icon),
                            Group::Cinematics => Icon::Film,
                            Group::Objectives => Icon::Flag,
                            _ => icon(hit.item),
                        };
                        let line = Row::new(&id, &e.source.name).tree(*depth, None).icon(mark).note(&note).changed(changed).does(does);
                        let row = line.selected(selected == Some(hit.item), focused).show(ui);
                        if row.clicked || row.opened {
                            go = Some(hit.item);
                        }
                    }
                    At::Line(hit) => {
                        let Some((n, words)) = &hit.line else { return };
                        let id = format!("script-line-{:?}", hit.item);
                        let line = Row::new(&id, words).tree(1, None).note(&format!("line {}", n + 1)).dim(true).does("Goes to the line").show(ui);
                        if line.clicked || line.opened {
                            go = Some(hit.item);
                        }
                    }
                    At::GoneHead => {
                        let does = "Drafts of what the level no longer has: another version of it was opened";
                        Row::new("scripts-gone", "Not in the level").tree(0, None).icon(Icon::Warning).does(does).says(ui);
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
                if reveal == Some(n) && !ui.is_item_visible() {
                    ui.set_scroll_here_y(0.5);
                }
            };
            crate::ui::kit::row::tree::clipped(ui, 0..rows.len(), reveal, |n| match &rows[n] {
                At::Def(hit, depth) => (*depth, None, selected == Some(hit.item)),
                At::Line(_) | At::Gone(_) => (1, None, false),
                At::GoneHead => (0, None, false),
                At::Group(_, _, open) => (0, Some(*open), false),
                At::Statics(_, _, open) => (1, Some(*open), false),
            }, &mut draw);
        }));
        if let Some(key) = drop {
            drafts.remove(&key);
        }
        if let Some((group, open)) = fold {
            self.set_open(l, group, open);
        }
        if let Some((group, open)) = listed {
            if open {
                self.statics.insert(group);
            } else {
                self.statics.remove(&group);
            }
        }
        if let Some(item) = go {
            let line = rows.iter().find_map(|r| match r {
                At::Line(hit) if hit.item == item => hit.line.as_ref().map(|(n, _)| *n),
                _ => None,
            });
            self.line = line.map(|n| (item, n));
            if selected != Some(item) {
                cx.actions.push(Action::Script(ScriptAction::Select(item)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::map_cards_tests::Temp;
    use crate::app::scripts::tests::scripted_source;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};

    #[test]
    fn encounter_prefixes_sort_as_numbers_and_do_not_guess_a_location() {
        let encounter = Group::purpose("e1_main").unwrap();
        assert_eq!(encounter, Group::purpose("e1_key").unwrap());
        assert_eq!(encounter.title(), "Encounter 1");
        assert_eq!(Group::purpose("E5b_main").unwrap().title(), "Encounter 5B");
        assert!(Group::purpose("e5b_main") < Group::purpose("e12_main"));
        assert_eq!(Group::purpose("e5bonus"), None);
        assert_eq!(Group::purpose("e5bonus_main"), None);
        assert_eq!(Group::purpose("mission_start"), Some(Group::Mission));
        assert_eq!(Group::purpose("c03_intro_01"), Some(Group::Cinematics));
        assert_eq!(Group::purpose("obj_hotel"), Some(Group::Objectives));
        assert_eq!(Group::purpose("helper"), None);
    }

    #[test]
    fn a_text_hit_in_a_folded_group_opens_its_script_and_follows_it_back() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let t = Temp::new("scripts-groups");
        let map = scripted_source(&t.0, true);
        let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(Action::OpenSource(map));
        app.open_page("scripts").unwrap();
        h.frames(&mut app, 4).unwrap();
        let press = |h: &mut Headless, app: &mut App, id: &str| {
            h.step(app, &Step::Click(format!("pane-scripts-scripts>{id}"), Button::Left)).unwrap();
            h.frames(app, 3).unwrap();
        };
        let main = "pane-scripts-scripts>###script-Script(1)";
        press(&mut h, &mut app, "###scripts-group");
        h.step(&mut app, &Step::Click("###menu-scripts-group-1".into(), Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        press(&mut h, &mut app, "###scripts-group-start");
        assert!(h.scene.find(main).is_err());
        press(&mut h, &mut app, "##scripts-find");
        h.step(&mut app, &Step::Type("invented_watch".into())).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert!(h.scene.find("pane-scripts-scripts>###script-line-Script(1)").is_ok());
        h.step(&mut app, &Step::Key(Key::Enter, 1)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert_eq!(app.scripts.selected, Some(Item::Script(1)));
        assert!(h.scene.find("screen-scripts>##script-text-false-main").is_ok());
        press(&mut h, &mut app, "##scripts-find");
        h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert!(h.scene.find("pane-scripts-scripts>###scripts-group-start").is_ok());
        assert!(h.scene.find(main).is_ok());
    }
}
