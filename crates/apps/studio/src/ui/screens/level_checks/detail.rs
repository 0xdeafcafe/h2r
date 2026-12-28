use dear_imgui_rs::Ui;
use play_check::{CheckResult, Game, Group, LevelReport, Status};

use crate::ui::kit::{bar, card::Shown, feedback, report, row, touch, words};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::shell::Cx;
use crate::App;

use super::{Ask, LevelChecks, View, back, first_fault, levels, status};

impl LevelChecks {
    pub(super) fn fault(&mut self, cx: &mut Cx<'_, '_>, nav: Area, body: Area) -> Option<Ask> {
        let ui = cx.ui;
        let (option, mut ask) = detail_nav(cx.app, ui, nav);
        let Some(result) = option else {
            no_report(ui, body, "No saved checks", "Run a level check to see its results.");
            return ask;
        };
        let level = &result.level;
        let chosen = cx.app.play_check.page.check.as_deref()
            .and_then(|id| result.checks.iter().find(|row| row.id == id))
            .or_else(|| first_fault(&result));
        let level_title = cx.app.play_check_level_title(level);
        let known = chosen.is_some_and(|check| cx.app.play_check.known_fault(level.game, &level.name, &check.id));

        let mut left = Dock::new(ui, nav);
        left.cut(Edge::Top, Len::Is(report::BAR));
        left.rest().scroll(ui, "##check-faults", |col| {
            col.put(|_| row::group_height(ui, &level_title, report::GROUP));
            col.put(|_| row::group_height(ui, "Checks", report::GROUP));
            for (group, heading, icon) in [
                (Group::Opens, "Opens", Icon::Level),
                (Group::Spawns, "Spawns", Icon::Players),
                (Group::Walk, "Walking", Icon::Path),
                (Group::Weapons, "Weapons", Icon::Weapon),
                (Group::Vehicles, "Vehicles", Icon::Vehicle),
                (Group::Matches, "Game types", Icon::Flag),
                (Group::Faults, "Crashes", Icon::Warning),
            ] {
                let checks: Vec<_> = levels::checks_in(Some(&result), group).collect();
                let (passed, failed, unmeasured) = levels::tally(checks.iter().copied());
                let note = if failed != 0 { format!("{failed} faults") } else if passed != 0 {
                    format!("{passed} of {}", passed + unmeasured)
                } else { "Not checked yet".to_owned() };
                col.put(|_| {
                    row::Row::new(&format!("checks-fault-group-{}", group.name()), heading).icon(icon).note(&note).show(ui);
                });
                for check in checks.into_iter().filter(|row| row.status == Status::Failed || chosen.is_some_and(|c| c.id == row.id)) {
                    let picked = chosen.is_some_and(|c| c.id == check.id);
                    col.put(|_| {
                        if select_check(ui, "checks-fault", check, &label(check), picked) {
                            ask = Some(show_check(View::Fault, &result, check));
                        }
                    });
                }
            }
            col.put(|_| row::group_height(ui, "This fault", report::GROUP));
            col.inset(Pad::sides(space::EDGE, space::ICON), |col| col.put(|w| {
                if let Some(check) = chosen {
                    words::paragraph(ui, &check.message, t::TEXT, w);
                    words::muted(ui, if known { "Known fault" } else { "No known mark" });
                } else {
                    words::note(ui, "No fault is selected.", None);
                }
            }));
            col.inset(Pad::sides(space::EDGE, space::ICON), |col| col.put(|_| {
                if Button::new("checks-physics-here", "Physics", "Compares the movement results for this level")
                    .off((level.game != Game::Halo1).then_some("Choose a Halo level to compare its movement")).show(ui)
                {
                    ask = Some(Ask::Show(View::Physics, level.game, Some(level.name.clone()), None));
                }
            }));
        });

        let mut dock = Dock::new(ui, body);
        let head = dock.cut(Edge::Top, Len::Is(report::HEAD));
        let evidence = dock.cut(Edge::Bottom, Len::Is(report::EVIDENCE));
        let picture = dock.rest();
        let title = chosen.map_or_else(|| if result.checks.is_empty() { "Not checked yet".into() } else { "No saved faults".into() }, label);
        let detail = chosen.map_or("Checks without a result are marked Not checked yet.", |row| row.message.as_str());
        let tone = chosen.map_or(feedback::Level::Info, |row| status(row.status).0);
        let buttons = retry_buttons(cx.app, &result, chosen, "Try it here");
        if let Some(n) = report::heading(ui, head, tone, &title, detail, &buttons, None) {
            ask = retry(n, &result, chosen, chosen.map(|row| row.group));
        }

        let frames = chosen.map_or(&[][..], |c| c.pictures.as_slice());
        let frame = cx.app.play_check.page.picture.and_then(|n| frames.get(n)).and_then(|frame| self.frame_picture(cx, frame));
        if let Some(frame) = frame {
            report::image(ui, picture, Some(frame), Icon::Picture);
        } else {
            if let Some(world) = world(cx, picture, &result) && let Some(row) = chosen && let Some(p) = row.position {
                if let Some(at) = world.project(p) {
                    report::points(ui, world.area, &[report::Point {
                        id: "checks-fault-place", at, label: "!", caption: &title, status: tone, selected: true,
                    }], false);
                }
            }
        }
        let mut foot = Dock::new(ui, evidence);
        let bar = foot.cut(Edge::Top, Len::Is(report::BAR));
        let check_buttons = fault_buttons(cx.app, &result, chosen, known);
        if let Some(hit) = report::actions(ui, bar, "Up to the moment", &check_buttons) {
            ask = chosen.map(|check| if hit == 0 {
                Ask::Open { game: level.game, name: level.name.clone(), check: check.id.clone(), play: false }
            } else {
                Ask::Known { game: level.game, name: level.name.clone(), check: check.id.clone(), known: !known }
            });
        }
        if frames.is_empty() {
            foot.rest().scroll(ui, "##check-fault-evidence", |col| {
                col.inset(Pad::all(space::EDGE), |col| {
                    let expected = chosen.and_then(|row| row.expected.as_deref()).unwrap_or("Not recorded");
                    col.put(|w| words::paragraph(ui, &format!("Expected   {expected}"), t::LABEL, w));
                    col.put(|w| words::paragraph(ui, &format!("Found   {detail}"), t::TEXT, w));
                    col.put(|_| words::muted(ui, "No pictures were recorded for this check."));
                });
            });
        } else {
            self.frames(cx, foot.rest(), frames);
        }
        ask
    }

    pub(super) fn frame_picture(&mut self, cx: &mut Cx<'_, '_>, frame: &str) -> Option<Shown> {
        let key = format!("check-evidence/{}/{}", cx.app.play_check.out().display(), frame);
        let picture = self.art.entry(key.clone()).or_insert_with(|| cx.app.play_check.saved_picture(frame)).as_ref()?;
        self.pictures.picture(cx.gpu, &key, picture).map(|id| (id, [picture.width, picture.height]))
    }

    pub(super) fn frames(&mut self, cx: &mut Cx<'_, '_>, area: Area, frames: &[String]) {
        area.scroll_across(cx.ui, "##check-frames", || {
            for (n, frame) in frames.iter().enumerate() {
                if n != 0 { bar::next(cx.ui); }
                let title = std::path::Path::new(frame).file_stem().and_then(|stem| stem.to_str())
                    .map_or_else(|| format!("Picture {}", n + 1), |stem| stem.replace(['-', '_'], " "));
                let pic = self.frame_picture(cx, frame);
                if report::frame(cx.ui, &format!("checks-frame-{n}"), &title, pic, cx.app.play_check.page.picture == Some(n)) {
                    let pick = (cx.app.play_check.page.picture != Some(n)).then_some(n);
                    if let Err(why) = cx.app.play_check_picture(pick) {
                        cx.app.error(why);
                    }
                }
            }
        });
    }
}

pub(super) fn detail_nav(app: &App, ui: &Ui, nav: Area) -> (Option<LevelReport>, Option<Ask>) {
    let state = &app.play_check.page;
    let game = state.game.unwrap_or(Game::Halo1);
    let result = state.level.as_deref().and_then(|name| app.play_check.level(game, name).ok());
    let head = nav.stick(Stick::Top, [nav.width(), report::BAR]);
    let back = head.pad(Pad::sides(space::EDGE, 0.0)).draw(ui, |_| back(ui, game)).flatten();
    (result, back)
}

pub(super) fn no_report(ui: &Ui, area: Area, title: &str, note: &str) {
    area.draw(ui, |area| { feedback::empty(ui, "checks-no-report", Icon::Level, title, note, None, area.size()); });
}

pub(super) struct World {
    pub area: Area,
    camera: scenario_edit::geometry::Camera,
}

impl World {
    pub(super) fn project(&self, position: [f64; 3]) -> Option<[f32; 2]> {
        self.camera.project(position.map(|v| v as f32), self.area.width() / self.area.height().max(1.0))
    }
}

pub(super) fn world(cx: &mut Cx<'_, '_>, area: Area, result: &LevelReport) -> Option<World> {
    let level = &result.level;
    let correct = if level.game == Game::Halo2 {
        cx.app.loaded_map() == Some(level.name.as_str())
    } else {
        h1_store::key::split_map_name(cx.app.loaded_map().unwrap_or_default()).is_some_and(|(game, name)| {
            game.dir() == level.game.name() && name == level.name
        })
    };
    if !correct || cx.app.play_check.opening() {
        let title = if cx.app.play_check.opening() { "Opening the level…" } else { "No level picture" };
        let note = cx.app.play_check.open_error().unwrap_or("The level's source needs to be available to show its picture.");
        no_report(cx.ui, area, title, note);
        return None;
    }
    let ui = cx.ui;
    area.draw(ui, |area| {
        let mut world = None;
        touch::still(ui, "##check-level-picture", area.size(), || {
            cx.studio.play.prepare_world(cx.app);
            let shown = cx.studio.take_world_picture(cx.app);
            let room = crate::ui::game_view::pane(ui).0;
            let surface = Area::here(ui, room);
            let feed = if shown.level {
                cx.app.pairing.level_view.picture()
            } else if shown.engine {
                cx.app.pairing.picture.as_ref()
            } else {
                None
            };
            let frame = feed.and_then(|feed| feed.frame());
            if let Some(frame) = frame {
                let dims = [frame.width, frame.height];
                let pose = crate::play::camera::Pose::of(cx.app.session.camera(), room[0] / room[1]);
                if let Some(pose) = pose {
                    let crop = crate::play::pane_size::crop(room, dims, 1.0);
                    let camera = crate::ui::game_view::picture_camera(pose, frame.camera, dims, crop);
                    world = Some(World { area: surface, camera });
                }
            }
            cx.studio.draw_world_picture(ui, cx.app, cx.gpu, shown, cx.actions);
        });
        world
    }).flatten()
}

pub(super) fn retry_buttons<'a>(app: &'a App, result: &LevelReport, check: Option<&CheckResult>, try_words: &'a str) -> [Button<'a>; 2] {
    let level = &result.level;
    let source = (!app.play_check_source_is_here(level.game, &level.name)).then_some("The level's source is unavailable");
    [
        Button::new("checks-run-again", "Run this again", "Checks this level again and compares it with its saved verdicts")
            .icon(Icon::Repeat).off(app.play_check_run_off().or(source)),
        Button::new("checks-try-here", try_words, "Starts the game at the recorded position")
            .tone(Tone::Primary).off(app.play_check_try_off().or(source).or(match check {
                Some(c) if c.position.is_some() => None,
                Some(_) => Some("This check did not record a position"),
                _ => Some("Select a check with a recorded position"),
            })),
    ]
}

fn fault_buttons<'a>(app: &'a App, result: &LevelReport, chosen: Option<&CheckResult>, known: bool) -> [Button<'a>; 2] {
    let unavailable = (!app.play_check_source_is_here(result.level.game, &result.level.name))
        .then_some("The level's source is unavailable");
    let pick = (!chosen.is_some_and(|row| row.status == Status::Failed)).then_some("Select a saved fault first");
    [
        Button::new("checks-open-here", "Open in the level", "Opens World and frames this fault without starting the game")
            .off(unavailable.or(pick).or(app.play_check.opening().then_some("Wait for the level that is opening"))),
        Button::new("checks-known", if known { "Clear known mark" } else { "Mark as known" }, "Changes whether this is a known fault. Undo reverts the mark")
            .off(app.play_check.known_off().or(pick)),
    ]
}

pub(super) fn retry(pressed: usize, result: &LevelReport, row: Option<&CheckResult>, group: Option<Group>) -> Option<Ask> {
    let level = &result.level;
    if pressed == 1 {
        return row.map(|c| Ask::Open { game: level.game, name: level.name.clone(), check: c.id.clone(), play: true });
    }
    Some(Ask::Run(crate::app::play_check::Spec {
        game: Some(level.game.name().into()),
        level: Some(level.name.clone()),
        only: group.map(|g| g.name().into()),
        difficulty: result.checks.iter().find(|r| r.id == "campaign.difficulty").map(|r| r.message.clone()),
        ..Default::default()
    }))
}

pub(super) fn show_check(view: View, result: &LevelReport, row: &CheckResult) -> Ask {
    Ask::Show(view, result.level.game, Some(result.level.name.clone()), Some(row.id.clone()))
}

pub(super) fn select_check(ui: &Ui, prefix: &str, check: &CheckResult, label: &str, selected: bool) -> bool {
    let (severity, verdict) = status(check.status);
    let hit = row::Row::new(&format!("{prefix}-{}", check.id), label).list()
        .icon(severity.icon()).selected(selected, true).note(verdict)
        .does("Shows the saved result and looks at its recorded place").show(ui);
    hit.clicked || hit.opened
}

pub(super) fn label(check: &CheckResult) -> String {
    let id = check.id.split_once("physics.").and_then(|(_, step)| step.split_once('.')).map_or(check.id.as_str(), |(_, id)| id);
    let name = match id {
        "opens" => "Opens",
        "walk.stand" => "Stand still",
        "walk.forward" => "Walk forwards",
        "walk.jump" => "Jump",
        "walk.crouch" => "Crouch",
        "campaign.route" => "The way through",
        "campaign.control" => "Starts",
        "campaign.encounters" => "Encounters",
        "campaign.script_devices" => "Doors and bridges",
        "campaign.checkpoint" => "Saves",
        "campaign.end" => "To the end",
        any if any.contains(".drive.") || any.contains(".seat.") => match any.rsplit('.').next() {
            Some("forward") => "Full throttle",
            Some("turn") => "Turning circle",
            Some("brake" | "stop") => "Coast to a stop",
            Some("enter") => "Get in",
            Some("exit") => "Get out",
            Some("fly") => "Climb",
            _ => any,
        },
        any => any,
    };
    name.to_owned()
}
