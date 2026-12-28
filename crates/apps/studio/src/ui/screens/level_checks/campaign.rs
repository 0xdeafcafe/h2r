use play_check::{CheckResult, Group, LevelReport, Status};

use crate::ui::kit::{feedback, report, row, words};
use crate::ui::kit::button::Button;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::shell::Cx;

use super::{Ask, LevelChecks, View, levels, status};
use super::detail::{self, label, retry, retry_buttons, select_check, show_check};

impl LevelChecks {
    pub(super) fn campaign(&mut self, cx: &mut Cx<'_, '_>, nav: Area, body: Area) -> Option<Ask> {
        let ui = cx.ui;
        let (option, mut ask) = detail::detail_nav(cx.app, ui, nav);
        let Some(result) = option else {
            detail::no_report(ui, body, "The way through", "Choose a campaign level with a saved report.");
            return ask;
        };
        let level = &result.level;
        let checks = &result.checks;
        let triggers = checks.iter().filter(|row| row.is_campaign_place()).collect::<Vec<_>>();
        let cutscenes = checks.iter().filter(|row| row.is_cutscene()).collect::<Vec<_>>();
        let chosen = cx.app.play_check.page.check.as_deref().and_then(|id| checks.iter().find(|row| row.id == id))
            .or_else(|| triggers.iter().copied().find(|row| row.status == Status::Failed))
            .or_else(|| triggers.first().copied());
        let route = check(&result, "campaign.route");
        let fault = triggers.iter().copied().find(|row| row.status == Status::Failed)
            .or_else(|| checks.iter().find(|r| r.group == Group::Campaign && r.status == Status::Failed));
        let end = check(&result, "campaign.end");
        let reached = number(end, "triggers_reached").or_else(|| number(route, "reached"));
        let total = number(end, "triggers").or_else(|| number(route, "triggers"));
        let run = reached.zip(total).map(|(reached, total)| format!("{reached:.0} of {total:.0}"));
        let title = match (fault, end) {
            (Some(fault), _) if fault.is_campaign_place() && !fault.id.starts_with("campaign.crash.") => {
                let name = trigger_name(fault);
                let progress = run.as_ref().map_or_else(String::new, |run| format!(", {run}"));
                format!("The level gets stuck at {name}{progress}")
            }
            (Some(fault), _) if fault.id.starts_with("campaign.crash.") => "The game stopped during the level".into(),
            (Some(_), _) => "The level check found a fault".into(),
            (None, Some(end)) if end.status == Status::Passed => "The level can be played to the end".into(),
            _ => run.as_ref().map_or_else(|| "The way through is not checked yet".into(), |run| format!("Reached {run} triggers")),
        };
        let note = chosen.or(route).or(end).or(fault).map_or("The report has no observation for this place.", |row| row.message.as_str());
        let severity = if fault.is_some() {
            feedback::Level::Error
        } else if end.is_some_and(|r| r.status == Status::Passed) {
            feedback::Level::Done
        } else {
            feedback::Level::Info
        };

        let mut column = Dock::new(ui, nav);
        column.cut(Edge::Top, Len::Is(report::BAR));
        column.rest().scroll(ui, "##check-campaign-route", |col| {
            col.put(|_| row::group_height(ui, "The way through", report::GROUP));
            if triggers.is_empty() {
                col.inset(Pad::sides(space::EDGE, space::ICON), |col| col.put(|_| {
                    words::note(ui, "Not checked yet", None);
                }));
            }
            for (n, row) in triggers.iter().enumerate() {
                let title = format!("{}  {}", n + 1, trigger_name(row));
                col.put(|_| {
                    if select_check(ui, "checks-trigger", row, &title, chosen.is_some_and(|c| c.id == row.id)) {
                        ask = Some(show_check(View::Campaign, &result, row));
                    }
                });
            }

            col.put(|_| row::group_height(ui, "Checks", report::GROUP));
            for (id, word) in levels::CAMPAIGN_CHECKS.into_iter().zip(["Starts", "Encounters", "Doors and bridges", "Saves", "To the end"]) {
                col.put(|_| {
                    if let Some(row) = check(&result, id) {
                        if select_check(ui, "checks-campaign", row, word, chosen.is_some_and(|c| c.id == row.id)) {
                            ask = Some(show_check(View::Campaign, &result, row));
                        }
                    } else {
                        words::muted(ui, format!("{word}   Not checked yet"));
                    }
                });
            }
            col.put(|_| row::group_height(ui, "Crashes", report::GROUP));
            let mut crashes = checks.iter().filter(|row| row.id.starts_with("campaign.crash.")
                || row.group == Group::Faults && row.status == Status::Failed).peekable();
            if crashes.peek().is_none() {
                col.put(|_| {
                    let count = number(end, "crashes").map_or_else(|| "Not checked yet".into(), |count| format!("{count:.0} observed"));
                    words::muted(ui, count);
                });
            }
            for row in crashes {
                col.put(|_| {
                    if select_check(ui, "checks-campaign-crashes", row, &label(row), chosen.is_some_and(|c| c.id == row.id)) {
                        ask = Some(show_check(View::Campaign, &result, row));
                    }
                });
            }
            col.put(|_| row::group_height(ui, "Played as", report::GROUP));
            col.inset(Pad::sides(space::EDGE, 0.0), |col| {
                col.put(|_| {
                    let difficulty = check(&result, "campaign.difficulty").map_or("Not recorded", |row| row.message.as_str());
                    words::muted(ui, format!("Difficulty   {difficulty}"));
                });
            });
            for (key, name) in [("saves", "Saves observed"), ("played_ticks", "Ticks played")] {
                if let Some(value) = number(end, key) {
                    col.inset(Pad::sides(space::EDGE, 0.0), |col| {
                        col.put(|_| words::muted(ui, format!("{name}   {value:.0}")));
                    });
                }
            }
            col.put(|_| row::group_height(ui, "Cutscenes", report::GROUP));
            if cutscenes.is_empty() {
                col.put(|_| words::muted(ui, "Not checked yet"));
            }
            for row in &cutscenes {
                col.put(|_| {
                    if select_check(ui, "checks-cutscene", row, &cutscene_name(row), chosen.is_some_and(|c| c.id == row.id)) {
                        ask = Some(show_check(View::Campaign, &result, row));
                    }
                });
            }
        });

        let mut dock = Dock::new(ui, body);
        let head = dock.cut(Edge::Top, Len::Is(report::HEAD));
        let retry_row = chosen.filter(|r| r.status == Status::Failed && r.position.is_some()).or(fault);
        let buttons = retry_buttons(cx.app, &result, retry_row, "Try it here");
        if let Some(hit) = report::heading(ui, head, severity, &title, note, &buttons, None) {
            ask = retry(hit, &result, retry_row, Some(Group::Campaign));
        }

        let frames = chosen.map_or(&[][..], |row| row.pictures.as_slice());
        let evidence_id = format!("{}:{}", level.load_name, chosen.map_or("", |row| row.id.as_str()));
        self.evidence.use_frames(&evidence_id, frames.len());
        let foot = dock.cut(Edge::Bottom, Len::Is(report::BAR));
        let button = Button::new("checks-route-overview", "Show the route", "Frames every reported trigger from above")
            .icon(Icon::Path).off(if cx.app.play_check.opening() {
                Some("Wait for the level that is opening")
            } else if !cx.app.play_check_source_is_here(level.game, &level.name) {
                Some("The level's source is unavailable")
            } else {
                (!triggers.iter().any(|r| r.position.is_some())).then_some("The report has no trigger positions")
            });
        if report::actions(ui, foot, "Played · Not reached · Script wait", &[button]).is_some() {
            ask = Some(Ask::Overview { game: level.game, name: level.name.clone() });
        }

        if !frames.is_empty() {
            let film = dock.cut(Edge::Bottom, Len::Is(report::EVIDENCE));
            self.frames(cx, film, frames);
        }
        let picture = dock.rest();
        let frame = self.evidence.shown().and_then(|n| frames.get(n)).and_then(|frame| self.frame_picture(cx, frame));
        if let Some(frame) = frame {
            report::image(ui, picture, Some(frame), Icon::Film);
        } else if detail::world(cx, picture, &result) {
            let camera = cx.app.session.camera();
            let aspect = picture.width() / picture.height().max(1.0);
            let cues: Vec<_> = triggers.iter().enumerate().filter_map(|(n, row)| {
                let at = camera.project(row.position?.map(|v| v as f32), aspect)?;
                Some((row, at, format!("{}", n + 1), trigger_name(row), format!("checks-route-pin-{}", row.id)))
            }).collect();
            let points: Vec<_> = cues.iter().map(|(row, at, number, name, id)| report::Point {
                id, at: *at, label: number, caption: name, status: status(row.status).0, selected: chosen.is_some_and(|r| r.id == row.id),
            }).collect();
            if let Some(n) = report::points(ui, picture, &points, true) {
                ask = Some(show_check(View::Campaign, &result, cues[n].0));
            }
        }

        if frames.is_empty() && let Some(row) = chosen {
            let card = picture.inset(Stick::BottomLeft, [report::NOTE, report::EVIDENCE], Pad::all(space::EDGE));
            card.paint(t::PANE).pad(Pad::all(space::EDGE)).scroll(ui, "##check-campaign-evidence", |col| {
                col.put(|_| row::group_height(ui, if row.is_cutscene() { "Cutscene" } else { "What it was waiting for" }, report::GROUP));
                col.put(|w| words::paragraph(ui, &row.message, t::TEXT, w));
                if row.id.starts_with("campaign.crash.") {
                    for line in &row.log {
                        col.put(|w| words::paragraph(ui, line, t::LABEL, w));
                    }
                }
                if let Some(expected) = &row.expected {
                    col.put(|w| words::paragraph(ui, &format!("Needed   {expected}"), t::LABEL, w));
                }
                if let Some(tick) = row.tick {
                    col.put(|_| words::muted(ui, format!("Tick {tick}")));
                }
                if row.is_cutscene() {
                    col.put(|_| words::muted(ui, "No pictures were recorded for this cutscene."));
                }
            });
        }
        ask
    }
}

fn check<'a>(result: &'a LevelReport, id: &str) -> Option<&'a CheckResult> {
    result.checks.iter().find(|row| row.id == id)
}

fn trigger_name(row: &CheckResult) -> String {
    // Older reports give the trigger's name in the first sentence.
    let tagged = row.message.strip_prefix("Reached ").or_else(|| row.message.strip_prefix("Stopped at "))
        .and_then(|message| message.split_once(", used by ").map(|(trigger, _)| trigger));
    tagged.map_or_else(|| {
        let name = row.id.splitn(3, '.').nth(2).unwrap_or(&row.id);
        if row.id.starts_with("campaign.trigger.") {
            format!("Trigger {name}")
        } else {
            name.replace('_', " ")
        }
    }, str::to_owned)
}

fn number(check: Option<&CheckResult>, key: &str) -> Option<f64> {
    check?.numbers.get(key).copied()
}

fn cutscene_name(row: &CheckResult) -> String {
    row.id.splitn(3, '.').nth(2).unwrap_or("Cutscene").replace('_', " ")
}
