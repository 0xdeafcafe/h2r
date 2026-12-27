//! The Scenarios pane (docs/apps/studio/design/game-types.md, "Scenarios"):
//! the script's scenarios, how each came out on the fake game, and what the
//! picked one printed. A miss goes to the line of the script it came from.

use std::collections::BTreeSet;

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::app::rules_edit::cases::{Case, CaseRun, KEPT_SECONDS, Origin, Outcome};
use crate::app::rules_edit::{RulesEditor, byte_at};
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::{Number, TextField, returned};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::lines::{self, Pick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::kit::words::paragraph;
use crate::ui::kit::{bar, feedback};
use crate::ui::shell::Cx;
use crate::ui::{controls, interact};
use ::rules::ide::Position;

const KEEP: &str = "Keep a match###rules-keep-match";
/// The list's width beside a printout, and the pane's from which both show.
const LIST_W: f32 = 420.0;
const BESIDE: f32 = 760.0;
/// The seeds a match is played from.
const SEEDS: [f32; 2] = [1.0, 99_999.0];

#[derive(Default)]
pub(super) struct Side {
    /// The scenario whose printout shows.
    picked: Option<String>,
    /// Those whose misses are folded away.
    shut: BTreeSet<String>,
    lines: Pick,
    keep: Option<Keep>,
}

/// What Keep a match asks: the scenario's name and the match's seed.
struct Keep {
    name: String,
    seed: f32,
}

/// The line `line` of the script (from 1) as a place to jump to.
fn place(r: &RulesEditor, line: u32) -> usize {
    byte_at(&r.text, Position { line: line.saturating_sub(1), character: 0 })
}

/// How a scenario stands: its icon, and what is said at its right.
fn stands(run: Option<&CaseRun>, now: bool) -> (Icon, String) {
    let Some(run) = run else { return (Icon::Clock, "not run yet".to_owned()) };
    let (icon, says) = match &run.outcome {
        Outcome::Passed if run.expects => (Icon::Done, format!("passed, {} ticks", run.ticks)),
        Outcome::Passed => (Icon::Info, "ran, and expects nothing".to_owned()),
        Outcome::Failed(misses) => (Icon::Error, format!("failed, {} missed", misses.len())),
        Outcome::Refused(_) => (Icon::Warning, "did not run".to_owned()),
    };
    (icon, if now { says } else { format!("{says}, before the last change") })
}

/// Run one, or all of them, with the first that failed picked.
pub(super) fn run(app: &mut App, side: &mut Side, name: Option<&str>) {
    match app.rules.cases_run(name) {
        Err(why) => app.error(why),
        Ok(_) => {
            let failed = {
                let r = &mut app.rules;
                let list = r.cases_listed().to_vec();
                list.into_iter().find(|c| r.cases.run_of(&c.name).is_some_and(|run| !run.passed())).map(|c| c.name)
            };
            side.picked = name.map(str::to_owned).or(failed).or(side.picked.take());
            side.lines.clear();
        }
    }
}

/// What the list was asked.
enum Asked {
    Run(Option<String>),
    Pick(String),
    Line(u32),
    Keep,
}

fn tools(ui: &Ui, app: &App, w: f32, count: usize, asked: &mut Option<Asked>) {
    let [x, y] = ui.cursor_screen_pos();
    bar::ground(ui, w, size::PANE_TOOLS);
    let none = (count == 0).then_some("The script has no scenarios yet");
    let all = Tool::new("rules-cases-run", Icon::Play, "Run them all", "Runs every scenario on the fake game and checks how it came out");
    if all.key(Bound::Panel("Run the script's scenarios")).off(none).show(ui) {
        *asked = Some(Asked::Run(None));
    }
    bar::next(ui);
    let keep = Tool::new("rules-cases-keep", Icon::Add, "Keep a match", "Plays a match with invented players and keeps it as a scenario of this script");
    if keep.off(app.rules.keep_refusal()).show(ui) {
        *asked = Some(Asked::Keep);
    }
    bar::gap(ui);
    bar::word(ui, &tally(&app.rules, count));
    end_at(ui, [x, y + size::PANE_TOOLS]);
}

/// `2 failed of 8`, `8 passed`, `8, none run yet`.
fn tally(r: &RulesEditor, count: usize) -> String {
    let ran = r.cases.ran();
    match (ran, r.cases.failed()) {
        (0, _) => format!("{count}, none run yet"),
        (_, 0) => format!("{ran} of {count} passed"),
        (_, failed) => format!("{failed} of {count} failed"),
    }
}

fn list(ui: &Ui, r: &RulesEditor, cases: &[Case], side: &mut Side, focused: bool, asked: &mut Option<Asked>) {
    for case in cases {
        let run = r.cases.run_of(&case.name);
        let (icon, says) = stands(run, run.is_some_and(|run| r.case_is_now(run)));
        let under: Vec<(String, Option<u32>)> = match run.map(|r| &r.outcome) {
            Some(Outcome::Failed(misses)) => misses.iter().map(|m| (m.words.clone(), m.line)).collect(),
            Some(Outcome::Refused(why)) => vec![(why.clone(), None)],
            _ => Vec::new(),
        };
        let open = (!under.is_empty()).then(|| !side.shut.contains(&case.name));
        let does = match &case.from {
            Origin::Builtin(_) => "Comes with the built-in game type".to_owned(),
            Origin::File(path) => path.display().to_string(),
        };
        let id = format!("rules-case-{}", case.name);
        let words = case.name.replace('_', " ");
        let picked = side.picked.as_deref() == Some(case.name.as_str());
        let row = Row::new(&id, &words).icon(icon).note(&says).tree(0, open).does(&does).selected(picked, focused);
        let hit = row.trail_on_hover(Icon::Play, "Run it", "Runs this scenario").show(ui);
        if let Some(open) = hit.fold {
            if open { side.shut.remove(&case.name) } else { side.shut.insert(case.name.clone()) };
        }
        if hit.trail || hit.opened {
            *asked = Some(Asked::Run(Some(case.name.clone())));
        } else if hit.clicked {
            *asked = Some(Asked::Pick(case.name.clone()));
        }
        if let Some(_menu) = menu::context(ui, &id, &hit.at) {
            if MenuRow::new("rules-case-run", "Run it").icon(Icon::Play).does("Runs this scenario").show(ui) {
                *asked = Some(Asked::Run(Some(case.name.clone())));
            }
            let file = match &case.from {
                Origin::File(path) => Some(path),
                Origin::Builtin(_) => None,
            };
            let off = file.is_none().then_some("It is no file: it comes with the built-in game type");
            if MenuRow::new("rules-case-path", "Copy its path").icon(Icon::Copy).does("Copies where its file is").off(off).show(ui)
                && let Some(path) = file
            {
                interact::set_system_text(ui, &path.display().to_string());
            }
        }
        if open != Some(true) {
            continue;
        }
        for (n, (words, line)) in under.iter().enumerate() {
            let note = line.map(|l| format!("line {l}")).unwrap_or_default();
            let does = if line.is_some() { "Press to go to the line it came from" } else { "" };
            let miss = Row::new(&format!("{id}-miss-{n}"), words).tree(1, None).note(&note).does(does).show(ui);
            if let Some(line) = line.filter(|_| miss.clicked || miss.opened) {
                *asked = Some(Asked::Line(line));
            }
        }
    }
}

/// What the picked one printed, line for line as `h2 rules run --trace`.
fn printout(ui: &Ui, run: Option<&CaseRun>, lines: &mut Pick, focused: bool, room: [f32; 2]) {
    let Some(run) = run.filter(|r| !r.printout.is_empty()) else {
        feedback::empty(ui, "rules-case-none", Icon::Text, "Nothing printed yet", "Run a scenario and pick it to read what it did", None, room);
        return;
    };
    let all: Vec<&str> = run.printout.lines().collect();
    if lines.keys(ui, focused) {
        interact::set_system_text(ui, &lines.of(&all).unwrap_or(&all).join("\n"));
    }
    let reveal = lines.navigate(ui, focused, all.len());
    lines::list(ui, "##rules-case-lines", room, all.len(), false, reveal, |n| {
        lines::line(ui, "rules-case-line", n, lines, &(n + 1).to_string(), all[n], t::TEXT, false);
    });
}

fn keep_dialog(ui: &Ui, app: &mut App, side: &mut Side) {
    let Some(mut ask) = side.keep.take() else { return };
    let mut want = true;
    let mut go = false;
    crate::ui::kit::dialog::dialog(ui, KEEP, &mut want, [440.0, 190.0], [560.0, 320.0], || {
        let w = ui.content_region_avail()[0];
        let about = format!(
            "Plays the first {KEPT_SECONDS} seconds of a match between invented players and keeps it beside the script. From then on it passes while the script scores that match the same."
        );
        paragraph(ui, &about, t::LABEL, w);
        ui.dummy([0.0, space::WORD]);
        let name = Tip::new("Name", "What the scenario is called. Its file is named for the script and this");
        if ui.is_window_appearing() {
            ui.set_keyboard_focus_here();
        }
        let mut entered = false;
        Property { id: "rules-keep-name", tip: name, ..Property::default() }.show(ui, |w, _| {
            TextField::new("rules-keep-name-value", name, "first blood", w).show(ui, &mut ask.name);
            entered = returned(ui);
        });
        let seed = Tip::new("Seed", "Another number is another match. The same one is the same match every time");
        Property { id: "rules-keep-seed", tip: seed, ..Property::default() }.show(ui, |w, _| {
            Number::new("rules-keep-seed-value", seed, w).step(1.0, 0).ends(SEEDS).show(ui, &mut ask.seed);
        });
        ui.dummy([0.0, space::WORD]);
        let foot = menu::dialog_foot_typed(ui, "rules-keep-match", "Keep", None, entered);
        go = foot == Some(true);
        foot.is_some()
    });
    if go {
        match app.rules.keep_match(&ask.name, ask.seed.round() as u64) {
            Ok((path, left)) => {
                side.picked = path.file_stem().map(|s| s.to_string_lossy().into_owned());
                let more = if left.is_empty() { String::new() } else { format!(". A file cannot hold {}", left.join(", ")) };
                app.info(format!("Kept {}{more}", path.display()));
            }
            Err(why) => app.error(why),
        }
    } else if want {
        side.keep = Some(ask);
    }
}

pub(super) fn draw(cx: &mut Cx<'_, '_>, side: &mut Side) {
    let ui = cx.ui;
    let [w, h] = cx.room;
    let [x, y] = ui.cursor_screen_pos();
    let cases = cx.app.rules.cases_listed().to_vec();
    if side.picked.as_ref().is_some_and(|p| !cases.iter().any(|c| c.name == *p)) {
        side.picked = None;
    }
    let mut asked = None;
    tools(ui, cx.app, w, cases.len(), &mut asked);
    let room = [w, (h - size::PANE_TOOLS).max(1.0)];
    if cases.is_empty() {
        let off = cx.app.rules.keep_refusal();
        let hint = off.unwrap_or("Keep a match of it: it passes while the script scores that match the same");
        let act = off.is_none().then_some(("Keep a match\u{2026}", "Plays a match with invented players and keeps it as a scenario"));
        if feedback::empty(ui, "rules-cases-none", Icon::Play, "No scenarios try this script yet", hint, act, room) {
            asked = Some(Asked::Keep);
        }
    } else {
        let beside = w >= BESIDE;
        let list_w = if beside { LIST_W } else { w };
        let r = &cx.app.rules;
        scroll(ui, "##rules-cases", [list_w, room[1]], || list(ui, r, &cases, side, cx.focused, &mut asked));
        if beside {
            ui.set_cursor_screen_pos([x + list_w + space::ICON, y + size::PANE_TOOLS]);
            let run = side.picked.as_deref().and_then(|p| r.cases.run_of(p));
            printout(ui, run, &mut side.lines, cx.focused, [w - list_w - space::ICON, room[1]]);
        }
    }
    match asked {
        Some(Asked::Run(name)) => run(cx.app, side, name.as_deref()),
        Some(Asked::Pick(name)) => {
            side.picked = Some(name);
            side.lines.clear();
        }
        Some(Asked::Line(line)) => {
            let at = place(&cx.app.rules, line);
            cx.app.rules.jump(at);
        }
        Some(Asked::Keep) => side.keep = Some(Keep { name: String::new(), seed: SEEDS[0] }),
        None => {}
    }
    keep_dialog(ui, cx.app, side);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_is_counted_and_the_one_that_failed_is_picked() {
        let mut app = App::new();
        app.rules.open_starter("Slayer").unwrap();
        app.rules.refresh();
        let mut side = Side::default();
        let count = app.rules.cases_listed().len();
        assert!(count > 0, "Slayer comes with a scenario");
        assert_eq!(tally(&app.rules, count), format!("{count}, none run yet"));
        run(&mut app, &mut side, None);
        assert_eq!(tally(&app.rules, count), format!("{count} of {count} passed"));
        assert_eq!(side.picked, None);

        // A script that no longer scores fails it, and that one is picked.
        let text = app.rules.text.replace("score(killer, kill_points)", "score(killer, 0)");
        assert_ne!(text, app.rules.text, "Slayer scores a kill in these words");
        app.rules.set_text(text);
        let name = app.rules.cases_listed()[0].name.clone();
        let before = app.rules.cases.run_of(&name).unwrap().clone();
        assert!(stands(Some(&before), app.rules.case_is_now(&before)).1.ends_with("before the last change"));
        run(&mut app, &mut side, None);
        assert_eq!(side.picked.as_deref(), Some(name.as_str()));
        assert!(tally(&app.rules, count).ends_with("failed"));
        assert_eq!(stands(app.rules.cases.run_of(&name), true).0, Icon::Error);
    }
}
