//! Bots and training (docs/apps/studio/design/training.md): a clanker's
//! training as it goes. The document ([`train`]) is what the run is doing,
//! the plot of what its steps came to, and the steps themselves; round it
//! are the runs and the clankers kept ([`runs`]), what the next run is asked
//! to be ([`setup`]), the numbers a step came to ([`values`]) and two
//! clankers against each other ([`versus`]).
//!
//! Two more views share the page: matches of the game's own bots on the open
//! level ([`matches`]), and its superbounces tried one by one ([`proving`]).
//!
//! What it shows and does is the app's (`app::training`), which `train.*`
//! works on too. Drawing it starts nothing: a round is played after Start,
//! Go on or Play them, and never by opening the page.

mod matches;
mod proving;
mod runs;
mod setup;
#[cfg(test)]
mod tests;
mod train;
mod values;
mod versus;

use dear_imgui_rs::{Key, Ui};
use sim_bench::clanker::{Move, Player};
use sim_bench::config::{GameType, Skill};

use super::model::free;
use crate::app::shell::{LinkPage, Page};
use crate::app::training::{KEPT, State, Training as Kept, TrainingAction, View, act};
use crate::app::{Action, App};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::drag::{self, Carried, Cargo};
use crate::ui::kit::touch::Touch;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::size;
use crate::ui::kit::{bar, tabs};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};
use crate::ui::interact;

const PLAYERS: &str = "training-players";

fn drag_player(ui: &Ui, on: &Touch, id: &str, name: &str) {
    drag::carry(ui, on, || Carried {
        what: Cargo::Entry { of: PLAYERS.into(), key: id.into() },
        name: name.into(),
        icon: Icon::Bot,
        picture: None,
        count: 1,
    });
}

fn drop_player(ui: &Ui) -> Option<String> {
    let hit = drag::land(ui, ui.item_rect_min(), ui.item_rect_max(), |item| {
        matches!(&item.what, Cargo::Entry { of, .. } if of == PLAYERS)
            .then(|| Ok(format!("Choose {} for this side", item.name)))
    })?;
    match hit.what {
        Cargo::Entry { key, .. } => Some(key),
        _ => None,
    }
}

const ROUNDS: &str = "##training-rounds";
const SEATS: &str = "##training-seats";

/// A key of the screen and what it does. Its tools name the same ones.
const KEYS: [(Key, Does); 10] = [
    (Key::P, Does::Go),
    (Key::X, Does::Stop),
    (Key::N, Does::New),
    (Key::W, Does::Watch),
    (Key::K, Does::Save),
    (Key::C, Does::Compare),
    (Key::B, Does::Test),
    (Key::Y, Does::Undo),
    (Key::G, Does::Seat),
    (Key::Escape, Does::Latest),
];

/// The keys of the other two views.
const MATCH_KEYS: [(Key, Does); 3] = [(Key::P, Does::Go), (Key::X, Does::Stop), (Key::W, Does::Watch)];
const SPOT_KEYS: [(Key, Does); 3] = [(Key::P, Does::Go), (Key::X, Does::Stop), (Key::K, Does::Save)];

/// The views, in the order of [`View::ALL`].
const VIEWS: [(&str, &str); 3] = [
    ("Training", "A bot learns, step by step"),
    ("Playtest", "The game's own bots play matches on the open level"),
    ("Superbounce", "Spartans try the level's superbounces one by one"),
];

/// Something the screen does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    /// Pause it, or let it go on.
    Go,
    Stop,
    New,
    Watch,
    Save,
    Compare,
    Test,
    Undo,
    Seat,
    /// Look at the newest step again.
    Latest,
}

#[derive(Default)]
pub(in crate::ui) struct Training {
    train: train::Steps,
    runs: runs::Runs,
    setup: setup::Sheet,
    values: values::Values,
    versus: versus::Pair,
    matches: matches::Matches,
    /// Reveal Numbers once when a run gets its first result or a step is picked.
    shown: Option<(String, Option<u32>)>,
    /// Open the list of seats when its tool is next drawn.
    seats: bool,
}

/// What the page's first tool does as things stand.
struct Next {
    icon: Icon,
    name: &'static str,
    does: &'static str,
    action: TrainingAction,
    off: Option<String>,
}

fn next(app: &App) -> Next {
    let training = &app.training;
    let over = training.open.as_ref().is_none_or(|o| o.run.over() && o.run.doing.is_none());
    if training.state.active() {
        let does = "Stops the rounds under way. The step goes on where it was left";
        return Next { icon: Icon::Pause, name: "Pause", does, action: TrainingAction::Pause, off: None };
    }
    if training.open.is_some() && !over {
        let off = two_play(training).then(|| "Stop the test match first".to_owned());
        return Next { icon: Icon::Play, name: "Go on", does: "Plays on from where the run was left", action: TrainingAction::Resume, off };
    }
    Next { icon: Icon::Play, name: "Start", does: "Starts a run of what Setup asks for", action: TrainingAction::Start, off: app.training_off() }
}

fn two_play(training: &Kept) -> bool {
    training.versus.as_ref().is_some_and(|v| v.state.active())
}

/// Reward, as the page writes it: against even, so with its sign.
fn paid(v: f64) -> String {
    format!("{v:+.2}")
}

/// A share of 1 as a part of 100.
fn percent(v: f64) -> String {
    format!("{:.0}%", v * 100.0)
}

/// A number of a clanker, with the digits its range needs.
fn number(m: &Move, v: f64) -> String {
    let digits = if m.whole { 0 } else if m.max <= 0.2 { 3 } else { 2 };
    format!("{v:.digits$}")
}

/// A measure of a round ([`sim_bench::clanker::REWARDS`]), a bot.
fn measure(key: &str, v: f64) -> String {
    match key {
        "win" | "accuracy" => percent(v),
        "objective_ticks" => format!("{:.0} s", v / 30.0),
        "stuck_s" => format!("{v:.1} s"),
        _ => format!("{v:.1}"),
    }
}

/// A game type as the game calls it.
fn game_name(name: &str) -> &'static str {
    match GameType::parse(name) {
        Ok(GameType::Oddball) => "Oddball",
        Ok(GameType::Juggernaut) => "Juggernaut",
        Ok(GameType::King) => "King of the Hill",
        Ok(GameType::Ctf) => "Capture the Flag",
        Ok(GameType::Assault) => "Assault",
        Ok(GameType::Territories) => "Territories",
        _ => "Slayer",
    }
}

const SKILLS: [Skill; 4] = [Skill::Easy, Skill::Normal, Skill::Heroic, Skill::Legendary];

/// Everyone who can play: the game's own bots, then the clankers kept. The
/// word `App::training_player` knows each by, and its name.
fn players(training: &Kept) -> Vec<(String, String)> {
    let skills = SKILLS.map(|s| (s.name().to_owned(), Player::of(s).name));
    skills.into_iter().chain(training.models().iter().map(|m| (m.id.clone(), m.name.clone()))).collect()
}

/// Where `player` is in [`players`]; past the end when it is none of them.
fn place(all: &[(String, String)], player: &Player) -> usize {
    let word = match &player.model {
        Some(id) => Some(id.as_str()),
        None if player.params == Default::default() => Some(player.skill.as_str()),
        None => None,
    };
    word.and_then(|w| all.iter().position(|(id, _)| id == w)).unwrap_or(all.len())
}

/// The rows of how many of `model` to seat in the game that runs.
fn seat_rows(ui: &Ui, app: &App, model: &str, actions: &mut Vec<Action>) {
    let off = app.training_play_off();
    for (id, words, count) in [("seat-1", "One of it", 1), ("seat-2", "Two of it", 2), ("seat-4", "Four of it", 4)] {
        let row = MenuRow::new(id, words).does("Seats it beside who is playing, on the team that has fewer").icon(Icon::Bot).off(off);
        if row.show(ui) {
            actions.push(act(TrainingAction::Play { model: model.to_owned(), count, team: None }));
        }
    }
}

impl Training {
    fn run(&mut self, cx: &mut Cx<'_, '_>, does: Does) {
        let refused = match (cx.app.training.view, does) {
            (View::Train, _) => return self.train_does(cx, does),
            (View::Playtest, Does::Go) => matches::run(cx.app).map(str::to_owned),
            (View::Playtest, Does::Stop) => matches::stop(cx.app).map(str::to_owned),
            (View::Playtest, _) => matches::to_world(cx.app).map(str::to_owned),
            (View::Superbounce, Does::Go) => proving::run(cx.app),
            (View::Superbounce, Does::Stop) => proving::stop(cx.app),
            (View::Superbounce, _) => proving::save(cx.app),
        };
        if let Some(why) = refused {
            cx.app.info(why);
        }
    }

    fn train_does(&mut self, cx: &mut Cx<'_, '_>, does: Does) {
        let app = &*cx.app;
        let refused = match does {
            Does::Go => {
                let next = next(app);
                if next.off.is_none() {
                    cx.actions.push(act(next.action));
                }
                next.off
            }
            Does::Stop => match stop_off(app) {
                None => {
                    cx.actions.push(act(TrainingAction::Stop));
                    None
                }
                off => off.map(str::to_owned),
            },
            Does::New => {
                let off = app.training_off();
                if off.is_none() {
                    cx.actions.push(act(TrainingAction::Start));
                }
                off
            }
            Does::Watch => {
                let rounds = rounds(app);
                match rounds.first() {
                    Some((step, round)) => {
                        cx.actions.push(act(TrainingAction::Watch { step: *step, round: round.clone() }));
                        None
                    }
                    None => Some(NO_ROUND.to_owned()),
                }
            }
            Does::Save => {
                if let Some(step) = app.training.shown() {
                    cx.actions.push(act(TrainingAction::Step(Some(step.n))));
                    self.values.focus_name();
                    cx.show_pane("values");
                    None
                } else {
                    Some("Finish a step before keeping its bot".into())
                }
            }
            Does::Compare => {
                self.versus.sync(&app.training);
                if let Some(step) = app.training.shown() {
                    self.versus.choose_step(step.n);
                }
                cx.show_pane("compare");
                None
            }
            Does::Test => {
                cx.show_pane("compare");
                self.versus.play(cx);
                None
            }
            Does::Undo => {
                cx.actions.push(act(TrainingAction::Undo));
                None
            }
            Does::Seat => {
                self.seats = true;
                None
            }
            Does::Latest => {
                cx.actions.push(act(TrainingAction::Step(None)));
                None
            }
        };
        if let Some(why) = refused {
            cx.app.info(why);
        }
    }

    fn keys(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let io = ui.io();
        if !cx.focused || !free(ui) || io.key_ctrl() || io.key_super() || io.key_alt() {
            return;
        }
        let keys: &[(Key, Does)] = match cx.app.training.view {
            View::Train => &KEYS,
            View::Playtest => &MATCH_KEYS,
            View::Superbounce => &SPOT_KEYS,
        };
        for (key, does) in keys {
            if ui.is_key_pressed_with_repeat(*key, false) {
                self.run(cx, *does);
            }
        }
    }

    fn verbs(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut asked = None;
        let next = next(cx.app);
        if Tool::new("training-go", next.icon, next.name, next.does).key(Bound::Own("P")).off(next.off.as_deref()).show(ui) {
            asked = Some(Does::Go);
        }
        bar::next(ui);
        let does = "Ends the run at its last finished step and drops what the next had played";
        if Tool::new("training-stop", Icon::Stop, "Stop", does).key(Bound::Own("X")).off(stop_off(cx.app)).show(ui) {
            asked = Some(Does::Stop);
        }
        bar::next(ui);
        let off = cx.app.training_off();
        if Tool::new("training-new", Icon::New, "New run", "Starts another run of what Setup asks for").key(Bound::Own("N")).off(off.as_deref()).show(ui) {
            asked = Some(Does::New);
        }
        bar::gap(ui);
        self.watch_tool(cx);
        bar::next(ui);
        if Tool::new("training-save", Icon::Save, "Keep this bot", "Name the bot after this step in Numbers").key(Bound::Own("K")).off(step_off(cx.app)).show(ui) {
            asked = Some(Does::Save);
        }
        bar::gap(ui);
        if Tool::new("training-compare", Icon::Players, "Test match", "Choose this step for a test match without starting it").key(Bound::Own("C")).show(ui) {
            asked = Some(Does::Compare);
        }
        bar::next(ui);
        self.seat_tool(cx);
        bar::next(ui);
        let undo = cx.app.training.undo_name();
        if Tool::new("training-undo", Icon::Undo, "Undo", undo.unwrap_or("Undo a change to Setup or Keep"))
            .key(Bound::Own("Y")).off(undo.is_none().then_some("Nothing to undo in Training")).show(ui)
        {
            asked = Some(Does::Undo);
        }
        if let Some(does) = asked {
            self.run(cx, does);
        }
    }

    fn watch_tool(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let off = step_off(cx.app);
        let watch = Button::new("training-watch", "Watch a round…", "Choose a round from this step to watch in the World")
            .icon(Icon::Film).key(Bound::Own("W")).off(off);
        if bar::centred(ui, size::button(), || watch.show(ui)) {
            menu::open_below(ui, ROUNDS, false);
        }
        let Some(_list) = menu::popup(ui, ROUNDS) else { return };
        let rounds = rounds(cx.app);
        menu::group(ui, if rounds.is_empty() { "None was kept" } else { "Rounds of the step's best try" });
        for (n, (step, round)) in rounds.iter().enumerate() {
            let (map, more) = round_words(cx.app, round);
            if MenuRow::new(&format!("round-{n}"), &map).does(&more).icon(Icon::Film).show(ui) {
                cx.actions.push(act(TrainingAction::Watch { step: *step, round: round.clone() }));
            }
        }
    }

    fn seat_tool(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let model = self.runs.picked(cx.app).map(|m| (m.id.clone(), m.name.clone()));
        let off = model.is_none().then_some("Keep a bot first");
        let does = "Seats the selected bot in the running game";
        let pressed = Tool::new("training-seat", Icon::Bot, "Put in a game", does).key(Bound::Own("G")).off(off).more().show(ui);
        if pressed || (std::mem::take(&mut self.seats) && off.is_none()) {
            menu::open_below(ui, SEATS, false);
        }
        let Some((id, name)) = model else { return };
        if let Some(_list) = menu::popup(ui, SEATS) {
            menu::group(ui, &name);
            seat_rows(ui, cx.app, &id, cx.actions);
        }
    }
}

const NO_ROUND: &str = "No round was kept for this step";

fn stop_off(app: &App) -> Option<&'static str> {
    let training = &app.training;
    (!training.state.active() && training.state != State::Paused).then_some("Nothing is training")
}

fn step_off(app: &App) -> Option<&'static str> {
    app.training.shown().is_none().then_some("No step is finished yet")
}

/// The rounds of the step shown that can be watched: its number, and each
/// one's folder.
fn rounds(app: &App) -> Vec<(u32, String)> {
    let Some(n) = app.training.shown().map(|s| s.n) else { return Vec::new() };
    app.training.rounds(n).into_iter().take(KEPT).map(|(id, _)| (n, id)).collect()
}

/// A round's folder in words: its map, and the seed and the side it was.
fn round_words(app: &App, round: &str) -> (String, String) {
    let key = sim_bench::tune::pair_key(round);
    let map = app.training.open.as_ref().and_then(|o| o.run.setup.maps.iter().find(|m| key.contains(m.as_str())));
    let map = map.map_or_else(|| "Round".to_owned(), |m| app.training_map_name(m));
    let seed = key.rsplit("-s").next().unwrap_or_default();
    let side = if round.ends_with("-swapped") { ", from the other side" } else { "" };
    (map, format!("Seed {seed}{side}"))
}

impl Screen for Training {
    fn id(&self) -> &'static str {
        "training"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Training)
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        match app.training.view {
            View::Train => vec![
                Pane::new("runs", "Runs", Icon::Graph, Place::Left),
                Pane::new("values", "Numbers", Icon::Curve, Place::Right).size(size::TRAINING_NUMBERS),
                Pane::new("setup", "Setup", Icon::Settings, Place::Right).size(size::TRAINING_NUMBERS),
                Pane::new("compare", "Compare", Icon::Players, Place::Foot).size(size::TRAINING_MATCH),
            ],
            View::Playtest => vec![Pane::new("matches", "Setup", Icon::Settings, Place::Right).size(size::EMPTY_WIDTH)],
            View::Superbounce => vec![
                Pane::new("spots", "Setup", Icon::Settings, Place::Right).size(size::EMPTY_WIDTH),
                Pane::new("spartans", "Spartans", Icon::Players, Place::Right).size(size::EMPTY_WIDTH),
            ],
        }
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some("runs"),
            Place::Right => Some("setup"),
            Place::Foot => Some("compare"),
            Place::Below => None,
        }
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        match id {
            "compare" => two_play(&app.training).then(|| "playing".to_owned()),
            "spartans" => (!app.sim.spartans.is_empty()).then(|| app.sim.spartans.len().to_string()),
            _ => None,
        }
    }

    fn pane_title(&self, _app: &App, id: &str) -> Option<String> {
        (id == "compare").then(|| "Test match".into())
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        cx.app.training.read();
        self.keys(cx);
        match id {
            "runs" => self.runs.draw(cx),
            "setup" => self.setup.draw(cx),
            "values" => {
                if self.values.draw(cx) {
                    self.runs.pick(None);
                }
            }
            "compare" => self.versus.draw(cx),
            "matches" => matches::setup(cx),
            "spots" => proving::setup(cx),
            "spartans" => proving::spartans(cx),
            _ => {}
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut to = None;
        bar::tools(ui, "training-more", cx.room[0], tabs::switch_width(ui, &VIEWS), |end, _| match end {
            bar::End::Left => match cx.app.training.view {
                View::Train => self.verbs(cx),
                View::Playtest => matches::tools(cx),
                View::Superbounce => proving::tools(cx),
            },
            bar::End::Right => to = tabs::switch(ui, "training-view", &VIEWS, cx.app.training.view as usize),
        });
        if let Some(n) = to {
            cx.app.training.view = View::ALL[n];
        }
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        interact::panel(cx.ui, interact::Panel::Page);
        cx.app.training.read();
        self.keys(cx);
        match cx.app.training.view {
            View::Train => {
                if cx.app.training.open.is_none() {
                    self.setup.start(cx);
                } else {
                    self.train.draw(cx);
                }
                if let Some((n, does)) = self.train.action.take() {
                    // A row menu can be opened on an unselected step.
                    cx.app.training.step = Some(n);
                    self.train_does(cx, does);
                }
                let t = &cx.app.training;
                let shown = t.open.as_ref().filter(|o| !o.run.steps.is_empty()).map(|o| (o.id.clone(), t.step));
                if shown != self.shown {
                    self.shown = shown;
                    if self.shown.is_some() {
                        cx.show_pane("values");
                    } else {
                        cx.show_pane("setup");
                    }
                }
            }
            View::Playtest => self.matches.draw(cx),
            View::Superbounce => proving::draw(cx),
        }
    }

    fn status(&self, app: &App) -> Status {
        let training = &app.training;
        let hint = match training.view {
            View::Train => "",
            View::Playtest => "P plays the matches Setup asks for. W shows their marks in the World.",
            View::Superbounce => "P has Spartans try the spots. Press a spot to look at it, Space to fly the best again.",
        };
        if !hint.is_empty() {
            return Status { hint: hint.into(), cells: Vec::new() };
        }
        let mut cells = Vec::new();
        if let Some(open) = &training.open {
            cells.push(Cell { id: "run", words: open.run.name.clone(), does: "The run that is open. Press to see its folder", acts: true });
        }
        if let Some((step, run)) = training.shown().zip(training.open.as_ref()) {
            cells.push(Cell { id: "step", words: format!("Step {} of {}", step.n, run.run.setup.steps), does: "The step looked at. Press to follow the newest", acts: true });
        }
        if training.state == State::Done {
            cells.push(Cell { id: "complete", words: "Training complete".into(), does: "The run finished its planned steps", acts: false });
        }
        if let Some(pace) = training.rounds_an_hour() {
            cells.push(Cell { id: "pace", words: format!("{pace:.0} rounds an hour"), does: "How fast this session's rounds went", acts: false });
        }
        let hint = match (&training.state, training.shown()) {
            (State::Idle, _) if two_play(training) => "B stops the test match.",
            (State::Idle, _) => "P starts training. B plays a test match without training.",
            (_, None) => "The first step shows here once all of its rounds have ended.",
            _ => "Pick a step to test its bot. W shows a round from the best try. K keeps the bot after this step.",
        };
        Status { hint: hint.into(), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "run" => {
                if let Some(open) = &cx.app.training.open {
                    cx.actions.push(Action::RevealPath(open.dir.display().to_string()));
                }
            }
            "step" => cx.actions.push(act(TrainingAction::Step(None))),
            _ => {}
        }
    }
}
