//! Tools > Devices (docs/apps/studio/design/devices.md): the devices a person
//! has, by their own names, and the game on them. The pane at the left lists
//! them ([`list`]); the document has the one that is picked ([`front`]): the
//! button that plays there, its progress, Details or the live game.
//! At right are the contents and crash reports. The log docks below.
//!
//! What is known and what can be asked is the app's (`app::device_hub`),
//! which the toolbar and `device.*` read and ask too, so a page that is left
//! stops nothing.

mod content;
mod crashes;
mod details;
mod front;
mod holds;
mod list;
mod log;
mod setup;
mod signing;
#[cfg(test)]
mod tests;
mod watch;

use std::collections::HashSet;

use dear_imgui_rs::{Key, Ui};

use crate::app::device_hub::told;
use crate::app::shell::{LinkPage, Page};
use crate::app::{Action, App};
use crate::device_build::{State, Target};
use crate::devices::{Ask, Device, Kind, Met, Need, Play, SetUp};
use crate::ui::interact;
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Pad, Stick};
use crate::ui::kit::lines::Pick;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words::{self, paragraph};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

/// Round what is not a list in the document.
const PAD: f32 = size::DIALOG_INSET;

/// The keys that pick a device, by its place in the list.
const PICKS: [(Key, &str); 9] = [
    (Key::Key1, "1"),
    (Key::Key2, "2"),
    (Key::Key3, "3"),
    (Key::Key4, "4"),
    (Key::Key5, "5"),
    (Key::Key6, "6"),
    (Key::Key7, "7"),
    (Key::Key8, "8"),
    (Key::Key9, "9"),
];

/// What the recipes build for `kind`.
fn target_of(kind: Kind) -> Target {
    match kind {
        Kind::Phone | Kind::Tablet => Target::Ios,
        Kind::AppleTv => Target::Tvos,
        Kind::Quest => Target::Quest,
        Kind::Xbox => Target::Xbox,
    }
}

/// The page in front, one of it, over whatever was there, which stays as it
/// was (docs/apps/studio/frame.md, "Pages and focus").
pub(in crate::ui) fn open(app: &mut App) {
    if app.front_page() == Page::Link(LinkPage::Devices) {
        return;
    }
    if app.pairing.input.captured() && !app.game_window.popped() {
        app.pairing.input.request_release();
    }
    app.dispatch(Action::Go(crate::app::shell::Dest::Key(LinkPage::Devices.key().into())));
}

/// A row of the document.
fn prop<'a>(id: &'a str, tip: Tip<'a>) -> Property<'a> {
    Property { id, tip, fixed: true, ..Property::default() }
}

/// A row that says something and changes nothing.
fn fact(ui: &Ui, id: &str, name: &str, does: &str, value: &str) {
    prop(id, Tip::new(name, does)).form(ui, |w, _| {
        Area::here(ui, [w, size::FIELD]).stick(Stick::Left, [w, ui.text_line_height()]).draw(ui, |area| {
            words::body(ui, words::fit(ui, value, area.width()));
        });
    });
}

/// A line of the document in words: dim where `level` is `None`, else a
/// message.
fn said(ui: &Ui, level: Option<Level>, words: &str) {
    layout::column(ui, |column| {
        column.inset(Pad::sides(space::EDGE, space::ICON), |column| {
            column.put(|room| {
                let width = room.min(size::FORM_LABEL_W + size::FORM_W);
                match level {
                    None => paragraph(ui, words, t::DIM, width),
                    Some(level) => feedback::explain(ui, level, words, width),
                }
            });
        });
    });
}

fn copied(ui: &Ui, words: &str) {
    crate::ui::console::copy_text(ui, words);
    crate::ui::toast::push("Copied");
}

#[derive(Default)]
pub(in crate::ui) struct Devices {
    /// The document offers the kinds, or has the set-up of one, in place of
    /// the device that is picked.
    adding: bool,
    here_folded: bool,
    away_folded: bool,
    computers_folded: bool,
    connection_shut: bool,
    connection_folded: bool,
    timings_folded: bool,
    next_start_folded: bool,
    setup: setup::State,
    holds: holds::State,
    details: details::Details,
    watch: watch::State,
    /// The crash that is open, by its id.
    crash: Option<String>,
    /// Why the last thing asked of a device could not be begun, and which.
    refused: Option<(String, String)>,
    /// What the tools said of a failure is shown.
    said: bool,
    /// The run whose log was brought up by itself.
    logged: Option<String>,
    /// The lines picked of a run's log.
    run_pick: Pick,
    /// The devices whose files were asked for since the page was opened.
    read: HashSet<String>,
    /// The last frame it was drawn in.
    seen: usize,
    /// The lines picked of the log at the foot.
    pick: Pick,
}

impl Devices {
    /// What is done once a frame, by whichever of its parts is drawn first.
    fn turn(&mut self, cx: &mut Cx<'_, '_>) {
        let now = cx.ui.frame_count();
        if now == self.seen {
            return;
        }
        self.adding |= std::mem::take(&mut cx.app.devices.adds);
        if let Some(id) = cx.app.devices.inspect.take() {
            self.adding = false;
            self.details.open = false;
            self.watch = watch::State::default();
            self.pick(cx.app, &id);
        }
        let opened = self.seen == 0 || now != self.seen + 1;
        self.seen = now;
        // Another page asks for a kind: its first device, or its set-up.
        if let Some(target) = cx.app.device_build.open_target.take() {
            let kinds = Kind::ALL.into_iter().filter(|k| target_of(*k) == target || (target == Target::QuestViewer && *k == Kind::Quest));
            let of = |d: &&Device| kinds.clone().any(|k| k == d.kind);
            match cx.app.devices.board.devices.iter().find(of).map(|d| d.id.clone()) {
                Some(id) => self.pick(cx.app, &id),
                None => self.adding = true,
            }
        }
        if opened {
            self.read.clear();
            self.look(cx.app);
        }
        // Paired, a device has another id than it had before.
        let hub = &cx.app.devices;
        let gone = hub.picked.as_deref().is_some_and(|id| hub.board.device(id).is_none());
        let about = hub.board.set_up.as_ref().and_then(|s| s.about.clone()).filter(|id| gone && hub.board.device(id).is_some());
        if about.is_some() {
            cx.app.devices.picked = about;
        }
        self.settled(cx.app);
        // What the tools say comes up with the run, once.
        let run = cx.app.devices.shown().and_then(|d| cx.app.devices.under_way(&d.id)).map(|r| r.device.clone());
        if run != self.logged {
            if run.is_some() {
                self.run_pick.clear();
                cx.show_pane("run-log");
            }
            self.logged = run;
        }
        if self.adding || cx.app.devices.board.set_up.is_some() {
            if let Some(now) = &cx.app.devices.board.set_up {
                self.setup.observe(now);
            } else {
                self.setup = setup::State::default();
            }
        }
        // What is on it is read once, when it is there to be read.
        let shown = cx.app.devices.shown().filter(|d| d.reach.here() && d.never.is_none()).map(|d| d.id.clone());
        if let Some(id) = shown
            && cx.app.devices.has_machine()
            && cx.app.devices.board.store(&id).is_none()
            && self.read.insert(id.clone())
        {
            let _ = cx.app.ask_device(&Ask::Read { device: id });
        }
    }

    /// The set-up of the device that is on the page, which is done there and
    /// not on a page of its own.
    fn setting_up<'a>(&self, app: &'a App) -> Option<&'a SetUp> {
        let (now, device) = (app.devices.board.set_up.as_ref()?, app.devices.shown()?);
        (!self.adding && now.kind == device.kind).then_some(now)
    }

    /// A set-up with nothing left to do ends by itself, on the page of the
    /// device it was for. Linking is not one of its steps there: the button
    /// that plays does it.
    fn settled(&mut self, app: &mut App) {
        let Some(now) = &app.devices.board.set_up else { return };
        if now.trouble.is_some() || !now.needs.iter().all(|(need, met)| *need == Need::Link || matches!(met, Met::Yes(_))) {
            return;
        }
        let kind = now.kind;
        let of_kind = |d: &&Device| d.kind == kind && d.reach.here();
        let hub = &app.devices;
        let found = now.device.as_deref().and_then(|id| hub.board.device(id))
            .or_else(|| hub.shown().filter(of_kind))
            .or_else(|| hub.board.devices.iter().find(of_kind));
        let Some((id, name)) = found.map(|d| (d.id.clone(), d.name.clone())) else { return };
        self.pick(app, &id);
        self.ask(app, "", &Ask::LeaveSetUp);
        app.devices.board.set_up = None;
        crate::ui::toast::push(format!("{name} is ready"));
    }

    /// Shows the device `id`.
    fn pick(&mut self, app: &mut App, id: &str) {
        if app.devices.shown().is_none_or(|d| d.id != id) {
            self.holds = holds::State::default();
            self.watch = watch::State::default();
            self.crash = None;
            self.said = false;
        }
        app.devices.picked = Some(id.to_owned());
        self.adding = false;
    }

    /// Asks for something with a device, and keeps why it could not be.
    fn ask(&mut self, app: &mut App, device: &str, ask: &Ask) -> bool {
        let done = app.ask_device(ask);
        self.refused = done.as_ref().err().map(|why| (device.to_owned(), why.clone()));
        done.is_ok()
    }

    fn command_available(&self, app: &App) -> bool {
        app.device_build.state != State::Idle || app.devices.shown().is_some_and(|device| {
            app.devices.board.live(&device.id).is_some() || self.performance(app, device)
        })
    }

    fn play(&mut self, app: &mut App, device: &Device) {
        self.said = false;
        self.details.keep(app);
        let play = app.what_plays(&device.id);
        if self.ask(app, &device.id, &Ask::Play { device: device.id.clone(), play }) {
            // It was played on: Play goes there from now on.
            if let Err(why) = app.play_on(Some(&device.id)) {
                self.refused = Some((device.id.clone(), why));
            }
        }
    }

    /// Links the device with this computer, as the button said, and plays.
    fn link_and_play(&mut self, app: &mut App, device: &Device) {
        if self.ask(app, &device.id, &Ask::Link { device: device.id.clone() }) {
            app.devices.board.unlinked.retain(|id| *id != device.id);
            self.play(app, device);
        }
    }

    fn stop(&mut self, app: &mut App, device: &Device) {
        self.ask(app, &device.id, &Ask::Stop { device: device.id.clone() });
    }

    /// Looks for devices again. With nothing that can, there is nothing to
    /// say here: the document says it.
    fn look(&mut self, app: &mut App) {
        if app.devices.has_machine() {
            self.ask(app, "", &Ask::Look);
        }
    }

    /// Asks an Apple TV to pair, and goes on with its set-up from there.
    fn pair(&mut self, app: &mut App, device: &str) {
        self.setup.forget();
        self.ask(app, "", &Ask::Pair { device: device.to_owned() });
    }

    fn set_up(&mut self, app: &mut App, kind: Kind) {
        // The device that is on the page is set up there.
        self.adding = app.devices.shown().is_none_or(|d| d.kind != kind);
        self.setup = setup::State::default();
        self.ask(app, "", &Ask::SetUp { kind });
    }

    /// Why the last thing asked of `device` could not be begun.
    fn refused(&self, ui: &Ui, device: &str) {
        if let Some((_, why)) = self.refused.as_ref().filter(|(of, _)| of == device || of.is_empty()) {
            said(ui, Some(Level::Error), why);
        }
    }

    fn command_stop(&mut self, cx: &mut Cx<'_, '_>) {
        if cx.app.device_build.busy() {
            bar::gap(cx.ui);
            if Tool::new("device-stop", Icon::Stop, "Stop the command", "Ends the command of Details. What it has done so far stays").show(cx.ui) {
                self.details.error = cx.app.device_build.cancel().err();
            }
        }
    }

    fn keys(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let io = ui.io();
        if !cx.focused || !super::model::free(ui) || io.key_ctrl() || io.key_super() || io.key_alt() {
            return;
        }
        let pressed = |key| ui.is_key_pressed_with_repeat(key, false);
        let nth = PICKS.iter().position(|(key, _)| pressed(*key));
        let picked = nth.and_then(|n| list::ordered(&cx.app.devices.board).nth(n).map(|d| d.id.clone()));
        if let Some(id) = picked {
            self.pick(cx.app, &id);
        } else if nth == Some(cx.app.devices.board.devices.len()) && cx.studio.play.play.over_lab() {
            list::other_computer(cx);
        }
        if pressed(Key::A) {
            self.adding = !self.adding;
        }
        if pressed(Key::R) && !cx.app.devices.board.looks {
            self.look(cx.app);
        }
        if pressed(Key::D) && !self.adding {
            self.details.toggle();
        }
        let Some(device) = cx.app.devices.shown().cloned().filter(|_| !self.adding) else { return };
        if pressed(Key::V) && self.has_readings(cx.app, &device) {
            let to = !self.performance(cx.app, &device);
            self.change_view(cx, &device, to);
        }
        if pressed(Key::Escape) {
            self.watch.sample = None;
        }
        if pressed(Key::P) && cx.app.devices.play_off(&device).is_none() {
            if cx.app.devices.unlinked(&device.id) {
                self.link_and_play(cx.app, &device);
            } else {
                self.play(cx.app, &device);
            }
        }
        let runs = cx.app.devices.under_way(&device.id).is_some();
        let live = cx.app.devices.board.live(&device.id);
        if pressed(Key::S) && (runs || live.is_some()) {
            self.stop(cx.app, &device);
        } else if let Some(paused) = live.filter(|l| l.steps_off.is_none()).map(|l| l.paused) {
            if pressed(Key::K) {
                self.ask(cx.app, &device.id, &watch::pause(&device.id, paused));
            } else if pressed(Key::Period) && paused {
                self.ask(cx.app, &device.id, &Ask::Step { device: device.id.clone() });
            }
        }
    }
}

impl Screen for Devices {
    fn id(&self) -> &'static str {
        "devices"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Devices)
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let mut panes = vec![Pane::new("devices", "Devices", Icon::Device, Place::Left)];
        let performance = app.devices.shown().is_some_and(|d| self.performance(app, d));
        let adding = self.adding || app.devices.adds;
        if adding || app.devices.shown().is_none() {
            if adding && app.devices.board.set_up.is_some() {
                panes.push(Pane::new("checks", "Setup checks", Icon::Device, Place::Right).size(size::DEVICE_INSPECTOR));
                panes.push(Pane::new("setup-log", "Setup log", Icon::Console, Place::Foot).size(size::DEVICE_OUTPUT));
            } else if app.devices.has_machine() {
                panes.push(Pane::new("connect", "Connection", Icon::Link, Place::Right).size(size::DEVICE_INSPECTOR));
            }
        } else {
            if performance {
                panes.push(Pane::new("last", "Last picture", Icon::Play, Place::Right).size(size::DEVICE_INSPECTOR));
                panes.push(Pane::new("memory", "Memory", Icon::Device, Place::Below).size(size::DIALOG_REPORT));
            }
            let place = if performance { Place::Below } else { Place::Right };
            let extent = if performance { size::DIALOG_REPORT } else { size::DEVICE_INSPECTOR };
            // Nothing to list, no pane: it comes with the first game there.
            let of = app.devices.shown();
            if of.is_some_and(|d| holds::to_show(app, d)) {
                panes.push(Pane::new("running", "Contents", Icon::Play, place).size(extent));
            }
            if of.is_some_and(|d| !app.devices.board.crashes(&d.id).is_empty()) {
                panes.push(Pane::new("crashes", "Crashes", Icon::Warning, place).size(extent));
            }
        }
        if !adding && app.devices.shown().is_some_and(|d| self.watching(app, d) || performance || app.devices.board.live(&d.id).is_some()) {
            let height = if performance { size::DEVICE_LOG } else { size::DEVICE_GAME_LOG };
            panes.push(Pane::new("game-log", "Game log", Icon::Console, Place::Foot).size(height));
        }
        if !adding && app.devices.shown().is_some_and(|d| app.devices.board.run(&d.id).is_some()) {
            panes.push(Pane::new("run-log", "Play log", Icon::Console, Place::Foot).size(size::DEVICE_LOG));
        }
        if app.device_build.state != State::Idle || (!adding && self.command_available(app)) {
            panes.push(Pane::new("log", "Command log", Icon::Console, Place::Foot));
        }
        panes
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some("devices"),
            Place::Right if self.adding => Some("checks"),
            Place::Foot if self.adding => Some("setup-log"),
            Place::Right => Some("running"),
            Place::Foot => Some("game-log"),
            Place::Below => Some("memory"),
        }
    }

    fn pane_title(&self, _: &App, id: &str) -> Option<String> {
        (id == "running").then(|| "What is on it".to_owned())
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        let hub = &app.devices;
        match id {
            "crashes" => hub.shown().map(|d| hub.board.crashes(&d.id).len()).filter(|n| *n > 0).map(|n| n.to_string()),
            "log" => app.device_build.busy().then(|| told::clock(app.device_build.elapsed_s() as f32)),
            _ => None,
        }
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.turn(cx);
        self.keys(cx);
        let area = Area::here(cx.ui, cx.room);
        match id {
            "devices" => self.list_pane(cx),
            "last" => self.last_picture(cx),
            "memory" => area.scroll(cx.ui, "##device-memory-panel", |column| { column.put(|_| self.memory_panel(cx)); }),
            "checks" => area.scroll(cx.ui, "##setup-checks", |column| { column.put(|_| self.checks(cx)); }),
            "connect" => area.scroll(cx.ui, "##device-connect", |column| { column.put(|_| setup::connect(cx.ui)); }),
            "setup-log" => self.setup_log(cx),
            "running" => self.contents(cx),
            "game-log" => self.log_of_game(cx),
            "run-log" => self.log_of_run(cx),
            "crashes" => self.crashes_pane(cx),
            _ => self.log_pane(cx),
        }
    }

    fn bars(&self, app: &App) -> Bars {
        let readings = !self.adding && app.devices.shown().is_some_and(|d| self.has_readings(app, d));
        Bars { tools: self.adding || app.devices.adds || readings || app.device_build.busy(), strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        self.turn(cx);
        if self.adding {
            self.setup_tools(cx);
            return;
        }
        if let Some(device) = cx.app.devices.shown().cloned().filter(|d| !self.adding && self.has_readings(cx.app, d)) {
            self.watch_tools(cx, &device);
            return;
        }
        self.command_stop(cx);
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        interact::panel(cx.ui, interact::Panel::Page);
        self.turn(cx);
        self.keys(cx);
        let shown = cx.app.devices.shown().cloned();
        let area = Area::here(cx.ui, cx.room);
        match shown {
            _ if self.adding => area.scroll(cx.ui, "##device-setup", |column| { column.put(|_| self.setup_page(cx)); }),
            Some(device) if self.performance(cx.app, &device) => self.performance_page(cx, &device),
            Some(device) if self.watching(cx.app, &device) => self.watch_pane(cx),
            Some(device) => area.scroll(cx.ui, "##device-front", |column| { column.put(|_| self.front(cx, &device)); }),
            None => self.nothing(cx),
        }
    }

    fn status(&self, app: &App) -> Status {
        let hub = &app.devices;
        let team_hint = hub.board.set_up.as_ref()
            .filter(|setup| setup.next() == Some(crate::devices::Need::Signing))
            .and_then(|setup| self.details.team_count(setup.kind))
            .filter(|count| (1..10).contains(count))
            .map(|count| {
                let n = 10 - count;
                let unit = if n == 1 { "character" } else { "characters" };
                format!("Enter {n} more {unit} to complete the team ID.")
            });
        let hint = match hub.shown() {
            _ if !hub.has_machine() => "Use the desktop app to connect a device.".to_owned(),
            _ if self.adding && hub.board.set_up.is_some() =>
                team_hint.unwrap_or_else(|| "Checks update as you complete each step.".to_owned()),
            _ if self.adding || hub.shown().is_none() => "Choose a device to start setup. R searches again.".to_owned(),
            Some(d) if self.performance(app, d) && hub.board.live(&d.id).is_some_and(|l| l.paused && l.steps_off.is_none()) => "K resumes the game. Full stop advances one tick.".into(),
            Some(d) if self.performance(app, d) => "Choose a second to see its log lines. Esc follows the latest reading. V returns to Game.".into(),
            Some(d) if hub.under_way(&d.id).is_some() => "It goes on when you leave the page. S stops it".to_owned(),
            Some(d) if hub.board.live(&d.id).is_some() => "Play latest builds and sends changes, then starts the game again.".into(),
            Some(_) if self.setting_up(app).is_some() => "Each step ticks itself off when it is done.".to_owned(),
            Some(d) if hub.play_off(d).is_none() && hub.unlinked(&d.id) => format!("P links {} and plays on it", d.name),
            Some(d) if hub.play_off(d).is_none() => format!("P plays on {}", d.name),
            _ => "A adds a device, R looks again".to_owned(),
        };
        let mut cells = Vec::new();
        if app.device_build.state != State::Idle {
            cells.push(Cell { id: "job", words: log::told(&app.device_build), does: "The last command of Details. A press shows what it said", acts: true });
        }
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "job" {
            cx.show_pane("log");
        }
    }
}

/// What is played on a device now, in words.
fn plays(cx: &mut Cx<'_, '_>, kind: Kind, play: &Play) -> String {
    match play {
        Play::Game if kind == Kind::Xbox => "The game from its own start. An Xbox takes the game as a whole, and no level by itself".to_owned(),
        Play::Tag(_) => "Shows what is open in the game that runs there".to_owned(),
        Play::Front => {
            let map = cx.app.session.map_name().map(|m| cx.app.name_of_map(m)).unwrap_or_default();
            let as_what = cx.studio.played_as(cx.app);
            if as_what.is_empty() { map } else { format!("{map}, {as_what}") }
        }
        Play::Game => "The game from its own start. Open a level to play that".to_owned(),
    }
}
