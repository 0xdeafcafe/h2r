//! What the step shown came to: the numbers its clanker plays by against
//! those the run began with, and what it did in its rounds beside its rival.

use dear_imgui_rs::Ui;
use sim_bench::clanker::{Player, REWARDS, Scored, Setup};

use super::{measure, number, percent};
use crate::app::training::{TrainingAction, act};
use crate::ui::kit::button::Button;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{feedback, row, touch};
use crate::ui::screens::parts::opens;
use crate::ui::shell::Cx;

pub(super) struct Values {
    open: [bool; 2],
}

impl Default for Values {
    fn default() -> Self {
        Self { open: [true; 2] }
    }
}

/// What `scored` did, a bot, beside its rival. `who` names the two.
pub(super) fn did(ui: &Ui, id: &str, scored: &Scored, who: [&str; 2], focused: bool) {
    let columns = [("A bot, a round", 0.0), (who[0], 88.0), (who[1], 88.0)].map(|(title, width)| row::Column { title, width, right: width > 0.0 });
    let _ = row::table_head(ui, id, &columns, None);
    let won = [percent(scored.win), percent(1.0 - scored.win)];
    let line = |key: &str, name: &str, [a, b]: [&str; 2]| {
        row::table_row(ui, &format!("{id}-{key}"), &columns, &[name, a, b], false, focused, None);
    };
    line("won", "Rounds won", won.each_ref().map(String::as_str));
    for r in REWARDS.iter().filter(|r| r.key != "win") {
        let said = |of: &std::collections::BTreeMap<String, f64>| of.get(r.key).map_or_else(|| "not said".to_owned(), |v| measure(r.key, *v));
        let two = [said(&scored.mine), said(&scored.theirs)];
        line(r.key, r.name, two.each_ref().map(String::as_str));
    }
}

impl Values {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room, focused) = (cx.ui, cx.room, cx.focused);
        let training = &cx.app.training;
        let (Some(open), Some(step)) = (&training.open, training.shown()) else {
            feedback::empty(ui, "training-no-values", Icon::Curve, "No step is finished yet", "What a step came to shows here", None, room);
            return;
        };
        let run = &open.run;
        let mut on_from = false;
        touch::scroll(ui, "##training-values", room, || {
            if opens(ui, "training-numbers", "What it plays by", &format!("after step {}", step.n), &mut self.open[0]) {
                let columns = [("Number", 0.0), ("At first", 72.0), ("Now", 72.0)].map(|(title, width)| row::Column { title, width, right: width > 0.0 });
                let _ = row::table_head(ui, "training-numbers-head", &columns, None);
                for (m, was, now) in run.moved(&step.params) {
                    let cells = [number(m, was), number(m, now)];
                    row::table_row(ui, &format!("training-number-{}", m.key), &columns, &[m.name, &cells[0], &cells[1]], false, focused, None);
                }
                let [x, y] = ui.cursor_screen_pos();
                ui.set_cursor_screen_pos([x + space::EDGE, y + space::WORD]);
                let does = "The next run starts from these numbers. It is set up at once, and starts when you say";
                on_from = Button::new("training-on-from", "Train on from here", does).icon(Icon::Graph).show(ui);
                touch::end_at(ui, [x, y + space::WORD + size::BUTTON + space::WORD]);
            }
            if opens(ui, "training-did", "What it did", &format!("in step {}", step.n), &mut self.open[1]) {
                did(ui, "training-measures", &step.start, ["It", "Its rival"], focused);
            }
        });
        if on_from {
            let learner = Player { name: format!("{}, step {}", run.name, step.n), model: None, skill: run.setup.learner.skill.clone(), params: step.params.clone() };
            cx.actions.push(act(TrainingAction::Form(Box::new(Setup { learner, ..run.setup.clone() }))));
            cx.show_pane("setup");
        }
    }
}
