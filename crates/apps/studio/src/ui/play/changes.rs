//! The World playtest's change summary.

use dear_imgui_rs::Ui;
use scenario_edit::layers::LayerId;
use serde_json::Value;

use crate::app::frame::plural;
use crate::app::graph::Address;
use crate::app::tag_api;
use crate::app::{Action, App, NavAction, ToolKind};
use crate::play::pair::Request;
use crate::play::tag_sync::Effect;
use crate::play::{Apply, LinkState, LinkView, Play};
use crate::ui::kit::button::{self, Button, Tone};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{self, Bound};
use crate::ui::kit::{bar, live, menu, row};

pub(super) fn draw(ui: &Ui, app: &mut App, view: &LinkView, play: &mut Play) {
    row::group(ui, "Changes during play");

    let reload_needed = app.pairing.pending.iter().any(needs_reload);
    let loading = play.game_load().is_some();
    let reload_off = reload_refusal(view, reload_needed, loading);
    let unsaved = app.unsaved_count();
    let unsaved_words = plural(unsaved, "unsaved edit", "unsaved edits");
    let (reload, review) = bar::action_group(ui, |bar| {
        let reload = bar.show(
            Button::new("play-changes-reload", "Reload level", "Loads a play copy with the edits and ends any round in progress")
                .icon(Icon::Refresh)
                .key(Bound::Focused("Return"))
                .off(reload_off.as_deref()),
        );
        let review = unsaved > 0
            && bar.show(
                Button::new("play-changes-unsaved", &unsaved_words, "Opens Changes to review edits that still need saving")
                    .icon(Icon::Save)
                    .tone(Tone::Link)
                    .key(Bound::Focused("Return")),
            );
        (reload, review)
    });

    if reload {
        play.request(Request::Apply(Apply::Reload));
    }
    if review {
        let rest = app.write_target_name();
        crate::ui::frame::hop(app, Address::Other { kind: "pkg".into(), rest });
    }
    let round_warning = [(Level::Warning, "Reloading ends the current round".to_owned())];
    let notes = if reload_off.is_none() && !app.pairing.held {
        &round_warning[..]
    } else {
        &[]
    };
    live::note(ui, "play-changes-reload-note", notes);

    if view.paired {
        let edit_off = (!view.state.can_edit()).then(|| {
            view.why.as_deref().map_or_else(
                || "Wait for the game to be ready".into(),
                crate::plain::from_game,
            )
        });
        let on = play.live_edits;
        let _off = crate::ui::kit::touch::disabled::off(ui, edit_off.as_deref());
        if button::switch(ui, "Send edits to game", "edit-switch", on) {
            play.request(Request::Edit(!on));
        }
        tips::says(ui, "Sends supported changes as you edit");
    }

    draw_game_changes(ui, app, view, loading);
    draw_view_settings(ui, app);
}

fn needs_reload(row: &Value) -> bool {
    Effect::is_reload(row) || row["needs_reload"] == true
}

fn reload_refusal(view: &LinkView, needed: bool, loading: bool) -> Option<String> {
    if !view.paired {
        return Some("Pair with a game on this level first".into());
    }
    if loading || view.playtest_busy {
        return Some("Wait for the game to finish its current action".into());
    }
    if !needed {
        return Some("No reported edit needs a reload".into());
    }
    match &view.state {
        LinkState::Viewing { .. } => return Some("Turn on Send edits to game first".into()),
        LinkState::Editing { .. } => {}
        _ => {
            return Some(view.why.as_deref().map_or_else(
                || "The game is not ready to take edits for this level".into(),
                crate::plain::from_game,
            ));
        }
    }

    view.reload_off.as_deref().map(crate::plain::from_game)
}

fn waiting_label(change: &Value, current_game: bool) -> &'static str {
    if !current_game {
        "Game status unavailable"
    } else if change["unknown"] == true {
        "Not confirmed"
    } else if change["conflict"] == true {
        "Conflict in game"
    } else if change["refused"] == true {
        "Refused by game"
    } else if needs_reload(change) {
        "Needs reload"
    } else {
        "Awaiting confirmation"
    }
}

fn journal_label(change: &Value) -> &'static str {
    if change["live"] == true {
        "Confirmed by game"
    } else {
        "Not confirmed"
    }
}

fn draw_game_changes(ui: &Ui, app: &mut App, view: &LinkView, loading: bool) {
    let current_game = view.paired && !loading && !matches!(&view.state, LinkState::OtherMap { .. });
    let journal = app.pairing.journal.as_slice();
    let journal = if current_game { journal } else { &[] };
    let pending = &app.pairing.pending;
    let empty = if current_game {
        "No pending edits or journal entries"
    } else {
        "Game edit status unavailable"
    };
    let mut go = None;
    live::list(ui, "play-changes-list", 4, pending.len() + journal.len(), empty, || {
        for (index, change) in pending.iter().enumerate() {
            let target = view.issues.get(index).map(|issue| &issue.target);
            let name = pending_name(app, change, target);
            let doc = change["doc"].as_str().unwrap_or("level");
            let path = change["path"].as_str().unwrap_or_default();
            let id = format!("play-change-{doc}-{}-{path}", change["tag"]);
            let note = waiting_label(change, current_game);
            let detail = change["why"].as_str().filter(|why| !why.is_empty() && current_game);
            let detail = detail.map_or_else(|| note.to_owned(), crate::plain::from_game);
            let hit = Row::new(&id, &name).list().note(note).does(&detail).show(ui);
            let Some(target) = target else { continue };
            let (label, does) = if target["panel"] == "pending" {
                ("Open Patches", "Shows the game's edit details")
            } else {
                ("Go to", "Opens the edited field or placement")
            };
            let opened = menu::context(ui, &id, &hit.at).is_some_and(|_menu| {
                menu::MenuRow::new("play-changes-go", label).does(does).show(ui)
            });
            if hit.opened || opened {
                go = Some(target.clone());
            }
        }

        for change in journal {
            let id = format!("play-journal-{}-{}", change["id"], change["addr"]);
            let name = journal_name(app, change);
            Row::new(&id, &name).list().note(journal_label(change))
                .does("Value from the game's last journal report").show(ui);
        }
    });

    if let Some(target) = go {
        go_to(app, &target);
    }
}

fn journal_name(app: &App, change: &Value) -> String {
    let name = change["name"].as_str().and_then(tag_api::path_leaf).unwrap_or("Game field edit");
    if let Ok(tag) = tag_api::lookup(&app.tags, &change["tag"])
        && let Some(path) = change["path"].as_str()
        && let Ok((_, _, field)) = tag_api::resolve(&app.tags, tag, path)
    {
        return format!("{name} · {}", field.name);
    }
    name.to_owned()
}

fn pending_name(app: &App, change: &Value, target: Option<&Value>) -> String {
    if let Some(label) = change["label"].as_str() {
        let label = label.trim();
        if let Some((tag, field)) = label.split_once(" · ") {
            let tag = tag_api::path_leaf(tag).unwrap_or("Tag");
            return format!("{tag} · {field}");
        }
        return crate::plain::shown(label).into_owned();
    }
    if let Some((kind, index)) = target.and_then(|target| crate::api::P(target).entry(app).ok())
        && let Some(scenario) = app.session.scenario()
    {
        return tag_api::placement_label(scenario, kind, index);
    }
    let block = change["block"].as_str().or_else(|| change["path"].as_str());
    if let Some(block) = block
        && let Some(def) = scenario_edit::layout::BLOCKS.iter().find(|def| format!("{:?}", def.kind) == block)
    {
        return def.label.to_owned();
    }
    match change["doc"].as_str() {
        Some("scenario" | "object") => "Placement edit",
        Some("geometry") => "Geometry edit",
        Some("tags") => "Tag edit",
        _ => "Level edit",
    }
    .into()
}

fn go_to(app: &mut App, target: &Value) {
    if target["panel"] == "pending" {
        app.pairing.open_pending = true;
    } else if let Ok(entry) = crate::api::P(target).entry(app) {
        app.dispatch(Action::Select(Some(entry)));
        app.dispatch(Action::SetTool(ToolKind::Scenario));
    } else if let Ok(tag) = tag_api::lookup(&app.tags, &target["tag"]) {
        app.dispatch(Action::Navigate(NavAction::Go {
            tag,
            path: target["path"].as_str().map(str::to_owned),
            element: None,
        }));
        app.dispatch(Action::SetTool(ToolKind::Scenario));
    }
}

fn draw_view_settings(ui: &Ui, app: &mut App) {
    row::group(ui, "View settings in ick");
    let mut live = app.layers.marked(LayerId::Live);
    if tips::told(
        ui,
        button::inline::checkbox(ui, "Show live objects in the viewport", &mut live),
        "Draws the game's objects over the World view",
    ) {
        let mut layers = app.layers.clone();
        layers.set_mark(LayerId::Live, live);
        app.dispatch(Action::SetLayers(layers));
    }
    tips::told(
        ui,
        button::inline::checkbox(ui, "Latest (no interpolation)", &mut app.pairing.latest),
        "Shows the latest sample of the running game without smoothing",
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn timing_does_not_confirm_a_write() {
        let pending = json!({"effect": "now"});
        assert_eq!(waiting_label(&pending, true), "Awaiting confirmation");
        assert_eq!(waiting_label(&pending, false), "Game status unavailable");
        assert_eq!(waiting_label(&json!({"effect": "reload"}), true), "Needs reload");
        assert_eq!(waiting_label(&json!({"effect": "reload", "refused": true}), true), "Refused by game");
        assert_eq!(journal_label(&json!({"holds": "1234", "live": false})), "Not confirmed");
        assert_eq!(journal_label(&json!({"holds": "1234", "live": true})), "Confirmed by game");
    }

    #[cfg(feature = "native")]
    #[test]
    fn reload_only_queues_when_supported_and_view_settings_stay_local() {
        use crate::headless::{Headless, ONE_CONTEXT};
        use dear_imgui_rs::Condition;

        fn click(h: &mut Headless, app: &mut App, view: &LinkView, play: &mut Play, id: &str) {
            let frame = |h: &mut Headless, app: &mut App, play: &mut Play| {
                h.draw(|ui| {
                    ui.window("Changes###test-play-changes")
                        .size([600.0, 440.0], Condition::Always)
                        .position([0.0, 0.0], Condition::Always)
                        .build(|| draw(ui, app, view, play));
                }).unwrap();
            };
            frame(h, app, play);
            frame(h, app, play);
            let (_, at) = h.scene.find(id).unwrap_or_else(|err| panic!("No {id}: {err:?}"));
            for down in [false, false, true, false, false] {
                h.mouse(at, down);
                frame(h, app, play);
            }
        }

        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([640.0, 480.0], 1.0) else { return };
        let mut app = App::new();
        let mut play = Play::new();
        let mut view = play.link_view(&app);
        view.paired = true;
        view.state = LinkState::Editing { map: "Example".into(), phase: agent_proto::Phase::Gameplay, tick: 7 };
        app.pairing.pending.push(json!({"doc": "scenario", "path": "PlayerStarts", "effect": "reload"}));
        view.reload_off = Some("The host cannot reload a play copy".into());

        let old_latest = app.pairing.latest;
        click(&mut h, &mut app, &view, &mut play, "Latest (no interpolation)");
        assert_ne!(app.pairing.latest, old_latest);
        assert_eq!(app.unsaved_count(), 0);
        assert!(play.queued_last().is_none());

        click(&mut h, &mut app, &view, &mut play, "###play-changes-reload");
        assert!(play.queued_last().is_none());
        view.reload_off = None;
        click(&mut h, &mut app, &view, &mut play, "###play-changes-reload");
        assert!(matches!(play.queued_last(), Some(Request::Apply(Apply::Reload))));
        assert_eq!(app.pairing.pending.len(), 1, "queuing is not a game acknowledgement");
        assert!(h.scene.find("###play-change-scenario-null-PlayerStarts").is_ok());
    }
}
