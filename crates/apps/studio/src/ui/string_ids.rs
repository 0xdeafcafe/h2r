//! **String IDs**: every name of the level, where it comes from, how many
//! places use it and which, to pick one for a field, make one, rename one or
//! join several (docs/apps/studio/string-ids.md). And **Rename it
//! everywhere** ([`Change`]), which says which fields change, what keeps the
//! old name and what would break, before anything does. A name the level
//! has already is joined.
//!
//! What uses each name is counted on another thread
//! ([`TagDoc::string_uses_kept`]): the window opens at once and the uses
//! fill in.

use std::collections::BTreeSet;

use dear_imgui_rs::{Key, ListClipper, MouseButton, Ui};
use map::{FourCC, TagId};

use super::kit::button::Button;
use super::kit::feedback::{self, Level};
use super::kit::field::{Combo, TextField, search};
use super::kit::icon::Icon;
use super::kit::menu;
use super::kit::row::{self, Column, Row};
use super::kit::selection::{self, Bounds, Drag, Follow};
use super::kit::tips::Tip;
use super::kit::tokens::{self as t, size, space};
use super::kit::touch::{end_at, fill, scroll, still, text};
use super::kit::words::paragraph;
use super::library::grouped;
use super::tags::{class, go_to};
use crate::app::frame::plural;
use crate::app::string_ids::{self as names, Ask, Asked, Field, Index, Kept, Name, Only, Origin, Plan};
use crate::app::{Action, App, TagAction, TagDoc, tag_tree};
use crate::fields::row::kind_name;
use crate::theme;

/// What the window says where the uses are not counted yet.
const COUNTING: &str = "Counting what uses each string";
const LIST: &str = "String IDs###string-ids";
const CHANGE: &str = "###string-ids-rename";
/// How wide the picked name's side is.
const SIDE: f32 = 320.0;

/// Which names the list has, in the order of its combo.
const WHICH: [&str; 4] = ["All", "The game's", "Yours", "Not used"];

/// The columns of the list.
const COLUMNS: [Column<'static>; 3] = [
    Column { title: "String", width: 0.0, right: false },
    Column { title: "From", width: 88.0, right: false },
    Column { title: "Used", width: 64.0, right: true },
];

/// What the window says of names, while one of its dialogs is open.
#[derive(Default)]
pub(super) struct StringIds {
    list: Option<List>,
    /// Over the list, which is back once it is done.
    change: Option<Change>,
}

struct List {
    field: Option<Field>,
    find: String,
    which: usize,
    /// The column it is sorted by, and whether from the top down; the best
    /// match first when none.
    sorted: Option<(usize, bool)>,
    /// The name shown at the right, and all that are picked.
    on: String,
    picked: BTreeSet<String>,
    /// The row a shift click picks from.
    from: Option<usize>,
    sweep: Option<Drag<(String, Option<usize>, BTreeSet<String>)>>,
    /// Scroll to the name shown.
    show: bool,
    names: Vec<Name>,
    /// What `names` was read for.
    read: Option<Read>,
    /// What the name shown joins, in words, and what it was worked out from.
    joins: Option<((u64, u64, String), String)>,
    /// What is typed for a new one.
    new: String,
}

/// What a list of names depends on: the document's edits, the count of what
/// uses each, and what is asked for.
#[derive(PartialEq)]
struct Read {
    rev: u64,
    turn: u64,
    find: String,
    which: usize,
    sorted: Option<(usize, bool)>,
}

/// Names to give another, and what is typed for it.
struct Change {
    from: Vec<String>,
    to: String,
    /// What that does, and what it was worked out from.
    plan: Option<((u64, u64, String), Result<Plan, String>)>,
    problem: Option<String>,
}

impl Change {
    fn new(from: Vec<String>, to: String) -> Self {
        Self { from, to, plan: None, problem: None }
    }
}

impl List {
    fn new(name: String, field: Option<Field>) -> Self {
        Self {
            field,
            find: String::new(),
            which: 0,
            sorted: None,
            picked: BTreeSet::from([name.clone()]),
            on: name,
            from: None,
            sweep: None,
            show: true,
            names: Vec::new(),
            read: None,
            joins: None,
            new: String::new(),
        }
    }

    /// List the names again where the level, its uses or what is asked
    /// changed.
    fn refresh(&mut self, doc: &TagDoc, uses: &Kept) {
        let now = Read { rev: doc.rev(), turn: uses.turn(), find: self.find.clone(), which: self.which, sorted: self.sorted };
        if self.read.as_ref() == Some(&now) {
            return;
        }
        let asked = Asked {
            query: self.find.trim(),
            from: [None, Some(Origin::Game), Some(Origin::Yours), None][self.which],
            used: (self.which == 3).then_some(false),
            by_uses: false,
        };
        self.names = match &uses.index {
            Some(index) => names::names(doc, &asked, index),
            // Nothing is known to be unused yet.
            None if self.which == 3 => Vec::new(),
            None => names::names(doc, &asked, &Index::default()),
        };
        sort(&mut self.names, self.sorted);
        self.from = None;
        self.sweep = None;
        let typed = self.read.replace(now).is_some_and(|was| was.find != self.find);
        // Return uses what is typed for, not what was picked before.
        if typed {
            self.picked.clear();
            self.on.clear();
            self.pick(0, false, false);
            self.show = true;
        }
    }

    /// Pick the row `i`: alone, with those picked (`more`) or with all from
    /// the last one picked (`range`).
    fn pick(&mut self, i: usize, more: bool, range: bool) {
        let Some(name) = self.names.get(i).map(|n| n.text.clone()) else { return };
        if range {
            let from = self.from.unwrap_or(i);
            self.picked.extend(self.names[from.min(i)..=from.max(i)].iter().map(|n| n.text.clone()));
        } else if more {
            if self.picked.len() > 1 && self.picked.remove(&name) {
                self.on = self.picked.first().cloned().unwrap_or_default();
                return;
            }
            self.picked.insert(name.clone());
        } else {
            self.picked = BTreeSet::from([name.clone()]);
        }
        if !range {
            self.from = Some(i);
        }
        self.on = name;
    }

    /// Pick the name `name` alone, listed or not.
    fn turn_to(&mut self, name: String) {
        self.picked = BTreeSet::from([name.clone()]);
        (self.on, self.show) = (name, true);
    }

    fn sweep(&mut self, ui: &Ui, view: Bounds, [x, y]: [f32; 2], boxed: bool) -> (bool, Option<Bounds>) {
        if !boxed && selection::pressed(ui, view) {
            let p = ui.io().mouse_pos();
            let before = (self.on.clone(), self.from, self.picked.clone());
            self.sweep = Some(Drag::new(ui, [p[0] - x, p[1] - y], before));
        }
        let Some(mut sweep) = self.sweep.take() else { return (false, None) };
        match sweep.follow(ui) {
            Follow::Click => (false, None),
            Follow::Waiting => {
                self.sweep = Some(sweep);
                (false, None)
            }
            Follow::Cancelled => {
                (self.on, self.from, self.picked) = sweep.before;
                (true, None)
            }
            Follow::Box { point, done } => {
                if !done {
                    selection::scroll(ui, point, view);
                }
                let end = selection::clamp(point, view);
                let to = end[1] - y;
                let hits = selection::rows(sweep.from[1], to, size::ROW, self.names.len());
                self.picked = sweep.mode.apply(&sweep.before.2, self.names[hits].iter().map(|n| n.text.clone()));
                self.from = selection::rows(to, to, size::ROW, self.names.len()).next();
                self.on = self.from.map(|i| &self.names[i].text).filter(|n| self.picked.contains(*n))
                    .or_else(|| self.picked.first()).cloned().unwrap_or_default();
                let paint = selection::bounds([x + sweep.from[0], y + sweep.from[1]], end);
                if !done {
                    self.sweep = Some(sweep);
                }
                (true, (!done).then_some(paint))
            }
        }
    }
}

fn returned(ui: &Ui) -> bool {
    ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter)
}

fn from_words(from: Origin) -> &'static str {
    match from {
        Origin::Game => "The game",
        Origin::Yours => "Yours",
    }
}

/// Sort by the column asked for; the names of one use keep their order.
fn sort(names: &mut [Name], by: Option<(usize, bool)>) {
    let Some((column, down)) = by else { return };
    match column {
        0 => names.sort_by_cached_key(|n| n.text.to_lowercase()),
        1 => names.sort_by_key(|n| n.from != Origin::Yours),
        // The most used first.
        _ => names.sort_by_key(|n| std::cmp::Reverse(n.uses)),
    }
    if !down {
        names.reverse();
    }
}

/// What the name joins, in words: `Joins Seats › Label of a vehicle, …`.
fn joins(doc: &TagDoc, uses: &[names::Use]) -> String {
    const NAMED: usize = 3;
    let all = names::joins(doc, uses);
    let one = |(group, path, _): &(String, String, usize)| {
        let kind = group.as_bytes().try_into().map_or_else(|_| group.clone(), |g| kind_name(doc, FourCC(g)));
        format!("{} ({})", names::words(path), kind.to_lowercase())
    };
    let named = all.iter().take(NAMED).map(one).collect::<Vec<_>>().join(", ");
    match all.len() {
        0 => "Nothing uses it.".to_owned(),
        1 => format!("Every place that uses it is {named}."),
        n if n > NAMED => format!("Joins {named} and {} more by name.", n - NAMED),
        _ => format!("Joins {named} by name."),
    }
}

/// The names picked and the one the rest would join: the most used.
fn to_join(list: &List) -> Option<Change> {
    if list.picked.len() < 2 {
        return None;
    }
    let uses = |name: &String| list.names.iter().find(|n| n.text == *name).map_or(0, |n| n.uses);
    let to = list.picked.iter().max_by_key(|name| uses(name))?.clone();
    Some(Change::new(list.picked.iter().cloned().collect(), to))
}

/// Draw the dialog that is open, if one is. One asked for in this frame
/// opens in it.
pub(super) fn draw(ui: &Ui, app: &mut App, st: &mut StringIds, actions: &mut Vec<Action>) {
    for action in actions.extract_if(.., |a| matches!(a, Action::StringIds(_))) {
        if let Action::StringIds(ask) = action {
            app.string_ids_asked = Some(ask);
        }
    }
    match app.string_ids_asked.take() {
        Some(Ask::Show { name, field }) => *st = StringIds { list: Some(List::new(name, Some(field))), change: None },
        #[cfg(not(feature = "native"))]
        Some(Ask::Browse) => *st = StringIds { list: Some(List::new(String::new(), None)), change: None },
        Some(Ask::Rename(name)) => *st = StringIds { list: None, change: Some(Change::new(vec![name.clone()], name)) },
        None => {}
    }
    if st.change.is_none() && st.list.is_none() {
        return;
    }
    let uses = app.shown_tags().string_uses_kept();
    if uses.counting {
        crate::perf::keep_drawing("string uses");
    }
    if let Some(mut change) = st.change.take() {
        let mut named = None;
        if rename(ui, app, &uses, &mut change, &mut named) {
            st.change = Some(change);
        } else if let (Some(list), Some(name)) = (&mut st.list, named) {
            list.turn_to(name);
        }
        return;
    }
    let Some(mut list) = st.list.take() else { return };
    let mut want = true;
    crate::ui::kit::dialog::dialog(ui, LIST, &mut want, [760.0, 440.0], [860.0, 600.0], || body(ui, app, &uses, &mut list, &mut st.change, actions));
    // The rename asked for stands in its place until it is done.
    if want || st.change.is_some() {
        st.list = Some(list);
    }
}

/// The dialog's body. Whether it is done.
fn body(ui: &Ui, app: &mut App, uses: &Kept, list: &mut List, change: &mut Option<Change>, actions: &mut Vec<Action>) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let [w, h] = ui.content_region_avail();
    list.refresh(app.shown_tags(), uses);

    // What is listed, and what can be done to it.
    let appearing = ui.is_window_appearing();
    if appearing {
        ui.set_keyboard_focus_here();
    }
    let tip = Tip::new("Find a string", "Lists only the strings with these words in them");
    search(ui, "string-ids-find", tip, "Find a string", &mut list.find, 288.0);
    let at = y + (size::SEARCH - size::FIELD) * 0.5;
    ui.set_cursor_screen_pos([x + 288.0 + space::WORD, at]);
    let tip = Tip::new("Which strings", "Lists only the game's, those made here or those nothing uses");
    if let Some(n) = Combo::new("string-ids-which", tip, WHICH[list.which], 112.0).choose(ui, &WHICH, list.which) {
        list.which = n;
    }
    let many = list.picked.len();
    let none = list.on.is_empty().then_some("Pick a string first");
    let new = Button::new("string-ids-new", "New\u{2026}", "Makes a string that nothing uses yet").icon(Icon::New);
    let rename = Button::new("string-ids-rename-it", "Rename\u{2026}", "Gives it another name in every field that uses it").off(none.or((many > 1).then_some("Pick one string to rename")));
    let pick_more = host_shell::words::say("Drag a box or pick two strings with Cmd or Shift");
    let merge = Button::new("string-ids-merge", "Merge\u{2026}", "Makes every field that uses one of the picked strings use the same one")
        .off((many < 2).then_some(pick_more.as_ref()));
    let across = [&new, &rename, &merge].map(|b| b.natural(ui));
    let gap = space::word();
    ui.set_cursor_screen_pos([x + w - across.iter().sum::<f32>() - 2.0 * gap, at]);
    let boxed = crate::ui::kit::bar::action_group_spaced(ui, gap, |row| {
        if row.show(new) {
            list.new = list.find.trim().to_owned();
            menu::open_below(ui, "##string-ids-new-name", false);
        }
        // Return and the arrows are the box's while it is open.
        let boxed = ui.is_popup_open("##string-ids-new-name");
        crate::ui::kit::popup_anchor::keep_last_item(|| new_name(ui, app, list));
        if row.show(rename) {
            *change = Some(Change::new(vec![list.on.clone()], list.on.clone()));
        }
        if row.show(merge) {
            *change = to_join(list);
        }
        boxed
    });

    // The list, and the one picked beside it.
    let top = y + size::SEARCH + space::ICON;
    let tall = (y + h - size::dialog_button_height() - space::word() - top).max(4.0 * size::row());
    let left = (w - SIDE - space::WORD).max(200.0);
    ui.set_cursor_screen_pos([x, top]);
    // Return uses the string shown, typed for or not.
    let mut use_it = !appearing && !boxed && ui.io().want_text_input() && returned(ui);
    head(ui, list, left);
    ui.set_cursor_screen_pos([x, top + size::BAND]);
    scroll(ui, "##string-ids-list", [left, tall - size::BAND], || use_it |= rows(ui, uses, list, boxed, change));
    ui.set_cursor_screen_pos([x + left + space::WORD, top]);
    let mut gone = None;
    scroll(ui, "##string-ids-side", [SIDE, tall], || gone = side(ui, app.shown_tags(), uses, list));
    if let Some((tag, path)) = gone {
        go_to(app, tag, &path, actions);
        return true;
    }

    // Use it, or leave.
    let foot = [x, y + h - size::dialog_button_height()];
    let doc = app.shown_tags();
    let yours = doc.new_strings().len();
    let count = format!("{} strings from the game, {} of yours", grouped(names::count(doc).saturating_sub(yours)), grouped(yours));
    text(ui, &theme::paint(), foot[0], foot[1], size::dialog_button_height(), w * 0.5, t::DIM, &count);
    ui.set_cursor_screen_pos(foot);
    let Some(field) = &list.field else {
        let close = Button::new("string-ids-close", "Close", "Closes the list");
        ui.set_cursor_screen_pos([x + w - close.natural(ui), foot[1]]);
        return close.show(ui) || change.is_some();
    };
    let off = none.or((many > 1).then_some("Pick one string to use")).or(field.off.as_deref());
    let off = off.or(doc.string_id(&list.on).is_none().then_some("The level has no such string"));
    let off = off.or(boxed.then_some("Make the new string first, or leave its box"));
    let does = if none.is_some() { "Use it".to_owned() } else { format!("Use {}", list.on) };
    let answer = menu::dialog_foot(ui, "string-ids", &does, false, off);
    let done = answer.or((use_it && off.is_none()).then_some(true)).filter(|_| change.is_none());
    if done == Some(true) {
        let Field { tag, address, label, .. } = field.clone();
        actions.push(Action::Tag(TagAction::SetString { tag, address, text: list.on.clone(), label }));
        actions.push(Action::Tag(TagAction::Seal));
    }
    done.is_some() || change.is_some()
}

/// The list's head, over its rows and `width` wide.
fn head(ui: &Ui, list: &mut List, width: f32) {
    let mut hit = None;
    still(ui, "##string-ids-head", [width, size::BAND], || hit = row::table_head(ui, "string-ids-by", &COLUMNS, list.sorted));
    if let Some(n) = hit {
        // Down, up, then the best match first again.
        list.sorted = match list.sorted {
            Some((by, true)) if by == n => Some((n, false)),
            Some((by, false)) if by == n => None,
            _ => Some((n, true)),
        };
    }
}

/// The list's rows, `boxed` while the keys are another box's. Whether a
/// name was double clicked.
fn rows(ui: &Ui, uses: &Kept, list: &mut List, boxed: bool, change: &mut Option<Change>) -> bool {
    if list.names.is_empty() {
        list.sweep = None;
        let room = ui.content_region_avail();
        if list.which == 3 && uses.index.is_none() {
            feedback::empty(ui, "string-ids-counting", Icon::Search, COUNTING, "Those that nothing uses are listed once it is done", None, room);
            return false;
        }
        feedback::empty(ui, "string-ids-none", Icon::Search, "No string has those words", "New makes one", None, room);
        return false;
    }
    let view = selection::window(ui);
    let (swept, paint) = list.sweep(ui, view, ui.cursor_screen_pos(), boxed);
    let at = list.names.iter().position(|n| n.text == list.on);
    let step = i32::from(ui.is_key_pressed(Key::DownArrow)) - i32::from(ui.is_key_pressed(Key::UpArrow));
    if step != 0 && !boxed && !swept {
        let to = at.map_or(0, |i| i.saturating_add_signed(step as isize).min(list.names.len() - 1));
        list.pick(to, false, false);
        list.show = true;
    }
    let on = list.names.iter().position(|n| n.text == list.on);
    let show = std::mem::take(&mut list.show);
    let (mut hit, mut twice) = (None, false);
    let mut clip = ListClipper::new(list.names.len()).items_height(size::ROW).begin(ui);
    if let Some(on) = on.filter(|_| show) {
        clip.include_item_by_index(on);
    }
    for i in clip.iter() {
        let n = &list.names[i];
        let used = uses.index.as_ref().map(|_| grouped(n.uses)).unwrap_or_default();
        let cells = [n.text.as_str(), from_words(n.from), &used];
        let touch = row::table_row_with(ui, &format!("string-ids-{:08x}", n.value), Some(Icon::Label), &COLUMNS, &cells, list.picked.contains(&n.text), true, None);
        if !swept && !boxed && super::kit::rename::requested(ui, &touch) {
            *change = Some(Change::new(vec![n.text.clone()], n.text.clone()));
        }
        if touch.clicked && !swept {
            hit = Some(i);
        }
        twice |= !swept && touch.hovered && ui.is_mouse_double_clicked(MouseButton::Left);
        if show && on == Some(i) {
            ui.set_scroll_here_y(0.5);
        }
    }
    if let Some(i) = hit {
        let io = ui.io();
        list.pick(i, io.key_super() || io.key_ctrl(), io.key_shift());
    }
    if let Some(bounds) = paint {
        selection::paint(view, bounds);
    }
    twice
}

/// The name shown: what it joins, and every place that uses it. The place
/// that was pressed.
fn side(ui: &Ui, doc: &TagDoc, uses: &Kept, list: &mut List) -> Option<(TagId, String)> {
    let name = list.on.as_str();
    let [x, y] = ui.cursor_screen_pos();
    let [w, h] = ui.content_region_avail();
    fill(&theme::paint(), [x - space::WORD, y], [x - space::WORD + 1.0, y + h], t::LINE);
    let value = doc.string_id(name).filter(|_| !name.is_empty());
    let Some(value) = value else {
        feedback::empty(ui, "string-ids-no-name", Icon::Label, "Pick a string", "What uses it is listed here", None, [w, h]);
        return None;
    };
    {
        let _bold = theme::push_bold(ui);
        text(ui, &theme::paint(), x + space::EDGE, y, size::BAND, w - 2.0 * space::EDGE, t::TEXT, name);
    }
    ui.set_cursor_screen_pos([x + space::EDGE, y + size::BAND]);
    let Some(index) = &uses.index else {
        paragraph(ui, COUNTING, t::DIM, w - 2.0 * space::EDGE);
        return None;
    };
    let uses = index.uses(value);
    let now = (doc.rev(), index.turn, name.to_owned());
    if list.joins.as_ref().is_none_or(|(of, _)| *of != now) {
        list.joins = Some((now, joins(doc, uses)));
    }
    let joined = list.joins.as_ref().map_or("", |(_, words)| words);
    paragraph(ui, joined, t::LABEL, w - 2.0 * space::EDGE);
    let at = ui.cursor_screen_pos()[1];
    end_at(ui, [x, at + space::WORD]);
    if uses.len() > 1 {
        let words = format!("Renaming it changes all {} together, so they still find each other", uses.len());
        feedback::message(ui, Level::Info, &words, w);
    }
    let mut gone = None;
    row::group(ui, &format!("Used by {}", plural(uses.len(), "field", "fields")));
    for i in ListClipper::new(uses.len()).items_height(size::ROW).begin(ui).iter() {
        let u = &uses[i];
        let Some(tag) = doc.tag(u.tag) else { continue };
        let does = format!("{}. Opens it there", tag.name);
        let id = format!("string-ids-use-{i}");
        let hit = Row::new(&id, tag_tree::leaf(&tag.name)).of(&u.place()).icon(class::icon(tag.group)).list().does(&does).show(ui);
        if hit.clicked {
            gone = Some((u.tag, u.path.clone()));
        }
    }
    if index.unread > 0 {
        row::group(ui, &format!("{} in shared maps are not read", plural(index.unread, "tag", "tags")));
    }
    gone
}

/// The box **New** opens: a name, and what is wrong with it.
fn new_name(ui: &Ui, app: &mut App, list: &mut List) {
    let Some(_box) = menu::popup(ui, "##string-ids-new-name") else { return };
    const W: f32 = 280.0;
    if ui.is_window_appearing() {
        ui.set_keyboard_focus_here();
    }
    TextField::new("string-ids-new-text", Tip::new("New string", "The name it has"), "New string", W).show(ui, &mut list.new);
    let name = list.new.trim().to_owned();
    let why = if name.is_empty() { Some("Type its name first".to_owned()) } else { app.shown_tags().check_new_string(&name).err() };
    let make = Button::new("string-ids-make", "Make it", "Adds it to the level's strings, with nothing using it yet").off(why.as_deref());
    if make.show(ui) || (why.is_none() && returned(ui)) {
        match app.string_add(&name) {
            Ok(_) => list.turn_to(name),
            Err(why) => app.error(why),
        }
        ui.close_current_popup();
    }
}

/// Work out a rename to a new name, or a merge of several names.
fn plan(doc: &TagDoc, from: &[String], to: &str) -> Result<Plan, String> {
    let merge = from.len() > 1 && doc.string_id(to).is_some();
    let from: Vec<String> = if from.len() > 1 { from.iter().filter(|name| *name != to).cloned().collect() } else { from.to_vec() };
    names::plan(doc, &from, to, merge, &Only::default())
}

/// What the button that does `plan` says.
fn does(plan: Option<&Plan>) -> &'static str {
    match plan {
        Some(p) if !p.adds => "Merge",
        _ => "Rename",
    }
}

/// What `plan` changes, in words.
fn changes(plan: &Plan) -> String {
    let fields = plural(plan.change.len(), "field", "fields");
    let tags = plural(names::tags_of(&plan.change), "tag", "tags");
    match plan.adds {
        true => format!("{fields} in {tags} will be called {}", plan.to),
        false => format!("The level has {} already: {fields} in {tags} will join it", plan.to),
    }
}

/// The fields `plan` changes, each its tag and its place, in `room`.
fn changed(ui: &Ui, doc: &TagDoc, plan: &Plan, room: [f32; 2]) {
    scroll(ui, "##string-ids-changed", room, || {
        for i in ListClipper::new(plan.change.len()).items_height(size::ROW).begin(ui).iter() {
            let u = &plan.change[i];
            let Some(t) = doc.tag(u.tag) else { continue };
            Row::new(&format!("string-ids-change-{i}"), tag_tree::leaf(&t.name)).icon(class::icon(t.group)).note(&u.place()).does(&t.name).show(ui);
        }
    });
}

/// **Rename it everywhere**. Whether it is still open; `named` is the name
/// they have once it was done.
fn rename(ui: &Ui, app: &mut App, uses: &Kept, ask: &mut Change, named: &mut Option<String>) -> bool {
    let under = space::word() + size::dialog_button_height();
    let mut want = true;
    let many = ask.from.len() > 1;
    let title = format!("{}{CHANGE}", if many { "Merge strings" } else { "Rename a string everywhere" });
    crate::ui::kit::dialog::dialog(ui, &title, &mut want, [440.0, 380.0], [600.0, 560.0], || {
        let [w, _] = ui.content_region_avail();
        if ui.is_window_appearing() {
            ui.set_keyboard_focus_here();
        }
        let was = ask.from.join(", ");
        let does_it = if many { "What every field that uses one of them says instead" } else { "What every field that says the old name says instead" };
        let [left, top] = ui.cursor_screen_pos();
        let name_w = w * 0.6;
        if TextField::new("string-ids-to", Tip::new("New name", does_it).note(&was), "New name", name_w).show(ui, &mut ask.to) {
            ask.problem = None;
        }
        let finished = super::kit::rename::finish(ui, false);
        if finished == Some(false) {
            return true;
        }
        let returned = finished == Some(true);
        let [x, y] = ui.cursor_screen_pos();
        end_at(ui, [x, y + space::ICON]);

        let typed = ask.to.trim();
        let doc = app.shown_tags();
        let now = (doc.rev(), uses.turn(), typed.to_owned());
        if uses.counting {
            // It would leave out what the last edit added.
            ask.plan = None;
        } else if ask.plan.as_ref().is_none_or(|(of, _)| *of != now) {
            ask.plan = Some((now, plan(doc, &ask.from, typed)));
        }
        let made = ask.plan.as_ref().map(|(_, made)| made);
        let same = !many && typed == ask.from[0];
        let problem = if typed.is_empty() {
            Some("Enter a name")
        } else if same {
            None
        } else {
            ask.problem.as_deref().or_else(|| made.and_then(|m| m.as_ref().err()).map(String::as_str))
        };
        if let Some(why) = problem {
            let x = left + name_w + space::WORD;
            super::kit::rename::reason(ui, [x, top], left + w - x, why);
        }
        let mut off = None;
        match made {
            None => {
                off = Some("What uses the string is still being counted");
                let room = [w, (ui.content_region_avail()[1] - under).max(size::row())];
                feedback::empty(ui, "string-ids-rename-counting", Icon::Search, COUNTING, "The fields that change are listed here", None, room);
            }
            Some(Ok(plan)) => {
                feedback::message(ui, Level::Info, &changes(plan), w);
                for warning in &plan.warnings {
                    feedback::message(ui, Level::Warning, &warning.text, w);
                }
                if plan.change.is_empty() {
                    off = Some("No field that uses the name can be changed");
                }
                let room = [w, (ui.content_region_avail()[1] - under).max(size::row())];
                changed(ui, doc, plan, room);
            }
            Some(Err(_)) if !same && !typed.is_empty() => off = problem,
            _ => {
                off = Some("Type another name first");
                let room = [w, (ui.content_region_avail()[1] - under).max(size::row())];
                feedback::empty(ui, "string-ids-rename-none", Icon::Text, "Type the new name", "The fields that change are listed here", None, room);
            }
        }
        let plan = made.and_then(|made| made.as_ref().ok());
        let foot = menu::dialog_foot_typed(ui, "string-ids-rename", does(plan), off, returned);
        if let Some(plan) = plan.filter(|_| foot == Some(true)) {
            match app.string_apply(plan) {
                Ok(done) => {
                    app.info(format!("{was} is {} in {}", plan.to, plural(done.fields, "field", "fields")));
                    *named = Some(plan.to.clone());
                }
                Err(why) => {
                    ask.problem = Some(why);
                    return false;
                }
            }
        }
        foot.is_some()
    });
    want
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(adds: bool, fields: usize) -> Plan {
        let field = |i: usize| names::Use { tag: TagId(i as u32 / 2), path: format!("seats[{i}].label"), address: i as u32 };
        Plan { from: vec!["old".into()], to: "new".into(), adds, change: (0..fields).map(field).collect(), keep: Vec::new(), warnings: Vec::new() }
    }

    fn list(names: &[(&str, usize)]) -> List {
        let field = Field { tag: TagId(1), address: 0, label: "label".into(), off: None };
        let name = |(i, (text, uses)): (usize, &(&str, usize))| Name { text: (*text).into(), value: i as u32, from: Origin::Game, uses: *uses };
        List { names: names.iter().enumerate().map(name).collect(), ..List::new(String::new(), Some(field)) }
    }

    #[test]
    fn a_name_the_level_has_is_merged_into() {
        assert_eq!((does(None), does(Some(&made(true, 1))), does(Some(&made(false, 1)))), ("Rename", "Rename", "Merge"));
        assert_eq!(changes(&made(true, 3)), "3 fields in 2 tags will be called new");
        assert_eq!(changes(&made(false, 1)), "The level has new already: 1 field in 1 tag will join it");
    }

    #[test]
    fn a_click_picks_one_and_with_a_key_more() {
        let mut l = list(&[("a", 1), ("b", 9), ("c", 2), ("d", 0)]);
        l.pick(1, false, false);
        assert!(to_join(&l).is_none(), "one joins nothing");
        l.pick(3, false, true);
        assert_eq!((l.picked.len(), l.on.as_str()), (3, "d"));
        assert_eq!(to_join(&l).unwrap().to, "b", "the rest join the most used");
        l.pick(3, true, false);
        assert_eq!(l.picked.len(), 2);
        l.pick(0, false, false);
        assert_eq!((l.picked.len(), l.on.as_str()), (1, "a"));
        l.pick(0, true, false);
        assert_eq!(l.picked.len(), 1, "the last one stays");
    }

    #[test]
    fn an_empty_list_has_nothing_to_pick() {
        let mut l = list(&[]);
        l.picked.clear();
        l.pick(0, false, false);
        assert!(l.picked.is_empty() && l.on.is_empty() && to_join(&l).is_none());
    }

    #[test]
    fn the_list_sorts_by_its_columns() {
        let mut l = list(&[("b", 1), ("C", 9), ("a", 2)]);
        let order = |l: &List| l.names.iter().map(|n| n.text.clone()).collect::<String>();
        sort(&mut l.names, Some((0, true)));
        assert_eq!(order(&l), "abC");
        sort(&mut l.names, Some((2, true)));
        assert_eq!(order(&l), "Cab");
        sort(&mut l.names, Some((2, false)));
        assert_eq!(order(&l), "baC");
    }
}
