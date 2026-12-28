use std::collections::{BTreeMap, BTreeSet};

use dear_imgui_rs::{TableColumnWidth, Ui};
use play_check::{CheckResult, Game, Group, LevelReport, MotionSample, Status};

use crate::ui::kit::{feedback, field::Combo, report, row, tabs, words};
use crate::ui::kit::button::Button;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::shell::Cx;

use super::{Ask, LevelChecks, View, status};
use super::detail::{self, label, retry, retry_buttons, select_check, show_check};

const MOVERS: [Game; 3] = Game::ALL;

#[derive(Default)]
pub(super) struct Physics {
    subject: Option<String>,
    comparison: usize,
    tick: u64,
    trial: String,
}

impl LevelChecks {
    pub(super) fn physics(&mut self, cx: &mut Cx<'_, '_>, nav: Area, body: Area) -> Option<Ask> {
        let ui = cx.ui;
        let (option, mut ask) = detail::detail_nav(cx.app, ui, nav);
        let option = option.or_else(|| {
            cx.app.play_check.entries().iter().filter(|entry| entry.level.game == Game::Halo1)
                .filter_map(|entry| cx.app.play_check.last_for(entry))
                .find(|report| report.checks.iter().any(|row| row.requested_physics.is_some() && !row.numbers.is_empty()))
                .and_then(|report| cx.app.play_check.cached_level(report.level.game, &report.level.name))
        });
        let Some(result) = option else {
            detail::no_report(ui, body, "Halo 1 physics", "Run a Halo level check to measure the player and vehicles.");
            return ask;
        };
        let level = &result.level;
        let trials = trials(&result);
        let subjects: BTreeMap<_, _> = trials.iter().map(|trial| (trial.subject.as_str(), trial.subject_name.as_str())).collect();
        let subjects: Vec<_> = subjects.into_iter().collect();
        let picked = cx.app.play_check.page.check.as_deref();
        let picked = trials.iter().find(|trial| trial.rows.iter().flatten().any(|row| Some(row.id.as_str()) == picked));
        let subject = picked.map(|trial| trial.subject.as_str())
            .or(self.physics.subject.as_deref()).filter(|s| subjects.iter().any(|(id, _)| id == s))
            .or_else(|| subjects.first().map(|(id, _)| *id)).unwrap_or_default().to_owned();
        let chosen = picked.or_else(|| trials.iter().find(|trial| trial.subject == subject));
        let comparison = self.physics.comparison.clamp(1, 2);
        let selected = chosen.and_then(|trial| trial.rows[comparison].or(trial.rows[0]));
        let level_title = cx.app.play_check_level_title(level);
        let choice = chosen.map_or_else(String::new, |trial| format!("{}:{}", level.load_name, trial.id));
        if choice != self.physics.trial {
            self.physics.trial = choice;
            self.physics.tick = 0;
        }

        let mut left = Dock::new(ui, nav);
        left.cut(Edge::Top, Len::Is(report::BAR));
        left.rest().scroll(ui, "##check-physics-trials", |col| {
            col.put(|_| row::group_height(ui, "Halo 1 physics", report::GROUP));
            col.inset(Pad::sides(space::EDGE, space::ICON), |col| col.put(|w| {
                if subjects.is_empty() {
                    words::muted(ui, "Not checked yet");
                    return;
                }
                let index = subjects.iter().position(|(id, _)| *id == subject).unwrap_or_default();
                let names: Vec<_> = subjects.iter().map(|(_, label)| *label).collect();
                let title = if subject == "player" { "Player" } else { "Vehicle" };
                if let Some(i) = Combo::new("checks-physics-subject", Tip::new(title, "Shows another player or vehicle's trials"),
                    names[index], w).choose(ui, &names, index)
                {
                    self.physics.subject = Some(subjects[i].0.into());
                    if let Some(row) = trials.iter().find(|trial| trial.subject == subjects[i].0).and_then(Trial::first) {
                        ask = Some(show_check(View::Physics, &result, row));
                    }
                }
            }));
            col.put(|_| row::group_height(ui, &level_title, report::GROUP));
            for trial in trials.iter().filter(|trial| trial.subject == subject) {
                let Some(row) = trial.first() else { continue };
                col.put(|_| {
                    if select_check(ui, "checks-trial", row, &trial.title, chosen.is_some_and(|c| c.id == trial.id)) {
                        ask = Some(show_check(View::Physics, &result, row));
                    }
                });
            }
            col.inset(Pad::sides(space::EDGE, space::ICON), |col| col.put(|_| {
                words::note(ui, "The Halo 1 column is the recorded measurement with Halo 1 physics. The mover and the recorded numbers are shown for each trial.", None);
            }));
            col.inset(Pad::sides(space::EDGE, space::ICON), |col| col.put(|_| {
                if Button::new("checks-physics-level", "Open level picture", "Frames this trial in the real level")
                    .off((!cx.app.play_check_source_is_here(level.game, &level.name)).then_some("The level's source is unavailable"))
                    .show(ui)
                    && let Some(row) = selected
                {
                    ask = Some(show_check(View::Physics, &result, row));
                }
            }));
        });

        let mut dock = Dock::new(ui, body);
        let head = dock.cut(Edge::Top, Len::Is(report::HEAD));
        let numbers = dock.cut(Edge::Bottom, Len::Is(report::PHYSICS_EVIDENCE));
        let title = chosen.map_or("Halo 1 physics", |trial| trial.title.as_str());
        let note = selected.map_or("Not checked yet", |row| row.message.as_str());
        let tone = selected.map_or(feedback::Level::Info, |row| status(row.status).0);
        let buttons = retry_buttons(cx.app, &result, selected, "Drive it here");
        if let Some(hit) = report::heading(ui, head, tone, title, note, &buttons, None) {
            ask = retry(hit, &result, selected, chosen.map(|row| row.group));
        }

        let world = detail::world(cx, dock.rest(), &result);
        let mut foot = Dock::new(ui, numbers);
        let bar = foot.cut(Edge::Top, Len::Is(report::BAR));
        let mut line = Dock::new(ui, bar.paint(t::WINDOW).pad(Pad::sides(space::EDGE, 0.0)));
        let choices = [
            ("Halo 2", "Compares with the Halo 2 physics measurement"),
            ("Halo 3", "Compares with the Halo 3 physics measurement"),
        ];
        line.cut(Edge::Right, Len::Is(tabs::switch_width(ui, &choices))).draw(ui, |_| {
            if let Some(n) = tabs::switch(ui, "checks-physics-compare", &choices, comparison - 1) {
                self.physics.comparison = n + 1;
                self.physics.tick = 0;
            }
        });
        report::line(ui, line.rest(), t::LABEL, "Side by side");
        let chart = foot.rest();
        if let Some(trial) = chosen {
            let tracks = [trial.rows[0], trial.rows[comparison]].map(|r| r.map_or(&[][..], |r| r.motion.as_slice()));
            let max_tick = tracks.iter().filter_map(|track| Some(track.last()?.tick.checked_sub(track.first()?.tick)?))
                .max().unwrap_or_default();
            let compare_title = if comparison == 1 { "Halo 2 physics" } else { "Halo 3 physics" };
            if let Some(world) = world {
                let names = ["Halo 1 physics", compare_title];
                let points: Vec<_> = tracks.into_iter().enumerate().filter_map(|(n, track)| {
                    let first = track.first()?.tick;
                    let picked = track.iter().min_by_key(|sample| sample.tick.saturating_sub(first).abs_diff(self.physics.tick))?;
                    let at = world.project(picked.position)?;
                    Some(report::Point {
                        id: None,
                        at, label: if n == 0 { "1" } else { "2" }, caption: names[n],
                        status: feedback::Level::Info, selected: true,
                    })
                }).collect();
                report::points(ui, world.area, &points, false);
                let legend = world.area.inset(crate::ui::kit::layout::Stick::TopLeft,
                    [report::TRACE_LEGEND, report::TRIAL], Pad::all(space::EDGE));
                report::trace_key(ui, legend.paint(t::WINDOW).pad(Pad::sides(space::EDGE, 0.0)), names[0], names[1]);
            }
            let mut detail = Dock::new(ui, chart);
            if max_tick > 0 {
                self.physics.tick = self.physics.tick.min(max_tick);
                let footer = detail.cut(Edge::Bottom, Len::Is(report::GROUP));
                let caption = format!("Tick {} of {max_tick}", self.physics.tick);
                report::line(ui, footer, t::LABEL, &caption);
                for (id, name, measure) in [
                    ("checks-physics-speed", "Speed", speed as fn(&MotionSample) -> Option<f32>),
                    ("checks-physics-height", "Height", height),
                ] {
                    let values = tracks.map(|track| trace(track, measure));
                    let area = detail.cut(Edge::Top, Len::Is(report::TRACE_ROW));
                    report::traces(ui, area, id, name, [&values[0], &values[1]], max_tick, &mut self.physics.tick);
                }
            }
            detail.rest().draw(ui, |area| metrics(ui, area, trial, comparison));
        } else {
            detail::no_report(ui, chart, "Not checked yet", "Run a physics check to compare measurements.");
        }
        ask
    }
}

struct Trial<'a> {
    id: String,
    title: String,
    subject: String,
    subject_name: String,
    group: Group,
    rows: [Option<&'a CheckResult>; 3],
}

impl<'a> Trial<'a> {
    fn first(&self) -> Option<&'a CheckResult> {
        self.rows.iter().flatten().copied().next()
    }
}

fn trials(result: &LevelReport) -> Vec<Trial<'_>> {
    let mut trials = BTreeMap::<_, Trial<'_>>::new();
    for row in &result.checks {
        if !matches!(row.group, Group::Walk | Group::Vehicles) {
            continue;
        }
        let Some((_, id)) = row.id.strip_prefix("physics.").and_then(|id| id.split_once('.')) else { continue };
        let Some(which) = row.requested_physics.and_then(|game| MOVERS.iter().position(|mover| *mover == game)) else { continue };
        let subject = match row.group {
            Group::Walk => "player",
            _ => row.thing.as_deref().or_else(|| {
                let remaining = id.strip_prefix("vehicles.")?;
                remaining.rsplit_once(".seat.").or_else(|| remaining.rsplit_once(".drive.")).map(|(name, _)| name)
                    .or_else(|| remaining.rsplit_once('.').map(|(name, _)| name))
            }).unwrap_or("vehicles"),
        };
        let trial = trials.entry(id).or_insert_with(|| Trial {
            id: id.into(),
            title: label(row),
            subject: subject.into(),
            subject_name: subject_name(row, subject),
            group: row.group,
            rows: [None; 3],
        });
        trial.rows[which] = Some(row);
    }
    trials.into_values().collect()
}

fn subject_name(row: &CheckResult, subject: &str) -> String {
    if subject == "player" { return "Player".into(); }
    let which = subject.strip_prefix("vehicles:").map_or_else(
        || subject.strip_prefix("tag.").unwrap_or(subject).rsplit(['\\', '/']).next().unwrap_or(subject).replace('_', " "),
        |n| format!("Vehicle {n}"),
    );
    row.subject.as_ref().map_or(which.clone(), |name| {
        let name = name.rsplit(['\\', '/']).next().unwrap_or(name).replace('_', " ");
        if let Some(n) = subject.strip_prefix("vehicles:") { format!("{name} · {n}") } else { name }
    })
}

fn metrics(ui: &Ui, area: Area, trial: &Trial<'_>, comparison: usize) {
    let pair = [trial.rows[0], trial.rows[comparison]];
    let has: BTreeSet<_> = pair.into_iter().flatten().flat_map(|row| row.numbers.keys()).collect();
    let Some(table) = row::Table::data(ui, "##checks-physics-numbers", 3, area.size()) else { return };
    for title in ["Measure", "Halo 1 physics", if comparison == 1 { "Halo 2 physics" } else { "Halo 3 physics" }] {
        table.column(title, Some(TableColumnWidth::Stretch(1.0)));
    }
    table.freeze_head();
    table.head(&[]);
    table.row(report::GROUP);
    table.cell(0);
    words::muted(ui, "Verdict");
    for (n, check) in pair.iter().enumerate() {
        table.cell(n + 1);
        let (tone, word) = status(check.map_or(Status::NotRun, |row| row.status));
        report::verdict(ui, tone, word);
    }
    table.row(report::GROUP);
    table.cell(0);
    words::muted(ui, "Recorded mover");
    for (n, check) in pair.into_iter().enumerate() {
        table.cell(n + 1);
        words::muted(ui, check.and_then(|row| row.moved_by).map_or("Not checked yet", super::game_name));
    }
    for key in has {
        table.row(report::GROUP);
        table.cell(0);
        words::coloured(ui, t::TEXT, metric_name(key));
        for (n, check) in pair.into_iter().enumerate() {
            table.cell(n + 1);
            let value = check.and_then(|row| row.numbers.get(key)).map_or_else(|| "Not checked yet".into(), |value| format!("{value:.3}"));
            words::coloured(ui, t::LABEL, value);
        }
    }
}

fn metric_name(key: &str) -> String {
    match key {
        "distance" => "Distance (units)".into(),
        "forward_distance" => "Forward distance (units)".into(),
        "turn_degrees" => "Turn (degrees)".into(),
        "height" => "Height (units)".into(),
        "height_change" => "Height change (units)".into(),
        "speed_before" => "Speed before (units a second)".into(),
        "speed_after" => "Speed after (units a second)".into(),
        "peak_speed" => "Peak speed (units a second)".into(),
        _ => key.replace('_', " "),
    }
}

fn height(sample: &MotionSample) -> Option<f32> {
    Some(sample.position[2] as f32)
}

fn speed(sample: &MotionSample) -> Option<f32> {
    sample.speed.map(|speed| speed as f32)
}

fn trace(samples: &[MotionSample], value: fn(&MotionSample) -> Option<f32>) -> Vec<(u64, f32)> {
    let Some(first) = samples.first() else { return Vec::new() };
    samples.iter().filter_map(|sample| {
        let value = value(sample)?;
        if !value.is_finite() { return None; }
        Some((sample.tick.checked_sub(first.tick)?, value))
    }).collect()
}
