//! What the next run is asked to be: where it plays, who learns against
//! whom, what is rewarded, which numbers may change and how much is played.
//! A row that is not what a new run starts with is marked, and its mark puts
//! it back. The run in hand keeps what it was started with.

use dear_imgui_rs::Ui;
use sim_bench::clanker::{self, MAX_BOTS, MAX_MAPS, MAX_MINUTES, MAX_ROUNDS, MAX_STEPS, MAX_TRIES, MAX_WEIGHT, MOVES, Part, Player, REWARDS, Setup, Side};

use super::{game_name, place, players};
use crate::app::{Action, App};
use crate::app::shell::Dest;
use crate::app::frame::plural;
use crate::app::training::{MAX_PARALLEL, TrainingAction, act};
use crate::ui::kit::button::toggle;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Change, Combo, Number, TextField, search};
use crate::ui::kit::form::{Property, RowHit};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::screens::parts::{opens, row, words_in};
use crate::ui::shell::Cx;

/// The pane's width from which a row has its value beside its name.
const WIDE: f32 = 560.0;
/// The list of maps: its width, and the rows seen at once.
const MAPS_W: f32 = 260.0;
const MAPS_ROWS: usize = 14;

const SIDES: [(Side, &str); 3] = [(Side::Both, "Both in turn"), (Side::Red, "Red"), (Side::Blue, "Blue")];

pub(super) struct Sheet {
    open: [bool; 5],
    /// What the list of maps is searched for.
    find: String,
    choose_maps: bool,
}

impl Default for Sheet {
    fn default() -> Self {
        Self { open: [true, true, true, false, true], find: String::new(), choose_maps: false }
    }
}

/// A number of the form.
struct Field<'a> {
    id: &'a str,
    tip: Tip<'a>,
    value: f64,
    /// What a new run starts with.
    base: f64,
    ends: [f64; 2],
    step: f32,
    digits: usize,
    /// It shows how far it goes between its ends.
    filled: bool,
}

impl Field<'_> {
    /// Its row: the value it was given.
    fn show(&self, ui: &Ui, wide: bool) -> Option<f64> {
        let digits = self.digits;
        let words = |v: f64| format!("{v:.digits$}");
        let change = if words(self.value) == words(self.base) { Change::None } else { Change::Everywhere };
        let (now, was) = (words(self.value), words(self.base));
        let property = Property { id: self.id, tip: self.tip, change, was: &was, value: &now, ..Property::default() };
        let field = format!("{}-value", self.id);
        let mut to = None;
        let hit = row(ui, wide, &property, |w| {
            let mut value = self.value as f32;
            let mut number = Number::new(&field, self.tip, w).step(self.step, digits).change(change);
            if self.filled {
                number = number.ends(self.ends.map(|v| v as f32));
            }
            if number.show(ui, &mut value) {
                to = Some(f64::from(value));
            }
        });
        let to = to.or(hit.reset.then_some(self.base)).or_else(|| hit.copied?.parse().ok())?;
        // As many digits as it shows, so what is kept is what was read.
        let round = 10f64.powi(digits as i32);
        Some((to.clamp(self.ends[0], self.ends[1]) * round).round() / round)
    }
}

/// A whole number of a form, from 1.
pub(super) fn whole(ui: &Ui, wide: bool, id: &str, tip: Tip<'_>, value: &mut u32, base: u32, most: u32) {
    let note = format!("1 to {most}");
    let field = Field { id, tip: tip.note(&note), value: f64::from(*value), base: f64::from(base), ends: [1.0, f64::from(most)], step: 1.0, digits: 0, filled: true };
    if let Some(v) = field.show(ui, wide) {
        *value = v as u32;
    }
}

/// A choice of a form: the place of the one taken.
pub(super) fn choice(ui: &Ui, wide: bool, id: &str, tip: Tip<'_>, words: &[&str], on: usize, base: usize, other: &str) -> Option<usize> {
    let change = if on == base { Change::None } else { Change::Everywhere };
    let now = words.get(on).copied().unwrap_or(other);
    let property = Property { id, tip, change, was: words.get(base).copied().unwrap_or(""), value: now, ..Property::default() };
    let field = format!("{id}-value");
    let mut to = None;
    let hit: RowHit = row(ui, wide, &property, |w| to = Combo::new(&field, tip, now, w).change(change).choose(ui, words, on));
    to.or(hit.reset.then_some(base)).or_else(|| words.iter().position(|w| Some(*w) == hit.copied.as_deref()))
}

/// The maps in a line: the one, or how many.
fn maps_said(app: &App, setup: &Setup) -> String {
    match setup.maps.as_slice() {
        [] => "None".into(),
        [one] => app.training_map_name(one),
        more => format!("{} maps", more.len()),
    }
}

impl Sheet {
    /// Opening a page never starts a run. Offer the next action on the
    /// document itself, using the same map picker and draft as Setup.
    pub(super) fn start(&mut self, cx: &mut Cx<'_, '_>) {
        let training = &cx.app.training;
        let show = |title: &str, hint: &str, action: (&str, &str)| feedback::empty(cx.ui, "training-none", Icon::Bot, title, hint, Some(action), cx.room);
        if super::two_play(training) {
            if show("Test match in progress", "Training can start when the match ends.", ("Show test match", "Show the results or stop the match")) {
                cx.show_pane("compare");
            }
        } else if !training.runs().is_empty() {
            if show("Review a run", "Compare the steps or keep a bot to play against.", ("Open the last run", "Open without resuming training")) {
                cx.actions.push(act(TrainingAction::Open("last".into())));
            }
        } else if training.form.maps.is_empty() {
            if cx.app.training_maps().is_empty() {
                if show("Train a bot", "Training needs a Halo 2 multiplayer level.", ("Open Games", "Choose a disc or folder with multiplayer levels")) {
                    cx.actions.push(Action::Go(Dest::Key("games".into())));
                }
            } else if show("Train a bot", "Try different tactics and see which ones win more rounds.", ("Choose maps…", "Pick the multiplayer levels for this run")) {
                self.open[0] = true;
                self.find.clear();
                self.choose_maps = true;
                cx.show_pane("setup");
            }
        } else if cx.app.training_off().is_none() {
            let setup = &training.form;
            let hint = format!("{} · {} · {} per step", game_name(&setup.game_type), maps_said(cx.app, setup), plural(setup.rounds_a_step(), "round", "rounds"));
            if show("Train a bot", &hint, ("Start training", "Play the rounds in Setup")) {
                cx.actions.push(act(TrainingAction::Start));
            }
        } else if show("Train a bot", "Check the settings before you start.", ("Review setup", "Show the settings for the next run")) {
            cx.show_pane("setup");
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let wide = cx.room[0] >= WIDE;
        let app = &*cx.app;
        let before = &app.training.form;
        let (mut form, base) = (before.clone(), Setup::default());
        let (mut name, mut parallel) = (app.training.name.clone(), app.training.parallel);
        scroll(ui, "##training-setup", cx.room, || {
            if self.choose_maps {
                ui.set_scroll_y(0.0);
            }
            ready(ui, app, cx.room[0]);
            if opens(ui, "training-where", "Match", "", &mut self.open[0]) {
                let tip = Tip::new("Name", "What the run is called. Empty, it is named for who learns and where");
                row(ui, wide, &Property { id: "training-name", tip, ..Property::default() }, |w| {
                    TextField::new("training-name-value", tip, "Automatic", w).show(ui, &mut name);
                });
                self.maps(ui, wide, app, &mut form);
                let types: Vec<_> = clanker::game_types().collect();
                let words: Vec<&str> = types.iter().map(|t| game_name(t.name())).collect();
                let at = |name: &str| types.iter().position(|t| t.name() == name).unwrap_or(types.len());
                let tip = Tip::new("Game type", "What the rounds are played as, always in two teams");
                if let Some(n) = choice(ui, wide, "training-type", tip, &words, at(&form.game_type), at(&base.game_type), &form.game_type) {
                    form.game_type = types[n].name().into();
                }
                let tip = Tip::new("Minutes", "How long a round lasts at most, in the game's own time");
                whole(ui, wide, "training-minutes", tip, &mut form.minutes, base.minutes, MAX_MINUTES);
                let tip = Tip::new("Bots per side", "How many copies of each bot play on its team");
                whole(ui, wide, "training-bots", tip, &mut form.bots, base.bots, MAX_BOTS);
            }
            if opens(ui, "training-who", "Who plays", "", &mut self.open[1]) {
                who(ui, wide, app, &mut form, &base);
            }
            let weighed = REWARDS.iter().filter(|r| form.weight(r.key) != 0.0).count();
            if opens(ui, "training-rewards", "Rewards", &weighed.to_string(), &mut self.open[2]) {
                rewards(ui, wide, &mut form, &base);
            }
            if opens(ui, "training-moves", "What may change", &format!("{} of {}", form.moves.len(), MOVES.len()), &mut self.open[3]) {
                moves(ui, wide, &mut form, &base);
            }
            if opens(ui, "training-much", "Run length", "", &mut self.open[4]) {
                let tip = Tip::new("Tries", "How many ways of playing a step tries beside the clanker as it is");
                whole(ui, wide, "training-tries", tip, &mut form.tries, base.tries, MAX_TRIES);
                let tip = Tip::new("Rounds", "How many rounds each try plays a map, from each side that learns");
                whole(ui, wide, "training-rounds", tip, &mut form.rounds, base.rounds, MAX_ROUNDS);
                let tip = Tip::new("Steps", "The run stops by itself after this many");
                whole(ui, wide, "training-steps-asked", tip, &mut form.steps, base.steps, MAX_STEPS);
                at_once(ui, wide, app, &mut parallel);
                words_in(ui, &how_much(app, &form));
            }
        });
        if name != app.training.name {
            cx.actions.push(act(TrainingAction::Name(name)));
        }
        if parallel != app.training.parallel {
            cx.actions.push(act(TrainingAction::Parallel(parallel)));
        }
        if form != *before {
            cx.actions.push(act(TrainingAction::Form(Box::new(form))));
        }
    }

    /// The maps it plays, picked in a list that stays open.
    fn maps(&mut self, ui: &Ui, wide: bool, app: &App, form: &mut Setup) {
        let said = maps_said(app, form);
        let tip = Tip::new("Maps", "Where the rounds are played. Every try plays all of them");
        let none = Property { id: "training-maps", tip, value: &said, ..Property::default() };
        row(ui, wide, &none, |w| {
            Combo::new("training-maps-value", tip, &said, w).open(std::mem::take(&mut self.choose_maps)).list(ui, || {
                let all = app.training_maps();
                search(ui, "training-maps-find", Tip::new("Find a map", "Shows only the maps with these words"), "Find a map", &mut self.find, MAPS_W);
                let typed = self.find.trim().to_lowercase();
                let found: Vec<_> = all.iter().filter(|(_, name)| name.to_lowercase().contains(&typed)).collect();
                scroll(ui, "##training-maps-list", [MAPS_W, found.len().clamp(1, MAPS_ROWS) as f32 * size::dialog_row()], || {
                    if found.is_empty() {
                        menu::group(ui, if all.is_empty() { "The open source has no multiplayer map" } else { "No map by that name" });
                    }
                    for (stem, name) in found {
                        let on = form.maps.iter().position(|m| m.eq_ignore_ascii_case(stem));
                        let full = (on.is_none() && form.maps.len() >= MAX_MAPS).then_some("A run plays 12 maps at most");
                        // A tick box keeps the list open where a row closes it.
                        let mut ticked = on.is_some();
                        let tip = Tip::new(name, "Plays the rounds here");
                        if crate::ui::kit::button::check(ui, &format!("training-map-{stem}"), &tip, &mut ticked, false, full) {
                            match on {
                                Some(n) => drop(form.maps.remove(n)),
                                None => form.maps.push(stem.clone()),
                            }
                        }
                    }
                });
                menu::rule(ui);
                if MenuRow::new("training-maps-none", "None").does("Takes every map out").show(ui) {
                    form.maps.clear();
                }
            });
        });
    }
}

/// Why it cannot start, over the form.
fn ready(ui: &Ui, app: &App, w: f32) {
    if app.training.open.is_none() && app.training.runs().is_empty() && app.training.form.maps.is_empty() {
        return;
    }
    for why in app.training.form.problems().iter().take(2) {
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
        feedback::explain(ui, Level::Warning, why, w - 2.0 * space::EDGE);
        end_at(ui, [x, (ui.item_rect_max()[1] + space::ICON).max(y + size::ROW + space::ICON)]);
    }
}

fn who(ui: &Ui, wide: bool, app: &App, form: &mut Setup, base: &Setup) {
    let all = players(&app.training);
    let player = |app: &App, n: usize| -> Option<Player> {
        let (word, _) = all.get(n)?;
        match app.training.model(word) {
            Some(m) => Some(m.player()),
            None => sim_bench::config::Skill::parse(word).ok().map(Player::of),
        }
    };
    let names: Vec<&str> = all.iter().map(|(_, name)| name.as_str()).collect();
    let tip = Tip::new("Learns", "Who the run starts from. The game's own bots by skill, then the clankers kept");
    if let Some(p) = choice(ui, wide, "training-learner", tip, &names, place(&all, &form.learner), place(&all, &base.learner), &form.learner.name).and_then(|n| player(app, n)) {
        form.learner = p;
    }
    // Itself comes first: it is no one of the list.
    let rivals: Vec<&str> = std::iter::once("Itself, a step back").chain(names.iter().copied()).collect();
    let on = if form.itself { 0 } else { place(&all, &form.rival) + 1 };
    let tip = Tip::new("Plays against", "Who the other team is. Itself gets better as it does");
    if let Some(n) = choice(ui, wide, "training-rival", tip, &rivals, on, place(&all, &base.rival) + 1, &form.rival.name) {
        form.itself = n == 0;
        if let Some(p) = n.checked_sub(1).and_then(|n| player(app, n)) {
            form.rival = p;
        }
    }
    let words = SIDES.map(|(_, w)| w);
    let at = |side: Side| SIDES.iter().position(|(s, _)| *s == side).unwrap_or(0);
    let tip = Tip::new("Learning side", "Both plays every round from each side, so a map that favours one does not count");
    if let Some(n) = choice(ui, wide, "training-side", tip, &words, at(form.side), at(base.side), "") {
        form.side = SIDES[n].0;
    }
}

fn rewards(ui: &Ui, wide: bool, form: &mut Setup, base: &Setup) {
    for r in &REWARDS {
        let id = format!("training-reward-{}", r.key);
        let name = if r.key == "objective_ticks" { "Objective time" } else { r.name };
        let tip = Tip::new(name, r.does).note("0 leaves it out, -10 to 10");
        let field = Field { id: &id, tip, value: form.weight(r.key), base: base.weight(r.key), ends: [-MAX_WEIGHT, MAX_WEIGHT], step: 0.01, digits: 2, filled: false };
        if let Some(v) = field.show(ui, wide) {
            if v == 0.0 {
                form.rewards.remove(r.key);
            } else {
                form.rewards.insert(r.key.into(), v);
            }
        }
    }
}

fn moves(ui: &Ui, wide: bool, form: &mut Setup, base: &Setup) {
    let has = |setup: &Setup, key: &str| setup.moves.iter().any(|m| m == key);
    for m in &MOVES {
        if m.key == MOVES[0].key {
            crate::ui::kit::row::group(ui, "What it decides");
        } else if m.part == Part::Aim && MOVES.iter().find(|x| x.part == Part::Aim).is_some_and(|x| x.key == m.key) {
            crate::ui::kit::row::group(ui, "How it aims and fires");
        }
        let (mut on, was) = (has(&*form, m.key), has(base, m.key));
        let change = if on == was { Change::None } else { Change::Everywhere };
        let note = format!("{} to {}", super::number(m, m.min), super::number(m, m.max));
        let tip = Tip::new(m.name, m.does).note(&note);
        let id = format!("training-move-{}", m.key);
        let words = |on: bool| if on { "May change" } else { "Stays" };
        let property = Property { id: &id, tip, change, was: words(was), value: words(on), ..Property::default() };
        let mut to = None;
        let hit = row(ui, wide, &property, |_| {
            if toggle(ui, &format!("{id}-value"), &Tip { name: words(on), ..tip }, &mut on, change != Change::None, None) {
                to = Some(on);
            }
        });
        if let Some(on) = to.or(hit.reset.then_some(was)) {
            form.moves.retain(|k| k != m.key);
            if on {
                form.moves.push(m.key.into());
            }
            // In their own order, so the same ones are the same setup.
            form.moves.sort_by_key(|k| MOVES.iter().position(|m| m.key == k));
        }
    }
}

fn at_once(ui: &Ui, wide: bool, app: &App, parallel: &mut u32) {
    let own = if *parallel == 0 { format!("As it can, {}", app.training.at_once()) } else { "As it can".to_owned() };
    let words: Vec<String> = std::iter::once(own).chain((1..=MAX_PARALLEL).map(|n| n.to_string())).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let tip = Tip::new("At once", "How many rounds play at the same time. Each is a whole game, at the lowest priority");
    if let Some(n) = choice(ui, wide, "training-parallel", tip, &words, *parallel as usize, 0, "") {
        *parallel = n as u32;
    }
}

/// What a run of `form` comes to: rounds, and hours at this session's pace.
fn how_much(app: &App, form: &Setup) -> String {
    let step = form.rounds_a_step();
    let all = step * form.steps as usize;
    let base = format!("A step is {}, and the run {} at most", plural(step, "round", "rounds"), plural(all, "round", "rounds"));
    match app.training.rounds_an_hour() {
        Some(pace) => format!("{base}: about {} at this session's pace", hours(all as f64 / pace)),
        None => base,
    }
}

fn hours(h: f64) -> String {
    if h < 1.0 { plural((h * 60.0).ceil() as usize, "minute", "minutes") } else { plural(h.round() as usize, "hour", "hours") }
}
