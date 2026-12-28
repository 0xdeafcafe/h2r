//! Test a finished step before keeping it. The two slots describe the next
//! match. Everything below them belongs to the match that actually played.

use dear_imgui_rs::Ui;
use sim_bench::clanker::{Scored, Setup};

use super::{SKILLS, drop_player, game_name, measure, paid, percent, players, two_play};
use crate::app::App;
use crate::app::frame::plural;
use crate::app::training::{State, Training, TrainingAction, VERSUS_ROUNDS, Versus, act};
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::launcher::{Trail, field_button};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Column, Dock, Len, Pad, Stick};
use crate::ui::kit::row::TableRow;
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::{bar, dialog, find, row, words};
use crate::ui::shell::Cx;

const SLOTS: [&str; 2] = ["training-first-player-value", "training-second-player-value"];
const SCORE_COLUMNS: [&str; 7] = ["Bot", "Won", "Kills", "Deaths", "Damage", "Accuracy", "Stuck"];

#[derive(Default)]
pub(super) struct Pair {
    run: Option<String>,
    picked: [Option<String>; 2],
    picker: Option<usize>,
    query: String,
    sorted: Option<(usize, bool)>,
    selected: usize,
}

struct Draft<'a> {
    ids: [String; 2],
    choices: Vec<(String, String)>,
    setup: &'a Setup,
    run: Option<&'a str>,
    off: Option<&'static str>,
}

impl Pair {
    /// A step number belongs to one run. Leave its slot empty if the run
    /// changes, even when the new run happens to have the same step.
    pub(super) fn sync(&mut self, training: &Training) {
        let run = training.open.as_ref().map(|o| o.id.as_str());
        if self.run.is_none() && self.picked.iter().all(Option::is_none)
            && let Some(v) = &training.versus
            && v.run.as_deref() == run
        {
            self.picked = v.players.clone().map(Some);
        }
        if self.run.as_deref() != run {
            if self.run.is_some() {
                for id in self.picked.iter_mut().flatten().filter(|id| id.starts_with("step:")) {
                    id.clear();
                }
            }
            self.run = run.map(str::to_owned);
        }
    }

    pub(super) fn choose_step(&mut self, n: u32) {
        self.picked[0] = Some(format!("step:{n}"));
    }

    fn draft<'a>(&self, training: &'a Training) -> Draft<'a> {
        let step = training.shown().map(|s| s.n);
        let kept = training.models().first().map(|m| m.id.as_str());
        let a = self.picked[0].clone().unwrap_or_else(|| {
            step.map_or_else(|| kept.unwrap_or("legendary").to_owned(), |n| format!("step:{n}"))
        });
        let b = self.picked[1].clone().unwrap_or_else(|| kept.filter(|id| *id != a.as_str()).unwrap_or("heroic").to_owned());
        let ids = [a, b];
        let mut choices = players(training);
        // Keep a dropped step in the list while looking at a different one.
        if let Some(open) = &training.open {
            let pinned = ids.each_ref().map(|id| id.strip_prefix("step:").and_then(|n| n.parse::<u32>().ok()));
            for s in open.run.steps.iter().rev() {
                if Some(s.n) == step || pinned.contains(&Some(s.n)) {
                    choices.push((format!("step:{}", s.n), format!("Step {}", s.n)));
                }
            }
        }
        let from = training.open.as_ref().filter(|_| ids.iter().any(|id| id.starts_with("step:")));
        let setup = from.map_or(&training.form, |o| &o.run.setup);
        let off = if training.state.active() {
            Some("Pause training before playing a test match")
        } else if ids.iter().any(|id| !choices.iter().any(|(key, _)| key == id)) {
            Some("Choose a bot for each side")
        } else if ids[0] == ids[1] {
            Some("Choose two different bots")
        } else {
            setup.maps.is_empty().then_some("Choose a map in Setup")
        };
        Draft { ids, choices, setup, run: from.map(|o| o.id.as_str()), off }
    }

    /// The button and B share the same refusal and the same action.
    pub(super) fn play(&mut self, cx: &mut Cx<'_, '_>) {
        let training = &cx.app.training;
        if two_play(training) {
            cx.actions.push(act(TrainingAction::StopVersus));
            return;
        }
        self.sync(training);
        let draft = self.draft(training);
        if let Some(why) = draft.off {
            cx.app.info(why);
            return;
        }
        self.picked = draft.ids.clone().map(Some);
        cx.actions.push(act(TrainingAction::Test { players: draft.ids }));
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let training = &cx.app.training;
        self.sync(training);
        let draft = self.draft(training);
        let mut play = false;
        Area::here(ui, cx.room).scroll(ui, "##training-compare", |column| {
            let (pressed, map_shown) = self.controls(ui, cx.app, &draft, column);
            play = pressed;
            if let Some(v) = &training.versus {
                let include_map = !map_shown || v.setup.maps != draft.setup.maps;
                self.result(ui, cx.app, v, cx.focused, column, include_map);
            } else {
                let hint;
                let message = if draft.setup.maps.is_empty() {
                    "Compare two bots over the same rounds from both sides."
                } else {
                    let rounds = draft.setup.maps.len() * VERSUS_ROUNDS as usize * 2;
                    let rounds = plural(rounds, "round", "rounds");
                    hint = format!("{rounds} across both sides. Drag a step or a kept bot to either slot.");
                    draft.off.unwrap_or(&hint)
                };
                column.band(size::MESSAGE_ROW, |area| {
                    let area = area.pad(Pad::sides(space::EDGE, 0.0));
                    result_line(ui, Level::Info, message, area, None);
                });
            }
        });
        self.pick(ui, training, &draft);
        if play {
            self.play(cx);
        }
    }

    fn controls(&mut self, ui: &Ui, app: &App, draft: &Draft<'_>, column: &mut Column<'_>) -> (bool, bool) {
        let previous = app.training.versus.as_ref();
        let same = previous.is_some_and(|v| {
            let (last, next) = (&v.setup, draft.setup);
            v.players == draft.ids && v.run.as_deref() == draft.run && last.maps == next.maps && last.game_type == next.game_type
                && last.rounds == VERSUS_ROUNDS && last.bots == next.bots && last.minutes == next.minutes && last.seed == next.seed && last.rewards == next.rewards
        });
        let button = if two_play(&app.training) {
            Button::new("training-versus-stop", "Stop", "Stops the test match and discards its unfinished rounds").icon(Icon::Stop)
        } else {
            let name = if same { "Play again" } else { "Play" };
            Button::new("training-versus-play", name, "Tests these bots from both sides using the same seeds").icon(Icon::Play).off(draft.off)
        }.key(Bound::Own("B"));
        let maps = format!("{} · Both sides", maps(app, draft.setup));
        let map_width = ui.calc_text_size(&maps)[0].ceil();
        let labels = ["Play", "against"];
        let label_widths = labels.map(|label| ui.calc_text_size(label)[0].ceil());
        let button_width = button.natural(ui);
        let [first, second] = size::TRAINING_MATCH_SLOTS;
        let cells = [label_widths[0] + space::icon() + first, label_widths[1] + space::icon() + second, button_width];
        let sizes = cells.map(|width| [width, size::PANE_TOOLS]);
        let mut pressed = false;
        let show_map = column.inset(Pad::sides(space::EDGE, 0.0), |controls| {
            let mut fields = |width| layout::flow(ui, width, [space::icon(), 0.0], &sizes, |n, cell| {
                if let Some(label) = labels.get(n) {
                    let parts = [Len::Is(label_widths[n]), Len::REST];
                    let settings = cell.stick(Stick::Left, [cell.width(), size::TOOL]);
                    settings.draw(ui, |area| {
                        layout::across(ui, area.size(), &parts, space::icon(), |part, area| match part {
                            0 => {
                                let ink = if n == 0 { t::TEXT } else { t::DIM };
                                area.stick(Stick::Left, [area.width(), ui.text_line_height()])
                                    .draw(ui, |line| words::coloured(ui, ink, words::fit(ui, label, line.width())));
                            }
                            _ => self.slot(ui, draft, n, area.width()),
                        });
                    });
                } else {
                    pressed = cell.stick(Stick::Left, [button_width, size::button()]).draw(ui, |area| {
                        button.width(area.width()).show(ui)
                    }).unwrap_or(false);
                }
            });
            let total = cells.iter().sum::<f32>() + cells.len() as f32 * space::icon() + map_width;
            let show_map = !draft.setup.maps.is_empty() && total <= controls.width();
            if show_map {
                controls.band(size::PANE_TOOLS, |area| {
                    let mut line = Dock::new(ui, area);
                    line.gap(space::icon()).right(Len::Is(map_width), |area| {
                        area.stick(Stick::Right, [map_width, size::TOOL]).draw(ui, |_| {
                            bar::said(ui, &maps);
                            let source = if draft.run.is_some() { "Uses this run's maps, rules and rewards" } else { "Uses the maps, rules and rewards in Setup" };
                            tips::last(ui, &Tip::new("Next match", source));
                        });
                    });
                    line.fill(|area| fields(area.width()));
                });
            } else {
                controls.put(fields);
            }
            show_map
        });
        (pressed, show_map)
    }

    fn slot(&mut self, ui: &Ui, draft: &Draft<'_>, n: usize, width: f32) {
        let all = &draft.choices;
        let on = all.iter().position(|(id, _)| *id == draft.ids[n]).unwrap_or(all.len());
        let name = all.get(on).map_or("Choose bot", |(_, name)| name.as_str());
        let tip = Tip::new(name, "Pick a bot or drop a finished step or a kept bot here");
        if all.len() <= 6 {
            let names: Vec<_> = all.iter().map(|(_, name)| name.as_str()).collect();
            if let Some(to) = Combo::new(SLOTS[n], tip, name, width).icon(Icon::Bot).bar().choose(ui, &names, on) {
                self.picked[n] = Some(all[to].0.clone());
            }
        } else {
            if bar::centred(ui, size::field(), || field_button(ui, SLOTS[n], name, Trail::Ellipsis, width)) {
                self.query.clear();
                self.picker = Some(n);
            }
            tips::last(ui, &tip);
        }
        if let Some(id) = drop_player(ui) {
            self.picked[n] = Some(id);
        }
    }

    fn pick(&mut self, ui: &Ui, training: &Training, draft: &Draft<'_>) {
        let Some(slot) = self.picker else { return };
        let mut open = true;
        let title = if slot == 0 { "Choose a bot##training-pick" } else { "Choose an opponent##training-pick" };
        dialog::Dialog::new(title).show(ui, &mut open, |d| {
            let choice = d.body(|| {
                if d.search("training-find-bot", "Find a bot", &mut self.query) {
                    d.select(0);
                }
                let kept = SKILLS.len();
                let steps = kept + training.models().len();
                let mut matches = Vec::new();
                for (group, range) in [("This run", steps..draft.choices.len()), ("Kept bots", kept..steps), ("Built-in bots", 0..kept)] {
                    for i in range {
                        if find::fits(&draft.choices[i].1, &self.query).is_some() {
                            matches.push((group, i));
                        }
                    }
                }
                if matches.is_empty() {
                    d.note("No bots match this search");
                    return None;
                }
                let initial = matches.iter().position(|&(_, i)| draft.choices[i].0 == draft.ids[slot]).unwrap_or(0);
                let mut at = d.cursor(matches.len(), initial);
                d.list("##training-pick-list", matches.len() + 3, false, || {
                    let mut last = "";
                    for (n, &(group, i)) in matches.iter().enumerate() {
                        if last != group {
                            row::group(ui, group);
                            last = group;
                        }
                        let note = i.checked_sub(kept).and_then(|n| training.models().get(n)).map(|m| format!("Step {}", m.step)).unwrap_or_default();
                        let id = format!("training-pick-{i}");
                        let row = row::Row::new(&id, &draft.choices[i].1).icon(Icon::Bot).note(&note).does("Puts this bot in the match");
                        if d.pick(row, at == n) {
                            at = n;
                            d.select(at);
                        }
                    }
                });
                matches.get(at).map(|&(_, i)| draft.choices[i].0.clone())
            });
            let off = choice.is_none().then_some("Find a bot first");
            let action = d.action("training-choose-bot", "Choose", false, off);
            if action == Some(true) {
                self.picked[slot] = choice;
            }
            action.is_some()
        });
        if !open {
            self.picker = None;
        }
    }

    fn result(&mut self, ui: &Ui, app: &App, v: &Versus, focused: bool, column: &mut Column<'_>, include_map: bool) {
        let names = [v.a.name.as_str(), v.b.name.as_str()];
        if let Some(score) = &v.scored {
            column.band(size::BAND, |area| outcome(ui, names, score, area));
            column.put(|width| self.scores(ui, names, score, focused, width));
        } else {
            let progress = format!("{} of {}", v.done, plural(v.total, "round", "rounds"));
            let (level, status) = match &v.state {
                State::Playing => (Level::Info, progress),
                State::Held(why) => (Level::Warning, why.clone()),
                State::Failed(_) => (Level::Error, "Test match failed".into()),
                _ => (Level::Info, format!("Stopped after {progress}")),
            };
            let message = format!("{} against {} · {status}", v.a.name, v.b.name);
            column.band(size::MESSAGE_ROW, |area| {
                let tip = v.state.why().map(|why| Tip::new(&message, why));
                let area = area.pad(Pad::sides(space::EDGE, 0.0));
                result_line(ui, level, &message, area, tip.as_ref());
            });
            if v.state.active() {
                column.band(space::GROUP, |area| feedback::progress(ui, area.width(), Some(v.done as f32 / v.total.max(1) as f32)));
            }
        }
        column.band(size::BAND, |area| match_facts(ui, app, v, include_map, area));
    }

    fn scores(&mut self, ui: &Ui, names: [&str; 2], score: &Scored, focused: bool, w: f32) {
        let keys = ["win", "kills", "deaths", "damage_dealt", "accuracy", "stuck_s"];
        let part = Len::Part { share: 1.0 / SCORE_COLUMNS.len() as f32, least: size::VALUE_ROW_INLINE, most: size::FORM_INLINE_MIN };
        let available = layout::solve(&[part], w, 0.0)[0].1.max(1.0);
        let count = (((w - size::LABEL_W) / available) as usize + 1).clamp(2, SCORE_COLUMNS.len());
        let columns: [_; SCORE_COLUMNS.len()] = std::array::from_fn(|i| {
            let width = size::TRAINING_MATCH_SCORES[i].min(available);
            row::Column { title: SCORE_COLUMNS[i], width, right: width > 0.0 }
        });
        let columns = &columns[..count];
        if let Some(by) = row::table_head(ui, "training-versus-head", columns, self.sorted) {
            row::sort_by(&mut self.sorted, by);
        }
        let value = |i: usize, key: &str| match key {
            "win" => Some(if i == 0 { score.win } else { 1.0 - score.win }),
            _ => [&score.mine, &score.theirs][i].get(key).copied(),
        };
        let mut order = [0, 1];
        if let Some((by, down)) = self.sorted.filter(|(by, _)| *by < count) {
            let cmp = if by == 0 { Some(names[0].cmp(names[1])) } else {
                let key = keys[by - 1];
                value(0, key).partial_cmp(&value(1, key))
            };
            if cmp.is_some_and(|c| if down { c.is_lt() } else { c.is_gt() }) {
                order.reverse();
            }
        }
        for i in order {
            let values = keys.map(|key| value(i, key).map_or_else(String::new, |v| measure(key, v)));
            let mut cells = vec![names[i]];
            cells.extend(values.iter().map(String::as_str));
            let id = format!("training-versus-{i}");
            if TableRow::Dense.show(ui, &id, columns, &cells[..count], i == self.selected, focused, None).clicked {
                self.selected = i;
            }
        }
    }
}

fn outcome(ui: &Ui, names: [&str; 2], score: &Scored, area: Area) {
    let area = area.paint(t::WINDOW);
    let uncertainty = score.within.map_or_else(|| " (uncertainty unknown)".to_owned(), |d| format!(" ±{d:.2}"));
    let result = format!("{} scored {} over {}.", names[0], percent(score.win), plural(score.played.len(), "round", "rounds"));
    let reward = format!("Reward {}{uncertainty}", paid(score.reward));
    let reward_tip = Tip::new(&reward, "The range estimates the uncertainty in the first bot's reward");
    let lead = leader(score);
    let verdict = lead.map_or_else(|| "Too close to call".to_owned(), |i| format!("{} leads", names[i]));
    let level = if lead.is_some() { Level::Done } else { Level::Info };
    let verdict_width = ui.calc_text_size(&verdict)[0].ceil();
    let result_width = ui.calc_text_size(&result)[0].ceil() + size::ICON + space::ICON;
    let reward_width = ui.calc_text_size(&reward)[0].ceil();
    let mut dock = Dock::new(ui, area.pad(Pad::sides(space::EDGE, 0.0)));
    dock.gap(space::WORD).right(Len::Part { share: 0.4, least: 0.0, most: verdict_width }, |area| {
        area.stick(Stick::Right, [area.width(), ui.text_line_height()]).draw(ui, |line| {
            words::coloured(ui, level.colour(), words::fit(ui, &verdict, line.width()));
            tips::last(ui, &Tip::new(&verdict, "A bot leads only when its advantage exceeds the uncertainty"));
        });
    });
    dock.fill(|area| {
        let mut readouts = Dock::new(ui, area);
        if area.width() >= result_width + space::ICON + reward_width {
            readouts.gap(space::ICON).left(Len::Is(result_width), |area| result_line(ui, level, &result, area, None));
            readouts.fill(|_| {
                bar::said(ui, &reward);
                tips::last(ui, &reward_tip);
            });
        } else {
            result_line(ui, level, &result, area, Some(&reward_tip));
        }
    });
}

fn result_line(ui: &Ui, level: Level, result: &str, area: Area, tip: Option<&Tip<'_>>) {
    area.stick(Stick::Left, [area.width(), size::MESSAGE_ROW]).draw(ui, |line| {
        feedback::message(ui, level, result, line.width());
        if let Some(tip) = tip {
            tips::last(ui, tip);
        }
    });
}

fn match_facts(ui: &Ui, app: &App, v: &Versus, include_map: bool, area: Area) {
    let setup = &v.setup;
    let map = if include_map { format!("{} · ", maps(app, setup)) } else { String::new() };
    let details = format!("{map}{} · {} per side",
        plural(v.seeds.len(), "seed", "seeds"), plural(setup.bots as usize, "bot", "bots"));
    let facts = if let Some(run) = &v.run && app.training.open.as_ref().is_none_or(|o| o.id != *run) {
        let source = app.training.runs().iter().find(|r| r.id == *run).map_or("Another run", |r| r.name.as_str());
        format!("{source} · {details}")
    } else {
        details
    };
    let mut dock = Dock::new(ui, area.pad(Pad::sides(space::EDGE, 0.0)));
    dock.gap(space::WORD).right(Len::Is(ui.calc_text_size(&facts)[0].ceil()), |area| {
        bar::said(ui, &words::fit(ui, &facts, area.width()));
        let rules = format!("{}. The settings used for this match, with every seed played from both sides", game_name(&setup.game_type));
        tips::last(ui, &Tip::new(&facts, &rules));
    });
    dock.fill(|area| {
        let title = "Averages per bot per round";
        if v.scored.is_some() && ui.calc_text_size(title)[0] <= area.width() {
            bar::said(ui, title);
        }
    });
}

fn leader(score: &Scored) -> Option<usize> {
    (score.reward.abs() > score.within?).then_some(usize::from(score.reward < 0.0))
}

fn maps(app: &App, setup: &Setup) -> String {
    match setup.maps.as_slice() {
        [] => "No map".to_owned(),
        [map] => app.training_map_name(map),
        many => format!("{} maps", many.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lead_needs_a_measured_gap_larger_than_the_uncertainty() {
        let mut score = Scored { reward: 0.3, ..Scored::default() };
        assert_eq!(leader(&score), None);
        score.within = Some(0.3);
        assert_eq!(leader(&score), None);
        score.within = Some(0.2);
        assert_eq!(leader(&score), Some(0));
        score.reward = -0.3;
        assert_eq!(leader(&score), Some(1));
    }

    #[test]
    fn leaving_a_run_clears_only_the_step_slot() {
        let mut pair = Pair { run: Some("first".into()), ..Pair::default() };
        pair.choose_step(3);
        pair.picked[1] = Some("normal".into());
        let training = Training::default();
        pair.sync(&training);
        let draft = pair.draft(&training);
        assert_eq!(draft.ids, ["", "normal"]);
        assert!(draft.off.is_some());
    }
}
