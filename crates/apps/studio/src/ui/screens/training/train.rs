//! The document of a run: what it is doing, what each of its steps came to
//! as a line, and the steps in a table, the newest first.

use dear_imgui_rs::{Key, Ui};
use sim_bench::clanker::{Run, Scored, Step};

use super::{Does, paid, percent};
use crate::app::frame::plural;
use crate::app::training::{State, Training, TrainingAction, act};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::plot::{Legend, Level as Line, Plot, Point};
use crate::ui::kit::row::TableRow;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::{bar, feedback, live, row, tabs, words};
use crate::ui::shell::Cx;

/// What the line is of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Measure {
    #[default]
    Reward,
    Wins,
}

const MEASURES: [(&str, &str); 2] = [
    ("Reward", "The starting bot's average reward above its opponent's, using the run's weights"),
    ("Wins", "The share of rounds the starting bot won. A draw counts as half a win"),
];

const STEP_COLUMNS: [&str; 7] = ["Step", "Reward", "Either way", "Won", "Rounds", "Tries ahead", "After the step"];

impl Measure {
    const ALL: [Measure; 2] = [Measure::Reward, Measure::Wins];

    fn of(self, s: &Scored) -> f64 {
        match self {
            Measure::Reward => s.reward,
            Measure::Wins => s.win,
        }
    }

    fn words(self, v: f64) -> String {
        match self {
            Measure::Reward => paid(v),
            Measure::Wins => percent(v),
        }
    }
}

#[derive(Default)]
pub(super) struct Steps {
    measure: Measure,
    sorted: Option<(usize, bool)>,
    shown: Option<(String, u32)>,
    pub(super) action: Option<(u32, Does)>,
}

/// How the run is, in a line.
pub(super) fn said(training: &Training) -> (feedback::Level, String) {
    use feedback::Level;
    let run = training.open.as_ref().map(|o| &o.run);
    let of = run.map_or(0, |r| r.setup.steps);
    let finished = run.map_or(0, |r| r.steps.len());
    let now = run.and_then(|r| r.doing.as_ref()).map_or((finished as u32 + 1).min(of), |d| d.n);
    match &training.state {
        State::Idle => (Level::Info, "No run is open".into()),
        State::Playing => {
            let rounds = training.progress().map(|(done, all)| format!("  ·  {done} of {} played", plural(all, "round", "rounds"))).unwrap_or_default();
            // A slow round is not a stuck one: how long it has been is said.
            let under_way = training.under_way().map(|(rounds, seconds)| match seconds / 60 {
                0 => format!("  ·  {rounds} playing now"),
                minutes => format!("  ·  {rounds} playing now, {minutes} min so far"),
            }).unwrap_or_default();
            (Level::Info, format!("Step {now} of {of}{rounds}{under_way}"))
        }
        State::Held(why) => (Level::Warning, format!("Waiting. {why}")),
        State::Paused => (Level::Info, format!("Paused in step {now} of {of}")),
        State::Stopped => (Level::Info, format!("Stopped after {finished} of {of} steps")),
        State::Done => (Level::Done, format!("{} complete", plural(finished, "step", "steps"))),
        State::Failed(why) => (Level::Error, why.clone()),
    }
}

/// The score measures the bot *before* this step's update.
fn step_words(measure: Measure, s: &Step) -> String {
    let off = s.start.within.filter(|_| measure == Measure::Reward).map(|w| format!(" ±{w:.2}")).unwrap_or_default();
    format!("Step {} · {}{off}", s.n, measure.words(measure.of(&s.start)))
}

impl Steps {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let training = &cx.app.training;
        let Some(open) = &training.open else { return };
        let run = &open.run;
        let mut page = Dock::new(ui, Area::here(ui, cx.room));
        page.top(size::BAND, |area| summary(ui, training, run, area));
        if training.state.active() {
            let done = training.progress().map(|(done, all)| done as f32 / all.max(1) as f32);
            page.top(space::GROUP, |area| feedback::progress(ui, area.width(), done));
        }
        if run.steps.is_empty() {
            let hint = format!("The starting bot and its tries play {} in total per step", plural(run.setup.rounds_a_step(), "round", "rounds"));
            page.fill(|area| feedback::empty(ui, "training-first", Icon::Clock, "No step is finished yet", &hint, None, area.size()));
            return;
        }
        let picked = training.shown().and_then(|s| run.steps.iter().position(|r| r.n == s.n));
        page.top(size::PANE_TOOLS, |area| self.head(ui, area, run));
        let body = page.rest();
        let table_min = size::BAND + 2.0 * TableRow::Dense.height();
        let height = size::TRAINING_PLOT.min(body.height() - table_min);
        let mut body = Dock::new(ui, body);
        let mut to = if height >= size::VALUE_ROW_INLINE {
            body.top(height, |area| self.plot(ui, run, picked, area.size())).flatten()
        } else {
            None
        };
        if cx.focused && super::free(ui) {
            to = along(ui, run.steps.len(), picked).or(to);
        }
        let to = body.fill(|area| self.table(ui, training, to.or(picked), cx.focused, area)).flatten().or(to);
        if let Some(n) = to.and_then(|at| run.steps.get(at)).map(|s| s.n) {
            // Explicit picks stay put while training continues. Esc follows the latest.
            cx.actions.push(act(TrainingAction::Step(Some(n))));
        }
    }

    fn head(&mut self, ui: &Ui, area: Area, run: &Run) {
        let band = self.measure == Measure::Reward && run.steps.iter().any(|s| s.start.within.is_some());
        let legend = Legend {
            line: "Start of step",
            band: band.then_some("Uncertainty"),
            others: run.steps.iter().any(|s| !s.tries.is_empty()).then_some("Tries"),
        };
        let area = area.pad(Pad::sides(space::EDGE, 0.0));
        let legend_width = legend.width(ui);
        let mut tools = Dock::new(ui, area);
        if area.width() >= legend_width + tabs::switch_width(ui, &MEASURES) + space::WORD {
            tools.gap(space::WORD).right(Len::Is(legend_width), |area| {
                area.stick(Stick::Right, [area.width(), size::TOOL]).draw(ui, |_| legend.show(ui));
            });
        }
        tools.fill(|area| {
            let at = area.stick(Stick::Left, [area.width(), size::TOOL]);
            if let Some(n) = at.draw(ui, |_| tabs::switch(ui, "training-measure", &MEASURES, self.measure as usize)).flatten() {
                self.measure = Measure::ALL[n];
            }
        });
    }

    fn plot(&self, ui: &Ui, run: &Run, picked: Option<usize>, room: [f32; 2]) -> Option<usize> {
        let measure = self.measure;
        let within = |s: &Scored| s.within.filter(|_| measure == Measure::Reward).map(|w| w as f32);
        let point = |s: &Step| Point { x: s.n as f32, y: measure.of(&s.start) as f32, within: within(&s.start), marked: false };
        let points: Vec<Point> = run.steps.iter().map(point).collect();
        let others: Vec<[f32; 2]> = run.steps.iter().flat_map(|s| s.tries.iter().map(|t| [s.n as f32, measure.of(t) as f32])).collect();
        let (even, ends) = match measure {
            Measure::Reward => (0.0, None),
            Measure::Wins => (0.5, Some([0.0, 1.0])),
        };
        let last = format!("Step {}", run.steps.last().map_or(1, |s| s.n));
        let first = format!("Step {}", run.steps.first().map_or(1, |s| s.n));
        let plot = Plot {
            id: "training-plot",
            name: MEASURES[measure as usize].0,
            does: "Drag to pick a step. The line shows the starting bot and the small dots show its tries",
            points: &points,
            others: &others,
            level: Some(Line { at: even, name: "Even" }),
            ends,
            value: &|v| measure.words(f64::from(v)),
            said: &|n| run.steps.get(n).map(|s| step_words(measure, s)).unwrap_or_default(),
            feet: [&first, &last],
        };
        plot.show_steps(ui, room, picked).picked
    }
}

fn summary(ui: &Ui, training: &Training, run: &Run, area: Area) {
    let area = area.paint(t::WINDOW);
    let (level, words) = said(training);
    let summary = format!("{}  {words}", run.name);
    if training.state != State::Done {
        live::note(ui, "training-progress", &[(level, summary)]);
        return;
    }
    let rounds = run.steps.iter().flat_map(|s| std::iter::once(&s.start).chain(&s.tries))
        .map(|score| score.played.len()).sum::<usize>();
    let rounds = format!("{} rounds", words::thousands(rounds));
    let mut dock = Dock::new(ui, area.pad(Pad::sides(space::EDGE, 0.0)));
    let right = ui.calc_text_size(&rounds)[0].ceil();
    dock.gap(space::WORD).right(Len::Is(right), |area| {
        area.stick(Stick::Right, [right, size::TOOL]).draw(ui, |_| bar::said(ui, &rounds));
    });
    dock.fill(|area| {
        feedback::message(ui, level, &summary, area.width());
    });
}

/// Where the arrows, Home and End go from `on`, among `count` steps.
fn along(ui: &Ui, count: usize, on: Option<usize>) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let on = on.unwrap_or(last);
    [(Key::LeftArrow, on.saturating_sub(1)), (Key::RightArrow, (on + 1).min(last)), (Key::Home, 0), (Key::End, last)]
        .into_iter()
        .find(|(key, _)| ui.is_key_pressed(*key))
        .map(|(_, to)| to)
}

/// The default order is newest first. Sorting only changes the rows, never
/// the indices shared with the plot.
fn order(steps: &[Step], sorted: Option<(usize, bool)>, in_test: impl Fn(&Step) -> bool) -> Vec<usize> {
    let mut rows: Vec<_> = (0..steps.len()).rev().collect();
    if let Some((column, down)) = sorted {
        rows.sort_by(|&a, &b| {
            let (a, b) = (&steps[a], &steps[b]);
            let ord = match column {
                1 => a.start.reward.total_cmp(&b.start.reward),
                2 => a.start.within.partial_cmp(&b.start.within).unwrap_or(std::cmp::Ordering::Equal),
                3 => a.start.win.total_cmp(&b.start.win),
                4 => a.start.played.len().cmp(&b.start.played.len()),
                5 => a.better.cmp(&b.better),
                6 => in_test(a).cmp(&in_test(b)),
                _ => a.n.cmp(&b.n),
            };
            if down { ord.reverse() } else { ord }
        });
    }
    rows
}

impl Steps {
    fn table(&mut self, ui: &Ui, training: &Training, picked: Option<usize>, focused: bool, area: Area) -> Option<usize> {
        let open = training.open.as_ref()?;
        let steps = &open.run.steps;
        let in_test = |s: &Step| training.versus.as_ref().is_some_and(|v| v.includes(&open.id, s.n));
        // Reserve the last column for the result of the update even in a
        // narrow document. The full scores remain in each row's tooltip.
        let mut visible = vec![0, 1, 6];
        let widths = size::TRAINING_STEPS;
        let mut needed = widths[0] + widths[1] + size::FORM_VALUE_MIN;
        for i in [2, 3, 5, 4] {
            needed += widths[i];
            if area.width() >= needed {
                visible.push(i);
            }
        }
        visible.sort_unstable();
        let columns: Vec<_> = visible
            .iter()
            .map(|&i| {
                row::Column { title: STEP_COLUMNS[i], width: widths[i], right: widths[i] > 0.0 }
            })
            .collect();
        let sorted = self.sorted.and_then(|(by, down)| visible.iter().position(|&i| i == by).map(|i| (i, down)));
        if sorted.is_none() {
            self.sorted = None;
        }
        let mut table = Dock::new(ui, area);
        let change = table.top(size::BAND, |_| row::table_head(ui, "training-steps", &columns, sorted)).flatten();
        if let Some(i) = change {
            row::sort_by(&mut self.sorted, visible[i]);
        }
        let rows = order(steps, self.sorted, in_test);
        let mut to = None;
        if focused && super::free(ui) && let Some(at) = rows.iter().position(|&i| Some(i) == picked) {
            if ui.is_key_pressed(Key::UpArrow) && at > 0 {
                to = Some(rows[at - 1]);
            } else if ui.is_key_pressed(Key::DownArrow) {
                to = rows.get(at + 1).copied();
            }
        }
        let current = to.or(picked);
        let shown = current.map(|i| (open.id.clone(), steps[i].n));
        let reveal = change.is_some() || self.shown != shown;
        self.shown = shown;
        table.rest().scroll(ui, "##training-steps", |_| {
            for i in rows {
                let s = &steps[i];
                let id = format!("training-step-{}", s.n);
                let name = format!("Step {}", s.n);
                let within = s.start.within.map_or_else(String::new, |v| format!("±{v:.2}"));
                let better = format!("{} of {}", s.better, s.tries.len());
                let after = if in_test(s) { "In test match" } else { "" };
                let words = [s.n.to_string(), paid(s.start.reward), within, percent(s.start.win), s.start.played.len().to_string(), better, after.into()];
                let info = format!("At the start, reward {} {} and {} won over {} rounds. {} tries beat it.", words[1], words[2], words[3], words[4], words[5]);
                let tip = Tip::new(&name, "Pick to see the numbers after the step or drag to a test slot").note(&info);
                let selected = current == Some(i);
                let role = TableRow::Dense;
                let hit = role.drawn(ui, &id, &tip, &columns, selected, focused, |n, at, width, ink| {
                    row::cell(ui, &columns[n], at, width, role.height(), ink, &words[visible[n]]);
                });
                super::drag_player(ui, &hit, &format!("step:{}", s.n), &name);
                crate::ui::interact::copy_row(ui, &words.each_ref().map(String::as_str));
                if selected && reveal && !ui.is_item_visible() {
                    ui.set_scroll_here_y(0.5);
                }
                let asked = hit.asks_menu(ui);
                if hit.clicked || asked {
                    to = Some(i);
                }
                if let Some(_menu) = menu::context_at(ui, &id, hit.rect(), asked) {
                    menu::group(ui, &name);
                    if let Some(does) = step_menu(ui, training, s.n) {
                        self.action = Some((s.n, does));
                    }
                }
            }
        });
        to
    }
}

fn step_menu(ui: &Ui, training: &Training, step: u32) -> Option<Does> {
    let no_round = training.rounds(step).is_empty().then_some("No round was kept for this step");
    let actions = [
        ("training-step-test", "Test", "Puts the bot after this step in Test match", Icon::Players, "C", Does::Compare, None),
        ("training-step-keep", "Keep", "Give the bot after this step a name in Numbers", Icon::Save, "K", Does::Save, None),
        ("training-step-watch", "Watch a round", "Shows a round from the best try in the World", Icon::Film, "W", Does::Watch, no_round),
    ];
    actions.into_iter().find_map(|(id, name, tip, icon, key, action, off)| {
        MenuRow::new(id, name).does(tip).icon(icon).key(Bound::Own(key)).off(off).show(ui).then_some(action)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Action;
    use crate::app::training::tests::{Fake, app, turns};
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step as Input};

    #[test]
    fn the_plot_and_sorted_table_refer_to_the_same_steps() {
        let steps = [0.1, 0.8, 0.3]
            .into_iter()
            .enumerate()
            .map(|(i, reward)| Step {
                n: i as u32 + 1,
                start: Scored { reward, within: Some(0.12), ..Scored::default() },
                ..Step::default()
            })
            .collect::<Vec<_>>();
        let in_test = |s: &Step| s.n == 1;
        assert_eq!(order(&steps, None, in_test), [2, 1, 0]);
        assert_eq!(order(&steps, Some((1, true)), in_test), [1, 2, 0]);
        assert_eq!(order(&steps, Some((6, true)), in_test), [0, 2, 1]);
        assert!(step_words(Measure::Reward, &steps[1]).ends_with("+0.80 ±0.12"));
        assert!(!step_words(Measure::Wins, &steps[1]).contains('±'));
    }

    #[test]
    fn dragging_the_line_picks_steps_and_the_menu_targets_its_row() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path(), Fake::new().0);
        app.dispatch(Action::Go(crate::app::shell::Dest::Key("training".into())));
        h.frames(&mut app, 4).unwrap();
        app.training_start().unwrap();
        app.training.gate = crate::app::training::Gate::Free;
        turns(&mut app, std::time::Instant::now(), 90);
        h.frames(&mut app, 3).unwrap();
        let (rect, [x, y]) = h.scene.find("screen-training>##training-plot").unwrap();
        for (at, down, expected) in [(x, false, None), (x, true, Some(2)), (rect[0] + 8.0, true, Some(1)), (x, false, Some(1))] {
            h.mouse([at, y], down);
            h.frames(&mut app, 2).unwrap();
            assert_eq!(app.training.step, expected);
        }
        h.step(&mut app, &Input::Click("###training-step-2".into(), Button::Right)).unwrap();
        assert_eq!(app.training.step, Some(2));
        for item in ["test", "keep", "watch"] {
            assert!(h.scene.find(&format!("###menu-training-step-{item}")).is_ok());
        }
    }
}
