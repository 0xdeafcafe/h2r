//! The document of a run: what it is doing, what each of its steps came to
//! as a line, and the steps in a table, the newest first.

use dear_imgui_rs::{Key, Ui};
use sim_bench::clanker::{Run, Scored, Step};

use super::{paid, percent};
use crate::app::frame::plural;
use crate::app::training::{State, Training, TrainingAction, act};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::plot::{Level as Line, Plot, Point};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, feedback, row, tabs, touch};
use crate::ui::shell::Cx;

/// How tall the plot is, as a share of the document, and its ends.
const PLOT: (f32, f32, f32) = (0.45, 150.0, 420.0);

/// What the line is of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Measure {
    #[default]
    Reward,
    Wins,
}

const MEASURES: [(&str, &str); 2] = [
    ("Reward", "What each step's clanker was paid for its rounds, less what its rival would have been"),
    ("Wins", "How many rounds in 100 each step's clanker won"),
];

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
}

/// How the run is, in a line.
pub(super) fn said(training: &Training) -> (feedback::Level, String) {
    use feedback::Level;
    let run = training.open.as_ref().map(|o| &o.run);
    let of = run.map_or(0, |r| r.setup.steps);
    let now = run.and_then(|r| r.doing.as_ref()).map_or(1, |d| d.n);
    let finished = run.map_or(0, |r| r.steps.len());
    match &training.state {
        State::Idle => (Level::Info, "No run is open".into()),
        State::Playing => {
            let rounds = training.progress().map(|(done, all)| format!(": {done} of {} played", plural(all, "round", "rounds"))).unwrap_or_default();
            (Level::Info, format!("Step {now} of {of}{rounds}, {} at once", training.at_once()))
        }
        State::Held(why) => (Level::Warning, format!("Waiting. {why}")),
        State::Paused => (Level::Info, format!("Paused in step {now} of {of}")),
        State::Stopped => (Level::Info, format!("Stopped after {} of {of}", plural(finished, "step", "steps"))),
        State::Done => (Level::Done, format!("Done: all {} played", plural(finished, "step", "steps"))),
        State::Failed(why) => (Level::Error, why.clone()),
    }
}

/// A step's clanker in words, for its dot.
fn step_words(measure: Measure, s: &Step) -> String {
    let off = s.start.within.filter(|_| measure == Measure::Reward).map(|w| format!(", {w:.2} either way")).unwrap_or_default();
    let tries = match s.better {
        0 => "none of its tries beat it".to_owned(),
        n => format!("{} beat it", plural(n, "try", "tries")),
    };
    format!("Step {}: {}{off}, {tries}", s.n, measure.words(measure.of(&s.start)))
}

impl Steps {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, [w, h]) = (cx.ui, cx.room);
        let training = &cx.app.training;
        let Some(open) = &training.open else {
            let last = training.runs().first().map(|_| ("Open the last run", "Shows it as it was left. It does not go on by itself"));
            let hint = "Pick the maps and what is rewarded in Setup, then Start";
            if feedback::empty(ui, "training-none", Icon::Bot, "No run is open", hint, last, cx.room) {
                cx.actions.push(act(TrainingAction::Open("last".into())));
            }
            return;
        };
        let [x, y] = ui.cursor_screen_pos();
        let (level, words) = said(training);
        ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
        feedback::message(ui, level, &words, w - 2.0 * space::EDGE);
        let mut top = y + space::ICON + size::ROW + space::ICON;
        if training.state.active() {
            ui.set_cursor_screen_pos([x, top]);
            let done = training.progress().map(|(done, all)| done as f32 / all.max(1) as f32);
            feedback::progress(ui, w, done);
            top += space::ICON;
        }
        touch::end_at(ui, [x, top]);
        let run = &open.run;
        let left = (h - (top - y)).max(1.0);
        if run.steps.is_empty() {
            let hint = format!("A step is {}: the clanker and its tries play the same ones", plural(run.setup.rounds_a_step(), "round", "rounds"));
            feedback::empty(ui, "training-first", Icon::Clock, "No step is finished yet", &hint, None, [w, left]);
            return;
        }
        let picked = training.shown().and_then(|s| run.steps.iter().position(|r| r.n == s.n));
        self.head(ui, w, run, picked);
        let tall = (left * PLOT.0).clamp(PLOT.1, PLOT.2).min(left);
        let mut to = self.plot(ui, run, picked, [w, tall]);
        let used = ui.cursor_screen_pos()[1] - y;
        to = table(ui, run, picked, cx.focused, [w, (h - used).max(1.0)]).or(to);
        if cx.focused && super::free(ui) {
            to = along(ui, run.steps.len(), picked).or(to);
        }
        if let Some(n) = to.and_then(|at| run.steps.get(at)).map(|s| s.n) {
            // The newest is followed until another is picked.
            let newest = run.steps.last().is_some_and(|s| s.n == n);
            cx.actions.push(act(TrainingAction::Step((!newest).then_some(n))));
        }
    }

    /// What is drawn, at the left, and the step it is at, at the right.
    fn head(&mut self, ui: &Ui, w: f32, run: &Run, picked: Option<usize>) {
        let words = picked.and_then(|n| run.steps.get(n)).map(|s| step_words(self.measure, s)).unwrap_or_default();
        let room = ui.calc_text_size(&words)[0].ceil() + space::EDGE;
        bar::pane_tools(ui, w, room, |end| match end {
            bar::End::Left => {
                if let Some(n) = tabs::switch(ui, "training-measure", &MEASURES, self.measure as usize) {
                    self.measure = Measure::ALL[n];
                }
            }
            bar::End::Right => bar::said(ui, &words),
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
            does: "The clanker as each step began. The dots are the step's tries",
            points: &points,
            others: &others,
            level: Some(Line { at: even, name: "Even" }),
            ends,
            value: &|v| measure.words(f64::from(v)),
            said: &|n| run.steps.get(n).map(|s| step_words(measure, s)).unwrap_or_default(),
            feet: [&first, &last],
        };
        plot.show(ui, room, picked).picked
    }
}

/// Where the arrows, Home and End go from `on`, among `count` steps.
fn along(ui: &Ui, count: usize, on: Option<usize>) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let on = on.unwrap_or(last);
    [(Key::LeftArrow, on.saturating_sub(1)), (Key::RightArrow, (on + 1).min(last)), (Key::Home, 0), (Key::End, last)]
        .into_iter()
        .find(|(key, to)| ui.is_key_pressed(*key) && *to != on)
        .map(|(_, to)| to)
}

/// The steps, the newest first: the place of the one pressed.
fn table(ui: &Ui, run: &Run, picked: Option<usize>, focused: bool, [w, h]: [f32; 2]) -> Option<usize> {
    let columns = [("Step", 56.0), ("Reward", 88.0), ("Either way", 88.0), ("Won", 72.0), ("Rounds", 72.0), ("Tries that beat it", 0.0)]
        .map(|(title, width)| row::Column { title, width, right: width > 0.0 });
    let _ = row::table_head(ui, "training-steps", &columns, None);
    let mut to = None;
    touch::scroll(ui, "##training-steps", [w, (h - size::BAND).max(1.0)], || {
        for (n, s) in run.steps.iter().enumerate().rev() {
            let within = s.start.within.map_or_else(String::new, |v| format!("{v:.2}"));
            let better = if s.better == 0 { "None".to_owned() } else { format!("{} of {}", s.better, s.tries.len()) };
            let words = [s.n.to_string(), paid(s.start.reward), within, percent(s.start.win), s.start.played.len().to_string(), better];
            let cells = words.each_ref().map(String::as_str);
            let on = row::table_row(ui, &format!("training-step-{}", s.n), &columns, &cells, picked == Some(n), focused, None);
            if on.clicked {
                to = Some(n);
            }
        }
    });
    to
}
