//! Strings (docs/apps/studio/design/strings.md): every string of the open
//! level in one language, in a table over the whole document. The one
//! picked is changed in the pane beside it, where it also shows as the game
//! draws it. A string table's own tab is the same screen with that table's
//! strings alone. The labels on the map ([`labels`]) are the page's other
//! lens.
//!
//! What is typed is a draft (`app::string_drafts`), kept by level,
//! language and package: nothing asks before the language or the level
//! changes, the Not saved pane lists what is left, and Save writes what the
//! page lists.

#[cfg(feature = "native")]
mod labels;
mod lines;
#[cfg(any(feature = "native", feature = "web-screens"))]
mod linked;
mod pick;
mod side;

use std::collections::BTreeMap;

use dear_imgui_rs::{ListClipper, MouseButton, Ui};
#[cfg(test)]
use serde_json::json;
use tags::localization::Language;

use self::lines::{Line, Of, many};
use crate::app::localized_strings::language_name;
#[cfg(feature = "native")]
use crate::app::panel_state::Fix;
use crate::app::patch_store::package_label;
use crate::app::shell::{LinkPage, Page};
use crate::app::shortcuts::Command;
use crate::app::string_drafts::DraftFilter;
use crate::app::{Action, App, Doc};
use crate::theme;
use crate::ui::interact;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::{Combo, search};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{self, Column, TableRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::text;
use crate::ui::kit::{bar, feedback, tabs};
use crate::ui::screens::glyphs::{self, Icons};
use crate::ui::screens::tag;
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const STRING: &str = "string";
const UNSAVED: &str = "unsaved";
#[cfg(feature = "native")]
const LABEL: &str = "label";
/// The page's lenses.
#[cfg(feature = "native")]
const LENSES: [(&str, &str); 2] = [
    ("Strings", "The words of the level: menus, messages, the names of things"),
    ("Map labels", "Notes of your own, each at a place in the level"),
];
/// A string table's own tab, and the tag it is.
const TABLE_VIEWS: [(&str, &str); 2] = [("Strings", "The words it holds"), ("Form", "Every field of the tag")];
const FIND: &str = "Find a string";
const FIND_W: f32 = size::LEFT.1[0];

#[derive(Default)]
pub(in crate::ui) struct Strings {
    /// The frame it was last made ready in.
    frame: Option<usize>,
    /// English until another is picked.
    language: Option<Language>,
    find: String,
    /// The column the table is in the order of, and whether from the top
    /// down.
    sorted: Option<(usize, bool)>,
    of: Of,
    /// Every string there is, or why there are none to read.
    lines: Option<Result<Vec<Line>, String>>,
    /// Those the table shows.
    shown: Vec<usize>,
    /// What `shown` was worked out from, besides the lines.
    asked: Option<(String, Option<String>, Option<(usize, bool)>, u64)>,
    /// The key of the one picked, and its table's tag.
    on: Option<(String, String)>,
    /// Bring the one picked into sight.
    go: bool,
    field: side::Field,
    bands: side::Bands,
    icons: Icons,
    #[cfg(feature = "native")]
    labels: labels::Labels,
    /// Why the last save or change did not write.
    wrong: Option<String>,
}

/// The level's name, as the page is open on it.
fn level(app: &App) -> Option<&str> {
    app.shown_map_name()
}

impl Strings {
    /// The table with its tools over it, for the foot of the menus' page:
    /// `lead` draws what stands before them.
    #[cfg(any(feature = "native", feature = "web-screens"))]
    pub(in crate::ui::screens) fn foot(&mut self, cx: &mut Cx<'_, '_>, lead_w: f32, mut lead: impl FnMut(&Ui)) {
        self.ready(cx);
        cx.app.menus.typed.dock_focus |= cx.focused;
        let (ui, room) = (cx.ui, cx.room);
        let matches = match self.shown.len() {
            1 => "1 match".to_owned(),
            n => format!("{} matches", crate::ui::library::grouped(n)),
        };
        let count = if self.find.trim().is_empty() { "" } else { matches.as_str() };
        let right = FIND_W + size::LANGUAGE_FIELD + size::TOOL + 2.0 * bar::NEXT;
        let right = right.min((room[0] - lead_w).max(0.0));
        let find_w = (right - size::LANGUAGE_FIELD - size::TOOL - 2.0 * bar::NEXT).max(size::VALUE_ROW_INLINE);
        let mut dock = Dock::new(ui, Area::here(ui, room));
        dock.top(size::PANE_TOOLS, |area| bar::pane_bar(ui, "strings-foot", area.width(), right, |end, _| match end {
            bar::End::Left => {
                lead(ui);
                bar::gap(ui);
                self.verbs(cx);
            }
            bar::End::Right => {
                self.languages(ui);
                bar::next(ui);
                bar::centred(ui, size::SEARCH, || {
                    let tip = Tip::new(FIND, "By its name, its key or what it says");
                    let search = crate::ui::kit::field::Search { id: "strings-find", tip, hint: FIND, count, width: find_w };
                    search.show(ui, &mut self.find, &mut false);
                });
                bar::next(ui);
                let tool = if page_lenses().is_some() {
                    Tool::new("strings-labels", Icon::Label, "Map labels", "Goes to the notes of your own on the level")
                } else {
                    Tool::new("string-ids", Icon::Text, "String IDs", "Lists the level's names and makes a new one")
                };
                if tool.off(level(cx.app).is_none().then_some("Open a level first")).show(ui) {
                    cx.actions.push(cx.app.open_string_labels());
                }
            }
        }));
        dock.fill(|area| {
            cx.room = area.size();
            self.table(cx);
        });
        cx.room = room;
    }

    /// The language the table is in.
    fn languages(&mut self, ui: &Ui) {
        let on = self.language.unwrap_or(Language::English);
        let names = Language::ALL.map(language_name);
        let at = Language::ALL.iter().position(|l| *l == on).unwrap_or(0);
        let tip = Tip::new("Language", "The language the strings are shown and changed in");
        if let Some(n) = Combo::new("strings-language", tip, names[at], size::LANGUAGE_FIELD).bar().choose(ui, &names, at) {
            self.language = Some(Language::ALL[n]);
        }
    }

    /// The icons of the game's font, for words drawn elsewhere on the page.
    #[cfg(any(feature = "native", feature = "web-screens"))]
    pub(in crate::ui::screens) fn icons(&mut self, app: &mut App) -> &Icons {
        sync_icons(&mut self.icons, app);
        &self.icons
    }

    /// The page brought up to what is open, once a frame by whichever part
    /// draws first.
    fn ready(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if self.frame.replace(ui.frame_count()) == Some(ui.frame_count()) {
            return;
        }
        #[cfg(feature = "native")]
        self.sync_labels(cx);
        #[cfg(any(feature = "native", feature = "web-screens"))]
        self.follow_request(cx);
        // Review, in the list of what is not saved.
        if let Some(group) = cx.app.string_drafts.show.take()
            && let Ok(language) = group.language.parse()
        {
            self.language = Some(language);
            self.find.clear();
            #[cfg(feature = "native")]
            {
                cx.app.map_text.front = false;
            }
            cx.show_pane(UNSAVED);
        }
        let app = &mut *cx.app;
        // A string table has strings alone.
        #[cfg(feature = "native")]
        {
            app.map_text.front &= app.string_table().is_none();
        }
        if !ui.is_any_item_active() {
            app.string_drafts.seal();
        }
        sync_icons(&mut self.icons, app);
        if level(app).is_none() {
            (self.lines, self.on) = (None, None);
            app.string_drafts.listed = None;
            return;
        }
        let of = Of::now(app, self.language.unwrap_or(Language::English));
        if self.of.map != of.map {
            self.on = None;
        }
        let reading = matches!(&self.lines, Some(Err(why)) if crate::app::art_reads::is_reading(why));
        if self.lines.is_none() || self.of != of || reading {
            self.lines = Some(lines::read(app, &of));
            self.of = of;
            self.asked = None;
        }
        // Save writes these alone.
        app.string_drafts.listed = (!labels_in_front(app)).then(|| self.of.group());
        #[cfg(any(feature = "native", feature = "web-screens"))]
        if app.of_menus(cx.page) {
            self.sync_dock(app);
        }
        let Some(Ok(all)) = &self.lines else { return };
        let edits = if self.find.is_empty() && self.sorted.is_none() { 0 } else { app.string_drafts.edit_revision() };
        let asked = (self.find.clone(), app.string_table().map(str::to_owned), self.sorted, edits);
        if self.asked.as_ref() != Some(&asked) {
            let drafts: BTreeMap<_, _> = app.string_drafts.matching(&self.of.group().filter()).into_iter().map(|(key, words)| (key.id, words)).collect();
            self.shown = lines::shown(all, &asked.0, asked.1.as_deref(), asked.2, &drafts);
            self.asked = Some(asked);
            self.go = true;
        }
        match self.line() {
            Some(line) => {
                let (key, shown) = (self.of.key(&line.id), line.text.clone());
                self.field.follow(&key, app.string_drafts.get(&key).unwrap_or(&shown));
            }
            None => self.field = side::Field::default(),
        }
    }

    /// The one picked.
    fn line(&self) -> Option<&Line> {
        let (id, tag) = self.on.as_ref()?;
        self.lines.as_ref()?.as_ref().ok()?.iter().find(|l| l.is((id, tag)))
    }

    fn pick(&mut self, id: &str, tag: &str) {
        self.on = Some((id.to_owned(), tag.to_owned()));
        self.wrong = None;
    }

    /// To the pane that changes the one picked, typing.
    fn edit(&mut self, cx: &mut Cx<'_, '_>) {
        self.bands.words = true;
        self.field.type_next();
        cx.show_pane(STRING);
    }

    fn table(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        if level(cx.app).is_none() {
            let (words, does) = OPEN_ONE;
            let act = Some((words, does, Bound::Shell(Command::OpenSource)));
            if feedback::empty_keyed(ui, "strings-closed", Icon::Text, "No level is open", "Its words are listed here once one is", act, room) {
                open_one(cx);
            }
            return;
        }
        let all = match &self.lines {
            Some(Ok(all)) => all,
            Some(Err(why)) if crate::app::art_reads::is_reading(why) => {
                feedback::empty(ui, "strings-reading", Icon::Text, "Reading strings", why, None, room);
                return;
            }
            Some(Err(why)) => {
                if feedback::empty(ui, "strings-again", Icon::Warning, "The strings can't be read", why, Some(("Try again", "Reads them once more")), room) {
                    self.lines = None;
                }
                return;
            }
            None => return,
        };
        if self.shown.is_empty() {
            if self.find.trim().is_empty() {
                feedback::empty(ui, "strings-none", Icon::Text, "No strings", "There are none in this language. Pick another in the bar", None, room);
            } else {
                let act = Some(("Show every string", "Empties the search"));
                if feedback::empty(ui, "strings-all", Icon::Search, "No string has those words", "It looks in their names, their keys and what they say", act, room) {
                    self.find.clear();
                }
            }
            return;
        }
        let name_w = (room[0] * 0.28).floor();
        let words_w = (room[0] * 0.53).floor();
        let column = |title, width| Column { title, width, right: false };
        let columns = [column("Name", name_w), column("Words", words_w), column("State", 0.0)];
        let mut dock = Dock::new(ui, Area::here(ui, room));
        if let Some(Some(by)) = dock.top(size::BAND, |_| row::table_head(ui, "strings-by", &columns, self.sorted)) {
            row::sort_by(&mut self.sorted, by);
        }
        let sheet = self.icons.sheet(cx);
        let (mut picked, mut edit, mut does) = (None, false, None);
        let body = dock.rest();
        body.scroll(ui, "##strings", |column| column.put(|_| {
            let mut on = self.on.as_ref().and_then(|(id, tag)| self.shown.iter().position(|n| all[*n].is((id, tag))));
            let mut go = std::mem::take(&mut self.go);
            let row = TableRow::Dense;
            let height = row.height();
            let page = (body.height() / height) as usize;
            let owns = cx.focused && !crate::ui::kit::keys::steering() && !ui.is_any_item_active()
                && !interact::text_active(ui) && !ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP);
            if owns
                && let Some(n) = interact::list_step(ui, on, self.shown.len(), page)
                    .or_else(|| crate::ui::kit::keys::jump(ui, self.shown.iter().map(|&i| all[i].name.as_str()), on))
            {
                let line = &all[self.shown[n]];
                picked = Some((line.id.clone(), line.tag.clone()));
                on = Some(n);
                go = true;
            }
            let mut clip = ListClipper::new(self.shown.len()).items_height(height).begin(ui);
            if let Some(on) = on.filter(|_| go) {
                clip.include_item_by_index(on);
            }
            for i in clip.iter() {
                let line = &all[self.shown[i]];
                let key = self.of.key(&line.id);
                let draft = cx.app.string_drafts.get(&key);
                let state = match (draft, &line.own) {
                    (Some(_), _) => "Not saved",
                    (None, Some(_)) => "Changed",
                    (None, None) => "",
                };
                let id = format!("string-{}-{}", line.tag, line.id);
                let selected = on == Some(i);
                let was = line.own.as_ref().map(|own| format!("The game's own words are {own:?}"));
                let does_say = was.unwrap_or_else(|| line.table.clone());
                let hit = row.drawn(ui, &id, &Tip::new(&line.name, &does_say), &columns, selected, cx.focused, |n, [x, y], w, ink| {
                    let (x, w) = (x + space::EDGE, (w - 2.0 * space::EDGE).max(0.0));
                    let marked = if state.is_empty() || ink != t::TEXT { ink } else { t::GOLD };
                    match n {
                        0 => _ = text(ui, &theme::paint(), x, y, height, w + 1.0, ink, &crate::ui::kit::words::fit_key(ui, &line.name, w)),
                        1 => {
                            let said = draft.unwrap_or(&line.text).lines().next().unwrap_or_default();
                            glyphs::words(ui, sheet, [x, y], height, w, marked, said);
                        }
                        _ => _ = text(ui, &theme::paint(), x, y, height, w, marked, state),
                    }
                });
                interact::copy_cursor_row(ui, &[&line.name, draft.unwrap_or(&line.text), state], Some(selected && cx.focused));
                if go && selected {
                    ui.set_scroll_here_y(0.5);
                }
                edit |= hit.hovered && ui.is_mouse_double_clicked(MouseButton::Left) || hit.clicked && selected && hit.focused
                    || selected && owns && ui.is_key_pressed_with_repeat(dear_imgui_rs::Key::Enter, false);
                if hit.clicked || hit.asks_menu(ui) {
                    picked = Some((line.id.clone(), line.tag.clone()));
                }
                if let Some(_menu) = menu::context(ui, &id, &hit) {
                    does = does.or(menu_rows(ui, draft.is_some(), line.own.is_some()));
                }
            }
        }));
        if let Some((id, tag)) = picked {
            self.pick(&id, &tag);
            cx.show_pane(STRING);
        }
        match does {
            Some(Does::Edit) => edit = true,
            Some(does) => self.run(cx, does),
            None => {}
        }
        if edit {
            self.edit(cx);
        }
    }

    /// What a menu or the bar does to the one picked.
    fn run(&mut self, cx: &mut Cx<'_, '_>, does: Does) {
        let Some(line) = self.line().cloned() else { return };
        let key = self.of.key(&line.id);
        match does {
            Does::Edit => self.edit(cx),
            Does::CopyWords => {
                let said = cx.app.string_drafts.get(&key).unwrap_or(&line.text).to_owned();
                interact::set_system_text(cx.ui, &said);
            }
            Does::CopyName => interact::set_system_text(cx.ui, &line.name),
            Does::GamesOwn if line.own.is_some() => {
                self.wrong = cx.app.strings_reset(&key).err();
                if self.wrong.is_none() {
                    draft_changed(cx.app);
                }
            }
            Does::PutBack | Does::GamesOwn => {
                cx.app.string_drafts.put_back(&key, Some(&line.text), &line.name);
                draft_changed(cx.app);
            }
        }
    }

    /// Save the drafts of `filter`, or say why one did not.
    fn save(&mut self, app: &mut App, filter: &DraftFilter) {
        self.wrong = app.save_string_drafts(filter).into_iter().next();
    }

    /// What can be done to the strings, at the left of the bar.
    fn verbs(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let line = self.line();
        let none = line.is_none().then_some("Pick a string first");
        let drafted = line.is_some_and(|l| cx.app.string_drafts.get(&self.of.key(&l.id)).is_some());
        let own = line.is_some_and(|l| l.own.is_some());
        let mut does = None;
        let back = none.or((!drafted).then_some("Nothing has been typed in it since it was saved"));
        if Tool::new("string-back", Icon::Undo, "Put back", "Drops what was typed in this string since it was saved").off(back).show(ui) {
            does = Some(Does::PutBack);
        }
        bar::next(ui);
        let game = none.or((!own && !drafted).then_some("These are the game's own words"));
        let tool = Tool::new("string-reset", Icon::Eraser, "Use the game's words", "Takes yours out of the package, where they are saved");
        if tool.off(game).show(ui) {
            does = Some(Does::GamesOwn);
        }
        bar::gap(ui);
        let saved = cx.app.string_drafts.is_empty().then_some("Every string is saved");
        let all = Tool::new("strings-save-all", Icon::SaveAll, "Save all", "Saves every string that was typed, of every level, language and package");
        if all.off(saved).show(ui) {
            cx.actions.push(Action::SaveAllStrings);
        }
        bar::next(ui);
        if Tool::new("strings-drop-all", Icon::Delete, "Drop all", "Drops everything typed that is not saved. Undo brings it back").off(saved).show(ui) {
            cx.app.string_drafts.discard(&DraftFilter::default());
            draft_changed(cx.app);
        }
        if let Some(does) = does {
            self.run(cx, does);
        }
    }
}

/// What can be done to one string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    Edit,
    CopyWords,
    CopyName,
    PutBack,
    GamesOwn,
}

fn menu_rows(ui: &Ui, drafted: bool, changed: bool) -> Option<Does> {
    let back = (!drafted).then_some("Nothing has been typed in it since it was saved");
    let game = (!changed && !drafted).then_some("These are the game's own words");
    let rows = [
        (Does::Edit, "edit", "Change its words", "Goes to them in the pane", None, None),
        (Does::CopyWords, "copy", "Copy its words", "Puts them on the clipboard", Some(Icon::Copy), None),
        (Does::CopyName, "copy-name", "Copy its name", "Puts the name the game finds it by on the clipboard", None, None),
        (Does::PutBack, "back", "Put back", "Drops what was typed since it was saved", Some(Icon::Undo), back),
        (Does::GamesOwn, "reset", "Use the game's words", "Takes yours out of the package", Some(Icon::Eraser), game),
    ];
    let mut picked = None;
    for (does, id, words, says, icon, off) in rows {
        if does == Does::PutBack {
            menu::rule(ui);
        }
        let id = format!("string-{id}");
        let mut line = MenuRow::new(&id, words).does(says).off(off);
        if let Some(icon) = icon {
            line = line.icon(icon);
        }
        if line.show(ui) {
            picked = Some(does);
        }
    }
    picked
}

impl Screen for Strings {
    fn id(&self) -> &'static str {
        "strings"
    }

    fn shows(&self, app: &App, page: Page) -> bool {
        match page {
            Page::Link(LinkPage::Strings) => true,
            Page::Tag | Page::Doc(Doc::Tag(_)) => app.string_table().is_some(),
            _ => false,
        }
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        interact::panel(cx.ui, interact::Panel::Page);
        self.ready(cx);
        #[cfg(feature = "native")]
        if labels_in_front(cx.app) {
            return self.labels.table(cx);
        }
        self.table(cx);
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        #[cfg(feature = "native")]
        if labels_in_front(_app) {
            return vec![Pane::new(LABEL, "Label", Icon::Label, Place::Right)];
        }
        vec![Pane::new(STRING, "String", Icon::Text, Place::Right), Pane::new(UNSAVED, "Not saved", Icon::Save, Place::Right)]
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        (place == Place::Right).then_some(STRING)
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        let left = app.string_drafts.len();
        (id == UNSAVED && left > 0).then(|| left.to_string())
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        #[cfg(any(feature = "native", feature = "web-screens"))]
        if cx.app.of_menus(cx.page) {
            cx.app.menus.typed.dock_focus |= cx.focused;
        }
        match id {
            STRING => self.string(cx),
            UNSAVED => self.unsaved(cx),
            #[cfg(feature = "native")]
            LABEL => self.labels.pane(cx),
            _ => {}
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        self.page_tools(cx);
    }

    fn status(&self, app: &App) -> Status {
        #[cfg(feature = "native")]
        if labels_in_front(app) {
            return self.labels.status(app);
        }
        self.string_status(app)
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == UNSAVED {
            cx.show_pane(UNSAVED);
        }
    }
}

impl Strings {
    fn page_tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let front = labels_in_front(cx.app);
        let alone = cx.app.string_table().is_some();
        let views = if alone { Some(&TABLE_VIEWS) } else { page_lenses() };
        let switch = views.map_or(0.0, |views| bar::next_width() + tabs::switch_width(ui, views));
        let right = FIND_W + switch + if front { 0.0 } else { size::LANGUAGE_FIELD + bar::next_width() };
        bar::tools(ui, "strings-more", cx.room[0], right, |end, _| match end {
            bar::End::Left => {
                #[cfg(feature = "native")]
                if front {
                    return self.labels.tools(cx);
                }
                #[cfg(not(feature = "native"))]
                string_ids_tool(cx);
                self.verbs(cx);
            }
            bar::End::Right => {
                if !front {
                    self.languages(ui);
                    bar::next(ui);
                }
                bar::centred(ui, size::SEARCH, || {
                    #[cfg(feature = "native")]
                    if front {
                        return self.labels.search(ui, FIND_W);
                    }
                    search(ui, "strings-find", Tip::new(FIND, "By its name, its key or what it says"), FIND, &mut self.find, FIND_W);
                });
                if let Some(views) = views {
                    bar::next(ui);
                    if let Some(lens) = tabs::switch(ui, "strings-lens", views, usize::from(front)) {
                        if alone && lens == 1 {
                            tag::show(cx.app, "data");
                        }
                        #[cfg(feature = "native")]
                        if !alone {
                            cx.app.map_text.front = lens == 1;
                        }
                    }
                }
            }
        });
    }

    #[cfg(feature = "native")]
    fn sync_labels(&mut self, cx: &mut Cx<'_, '_>) {
        cx.app.sync_map_text();
        if std::mem::take(&mut cx.app.map_text.reveal) {
            cx.app.map_text.front = true;
            self.labels.type_next();
            cx.show_pane(LABEL);
        }
    }

    fn string_status(&self, app: &App) -> Status {
        let Some(Ok(all)) = &self.lines else { return Status::default() };
        let count = if self.shown.len() == all.len() { many(all.len(), "string") } else { format!("{} of {}", self.shown.len(), many(all.len(), "string")) };
        let mut cells = vec![Cell { id: "shown", words: count, does: "How many the table lists", acts: false }];
        let left = app.string_drafts.len();
        if left > 0 {
            cells.push(Cell { id: UNSAVED, words: format!("{} not saved", many(left, "string")), does: "Lists them", acts: true });
        }
        cells.push(Cell { id: "to", words: package_label(&self.of.package).to_owned(), does: "The package Save writes them into", acts: false });
        let hint = if self.on.is_some() { "Return edits the words. An icon counts as one character." } else { "Press a string to change its words" };
        Status { hint: hint.to_owned(), cells }
    }
}

#[cfg(feature = "native")]
fn labels_in_front(app: &App) -> bool {
    app.map_text.front
}

#[cfg(not(feature = "native"))]
fn labels_in_front(_app: &App) -> bool {
    false
}

#[cfg(feature = "native")]
fn page_lenses() -> Option<&'static [(&'static str, &'static str); 2]> {
    Some(&LENSES)
}

#[cfg(not(feature = "native"))]
fn page_lenses() -> Option<&'static [(&'static str, &'static str); 2]> {
    None
}

#[cfg(not(feature = "native"))]
fn string_ids_tool(cx: &mut Cx<'_, '_>) {
    let open = level(cx.app).is_none().then_some("Open a level first");
    let tool = Tool::new("string-ids", Icon::Text, "String IDs", "Lists the level's names and makes a new one");
    if tool.off(open).show(cx.ui) {
        cx.actions.push(Action::StringIds(crate::app::string_ids::Ask::Browse));
    }
    bar::gap(cx.ui);
}

fn sync_icons(icons: &mut Icons, app: &mut App) {
    #[cfg(all(not(feature = "native"), feature = "web-screens"))]
    app.sync_ui_disc();
    icons.sync(app);
}

fn draft_changed(_app: &mut App) {
    #[cfg(feature = "native")]
    _app.strings_draft_changed();
}

#[cfg(feature = "native")]
const OPEN_ONE: (&str, &str) = ("Open a disc or a level…", "Opens a file dialog");
#[cfg(not(feature = "native"))]
const OPEN_ONE: (&str, &str) = ("Open a disc or a level", "Opens the levels on Home or the disc picker");

#[cfg(feature = "native")]
fn open_one(_cx: &mut Cx<'_, '_>) {
    crate::ui::states::press_fix(Fix::OpenSource);
}

#[cfg(not(feature = "native"))]
fn open_one(cx: &mut Cx<'_, '_>) {
    if cx.app.start.disc.is_some() {
        cx.app.open_tool_page(LinkPage::Home);
    } else {
        cx.app.start.ask(crate::web::start::Ask::Disc);
    }
}

#[cfg(all(test, feature = "native"))]
mod tests;
