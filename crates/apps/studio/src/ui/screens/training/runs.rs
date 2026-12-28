//! Runs, kept bots and the selected run's original settings.

use dear_imgui_rs::Ui;
use sim_bench::clanker::{REWARDS, Setup, Side};

use super::{game_name, paid, percent, seat_rows};
use crate::app::films::date_line;
use crate::app::training::{Kept, Model, TrainingAction, act};
use crate::app::{Action, App};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{card, touch};
use crate::ui::screens::parts::facts::fact;
use crate::ui::screens::parts::{opens, words_in};
use crate::ui::shell::Cx;

pub(super) struct Runs {
    /// The clanker picked, by its folder; the newest when none is.
    picked: Option<String>,
    open: [bool; 4],
}

impl Default for Runs {
    fn default() -> Self {
        Self { picked: None, open: [true; 4] }
    }
}

/// What it was trained on: `Slayer on Lockout and 2 more`.
fn trained_on(app: &App, setup: &Setup) -> String {
    let map = setup.maps.first().map(|m| app.training_map_name(m)).unwrap_or_default();
    let more = if setup.maps.len() > 1 { format!(" and {} more", setup.maps.len() - 1) } else { String::new() };
    format!("{} on {map}{more}", game_name(&setup.game_type))
}

impl Runs {
    pub(super) fn pick(&mut self, id: Option<String>) {
        self.picked = id;
    }

    pub(super) fn picked<'a>(&self, app: &'a App) -> Option<&'a Model> {
        let picked = self.picked.as_deref().and_then(|id| app.training.model(id));
        picked.or(app.training.models().first())
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let runs = cx.app.training.runs().to_vec();
        let models = cx.app.training.models().to_vec();
        Area::here(ui, cx.room).scroll(ui, "##training-runs", |column| column.put(|_| {
            if opens(ui, "training-runs-band", "Runs", &runs.len().to_string(), &mut self.open[0]) {
                if runs.is_empty() {
                    words_in(ui, "Each run keeps its settings and results.");
                }
                for r in &runs {
                    run(ui, cx, r);
                }
            }
            if opens(ui, "training-models-band", "Kept bots", &models.len().to_string(), &mut self.open[1]) {
                if models.is_empty() {
                    words_in(ui, "Keep a bot from any finished step.");
                }
                let on = self.picked(cx.app).map(|m| m.id.clone());
                for m in &models {
                    self.model(cx, m, on.as_deref() == Some(m.id.as_str()));
                }
            }
            self.selected_run(cx);
        }));
    }

    fn selected_run(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(selected) = &cx.app.training.open else { return };
        let setup = &selected.run.setup;
        let ui = cx.ui;
        if opens(ui, "training-original", &selected.run.name, "", &mut self.open[2]) {
            let mut cards = setup.maps.iter().filter_map(|map| cx.app.halo2_card(map));
            if let Some((card, picture)) = cards.find_map(|card| Some((card, card.picture.as_ref()?)))
                && let Some(texture) = cx.studio.map_list.picture(cx.gpu, "training-level", picture)
            {
                let area = Area::here(ui, [ui.content_region_avail()[0], size::SCREEN_THUMB[1] + 2.0 * space::EDGE]);
                area.draw(ui, |area| {
                    let picture_area = area.pad(Pad::all(space::EDGE)).stick(Stick::TopLeft, [size::SCREEN_STRIP[1], size::SCREEN_THUMB[1]]);
                    picture_area.draw(ui, |area| {
                        let tip = Tip::new(&card.name, &card.description);
                        let on = touch::aside(ui, || touch::touch(ui, "##training-map-picture", area.size(), &tip));
                        card::cover(ui, (texture, [picture.width, picture.height]), on.min, on.max, [0.5; 2]);
                    });
                });
            }
            original(ui, cx.app, setup);
        }
        if opens(ui, "training-original-rewards", "Rewards", "", &mut self.open[3]) {
            for reward in &REWARDS {
                let weight = setup.weight(reward.key);
                if weight != 0.0 {
                    fact(ui, &format!("training-original-{}", reward.key), reward.name, reward.does, &paid(weight));
                }
            }
        }
    }

    fn model(&mut self, cx: &mut Cx<'_, '_>, m: &Model, on: bool) {
        let ui = cx.ui;
        let row_id = format!("training-model-{}", m.id);
        let does = format!("{}, {} of rounds won, {}. Drag to either side of the test match.", trained_on(cx.app, &m.setup), percent(m.win), date_line(m.made * 1000));
        let hit = Row::new(&row_id, &m.name).list().icon(Icon::Bot).note(&paid(m.reward)).does(&does).selected(on, cx.focused).show(ui);
        super::drag_player(ui, &hit.at, &m.id, &m.name);
        if hit.clicked {
            self.picked = Some(m.id.clone());
        }
        let Some(_menu) = menu::context(ui, &row_id, &hit.at) else { return };
        if MenuRow::new("model-learner", "Train it on").does("The next run starts from its numbers").icon(Icon::Graph).show(ui) {
            let setup = Setup { learner: m.player(), ..cx.app.training.form.clone() };
            cx.actions.push(act(TrainingAction::Form(Box::new(setup))));
            cx.show_pane("setup");
        }
        if MenuRow::new("model-rival", "Train against it").does("The next run plays against it").icon(Icon::Target).show(ui) {
            let setup = Setup { rival: m.player(), itself: false, ..cx.app.training.form.clone() };
            cx.actions.push(act(TrainingAction::Form(Box::new(setup))));
            cx.show_pane("setup");
        }
        menu::sub(ui, "model-seat", "Put in a game", "Seats it in the game that is running", cx.app.training_play_off(), || {
            seat_rows(ui, cx.app, &m.id, cx.actions);
        });
        menu::rule(ui);
        if MenuRow::new("model-folder", host_shell::words::show_in_manager()).does("Shows its folder: its numbers, and what it is").icon(Icon::FolderOpen).show(ui) {
            let folder = cx.app.training.dirs().models.join(&m.id);
            cx.actions.push(Action::RevealPath(folder.display().to_string()));
        }
    }
}

fn original(ui: &Ui, app: &App, setup: &Setup) {
    let maps = setup.maps.iter().map(|map| app.training_map_name(map)).collect::<Vec<_>>().join(", ");
    let game = match game_name(&setup.game_type) {
        "Slayer" => "Team Slayer",
        name => name,
    };
    let opponent = if setup.itself { "Itself, a step back" } else { &setup.rival.name };
    let sides = match setup.side {
        Side::Both => "Both",
        Side::Red => "Red",
        Side::Blue => "Blue",
    };
    let label = if setup.maps.len() == 1 { "Map" } else { "Maps" };
    fact(ui, "training-original-maps", label, "Every try plays each map", &maps);
    fact(ui, "training-original-game", "Game", "Rules for every round", game);
    fact(ui, "training-original-bots", "Bots per side", "Number of bots on each team", &setup.bots.to_string());
    fact(ui, "training-original-time", "Time limit", "Maximum game time per round", &format!("{} min", setup.minutes));
    fact(ui, "training-original-learner", "Learner", "The bot this run started from", &setup.learner.name);
    fact(ui, "training-original-rival", "Opponent", "The bot on the other team", opponent);
    fact(ui, "training-original-side", "Sides", "Which teams the learner plays on", sides);
    fact(ui, "training-original-tries", "Tries per step", "Alternatives tested against the starting bot", &setup.tries.to_string());
    fact(ui, "training-original-rounds", "Rounds per try", "Total across all maps and sides", &setup.rounds_a_try().to_string());
}

fn run(ui: &Ui, cx: &mut Cx<'_, '_>, r: &Kept) {
    let training = &cx.app.training;
    let on = training.open.as_ref().is_some_and(|o| o.id == r.id);
    // The one in hand has gone on since the list was read.
    let (steps, reward) = match training.open.as_ref().filter(|_| on) {
        Some(o) => (o.run.steps.len(), o.run.steps.last().map(|s| s.start.reward)),
        None => (r.steps, r.reward),
    };
    let reward = reward.map(|v| format!(". Last step scored {}", paid(v))).unwrap_or_default();
    let does = format!("Started {}{reward}", date_line(r.made * 1000));
    let playing = on && training.state.active();
    let off = if !on && super::two_play(training) {
        Some("Stop the test match first")
    } else {
        (!on && training.state.active()).then_some("Pause training first")
    };
    let icon = if playing { Icon::Play } else { Icon::Graph };
    let id = format!("training-run-{}", r.id);
    let hit = Row::new(&id, &r.name).list().icon(icon).note(&format!("{steps} of {}", r.of)).does(&does).selected(on, cx.focused).off(off).show(ui);
    if hit.clicked && !on {
        cx.actions.push(act(TrainingAction::Open(r.id.clone())));
    }
    if let Some(_menu) = menu::context(ui, &id, &hit.at)
        && MenuRow::new("run-folder", host_shell::words::show_in_manager()).does("Shows its folder: every step, and the rounds kept").icon(Icon::FolderOpen).show(ui)
    {
        let folder = training.dirs().runs.join(&r.id);
        cx.actions.push(Action::RevealPath(folder.display().to_string()));
    }
}
