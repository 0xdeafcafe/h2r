//! The command pane over the window (docs/apps/studio/component-kit.md,
//! "Command pane"; docs/apps/studio/frame.md, "Command pane"): the kit's
//! [`CommandPane`] on the rows of `command.list`. A pick runs on the same
//! API instance as a socket client's (`command.run`), its registered
//! providers included. A method that asks for something first turns the
//! pane to a form ([`form`]), and a message goes to the assistant
//! ([`ask`]).
use dear_imgui_rs::{Key, MouseButton, PopupQueryFlags, Ui, WindowHoveredFlags};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::kit::dialog::{Body, Dialog};
use super::kit::find::{self, CommandPane, Found, Go, On};
use super::kit::popup_anchor;
use super::map_list::MapListUi;
use super::tags::preview::Card;
use crate::api::Api;
use crate::app::graph::Address;
use crate::app::{Action, App, commands, kinds};
use crate::viewport::Gpu;
use tags::repo::TagKey;

mod ask;
mod form;
mod rows;
mod wells;

use form::{Answer, Form};
use rows::{fields, tag_parts, text};
use wells::Wells;

const POPUP: &str = "Command pane###palette";
/// Rows the pane asks `command.list` for: the open tag's fields, and the
/// other kinds together.
const LIMIT: usize = 200;
/// Why a tag of another level cannot open beside the front tab.
const NOT_SHOWN: &str = "Open its level before opening the tag beside another tab";

/// The keys and clicks of one frame that close the pane or step it back.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Pressed {
    escape: bool,
    /// The command pane shortcut again.
    toggle: bool,
    /// A click on nothing of the pane.
    outside: bool,
    /// Backspace, with nothing typed before it.
    empty: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Stay,
    /// From a form to the results, or from inside a tag to everything.
    Back,
    Close,
}

/// How far in the pane is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Depth {
    Everything,
    /// Inside a tag: its fields alone.
    Within,
    Form,
}

/// Escape leaves a form or closes the results;
/// the toggle and a click outside always close.
fn verdict(pressed: Pressed, depth: Depth) -> Verdict {
    let deep = depth == Depth::Form;
    match pressed {
        Pressed { toggle: true, .. } | Pressed { outside: true, .. } => Verdict::Close,
        Pressed { escape: true, .. } if deep => Verdict::Back,
        Pressed { escape: true, .. } => Verdict::Close,
        Pressed { empty: true, .. } if depth == Depth::Within => Verdict::Back,
        _ => Verdict::Stay,
    }
}

/// The tag the pane searches inside, or lists the users of.
struct Within {
    /// As `command.list` takes it (`group:path`).
    key: String,
    /// What was typed before, put back on the way out.
    typed: String,
    users: bool,
}

impl Within {
    /// The parameter of `command.list` it is.
    fn param(&self) -> &'static str {
        if self.users { "users_of" } else { "in" }
    }
}

/// What the pane opens on.
#[derive(Default)]
enum Start {
    #[default]
    Nothing,
    /// Words already typed.
    Typed(String),
    /// The tags that use one.
    Users(TagKey),
}

#[derive(Default)]
pub(super) struct PaletteUi {
    closing: bool,
    opening: bool,
    start: Start,
    pane: CommandPane,
    /// `command.list`'s rows, the assistant's among them.
    rows: Vec<Value>,
    /// The same as results.
    found: Vec<Found>,
    /// Where the assistant's row is.
    ask: Option<usize>,
    /// What the rows are for: what was typed and the tag it was inside.
    listed: Option<(String, Option<(String, bool)>)>,
    pending: Option<crate::api::command::Pending>,
    /// A key pressed while the answers still belong to previous typing.
    deferred: Option<Go>,
    /// The Index was still being read when they were asked for.
    unread: bool,
    within: Option<Within>,
    form: Option<Form>,
    wells: Wells,
    /// The hover card every tag list offers to, drawn here because the pane
    /// draws each frame after the windows, with the GPU at hand.
    card: Card,
    /// The tag to show in the Library.
    reveal: Option<Address>,
    /// A field was picked, and whether Return picked it.
    field: Option<bool>,
}

impl PaletteUi {
    pub fn open(&mut self) {
        self.opening = true;
    }

    /// Open it with `words` typed.
    pub fn open_on(&mut self, words: String) {
        (self.opening, self.start) = (true, Start::Typed(words));
    }

    /// Open it on the tags that use `key`.
    pub fn open_users(&mut self, key: TagKey) {
        (self.opening, self.start) = (true, Start::Users(key));
    }

    pub fn is_open(&self, ui: &Ui) -> bool {
        self.opening || ui.is_popup_open(POPUP)
    }

    /// The tag asked to be shown in the Library, once.
    pub fn take_reveal(&mut self) -> Option<Address> {
        self.reveal.take()
    }

    /// A field picked since last asked, and whether Return picked it.
    pub fn take_field(&mut self) -> Option<bool> {
        self.field.take()
    }

    fn close(&mut self) {
        self.closing = true;
    }

    pub fn draw(&mut self, ui: &Ui, app: &mut App, api: &mut Api, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
        self.card.draw(ui, app, gpu, pictures);
        let asked = app.dialogs.take_want("command-bar");
        let mut typed = String::new();
        if asked == Some(true) {
            typed = app.dialogs.command_query.take().unwrap_or_default();
        }
        let opening = asked.unwrap_or(self.opening);
        self.opening = false;
        let start = std::mem::take(&mut self.start);
        if opening {
            if let Start::Typed(words) = &start {
                typed.clone_from(words);
            }
            *self = Self {
                pane: CommandPane::with(typed),
                // What it read before outlives one opening.
                wells: std::mem::take(&mut self.wells),
                card: std::mem::take(&mut self.card),
                ..Self::default()
            };
            if let Start::Users(key) = start {
                self.enter(&key, true);
            }
            self.wells.afresh();
            api.begin_command_bar();
        }
        self.closing = false;
        let mut open = asked.unwrap_or(opening || ui.is_popup_open(POPUP));
        let (title, lead) = self.form.as_ref().map(|form| {
            let row = &self.rows[form.row];
            (text(row, "label").to_owned(), text(row, "detail").to_owned())
        }).unwrap_or_default();
        if open && self.form.is_none() {
            if let Some(reply) = self.pending.as_ref().and_then(|job| job.take()) {
                self.pending = None;
                self.receive(app, reply);
            }
            if opening {
                self.pane.none = Some("Searching…");
                // Paint the field before taking even a snapshot of the workspace.
                crate::perf::keep_drawing("command pane opening");
            } else {
                let changed = api.command_content_changed(app);
                if changed { self.wells.afresh(); }
                if self.stale() || (self.unread && app.index().is_ok()) || (!self.unread && changed) {
                    self.list(app, api);
                }
            }
        }
        let count = self.found.len() + usize::from(self.pane.none.is_some());
        let dialog = if self.form.is_some() {
            Dialog::new(POPUP).title(&title).lead(&lead)
        } else {
            Dialog::new(POPUP).command(count)
        };
        dialog.show(ui, &mut open, |d| {
            let mut pressed = self.pressed(ui, opening);
            pressed.escape = d.take_escape();
            match verdict(pressed, self.depth()) {
                Verdict::Close => self.close(),
                Verdict::Back => self.back(),
                Verdict::Stay => self.page(d, ui, app, api, gpu, pictures),
            }
            self.closing
        });
        if !open {
            self.pending = None;
            self.deferred = None;
        }
        app.dialogs.show("command-bar", open);
    }

    fn depth(&self) -> Depth {
        match () {
            () if self.form.is_some() => Depth::Form,
            () if self.within.is_some() => Depth::Within,
            () => Depth::Everything,
        }
    }

    fn pressed(&self, ui: &Ui, opening: bool) -> Pressed {
        let key = |k| ui.is_key_pressed_with_repeat(k, false);
        Pressed {
            escape: false,
            // The press that opens the pane is not also the one that closes it.
            toggle: !opening && super::interact::pressed(ui).into_iter().any(|chord| {
                use crate::app::shortcuts::{self, Command, Context};
                shortcuts::resolve(Context::Global, chord) == Some(Command::CommandBar)
            }),
            outside: !opening && ui.is_mouse_clicked(MouseButton::Left)
                && !ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP_ID)
                && !ui.is_window_hovered_with_flags(WindowHoveredFlags::ROOT_AND_CHILD_WINDOWS),
            empty: self.pane.typed.is_empty() && key(Key::Backspace),
        }
    }

    /// Search inside the tag `key`, or list its `users`. A way out goes back
    /// to everything, whatever was gone through.
    fn enter(&mut self, key: &TagKey, users: bool) {
        let typed = std::mem::take(&mut self.pane.typed);
        let typed = self.within.take().map_or(typed, |before| before.typed);
        self.within = Some(Within { key: ::workspace::edits::key_text(key), typed, users });
        self.pane = CommandPane::with(String::new());
        self.pane.within = kinds::file_name(rows::split(&key.path).1, key.group);
        self.pane.users = users;
        crate::perf::keep_drawing("command pane");
    }

    /// One step back.
    fn back(&mut self) {
        self.pane.wrong.clear();
        if self.form.take().is_none()
            && let Some(within) = self.within.take()
        {
            self.pending = None;
            self.deferred = None;
            self.listed = None;
            self.pane = CommandPane::with(within.typed);
        }
        self.pane.type_on();
        crate::perf::keep_drawing("command pane");
    }

    #[allow(clippy::too_many_arguments)]
    fn page(&mut self, d: &Body<'_>, ui: &Ui, app: &mut App, api: &mut Api, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
        if let Some(form) = &mut self.form {
            let n = form.row;
            let row = &self.rows[n];
            match form::draw(d, ui, row, form, &self.pane.wrong) {
                Some(Answer::Back) => self.back(),
                Some(Answer::Run) => match form::arguments(fields(row), &form.typed) {
                    Ok(params) => self.run(app, api, n, params),
                    Err(why) => self.pane.wrong = why,
                },
                None => {}
            }
            return;
        }
        if self.unread {
            crate::perf::keep_drawing("command pane waits for the Index");
        }
        if let On::Result(n) = self.pane.on && let Some(f) = self.found.get_mut(n) && f.plays.is_some() {
            f.plays = Some(Wells::playing(app));
        }
        popup_anchor::accent_edge();
        let wrong = self.pane.wrong.clone();
        let before = self.pane.typed.clone();
        let go = d.command_results(|room| {
            let (wells, rows) = (&mut self.wells, &self.rows);
            self.pane.show(ui, room, &self.found, &mut |ui, n, size| {
                rows.get(n).is_some_and(|row| wells.show(ui, app, gpu, pictures, row, size))
            })
        });
        if self.pane.typed != before {
            self.deferred = None;
            self.list(app, api);
        }
        if self.pending.is_some() || self.stale() || self.unread {
            if let Some(key) = Go::pressed(ui) {
                self.deferred = Some(key);
            }
            return;
        }
        let deferred = self.deferred.take().and_then(|how| match self.pane.on {
            On::Result(n) if how.words(&self.found[n]).is_some() => Some((n, how)),
            _ => None,
        });
        if let Some((n, how)) = go.or(deferred) {
            if let Some(why) = how.off(&self.found[n]) {
                self.pane.wrong = why.to_owned();
            } else {
                self.pane.wrong.clear();
                self.go(ui, app, api, n, how, go.is_none() || plain_return(ui));
            }
        }
        if self.pane.wrong != wrong {
            crate::perf::keep_drawing("command pane error");
        }
    }

    fn stale(&self) -> bool {
        let within = self.within.as_ref().map(|w| (&w.key, w.users));
        self.listed.as_ref().is_none_or(|(typed, inside)| *typed != self.pane.typed || inside.as_ref().map(|(key, users)| (key, *users)) != within)
    }

    /// `call` of the rows listed now, for the tag they are of.
    fn of(&self, mut call: Value) -> Value {
        if let Some(within) = &self.within {
            call[within.param()] = json!(within.key);
        }
        call
    }

    /// Ask for the rows of what is typed.
    fn list(&mut self, app: &mut App, api: &mut Api) {
        let within = self.within.as_ref().map(|w| (w.key.clone(), w.users));
        let typed = self.pane.typed.clone();
        self.listed = Some((typed.clone(), within));
        self.unread = false;
        self.pending = None;
        self.pane.wrong.clear();
        match api.list_commands(app, &self.of(json!({"query": typed, "limit": LIMIT}))) {
            Ok(job) => self.pending = Some(job),
            Err(error) => self.receive(app, Err(error)),
        }
    }

    fn receive(&mut self, app: &App, reply: crate::api::Reply) {
        self.pane.answered = Some(self.pane.typed.clone());
        self.pane.on = On::First;
        self.ask = None;
        self.rows.clear();
        self.found.clear();
        self.pane.none = None;
        match reply {
            Ok(mut result) => {
                self.pane.wrong = text(&result, "warning").to_owned();
                if let Value::Array(rows) = result["entries"].take() {
                    self.rows = rows;
                }
            }
            Err(error) => {
                self.deferred = None;
                self.unread = error.code == code::NOT_YET && error.data.as_ref().is_some_and(|d| d["index"]["state"] == "building");
                self.pane.wrong = error.message;
                return;
            }
        }
        let shown = app.shown_map_name();
        self.found = self.rows.iter().map(|row| rows::found(row, shown)).collect();
        let typed = self.pane.typed.trim();
        if self.rows.is_empty() {
            self.pane.none = Some(nothing(app, typed, self.within.as_ref().map(|w| w.users)));
        }
        if !typed.is_empty() {
            self.ask = Some(self.rows.len());
            self.rows.push(json!({"id": "agent", "kind": "agent"}));
            self.found.push(ask::row());
        }
    }

    fn go(&mut self, ui: &Ui, app: &mut App, api: &mut Api, n: usize, how: Go, by_key: bool) {
        if self.ask == Some(n) {
            let typed = self.pane.typed.trim().to_owned();
            ask::send(app, &typed);
            return self.close();
        }
        let row = &self.rows[n];
        let tag = tag_parts(text(row, "id")).map(|(_, group, path)| TagKey::new(group, path));
        match (how, tag) {
            (Go::Open, _) => match fields(row).len() {
                0 => {
                    let tag = wells::here(app, row).map(|(_, id)| id);
                    let field = text(row, "kind") == "field";
                    self.run(app, api, n, json!({}));
                    if field && self.pane.wrong.is_empty() {
                        self.field = Some(by_key);
                    }
                    // Picking a tag opens it. A level's own tag is the level.
                    if self.pane.wrong.is_empty()
                        && let Some(id) = tag
                        && app.tags.tag(id).is_some_and(|t| &t.group.0 != b"scnr")
                    {
                        app.dispatch(Action::OpenDoc(crate::app::Doc::Tag(id)));
                    }
                }
                count => {
                    self.pane.wrong.clear();
                    self.form = Some(Form::new(n, count));
                }
            },
            (Go::Beside, _) => match wells::here(app, row) {
                Some((_, id)) => {
                    app.dispatch(Action::OpenTagBeside(id));
                    self.close();
                }
                None => self.pane.wrong = NOT_SHOWN.to_owned(),
            },
            (Go::InTree, Some(key)) => {
                self.reveal = Some(Address::tag(&key));
                self.close();
            }
            (Go::Inside, Some(key)) => self.enter(&key, false),
            (Go::Users, Some(key)) => self.enter(&key, true),
            (Go::Copy, tag) => {
                let path = tag.map_or_else(|| text(&row["field"], "path").to_owned(), |key| key.path);
                super::interact::set_system_text(ui, &path);
            }
            (Go::Play, _) => {
                if let Err(why) = self.wells.play(app, row) {
                    self.pane.wrong = why;
                } else {
                    self.found[n].plays = Some(Wells::playing(app));
                }
            }
            (Go::InTree | Go::Inside | Go::Users, None) => {}
        }
    }

    fn run(&mut self, app: &mut App, api: &mut Api, n: usize, params: Value) {
        let call = self.of(json!({"id": self.rows[n]["id"], "query": self.pane.typed, "params": params}));
        match api.call(app, m::COMMAND_RUN, call) {
            Ok(_) => self.close(),
            Err(error) => self.pane.wrong = error.message,
        }
    }
}

/// The dialog treats unmodified Return as its default action.
fn plain_return(ui: &Ui) -> bool {
    let io = ui.io();
    !io.key_super() && !io.key_ctrl() && !io.key_alt()
        && [Key::Enter, Key::KeypadEnter].into_iter().any(|key| ui.is_key_pressed_with_repeat(key, false))
}

fn nothing(app: &App, typed: &str, within: Option<bool>) -> &'static str {
    match find::asked(typed).0 {
        _ if within == Some(true) && typed.is_empty() => "Nothing uses it",
        _ if within == Some(true) => "No tag by that name uses it",
        _ if within == Some(false) => "No field by that name or value",
        Some(find::Kind::Field) if commands::open_tag(app).is_none() => "No tag is open",
        Some(find::Kind::Placed) if !app.session.is_open() => "No level is open",
        _ => "Nothing found",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_steps_back_and_closes_from_the_results() {
        let none = Pressed::default();
        for depth in [Depth::Everything, Depth::Within, Depth::Form] {
            assert_eq!(verdict(none, depth), Verdict::Stay);
            assert_eq!(verdict(Pressed { toggle: true, ..none }, depth), Verdict::Close);
            assert_eq!(verdict(Pressed { outside: true, ..none }, depth), Verdict::Close);
        }
        let escape = Pressed { escape: true, ..none };
        assert_eq!(verdict(escape, Depth::Everything), Verdict::Close);
        assert_eq!(verdict(escape, Depth::Within), Verdict::Close);
        assert_eq!(verdict(escape, Depth::Form), Verdict::Back);
        // Backspace leaves a tag, and nothing else.
        let empty = Pressed { empty: true, ..none };
        assert_eq!(verdict(empty, Depth::Within), Verdict::Back);
        assert_eq!(verdict(empty, Depth::Everything), Verdict::Stay);
        assert_eq!(verdict(empty, Depth::Form), Verdict::Stay);
    }

    #[test]
    fn ask_follows_real_results_and_a_miss_is_one_line() {
        let app = App::new();
        let mut p = PaletteUi { pane: CommandPane::with("hello".into()), ..PaletteUi::default() };
        p.receive(&app, Ok(json!({"entries":[]})));
        assert_eq!((p.pane.none, p.ask), (Some("Nothing found"), Some(0)));
        p.receive(&app, Ok(json!({"entries":[{"kind":"command","label":"Hello"}]})));
        assert_eq!((p.pane.none, p.ask), (None, Some(1)));
        assert_eq!(p.found[1].words, "Ask the assistant");
        p.pane.typed.clear();
        p.receive(&app, Ok(json!({"entries":[]})));
        assert!(p.found.is_empty());
    }

    #[test]
    fn stepping_out_of_a_tag_puts_back_what_was_typed() {
        let mut p = PaletteUi { within: Some(Within { key: "weap:a\\b".into(), typed: "#rifle".into(), users: false }), ..PaletteUi::default() };
        p.pane = CommandPane::with("speed".into());
        p.pane.within = "b.weapon".into();
        p.form = Some(Form::new(0, 1));
        p.back();
        assert!(p.form.is_none() && p.within.is_some(), "the form first");
        p.back();
        assert!(p.within.is_none());
        assert_eq!((p.pane.typed.as_str(), p.pane.within.as_str()), ("#rifle", ""));
        assert!(p.stale(), "the rows are asked for again");
    }

    #[test]
    fn what_uses_a_tag_is_asked_for_and_left_for_everything() {
        let key = TagKey::new(tags::defs::parse_fourcc("weap").unwrap(), "a\\b");
        let mut p = PaletteUi { pane: CommandPane::with("#rifle".into()), ..PaletteUi::default() };
        p.enter(&key, true);
        assert_eq!(p.of(json!({})), json!({"users_of": "weap:a\\b"}));
        assert!(p.pane.users && p.stale());
        // Inside one of them, and out again.
        p.listed = Some((String::new(), Some(("weap:a\\b".into(), true))));
        p.enter(&key, false);
        assert!(p.stale(), "its fields are other rows than its users");
        assert_eq!(p.of(json!({})), json!({"in": "weap:a\\b"}));
        p.back();
        assert_eq!((p.pane.typed.as_str(), p.pane.users), ("#rifle", false));
    }
}
