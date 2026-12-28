//! The paired host's bots in this round.

use std::time::Instant;

use dear_imgui_rs::Ui;

use crate::play::Play;
use crate::play::roster::{Action, Roster};
use crate::ui::kit::{
    bar,
    button::Tool,
    form,
    feedback::Level,
    icon::Icon,
    live,
    menu::{self, MenuRow},
    row::Row,
    tips::Bound,
    tokens::size,
};

const REMOVE: &str = "Ask the host to remove this bot. Only bots added to the running game can be removed.";

pub(super) fn show(ui: &Ui, play: &mut Play, open: &mut bool) {
    if let Some(roster) = crate::api::tour_state::playing_roster() {
        controls(ui, open, &roster, None, |_| Some("The round is a stand-in"));
        return;
    }
    let action = controls(ui, open, &play.roster, play.roster_read_off(), |action| {
        play.roster_off(action)
    });
    let now = Instant::now();
    if let Some(action) = action {
        play.request_roster(action, now);
    } else if play.roster.refresh_due(now) {
        play.request_roster(Action::Refresh, now);
    }
}

fn controls(
    ui: &Ui,
    open: &mut bool,
    roster: &Roster,
    read_off: Option<&str>,
    off: impl Fn(Action) -> Option<&'static str>,
) -> Option<Action> {
    let mut action = None;
    let add_help = "Ask the host to add one bot at Normal difficulty.";
    let read_help = "Read the current list of bots from the host.";
    let add_detail = roster.change_error.as_ref()
        .filter(|(failed, _)| *failed == Action::Add)
        .map(|(_, why)| format!("{add_help}\n{why}"));
    let read_detail = roster.read_error.as_ref().map(|why| format!("{read_help}\n{why}"));
    let count = roster.bots.as_ref().map(|list| format!("{} in this round", list.len())).unwrap_or_default();
    form::band_with(ui, "play-roster", "Bots", &count, open, 2.0 * size::TOOL + bar::next_width(), || {
        if Tool::new("#play-roster-add", Icon::Add, "Add bot", add_detail.as_deref().unwrap_or(add_help))
            .key(Bound::Focused("Return")).off(off(Action::Add)).show(ui)
        {
            action = Some(Action::Add);
        }
        bar::next(ui);
        if Tool::new("#play-roster-refresh", Icon::Refresh, "Refresh", read_detail.as_deref().unwrap_or(read_help))
            .key(Bound::Focused("Return")).off(off(Action::Refresh)).show(ui)
        {
            action = Some(Action::Refresh);
        }
    });
    if !*open {
        return action;
    }
    let bots = roster.bots.as_deref().unwrap_or_default();
    let mut notes = Vec::new();
    if roster.read_error.is_some() && read_off.is_none() {
        notes.push((Level::Warning, "Could not read the bots".into()));
    }
    if let Some((failed, _)) = &roster.change_error
        && !bots.iter().any(|bot| *failed == Action::Remove(bot.handle))
    {
        notes.push((Level::Error, failed.failure().into()));
    } else if roster.pending() == Some(Action::Add) {
        notes.push((Level::Info, "Asking the host to add a bot…".into()));
    }
    if !notes.is_empty() {
        live::note(ui, "play-roster-status", &notes);
    }

    let empty = read_off.unwrap_or(if roster.read_error.is_some() {
        "Roster unavailable"
    } else if roster.bots.is_some() {
        "No bots in this round"
    } else {
        "Reading the host roster…"
    });
    live::list(ui, "play-roster-rows", 4, bots.len(), empty, || {
        for bot in bots {
            let remove = Action::Remove(bot.handle);
            let id = format!("play-roster-bot-{}", bot.handle);
            let problem = roster.change_error.as_ref()
                .filter(|(failed, _)| *failed == remove)
                .map(|(_, why)| why.as_str());
            let difficulty = match bot.skill.as_str() {
                "easy" => "Easy",
                "normal" => "Normal",
                "heroic" => "Heroic",
                "legendary" => "Legendary",
                _ => "Difficulty unknown",
            };
            let note = if problem.is_some() {
                "Remove failed"
            } else if roster.pending() == Some(remove) {
                "Removing…"
            } else if bot.player.is_none() {
                "Joining…"
            } else {
                difficulty
            };
            let detail = match problem {
                Some(why) => format!("{} · {difficulty}\n{why}", remove.failure()),
                None => format!("{difficulty}. Right-click or press Shift+F10 for Remove."),
            };
            let remove_off = off(remove).or_else(|| {
                roster.remove_selector(bot.handle).is_none().then_some("The host cannot distinguish this bot's name and seat.")
            });
            let hit = Row::new(&id, &bot.name)
                .list()
                .icon(if problem.is_some() { Icon::Warning } else { Icon::Encounter })
                .note(note)
                .does(&detail)
                .trail_on_hover(Icon::Close, "Remove bot", REMOVE)
                .off(remove_off)
                .show(ui);
            if hit.trail {
                action = Some(remove);
            }
            if let Some(_menu) = menu::context(ui, &id, &hit.at) {
                let remove_id = format!("Remove bot###{id}-remove");
                if MenuRow::from_label(&remove_id).does(REMOVE).icon(Icon::Close).danger().off(remove_off).show(ui) {
                    action = Some(remove);
                }
            }
        }
    });

    action
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use agent_proto::{RpcError, code};
    use dear_imgui_rs::{Condition, Context, MouseButton};
    use serde_json::json;

    fn frame(ctx: &mut Context, roster: &Roster) -> (Option<Action>, Vec<crate::probe::Item>) {
        let ui = ctx.frame();
        crate::probe::begin();
        let mut action = None;
        ui.window("Live roster test")
            .position([0.0, 0.0], Condition::Always)
            .size([360.0, 320.0], Condition::Always)
            .build(|| {
                action = controls(ui, &mut true, roster, None, |_| None);
            });
        let items = crate::probe::items();
        let _ = ctx.render_legacy();
        (action, items)
    }

    fn click(ctx: &mut Context, roster: &Roster, label: &str) -> Action {
        let (_, items) = frame(ctx, roster);
        let item = items.iter().find(|item| item.label == label).expect(label);
        let [l, t, r, b] = item.rect;
        ctx.io_mut().add_mouse_pos_event([(l + r) / 2.0, (t + b) / 2.0]);
        frame(ctx, roster);
        ctx.io_mut().add_mouse_button_event(MouseButton::Left, true);
        frame(ctx, roster);
        ctx.io_mut().add_mouse_button_event(MouseButton::Left, false);
        frame(ctx, roster).0.expect(label)
    }

    #[test]
    fn roster_controls_read_the_host_and_keep_a_refused_bot_on_its_row() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut ctx, _fonts) = crate::context(None);
        ctx.font_atlas().try_claim_legacy_renderer().unwrap().build();
        ctx.io_mut().set_display_size([640.0, 480.0]);
        ctx.io_mut().set_delta_time(1.0 / 60.0);
        let now = Instant::now();
        let mut roster = Roster::default();
        let request = |ctx: &mut Context, roster: &mut Roster, label: &str| {
            let action = click(ctx, roster, label);
            roster.request(action, now).unwrap()
        };
        let (ticket, method, params) = request(&mut ctx, &mut roster, "###play-roster-refresh");
        assert_eq!((method, params), ("bots.stats", serde_json::Value::Null));
        let first = json!({"handle": 7, "name": "Rivet Shim", "skill": "heroic", "player": "player.1"});
        let second = json!({"handle": 8, "name": "Spare Bolt", "skill": "normal", "player": null});
        assert!(!roster.answer(ticket, Ok(json!({"bots": [first.clone()]}))));

        let (ticket, method, params) = request(&mut ctx, &mut roster, "###play-roster-add");
        assert_eq!((method, params), ("bots.add", json!({"count": 1})));
        assert!(roster.answer(ticket, Ok(json!({"changed": [second.clone()], "seated": [second.clone()]}))));
        let (ticket, method, _) = roster.request(Action::Refresh, now).unwrap();
        assert_eq!(method, "bots.stats");
        roster.answer(ticket, Ok(json!({"bots": [first.clone(), second.clone()]})));
        assert_eq!(roster.bots.as_ref().unwrap().len(), 2);

        let (ticket, method, params) = request(&mut ctx, &mut roster, "##play-roster-bot-7-trail");
        assert_eq!((method, params), ("bots.remove", json!({"bots": ["7"]})));
        assert!(roster.answer(ticket, Err(RpcError::new(code::INVALID_PARAMS, "no bot seated by this method"))));
        let (ticket, _, _) = roster.request(Action::Refresh, now).unwrap();
        roster.answer(ticket, Ok(json!({"bots": [first, second.clone()]})));
        assert!(matches!(roster.change_error, Some((Action::Remove(7), _))));
        let (_, items) = frame(&mut ctx, &roster);
        assert!(items.iter().any(|item| item.label == "Rivet Shim###play-roster-bot-7"));

        let (ticket, method, params) = request(&mut ctx, &mut roster, "##play-roster-bot-8-trail");
        assert_eq!((method, params), ("bots.remove", json!({"bots": ["8"]})));
        assert!(roster.answer(ticket, Ok(json!({"changed": [second], "seated": []}))));
        let (ticket, _, _) = roster.request(Action::Refresh, now).unwrap();
        roster.answer(ticket, Ok(json!({"bots": [{"handle": 7, "name": "Rivet Shim", "skill": "heroic", "player": "player.1"}]})));
        let (_, items) = frame(&mut ctx, &roster);
        assert!(items.iter().any(|item| item.label == "Rivet Shim###play-roster-bot-7"));
        assert!(!items.iter().any(|item| item.label.ends_with("###play-roster-bot-8")));
    }
}
