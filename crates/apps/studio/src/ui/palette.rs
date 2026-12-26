//! The command pane over the window (docs/apps/studio/component-kit.md,
//! "Command pane"; docs/apps/studio/frame.md, "Command pane"): the kit's
//! [`CommandPane`] on the rows of `command.list`. A pick runs on the same
//! API instance as a socket client's (`command.run`), its registered
//! providers included. A method that asks for something first turns the
//! pane to a form ([`form`]), and a message to the agent to a page that
//! says how the send goes ([`ask`]).
use dear_imgui_rs::{Key, MouseButton, Ui, WindowHoveredFlags};
use serde_json::{Value, json};
use studio_proto::method as m;

use super::kit::find::{self, CommandPane, Found, Go, On};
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
/// How wide the pane is on a page with a few words on it.
const PAGE_W: f32 = 560.0;
/// Why a tag of another level cannot open beside the front tab.
const NOT_SHOWN: &str = "Open its level first: a tag opens beside another of the shown level";

/// The keys and clicks of one frame that close the pane or step it back.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Pressed {
    escape: bool,
    /// Cmd+K or Cmd+P (Ctrl elsewhere) again.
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
    Sending,
}

/// What a frame's keys do. Escape steps back and closes from the results;
/// the toggle and a click outside always close.
fn verdict(pressed: Pressed, depth: Depth) -> Verdict {
    let deep = matches!(depth, Depth::Within | Depth::Form);
    match pressed {
        Pressed { toggle: true, .. } | Pressed { outside: true, .. } => Verdict::Close,
        Pressed { escape: true, .. } if deep => Verdict::Back,
        Pressed { escape: true, .. } => Verdict::Close,
        Pressed { empty: true, .. } if depth == Depth::Within => Verdict::Back,
        _ => Verdict::Stay,
    }
}

/// The tag the pane searches inside.
struct Within {
    /// As `command.list` takes it (`group:path`).
    key: String,
    /// What was typed before, put back on the way out.
    typed: String,
}

#[derive(Default)]
pub(super) struct PaletteUi {
    opening: bool,
    pane: CommandPane,
    /// `command.list`'s rows, the agent's among them.
    rows: Vec<Value>,
    /// The same as results.
    found: Vec<Found>,
    /// Where the agent's row is.
    ask: Option<(usize, ask::At)>,
    /// What the rows are for: what was typed and the tag it was inside.
    listed: Option<(String, Option<String>)>,
    within: Option<Within>,
    form: Option<Form>,
    /// The text sent to the agent: the pane says how it goes until Rush
    /// takes it, then closes.
    sent: Option<String>,
    /// Opened from the Agent panel: its row comes first.
    agent: bool,
    wells: Wells,
    /// The hover card every tag list offers to, drawn here because the pane
    /// draws each frame after the windows, with the GPU at hand.
    card: Card,
    /// The tag to show in the Library.
    reveal: Option<Address>,
}

impl PaletteUi {
    pub fn open(&mut self) {
        self.opening = true;
    }

    pub fn is_open(&self, ui: &Ui) -> bool {
        self.opening || ui.is_popup_open(POPUP)
    }

    /// The tag asked to be shown in the Library, once.
    pub fn take_reveal(&mut self) -> Option<Address> {
        self.reveal.take()
    }

    fn close(&mut self, ui: &Ui, api: &mut Api) {
        ui.close_current_popup();
        api.end_command_bar();
    }

    pub fn draw(&mut self, ui: &Ui, app: &mut App, api: &mut Api, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
        self.card.draw(ui, app, gpu, pictures);
        let asked = app.dialogs.take_want("command-bar");
        let mut typed = String::new();
        let mut agent = false;
        if asked == Some(true) {
            typed = app.dialogs.command_query.take().unwrap_or_default();
            agent = std::mem::take(&mut app.dialogs.command_agent);
        }
        let opening = asked.unwrap_or(self.opening);
        self.opening = false;
        if opening {
            *self = Self {
                pane: CommandPane::with(typed),
                agent,
                // What it read before outlives one opening.
                wells: std::mem::take(&mut self.wells),
                card: std::mem::take(&mut self.card),
                ..Self::default()
            };
            self.wells.afresh();
            api.begin_command_bar();
            ui.open_popup(POPUP);
        }
        let size = match self.depth() {
            Depth::Everything | Depth::Within => find::SIZE,
            Depth::Form | Depth::Sending => [PAGE_W, 0.0],
        };
        let open = find::window(ui, POPUP, size, || {
            let gone = asked == Some(false);
            match verdict(self.pressed(ui, opening), self.depth()) {
                Verdict::Close => self.close(ui, api),
                _ if gone => self.close(ui, api),
                Verdict::Back => self.back(),
                Verdict::Stay => self.page(ui, app, api, gpu, pictures, size),
            }
        });
        if !open {
            api.end_command_bar();
        }
        app.dialogs.show("command-bar", open);
    }

    fn depth(&self) -> Depth {
        match () {
            () if self.sent.is_some() => Depth::Sending,
            () if self.form.is_some() => Depth::Form,
            () if self.within.is_some() => Depth::Within,
            () => Depth::Everything,
        }
    }

    fn pressed(&self, ui: &Ui, opening: bool) -> Pressed {
        let io = ui.io();
        let key = |k| ui.is_key_pressed_with_repeat(k, false);
        Pressed {
            escape: key(Key::Escape),
            // The press that opens the pane is not also the one that closes it.
            toggle: !opening && (io.key_super() || io.key_ctrl()) && (key(Key::K) || key(Key::P)),
            outside: !opening && ui.is_mouse_clicked(MouseButton::Left) && !ui.is_window_hovered_with_flags(WindowHoveredFlags::ROOT_AND_CHILD_WINDOWS),
            empty: self.pane.typed.is_empty() && key(Key::Backspace),
        }
    }

    /// One step back.
    fn back(&mut self) {
        self.pane.wrong.clear();
        if self.form.take().is_none()
            && let Some(within) = self.within.take()
        {
            self.pane = CommandPane::with(within.typed);
        }
        self.pane.type_on();
        crate::perf::keep_drawing("command pane");
    }

    #[allow(clippy::too_many_arguments)]
    fn page(&mut self, ui: &Ui, app: &mut App, api: &mut Api, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, room: [f32; 2]) {
        if let Some(typed) = &self.sent {
            let then = ask::sending(ui, app, typed);
            if then == Some(ask::Then::Panel) {
                app.command_panel = Some("chat".to_owned());
            }
            if then.is_some() {
                self.close(ui, api);
            }
            return;
        }
        if let Some(form) = &mut self.form {
            let n = form.row;
            let row = &self.rows[n];
            match form::draw(ui, row, form, &self.pane.wrong) {
                Some(Answer::Back) => self.back(),
                Some(Answer::Run) => match form::arguments(fields(row), &form.typed) {
                    Ok(params) => self.run(ui, app, api, n, params),
                    Err(why) => self.pane.wrong = why,
                },
                None => {}
            }
            return;
        }
        if self.stale() {
            self.list(app, api);
        }
        self.refresh(ui, app);
        // The window may be smaller than the pane would like to be.
        let avail = ui.content_region_avail();
        let room = [room[0].min(avail[0]), room[1].min(avail[1])];
        let (wells, rows) = (&mut self.wells, &self.rows);
        let go = self.pane.show(ui, room, &self.found, &mut |ui, n, size| {
            rows.get(n).is_some_and(|row| wells.show(ui, app, gpu, pictures, row, size))
        });
        // What was picked was picked of the rows before this frame's typing.
        if let Some((n, how)) = go.filter(|_| !self.stale()) {
            self.go(ui, app, api, n, how);
        }
    }

    fn stale(&self) -> bool {
        let within = self.within.as_ref().map(|w| &w.key);
        self.listed.as_ref().is_none_or(|(typed, inside)| *typed != self.pane.typed || inside.as_ref() != within)
    }

    /// Ask for the rows of what is typed.
    fn list(&mut self, app: &mut App, api: &mut Api) {
        let within = self.within.as_ref().map(|w| w.key.clone());
        let typed = self.pane.typed.clone();
        self.rows.clear();
        self.ask = None;
        self.wells.afresh();
        match api.call(app, m::COMMAND_LIST, json!({"query": typed, "in": within, "limit": LIMIT})) {
            Ok(mut result) => {
                if let Value::Array(rows) = result["entries"].take() {
                    self.rows = rows;
                }
            }
            Err(error) => self.pane.wrong = error.message,
        }
        self.pane.cut = self.rows.len() >= LIMIT;
        self.pane.none = nothing(app, &typed, within.is_some());
        let shown = app.shown_map_name().map(str::to_owned);
        self.found = self.rows.iter().map(|row| rows::found(row, shown.as_deref())).collect();
        self.pane.inside = commands::open_tag(app)
            .and_then(|id| app.shown_tags().tag(id))
            .map(|tag| kinds::file_name(rows::split(&tag.name).1, tag.group))
            .unwrap_or_default();
        if within.is_none()
            && let Some(at) = ask::place(&typed, &self.rows, self.agent)
        {
            let n = if at == ask::At::First { 0 } else { self.rows.len() };
            self.rows.insert(n, json!({"id": "agent", "kind": "agent"}));
            self.found.insert(n, ask::row(app, &typed, at));
            self.ask = Some((n, at));
        }
        self.listed = Some((typed, within));
    }

    /// What of the results changes while they stand: how the agent is, and
    /// what was read of the picked one.
    fn refresh(&mut self, ui: &Ui, app: &mut App) {
        if let Some((n, at)) = self.ask {
            self.found[n] = ask::row(app, &self.pane.typed, at);
        }
        let On::Result(n) = self.pane.on else { return };
        let (Some(row), Some(found)) = (self.rows.get(n), self.found.get_mut(n)) else { return };
        if let Some(facts) = self.wells.hold(ui, app, row) {
            found.facts = facts;
        }
        if found.plays.is_some() {
            found.plays = Some(Wells::playing(app));
        }
    }

    fn go(&mut self, ui: &Ui, app: &mut App, api: &mut Api, n: usize, how: Go) {
        if self.ask.is_some_and(|(at, _)| at == n) {
            return self.send(app);
        }
        let row = &self.rows[n];
        let tag = tag_parts(text(row, "id")).map(|(_, group, path)| TagKey::new(group, path));
        match (how, tag) {
            (Go::Open, _) => match fields(row).len() {
                0 => self.run(ui, app, api, n, json!({})),
                count => {
                    self.pane.wrong.clear();
                    self.form = Some(Form::new(n, count));
                }
            },
            (Go::Beside, _) => match wells::here(app, row) {
                Some((_, id)) => {
                    app.dispatch(Action::OpenTagBeside(id));
                    self.close(ui, api);
                }
                None => self.pane.wrong = NOT_SHOWN.to_owned(),
            },
            (Go::InTree, Some(key)) => {
                self.reveal = Some(Address::tag(&key));
                self.close(ui, api);
            }
            (Go::Inside, Some(key)) => {
                let name = self.found[n].words.clone();
                let typed = std::mem::take(&mut self.pane.typed);
                self.within = Some(Within { key: ::workspace::edits::key_text(&key), typed });
                self.pane = CommandPane { within: name, ..CommandPane::with(String::new()) };
                crate::perf::keep_drawing("command pane");
            }
            (Go::Copy, tag) => {
                let path = tag.map_or_else(|| text(&row["field"], "path").to_owned(), |key| key.path);
                super::interact::set_system_text(ui, &path);
                let said = "Its path is copied";
                let facts = &mut self.found[n].facts;
                if !facts.iter().any(|f| f == said) {
                    facts.push(said.to_owned());
                }
            }
            (Go::Play, _) => {
                if let Err(why) = self.wells.play(app, row) {
                    self.pane.wrong = why.to_owned();
                }
            }
            (Go::InTree | Go::Inside, None) => {}
        }
    }

    /// What is typed, to the agent (`App::send_to_agent`): the pane then
    /// says how it goes.
    fn send(&mut self, app: &mut App) {
        let typed = self.pane.typed.trim().to_owned();
        if typed.is_empty() || ask::off(&app.chat_link).is_some() {
            return;
        }
        app.send_to_agent(&typed);
        self.sent = Some(typed);
    }

    fn run(&mut self, ui: &Ui, app: &mut App, api: &mut Api, n: usize, params: Value) {
        let within = self.within.as_ref().map(|w| &w.key);
        let call = json!({"id": self.rows[n]["id"], "query": self.pane.typed, "in": within, "params": params});
        match api.call(app, m::COMMAND_RUN, call) {
            Ok(_) => self.close(ui, api),
            Err(error) => self.pane.wrong = error.message,
        }
    }
}

/// What the pane says when it has nothing to show for `typed`: the words,
/// and what to do about it.
fn nothing(app: &App, typed: &str, within: bool) -> Option<(&'static str, &'static str)> {
    use find::Kind;
    match find::asked(typed).0 {
        _ if within => Some(("No field by that name or value", "Backspace goes back to everything")),
        Some(Kind::Field) if commands::open_tag(app).is_none() => Some(("No tag is open", "Open one, and its fields are here")),
        Some(Kind::Placed) if !app.session.is_open() => Some(("No level is open", "Open one, and what stands in it is here")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_steps_back_and_closes_from_the_results() {
        let none = Pressed::default();
        for depth in [Depth::Everything, Depth::Within, Depth::Form, Depth::Sending] {
            assert_eq!(verdict(none, depth), Verdict::Stay);
            assert_eq!(verdict(Pressed { toggle: true, ..none }, depth), Verdict::Close);
            assert_eq!(verdict(Pressed { outside: true, ..none }, depth), Verdict::Close);
        }
        let escape = Pressed { escape: true, ..none };
        assert_eq!(verdict(escape, Depth::Everything), Verdict::Close);
        assert_eq!(verdict(escape, Depth::Within), Verdict::Back);
        assert_eq!(verdict(escape, Depth::Form), Verdict::Back);
        // The message still goes.
        assert_eq!(verdict(escape, Depth::Sending), Verdict::Close);
        // Backspace leaves a tag, and nothing else.
        let empty = Pressed { empty: true, ..none };
        assert_eq!(verdict(empty, Depth::Within), Verdict::Back);
        assert_eq!(verdict(empty, Depth::Everything), Verdict::Stay);
        assert_eq!(verdict(empty, Depth::Form), Verdict::Stay);
    }

    #[test]
    fn stepping_out_of_a_tag_puts_back_what_was_typed() {
        let mut p = PaletteUi { within: Some(Within { key: "weap:a\\b".into(), typed: "#rifle".into() }), ..PaletteUi::default() };
        p.pane = CommandPane { within: "b.weapon".into(), ..CommandPane::with("speed".into()) };
        p.form = Some(Form::new(0, 1));
        p.back();
        assert!(p.form.is_none() && p.within.is_some(), "the form first");
        p.back();
        assert!(p.within.is_none());
        assert_eq!((p.pane.typed.as_str(), p.pane.within.as_str()), ("#rifle", ""));
        assert!(p.stale(), "the rows are asked for again");
    }
}
