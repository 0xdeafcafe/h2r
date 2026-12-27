//! The pane of what was trained: the runs on this machine, and the clankers
//! kept of them.

use dear_imgui_rs::Ui;
use sim_bench::clanker::Setup;

use super::{game_name, paid, percent, seat_rows};
use crate::app::films::date_line;
use crate::app::training::{Kept, Model, TrainingAction, act};
use crate::app::{Action, App};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::touch;
use crate::ui::screens::parts::{opens, words_in};
use crate::ui::shell::Cx;

pub(super) struct Runs {
    /// The clanker picked, by its folder; the newest when none is.
    picked: Option<String>,
    open: [bool; 2],
}

impl Default for Runs {
    fn default() -> Self {
        Self { picked: None, open: [true; 2] }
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
        let room = cx.room;
        let runs = cx.app.training.runs().to_vec();
        let models = cx.app.training.models().to_vec();
        touch::scroll(ui, "##training-runs", room, || {
            if opens(ui, "training-models-band", "Clankers", &models.len().to_string(), &mut self.open[0]) {
                if models.is_empty() {
                    words_in(ui, "None is kept yet. Keep one from a finished step, and it can be trained on, compared and put in a game");
                }
                let on = self.picked(cx.app).map(|m| m.id.clone());
                for m in &models {
                    self.model(cx, m, on.as_deref() == Some(m.id.as_str()));
                }
            }
            if opens(ui, "training-runs-band", "Runs", &runs.len().to_string(), &mut self.open[1]) {
                if runs.is_empty() {
                    words_in(ui, "None yet. Every step of a run is kept here, so it can be looked at and gone on with");
                }
                for r in &runs {
                    run(ui, cx, r);
                }
            }
        });
    }

    fn model(&mut self, cx: &mut Cx<'_, '_>, m: &Model, on: bool) {
        let ui = cx.ui;
        let row_id = format!("training-model-{}", m.id);
        let does = format!("{}, {} of rounds won, {}", trained_on(cx.app, &m.setup), percent(m.win), date_line(m.made * 1000));
        let hit = Row::new(&row_id, &m.name).list().icon(Icon::Bot).note(&paid(m.reward)).does(&does).selected(on, cx.focused).show(ui);
        if hit.clicked {
            self.picked = Some(m.id.clone());
        }
        let Some(_menu) = menu::context(ui, &row_id, &hit.at) else { return };
        let form = &cx.app.training.form;
        if MenuRow::new("model-learner", "Train it on").does("The next run starts from its numbers").icon(Icon::Graph).show(ui) {
            let setup = Setup { learner: m.player(), ..form.clone() };
            cx.actions.push(act(TrainingAction::Form(Box::new(setup))));
        }
        if MenuRow::new("model-rival", "Train against it").does("The next run plays against it").icon(Icon::Target).show(ui) {
            let setup = Setup { rival: m.player(), itself: false, ..form.clone() };
            cx.actions.push(act(TrainingAction::Form(Box::new(setup))));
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

fn run(ui: &Ui, cx: &mut Cx<'_, '_>, r: &Kept) {
    let training = &cx.app.training;
    let on = training.open.as_ref().is_some_and(|o| o.id == r.id);
    // The one in hand has gone on since the list was read.
    let steps = training.open.as_ref().filter(|_| on).map_or(r.steps, |o| o.run.steps.len());
    let reward = r.reward.map(|v| format!(", {} at its last", paid(v))).unwrap_or_default();
    let does = format!("{}{reward}. Press to open it as it was left", date_line(r.made * 1000));
    let playing = on && training.state.active();
    let off = (!on && training.state.active()).then_some("Pause what is training first");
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
