//! The Scenarios pane (docs/apps/studio/design/game-types.md, "Scenarios"):
//! the script's scenarios, how each came out on the fake game, and what the
//! picked one printed. A miss goes to the line of the script it came from.

mod events;

use std::collections::BTreeSet;
use crate::ui::kit::event_strip;

use dear_imgui_rs::Ui;

use crate::app::{Action, App};
use crate::app::rules_edit::cases::{Case, CaseRun, KEPT_SECONDS, Origin, Outcome};
use crate::app::rules_edit::{RulesEditor, byte_at};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::field::Number;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Stick};
use crate::ui::kit::lines::{self, Pick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::{bar, feedback};
use crate::ui::shell::Cx;
use crate::ui::interact;
use ::rules::ide::Position;

const KEEP: &str = "Keep a match###rules-keep-match";
/// The scenario list and the event picture in the document dock.
const CASE_LIST_W: f32 = 224.0;
const EVENT_H: f32 = 60.0;
const EVENT_MIN_W: f32 = 88.0;
/// The seeds a match is played from.
const SEEDS: [f32; 2] = [1.0, 99_999.0];

#[derive(Default)]
pub(super) struct Side {
    /// The scenario whose printout shows.
    pub(super) picked: Option<String>,
    strip: Option<events::Strip>,
    /// Those whose misses are folded away.
    shut: BTreeSet<String>,
    lines: Pick,
    keep: Option<Keep>,
}

/// What Keep a match asks: the scenario's name and the match's seed.
struct Keep {
    name: String,
    seed: f32,
    error: Option<String>,
}

/// The line `line` of the script (from 1) as a place to jump to.
fn place(r: &RulesEditor, line: u32) -> usize {
    byte_at(&r.text, Position { line: line.saturating_sub(1), character: 0 })
}

/// How a scenario stands: its icon, and what is said at its right.
fn stands(run: Option<&CaseRun>, now: bool) -> (Icon, String) {
    let Some(run) = run else { return (Icon::Clock, "not run yet".to_owned()) };
    let (icon, says) = match &run.outcome {
        Outcome::Passed if run.expects => (Icon::Done, format!("{} ticks", run.ticks)),
        Outcome::Passed => (Icon::Info, "ran, and expects nothing".to_owned()),
        Outcome::Failed(_) => (Icon::Error, format!("{} ticks", run.ticks)),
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
            if let Some(fix) = side.picked.as_deref().and_then(|case| app.rules.score_fix(case)) {
                app.rules.jump(fix.byte);
            }
            side.lines.clear();
        }
    }
}

/// What the list was asked.
enum Asked {
    Run(Option<String>),
    Pick(String),
    Line(String, u32),
    Keep,
}

fn tools(ui: &Ui, app: &App, area: Area, count: usize, asked: &mut Option<Asked>) {
    bar::pane_bar(ui, "rules-cases-tools", area.width(), 0.0, |end, _| {
        if end != bar::End::Left {
            return;
        }
        let none = (count == 0).then_some("The script has no scenarios yet");
        let all = Tool::new("rules-cases-run", Icon::Play, "Run them all", "Checks every scenario against this script in a simulation");
        if all.key(Bound::Panel("Run the script's scenarios")).off(none).show(ui) {
            *asked = Some(Asked::Run(None));
        }
        bar::next(ui);
        let keep = Button::new("rules-cases-keep", "Keep a match…", "Simulates a match and saves its result as a test for this script").icon(Icon::Add);
        if bar::centred(ui, size::button(), || keep.off(app.rules.keep_refusal()).show(ui)) {
            *asked = Some(Asked::Keep);
        }
        bar::gap(ui);
        bar::word(ui, &tally(&app.rules, count));
    });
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
        let current = run.is_none_or(|run| r.case_is_now(run));
        let (icon, says) = stands(run, current);
        let under: Vec<(String, Option<u32>)> = match run.map(|r| &r.outcome) {
            Some(Outcome::Failed(misses)) => misses.iter().map(|m| (m.words.clone(), m.line)).collect(),
            Some(Outcome::Refused(_)) => vec![("Cannot run this scenario".to_owned(), None)],
            _ => Vec::new(),
        };
        let open = (!under.is_empty()).then(|| !side.shut.contains(&case.name));
        let does = match &case.from {
            Origin::Builtin(_) => "Comes with the built-in game type".to_owned(),
            Origin::File(path) => path.display().to_string(),
        };
        let id = format!("rules-case-{}", case.name);
        let words = case.name.replace('_', " ").replace("ctf ", "CTF ");
        let picked = side.picked.as_deref() == Some(case.name.as_str());
        let does = format!("{says}. Return runs this scenario. {does}");
        let note = if current { &says[..] } else { "Earlier run" };
        let row = Row::new(&id, &words).icon(icon).note(note).tree(0, open).does(&does).selected(picked, focused);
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
            let link = line.filter(|_| current);
            let note = link.map(|l| format!("Line {l}")).unwrap_or_default();
            let does = match run.map(|r| &r.outcome) {
                Some(Outcome::Refused(why)) => why.as_str(),
                _ if !current => "Run this scenario again to find its line in the edited script",
                _ if link.is_some() => "Show the line that produced this result",
                _ => "Show the trace of this scenario",
            };
            let id = format!("{id}-miss-{n}");
            let words = words.replace(", not ", " instead of ");
            let miss = Row::new(&id, &words).list().tree(1, None).note(&note).does(does).show(ui);
            if miss.clicked || miss.opened {
                *asked = Some(match link {
                    Some(line) => Asked::Line(case.name.clone(), line),
                    None => Asked::Pick(case.name.clone()),
                });
            }
        }
    }
}

/// What the picked one printed, line for line as `h2 rules run --trace`.
fn printout(ui: &Ui, r: &RulesEditor, side: &mut Side, focused: bool, area: Area) {
    let run = side.picked.as_deref().and_then(|p| r.cases.run_of(p));
    let Some(run) = run.filter(|r| !r.printout.is_empty()) else {
        let (title, hint) = if run.is_some() {
            ("No trace", "This scenario could not run. See its reason in the list")
        } else {
            ("No trace yet", "Run a scenario to see its events and calls")
        };
        feedback::empty(ui, "rules-case-none", Icon::Text, title, hint, None, area.size());
        return;
    };
    let mut dock = Dock::new(ui, area);
    let mut reveal = None;
    if side.strip.as_ref().is_none_or(|strip| !strip.matches(run)) {
        side.strip = events::Strip::from_run(run);
        side.lines.clear();
        reveal = Some(side.strip.as_ref().and_then(events::Strip::line).unwrap_or(0));
    }
    let current = r.case_is_now(run);
    let mut lit = None;
    if let Some(strip) = &mut side.strip {
        let n = strip.events.len();
        let need = n as f32 * (EVENT_MIN_W + space::ICON) - space::ICON;
        if n > 0 && area.width() >= need + size::RIGHT.1[0] + space::ICON && area.height() >= size::PANE_TOOLS + EVENT_H {
            let overflow = area.width() - size::RIGHT.1[0] - space::ICON;
            let events = dock.gap(space::ICON).cut(Edge::Left, Len::Is(overflow));
            let mut events = Dock::new(ui, events);
            events.top(size::PANE_TOOLS, |area| bar::pane_bar(ui, "rules-case-event-head", area.width(), 0.0, |end, _| {
                if end == bar::End::Left && let Some(event) = strip.picked.and_then(|i| strip.events.get(i)) {
                    bar::word(ui, &event.detail);
                }
            }));
            let area = events.rest();
            let pictures = area.stick(Stick::Top, [area.width(), EVENT_H]);
            if let Some(i) = pictures.draw(ui, |area| event_strip::show(ui, "case-event", area.size(), &strip.events, strip.picked)).flatten() {
                strip.picked = Some(i);
                side.lines.clear();
                reveal = strip.line();
            }
        }
        lit = strip.line();
    }
    let all: Vec<_> = run.printout.lines().collect();
    let lines = &mut side.lines;
    dock.gap(0.0);
    let pressed = dock.top(size::TOOL, |_| {
        let copy = lines.copy_words(all.len(), "Copy the trace");
        let pressed = Tool::new("rules-case-copy", Icon::Copy, &copy, "Copies the selected lines or the whole trace").key(Bound::Own("Cmd+C")).show(ui);
        bar::next(ui);
        let event = side.strip.as_ref().and_then(|strip| strip.picked.and_then(|i| strip.events.get(i)));
        let words = if !current {
            "Earlier run".into()
        } else if let Some(event) = event {
            format!("Tick {} of {}", event.tick, run.ticks)
        } else {
            format!("{} calls", run.calls)
        };
        bar::word(ui, &words);
        pressed
    }).unwrap_or(false);
    if pressed || lines.keys(ui, focused) {
        interact::set_system_text(ui, &lines.of(&all).unwrap_or(&all).join("\n"));
    }
    let reveal = lines.navigate(ui, focused, all.len()).or(reveal);
    dock.fill(|area| {
        lines::list(ui, "##rules-case-lines", area.size(), all.len(), false, reveal, |n| {
            lines::line(ui, "rules-case-line", n, lines, &(n + 1).to_string(), all[n], t::TEXT, lit == Some(n));
        });
    });
}

fn keep_dialog(ui: &Ui, app: &mut App, side: &mut Side) {
    let Some(mut ask) = side.keep.take() else { return };
    let mut want = true;
    let lead = format!("Keep the first *{KEPT_SECONDS} seconds* of a simulated match to check that the script scores it the same way.");
    crate::ui::kit::dialog::Dialog::new(KEEP).lead(&lead).show(ui, &mut want, |d| {
        d.body(|| {
            let name = Tip::new("Name", "What the scenario is called. Its file is named for the script and this");
            if d.input("Name", "rules-keep-name-value", name, "first blood", &mut ask.name, ask.error.as_deref()) {
                ask.error = None;
            }
            let seed = Tip::new("Seed", "Another number is another match. The same one is the same match every time");
            d.form("Seed", |w| Number::new("rules-keep-seed-value", seed, w).step(1.0, 0).ends(SEEDS).show(ui, &mut ask.seed));
        });
        match d.action("rules-keep-match", "Keep", false, None) {
            Some(true) => match app.rules.keep_match(&ask.name, ask.seed.round() as u64) {
                Ok((path, left)) => {
                    side.picked = path.file_stem().map(|s| s.to_string_lossy().into_owned());
                    let more = if left.is_empty() { String::new() } else { format!(". A file cannot hold {}", left.join(", ")) };
                    app.info(format!("Kept {}{more}", path.display()));
                    true
                }
                Err(why) => {
                    ask.error = Some(why);
                    false
                }
            },
            pressed => pressed.is_some(),
        }
    });
    if want {
        side.keep = Some(ask);
    }
}

pub(super) fn draw(cx: &mut Cx<'_, '_>, side: &mut Side) {
    let ui = cx.ui;
    let area = Area::here(ui, cx.room);
    let cases = cx.app.rules.cases_listed().to_vec();
    if side.picked.as_ref().is_some_and(|p| !cases.iter().any(|c| c.name == *p)) {
        side.picked = None;
    }
    if side.picked.is_none() {
        let r = &cx.app.rules;
        let played = cases.iter().filter_map(|c| r.cases.run_of(&c.name).map(|run| (c, run)));
        side.picked = played.min_by_key(|(_, run)| (!r.case_is_now(run), run.passed())).map(|(case, _)| case.name.clone());
    }
    let mut asked = None;
    if cases.is_empty() {
        let unsaved = cx.app.rules.path.is_none();
        let (hint, act) = if unsaved {
            ("Save the script to keep test matches beside it.", ("Save script", "Save this game type in the selected package"))
        } else if cx.app.rules.keep_refusal().is_some() {
            ("Fix the script before keeping a test match.", ("Show problems", "Show the script errors"))
        } else {
            ("Keep a simulated match to check its score after you edit the script.", ("Keep a match…", "Choose a name and a seed"))
        };
        if feedback::empty(ui, "rules-cases-none", Icon::Play, "Test this script", hint, Some(act), cx.room) {
            if unsaved {
                cx.actions.push(Action::SaveRules);
            } else if cx.app.rules.keep_refusal().is_some() {
                cx.show_pane("problems");
            } else {
                asked = Some(Asked::Keep);
            }
        }
    } else {
        let mut dock = Dock::new(ui, area);
        let beside = dock.rest().width() >= size::RIGHT.0 + size::LEFT.1[0];
        let r = &cx.app.rules;
        let split = side.picked.is_some() && dock.rest().height() >= 5.0 * size::ROW;
        let case_list = if beside {
            dock.gap(space::ICON).cut(Edge::Left, Len::Is(CASE_LIST_W))
        } else if split {
            dock.cut(Edge::Top, Len::Part { share: 0.42, least: 0.0, most: size::LABEL_W })
        } else {
            dock.rest()
        };
        let mut case_list = Dock::new(ui, case_list);
        case_list.top(size::PANE_TOOLS, |area| tools(ui, cx.app, area, cases.len(), &mut asked));
        case_list.rest().scroll(ui, "##rules-cases", |col| col.put(|_| list(ui, r, &cases, side, cx.focused, &mut asked)));
        if beside || split {
            dock.fill(|area| printout(ui, r, side, cx.focused, area));
        }
    }
    match asked {
        Some(Asked::Run(name)) => run(cx.app, side, name.as_deref()),
        Some(Asked::Pick(name)) => {
            side.picked = Some(name);
            side.lines.clear();
        }
        Some(Asked::Line(name, line)) => {
            side.picked = Some(name);
            let at = place(&cx.app.rules, line);
            cx.app.rules.jump(at);
        }
        Some(Asked::Keep) => side.keep = Some(Keep { name: String::new(), seed: SEEDS[0], error: None }),
        None => {}
    }
    keep_dialog(ui, cx.app, side);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_and_return_link_to_the_actual_trace() {
        let mut r = RulesEditor::default();
        r.open_starter("Capture the Flag").unwrap();
        r.cases_run(None).unwrap();
        for (case, names, final_call) in [
            ("ctf_capture", ["Pickup", "Enter", "Score"], "score("),
            ("ctf_flag_return", ["Pickup", "Drop", "Return"], "reset_objective("),
        ] {
            let run = r.cases.run_of(case).unwrap();
            let strip = events::Strip::from_run(run).unwrap();
            assert_eq!(strip.events.iter().map(|e| e.name).collect::<Vec<_>>(), names);
            assert!(strip.lines.windows(2).all(|p| p[0] < p[1]));
            assert!(run.printout.lines().nth(strip.line().unwrap()).unwrap().trim_start().starts_with(final_call));
            assert_eq!(strip.events[0].left.1, Some(0));
            assert_eq!(strip.events[0].right.1, Some(1));
            assert!(strip.matches(run));
            r.cases_run(Some(case)).unwrap();
            assert!(!strip.matches(r.cases.run_of(case).unwrap()));
        }
    }

    #[test]
    fn pressing_a_simulated_event_reveals_its_trace() {
        use crate::app::{Action, Doc};
        use crate::headless::{Headless, ONE_CONTEXT};
        use crate::script::{Button, Step};

        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::new();
        app.rules.open_starter("Capture the Flag").unwrap();
        app.dispatch(Action::OpenDoc(Doc::Rules));
        let mut h = Headless::new([1840.0, 1080.0], 1.0).unwrap();
        h.frames(&mut app, 4).unwrap();
        let press = |h: &mut Headless, app: &mut App, item: &str| {
            h.step(app, &Step::Click(item.into(), Button::Left)).unwrap();
            h.frames(app, 4).unwrap();
        };
        press(&mut h, &mut app, "pane-game-type-scenarios>##rules-cases-run");
        let run = app.rules.cases.run_of("ctf_capture").unwrap();
        let strip = events::Strip::from_run(run).unwrap();
        assert_eq!(run.ticks, 12);
        assert!(h.scene.find("pane-game-type-scenarios>##rules-case-copy").is_ok());
        press(&mut h, &mut app, "pane-game-type-scenarios>##case-event-0");
        let target = format!("pane-game-type-scenarios>##rules-case-line-{}", strip.lines[0]);
        assert!(h.scene.find(&target).is_ok());
    }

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
