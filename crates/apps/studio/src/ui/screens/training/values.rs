//! What the step shown came to: the numbers its clanker plays by against
//! those the run began with, and what it did in its rounds beside its rival.

use dear_imgui_rs::Ui;
use sim_bench::clanker::{Player, REWARDS, Scored, Setup};

use super::{measure, number, percent, round_words};
use crate::app::training::{Model, TrainingAction, act};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::field::TextField;
use crate::ui::kit::form::Property;
use crate::ui::kit::layout::{Area, Pad, Stick};
use crate::ui::kit::row::TableRow;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::screens::changes::parts::Sight;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{feedback, row};
use crate::ui::screens::parts::{facts::fact, opens, words_in};
use crate::ui::shell::Cx;

pub(super) struct Values {
    open: [bool; 4],
    focus: bool,
    drafts: std::collections::BTreeMap<(String, u32), String>,
    traces: Option<((String, u32), Vec<String>)>,
}

impl Default for Values {
    fn default() -> Self {
        Self { open: [true; 4], focus: false, drafts: Default::default(), traces: None }
    }
}

/// What `scored` did, a bot, beside its rival. `who` names the two.
pub(super) fn did(ui: &Ui, id: &str, scored: &Scored, who: [&str; 2], focused: bool) {
    let titles = ["Per bot per round", who[0], who[1]];
    let columns = [0, 1, 2].map(|i| {
        row::Column { title: titles[i], width: size::TRAINING_STEP_SCORES[i], right: i > 0 }
    });
    let _ = row::table_head(ui, id, &columns, None);
    let won = [percent(scored.win), percent(1.0 - scored.win)];
    let line = |key: &str, name: &str, [a, b]: [&str; 2]| {
        TableRow::Dense.show(ui, &format!("{id}-{key}"), &columns, &[name, a, b], false, focused, None);
    };
    line("won", "Rounds won", won.each_ref().map(String::as_str));
    for r in REWARDS.iter().filter(|r| r.key != "win") {
        let said = |of: &std::collections::BTreeMap<String, f64>| of.get(r.key).map_or_else(String::new, |v| measure(r.key, *v));
        let two = [said(&scored.mine), said(&scored.theirs)];
        if two.iter().any(|value| !value.is_empty()) {
            let name = match r.key {
                "objective_ticks" => "Objective time",
                "stuck_s" => "Stuck",
                _ => r.name,
            };
            line(r.key, name, two.each_ref().map(String::as_str));
        }
    }
}

impl Values {
    pub(super) fn focus_name(&mut self) {
        self.focus = true;
        self.open[2] = true;
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) -> bool {
        let (ui, room, focused) = (cx.ui, cx.room, cx.focused);
        let training = &cx.app.training;
        let (Some(open), Some(step)) = (&training.open, training.shown()) else {
            if feedback::empty(ui, "training-no-values", Icon::Curve, "Step results", "Compare the bot’s settings and scores after its first step.",
                Some(("Show setup", "Review the next run")), room) {
                cx.show_pane("setup");
            }
            return false;
        };
        let run = &open.run;
        let key = (open.id.clone(), step.n);
        if self.traces.as_ref().is_none_or(|(of, _)| *of != key) {
            let ids = super::rounds(cx.app).into_iter().map(|(_, id)| id).collect();
            self.traces = Some((key.clone(), ids));
        }
        let mut keep = false;
        let mut pin = false;
        let mut watch = None;
        let mut on_from = false;
        Area::here(ui, room).scroll(ui, "##training-values", |column| column.put(|width| {
            if opens(ui, "training-numbers", &format!("After step {}", step.n), "", &mut self.open[0]) {
                let titles = ["Setting", "At first", "After"];
                let columns = [0, 1, 2].map(|i| {
                    row::Column { title: titles[i], width: size::TRAINING_SETTINGS[i], right: i > 0 }
                });
                let _ = row::table_head(ui, "training-numbers-head", &columns, None);
                for (m, was, now) in run.moved(&step.params) {
                    let cells = [number(m, was), number(m, now)];
                    TableRow::Dense.show(ui, &format!("training-number-{}", m.key), &columns, &[m.name, &cells[0], &cells[1]], false, focused, None);
                }
                let does = "The next run starts from these numbers. It is set up at once, and starts when you say";
                let button = Button::new("training-on-from", "Train on from here", does).icon(Icon::Graph);
                on_from = action(ui, width, Stick::Left, button);
            }
            let rounds = crate::app::frame::plural(step.start.played.len(), "round", "rounds");
            if opens(ui, "training-did", &format!("At the start of step {}", step.n), &rounds, &mut self.open[1]) {
                let rival = if run.setup.itself { "Previous" } else { &run.setup.rival.name };
                did(ui, "training-measures", &step.start, ["Learner", rival], focused);
            }
            if opens(ui, "training-keep", "Keep this bot", "", &mut self.open[2]) {
                fact(ui, "training-keep-run", "Run", "The run this bot came from", &run.name);
                let place = format!("{} of {}", step.n, run.setup.steps);
                fact(ui, "training-keep-step", "Step", "The finished step these numbers follow", &place);
                if step.better == 0 && !step.tries.is_empty() {
                    words_in(ui, "No try beat the starting bot.");
                }
                let tip = Tip::new("Name", "Name the bot after this step. Return keeps its numbers on this machine").key(Bound::Own("K"));
                let name = self.drafts.entry(key.clone()).or_insert_with(|| run.name.chars().take(40).collect());
                let field = format!("training-save-name-value-{}-{}", open.id, step.n);
                let mut entered = false;
                if self.focus {
                    Sight::of(ui).bring(ui, size::ROW * 3.0);
                }
                Property { id: "training-save-name", tip, ..Property::default() }.show(ui, |w, _| {
                    if self.focus {
                        ui.set_keyboard_focus_here();
                    }
                    entered = TextField::new(&field, tip, "Bot name", w).on_return().select_all().show(ui, name);
                    if ui.is_item_active() {
                        self.focus = false;
                        pin = true;
                    }
                });
                let invalid = Model::check_name(name).err();
                let label = format!("Keep step {}", step.n);
                let save = Button::new("training-save-ok", &label, "Keep these numbers as a bot on this machine")
                    .icon(Icon::Save).tone(Tone::Primary).key(Bound::Own("Return")).off(invalid.as_deref());
                let pressed = action(ui, width, Stick::Right, save);
                keep = invalid.is_none() && (pressed || entered);
                if let Some(why) = invalid {
                    crate::ui::screens::parts::words_in(ui, &why);
                }
            }
            if let Some((_, traces)) = &self.traces
                && opens(ui, "training-traces", "Rounds to watch", "Best try", &mut self.open[3])
            {
                if traces.is_empty() {
                    crate::ui::screens::parts::words_in(ui, super::NO_ROUND);
                }
                for (i, round) in traces.iter().enumerate() {
                    let (map, more) = round_words(cx.app, round);
                    let label = format!("{map} · Round {}", i + 1);
                    let side = match run.setup.side {
                        sim_bench::clanker::Side::Blue => "Blue",
                        sim_bench::clanker::Side::Both if !round.ends_with("-swapped") => "Blue",
                        _ => "Red",
                    };
                    let tip = format!("Watch the best try in the World. {more}");
                    let hit = row::Row::new(&format!("training-trace-{i}"), &label)
                        .list().pitch(size::PANE_TOOLS).icon(Icon::Film).note(side).does(&tip).show(ui);
                    if hit.clicked {
                        watch = Some(round.clone());
                    }
                }
            }
        }));
        if pin && training.step != Some(step.n) {
            cx.actions.push(act(TrainingAction::Step(Some(step.n))));
        }
        if keep {
            self.focus = false;
            let name = self.drafts[&key].clone();
            cx.actions.push(act(TrainingAction::Save { step: Some(step.n), name }));
        }
        if let Some(round) = watch {
            cx.actions.push(act(TrainingAction::Watch { step: step.n, round }));
        }
        if on_from {
            let learner = Player { name: format!("{}, step {}", run.name, step.n), model: None, skill: run.setup.learner.skill.clone(), params: step.params.clone() };
            cx.actions.push(act(TrainingAction::Form(Box::new(Setup { learner, ..run.setup.clone() }))));
            cx.show_pane("setup");
        }
        keep
    }
}

fn action(ui: &Ui, width: f32, at: Stick, button: Button<'_>) -> bool {
    Area::here(ui, [width, size::PANE_TOOLS]).draw(ui, |area| {
        let part = area.pad(Pad::sides(space::EDGE, 0.0)).stick(at, [button.natural(ui), size::button()]);
        part.draw(ui, |area| button.width(area.width()).show(ui)).unwrap_or(false)
    }).unwrap_or(false)
}
