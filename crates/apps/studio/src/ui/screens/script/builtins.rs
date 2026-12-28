//! The game's functions, at the right, by what they are for: what each takes
//! and answers, and where its name comes from. A press puts one in at the
//! cursor. Those with no name are the last group, folded.

use std::path::PathBuf;

use dear_imgui_rs::{Key, ListClipper, Ui};
use hs::{NameFrom, Purpose};

use super::shown;
#[cfg(feature = "native")]
use crate::app::films::title_words;
#[cfg(not(feature = "native"))]
use crate::app::pools::words as title_words;
use crate::app::scripts::Loaded;
use crate::app::scripts::nav::code;
use crate::app::{Action, App, ScriptAction};
#[cfg(feature = "native")]
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::search;
use crate::ui::kit::layout::{self, Area, Dock, Pad};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::screens::parts::{fact, opens, words_in};
use crate::ui::shell::Cx;

/// The groups: what the named ones are for, then those with no name.
const GROUPS: usize = Purpose::ALL.len() + 1;
const UNNAMED: usize = GROUPS - 1;

/// A function: its index, how it is called and what it answers.
struct Line {
    index: usize,
    call: String,
    returns: String,
}

/// A row: a group with how many it has and whether they show, or one of
/// its functions.
enum At {
    Group(usize, usize, bool),
    Of(usize),
}

/// What the rows were made for: the level, the compiles, the listing, the
/// names learnt and what is searched for.
type Of = (String, u64, Option<PathBuf>, u64, String);

pub(super) struct Builtins {
    find: String,
    names: bool,
    of: Option<Of>,
    /// The functions found, by group and in a group by name.
    lines: [Vec<Line>; GROUPS],
    open: [bool; GROUPS],
    /// The function the keys are at.
    at: Option<usize>,
}

impl Default for Builtins {
    fn default() -> Self {
        let open = std::array::from_fn(|group| group != UNNAMED);
        Self { find: String::new(), names: false, of: None, lines: Default::default(), open, at: None }
    }
}

fn group_of(l: &Loaded, index: usize) -> usize {
    let of = l.naming.name(index).map(Purpose::of);
    of.and_then(|of| Purpose::ALL.iter().position(|p| *p == of)).unwrap_or(UNNAMED)
}

fn lines(l: &Loaded, find: &str) -> [Vec<Line>; GROUPS] {
    let want = find.trim().to_lowercase();
    let line = |index: usize| {
        let call = l.naming.call_form(&l.catalog, index).ok()?;
        let f = l.catalog.function(index as u16).ok()?;
        let returns = l.catalog.type_name(f.return_type()).unwrap_or("?").to_owned();
        let hit = want.is_empty() || call.to_lowercase().contains(&want) || returns.to_lowercase().contains(&want);
        hit.then_some(Line { index, call, returns })
    };
    let mut groups: [Vec<Line>; GROUPS] = Default::default();
    for line in (0..l.naming.len()).filter_map(line) {
        groups[group_of(l, line.index)].push(line);
    }
    for named in &mut groups[..UNNAMED] {
        named.sort_by(|a, b| a.call.cmp(&b.call));
    }
    groups
}

/// Where the name of the function `index` comes from, and what is known
/// of it.
fn about(l: &Loaded, index: usize) -> String {
    let mut words = match l.naming.from(index) {
        Some(NameFrom::Map) => "Named by a call in this level's scripts.".to_owned(),
        Some(NameFrom::Disc) => {
            let map = l.learnt.map(index).map_or_else(|| "another level".to_owned(), title_words);
            format!("Named by a call in the scripts of {map}.")
        }
        Some(NameFrom::Host) => "One that ick adds: the game on the disc does not have it.".to_owned(),
        Some(NameFrom::Halo1) => "Halo 1's name for it: what it takes and answers and its place in the list are the same there.".to_owned(),
        Some(NameFrom::Code) => "The name of the code that runs it. No script on the disc calls it, so the game may spell it another way.".to_owned(),
        Some(NameFrom::Doc(d)) => {
            let mut words = "Named by the listing: what it takes and answers match.".to_owned();
            if let Some(Ok(doc)) = l.doc.as_ref().map(|(_, doc)| doc)
                && let Some(e) = doc.functions.get(d)
                && !e.description.is_empty()
            {
                words = format!("{}\n{words}", e.description);
            }
            words
        }
        None => "No script calls it and nothing else says what it is called, so it has only its number.".to_owned(),
    };
    if let Ok(f) = l.catalog.function(index as u16) {
        if f.evaluate() == hs::identified::DISCARDED {
            words.push_str("\nThe game keeps it and does nothing with it.");
        }
        if f.flags() & 2 != 0 {
            words.push_str("\nIt reads its own arguments: it can take more than is shown.");
        }
        if let Some(usage) = f.usage() {
            words.push_str(&format!("\nThe game says: {usage}"));
        }
    }
    words
}

/// Where names come from, surest first: `NameFrom::id`, the line's name and
/// what it means.
const FROM: [(Option<&str>, &str, &str); 7] = [
    (Some("map"), "This level", "Its scripts call them by name"),
    (Some("disc"), "Other levels", "The scripts of another level on the disc or in the Map Pack call them by name"),
    (Some("host"), "Added by ick", "The game on the disc does not have them"),
    (Some("halo1"), "Halo 1", "Halo 1 has the same function at the same place in its list, with a name"),
    (Some("doc"), "The listing", "The script listing you chose has one that takes and answers the same"),
    (Some("code"), "The game's code", "The name of the code that runs them: the game may spell it another way"),
    (None, "No name", "Nothing says what they are called: they are the last group of the list"),
];

/// What named how many, how the other maps are read, and the listing: which,
/// what it gave, and the way to another.
fn listing(ui: &Ui, app: &App, l: &Loaded, dialogs: bool) -> Option<ScriptAction> {
    let count = |id: Option<&str>| (0..l.naming.len()).filter(|&i| l.naming.from(i).map(NameFrom::id) == id).count();
    for (id, name, does) in FROM {
        fact(ui, &format!("builtins-from-{}", id.unwrap_or("none")), name, does, &count(id).to_string());
    }
    words_in(ui, "A script listing (hs_doc.txt) of the Halo 2 editing kit can name more. It is read from your copy and never kept.");
    let say = |level, words: &str| super::foot::say(ui, level, words);
    let mut act = None;
    if let Some(words) = app.scripts.names.reading() {
        say(Level::Info, &words);
    } else if let Some(why) = app.scripts.names.failed() {
        say(Level::Warning, why);
        let learn = Button::new("builtins-learn", "Read the maps again", "Looks for the disc and the Map Pack, and reads the names their scripts use");
        let pressed = layout::column(ui, |col| {
            col.inset(Pad::sides(space::EDGE, space::ICON), |col| col.put(|w| learn.width(learn.natural(ui).min(w)).show(ui)))
        });
        if pressed {
            act = Some(ScriptAction::LearnNames);
        }
    }
    match &l.doc {
        None => {}
        Some((_, Err(why))) => say(Level::Error, &format!("The listing could not be read: {why}")),
        Some((path, Ok(doc))) => {
            // Where the page keeps it says nothing to its reader.
            let name = path.file_name().filter(|_| !cfg!(feature = "native"));
            words_in(ui, &name.map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned()));
            if let Some(r) = &l.naming.report {
                say(Level::Done, &format!("{} functions got a name from its {} entries", r.named, r.functions));
                if !r.disagree.is_empty() {
                    say(Level::Warning, &format!("{} entries take other types than the game does: {}", r.disagree.len(), r.disagree.join(", ")));
                }
            }
            if !doc.unreadable.is_empty() {
                say(Level::Warning, &format!("{} of its lines did not read", doc.unreadable.len()));
            }
        }
    }
    let off = (!dialogs).then_some("This window has no file dialogs");
    let buttons = [
        Button::new("builtins-doc", "Choose a listing", "Names more of the functions from a script listing").off(off),
        Button::new("builtins-doc-clear", "Clear", "Goes back to the names known without it"),
    ];
    let count = if app.scripts.doc_path.is_some() { buttons.len() } else { 1 };
    let sizes = buttons.map(|button| [button.natural(ui), size::button()]);
    layout::column(ui, |col| {
        col.inset(Pad::sides(space::EDGE, space::ICON), |col| col.put(|w| {
            layout::flow(ui, w, [space::WORD, space::ICON], &sizes[..count], |n, cell| {
                if buttons[n].width(cell.width()).show(ui) {
                    if n == 0 {
                        #[cfg(feature = "native")]
                        if let Some(path) = FileDialog::new().set_title("Script listing (hs_doc.txt)").add_filter("Text", &["txt"]).pick_file() {
                            act = Some(ScriptAction::SetDoc(Some(path)));
                        }
                        #[cfg(not(feature = "native"))]
                        {
                            act = Some(ScriptAction::PickDoc);
                        }
                    } else {
                        act = Some(ScriptAction::SetDoc(None));
                    }
                }
            });
        }));
    });
    act
}

impl Builtins {
    /// The rows: each group that has any, with its functions when it is
    /// open. A search opens them all.
    fn rows(&self) -> Vec<At> {
        let finding = !self.find.trim().is_empty();
        let mut rows = Vec::new();
        for (group, lines) in self.lines.iter().enumerate().filter(|(_, lines)| !lines.is_empty()) {
            let open = finding || self.open[group];
            rows.push(At::Group(group, lines.len(), open));
            if open {
                rows.extend(lines.iter().map(|line| At::Of(line.index)));
            }
        }
        rows
    }

    fn line(&self, index: usize) -> Option<&Line> {
        self.lines.iter().flatten().find(|line| line.index == index)
    }

    /// Up and Down from the search: the function that shows next. Whether
    /// Return was pressed on one.
    fn keyed(&mut self, ui: &Ui, focused: bool) -> (bool, bool) {
        if !focused || !ui.io().want_text_input() {
            return (false, false);
        }
        let shown: Vec<usize> = self.rows().iter().filter_map(|row| if let At::Of(index) = row { Some(*index) } else { None }).collect();
        let now = shown.iter().position(|index| Some(*index) == self.at);
        let to = if ui.is_key_pressed(Key::DownArrow) {
            now.map_or(0, |at| at + 1)
        } else if ui.is_key_pressed(Key::UpArrow) {
            now.unwrap_or(shown.len()).saturating_sub(1)
        } else {
            return (false, ui.is_key_pressed(Key::Enter) && now.is_some());
        };
        self.at = shown.get(to.min(shown.len().saturating_sub(1))).copied();
        (self.at.is_some(), false)
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room, focused) = (cx.ui, cx.room, cx.focused);
        #[cfg(not(feature = "native"))]
        cx.app.read_script_names();
        let app = &*cx.app;
        let Ok(l) = app.scripts_loaded() else { return };
        let tip = Tip::new("Search the functions", "Looks at their names, what they take and what they answer").key(Bound::Own("Up, Down, Return"));
        let mut dock = Dock::new(ui, Area::here(ui, room));
        if dock.top(size::SEARCH, |area| search(ui, "builtins-find", tip, "Search functions", &mut self.find, area.width())).unwrap_or(false) {
            self.at = None;
        }
        let of = (l.map.clone(), app.scripts.compiles, app.scripts.doc_path.clone(), app.scripts.names.turn, self.find.clone());
        if self.of.as_ref() != Some(&of) {
            self.lines = lines(l, &self.find);
            self.of = Some(of);
        }
        let editing = shown(app, |_, _, _| ()).is_some();
        let (moved, entered) = self.keyed(ui, focused);
        let mut put = self.at.filter(|_| entered);
        let rows = self.rows();
        let (mut fold, mut act) = (None, None);
        dock.rest().scroll(ui, "##builtins-rows", |col| col.put(|_| {
            let named = (0..l.naming.len()).filter(|&i| l.naming.from(i).is_some()).count();
            if opens(ui, "builtins-names", "Names", &format!("{named} of {}", l.naming.len()), &mut self.names) {
                act = listing(ui, app, l, cx.studio.dialogs);
            }
            if rows.is_empty() {
                words_in(ui, "No function has that in it");
            }
            let reveal = moved.then(|| rows.iter().position(|row| matches!(row, At::Of(index) if Some(*index) == self.at))).flatten();
            let mut seen = ListClipper::new(rows.len()).items_height(size::ROW).begin(ui);
            if let Some(at) = reveal {
                seen.include_item_by_index(at);
            }
            for n in seen.iter() {
                let Some(row) = rows.get(n) else { continue };
                match row {
                    At::Group(group, many, open) => {
                        let (id, words, does) = match Purpose::ALL.get(*group) {
                            Some(of) => (of.id(), of.label(), of.does()),
                            None => ("unnamed", "No name", "No script on the disc calls them and nothing else names them: they go by their numbers"),
                        };
                        let id = format!("builtins-{id}");
                        let hit = Row::new(&id, words).tree(0, Some(*open)).note(&many.to_string()).does(does).show(ui);
                        if hit.clicked || hit.fold.is_some() {
                            fold = Some((*group, hit.fold.unwrap_or(!open)));
                        }
                    }
                    At::Of(index) => {
                        let Some(line) = self.line(*index) else { continue };
                        let id = format!("builtin-{index}");
                        let does = about(l, *index);
                        let row = Row::new(&id, &line.call).tree(1, None).note(&line.returns).dim(l.naming.from(*index).is_none()).does(&does);
                        if row.selected(self.at == Some(*index), focused).show(ui).clicked {
                            put = Some(*index);
                        }
                    }
                }
                if reveal == Some(n) && !ui.is_item_visible() {
                    ui.set_scroll_here_y(0.5);
                }
            }
        }));
        if let Some((group, open)) = fold {
            self.open[group] = open;
        }
        if let Some(index) = put {
            self.at = Some(index);
            if editing && let Some(line) = self.line(index) {
                shown(app, |_, _, d| d.apply(code::insert(&d.text, d.caret.at, &line.call)));
            }
        }
        cx.actions.extend(act.map(Action::Script));
    }
}
