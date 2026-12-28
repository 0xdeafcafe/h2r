//! The Changes pane (docs/apps/studio/frame-content.md, "The panes at the
//! foot"): the edits that wait for the running game, by what sending them
//! does, what the game already holds, and the game's own settings. Saved
//! and unsaved changes are the Changes page's (`ui/screens/changes`): one
//! link here goes there.

use dear_imgui_rs::{ChildFlags, StyleVar, Ui};
use serde_json::Value;

use super::PlayUi;
use crate::app::App;
use crate::app::frame::plural;
use crate::app::graph::Address;
use crate::app::panel_state::{Panel, State};
use crate::play::Apply;
use crate::play::pair::Request;
use crate::play::tag_sync::{self, Effect};
use crate::theme;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{self, Row};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::kit::words::paragraph;
use crate::ui::{frame, states};

/// The conflict of a waiting edit the game changed too, by its place in
/// the game, when it can be settled here.
fn conflict(app: &App, row: &Value) -> Option<u32> {
    let open = row["conflict"] == true && row["resolvable"] != false && tag_sync::check_conflict_path(&app.tags, row).is_ok();
    open.then(|| row["at"].as_u64()).flatten().map(|at| at as u32)
}

impl PlayUi {
    /// Draw the pane over `room`. `focused`: it has the keyboard.
    pub(in crate::ui) fn waiting(&mut self, ui: &Ui, app: &mut App, [w, h]: [f32; 2], focused: bool) {
        let mut action = self.waiting_tools(ui, app, w);
        let room = [w, (h - size::PANE_TOOLS).max(1.0)];
        scroll(ui, "##waiting", room, || {
            let top = ui.cursor_screen_pos()[1];
            if let Some(agreed) = self.said(ui, app, w) {
                action = Some(agreed);
            }
            self.game(ui, app);
            if app.pairing.pending.is_empty() && app.pairing.journal.is_empty() {
                let left = (room[1] - (ui.cursor_screen_pos()[1] - top)).max(6.0 * size::ROW);
                let state = match app.panel_state(Panel::Patches) {
                    State::Ready => State::empty("Nothing waits for the game"),
                    state => state,
                };
                states::pane(ui, &state, "waiting-none", Icon::Undo, [w, left]);
                return;
            }
            // Both are drawn, whichever is answered.
            let answers = [held(ui, app, focused), waits(ui, app, focused)];
            if let Some(answer) = answers.into_iter().flatten().next() {
                action = Some(answer);
            }
        });
        if let Some(action) = leaving(ui, app).or(action) {
            self.play.request(Request::Apply(action));
        }
    }

    fn waiting_tools(&mut self, ui: &Ui, app: &mut App, w: f32) -> Option<Apply> {
        let mut action = None;
        let count = app.pairing.pending.sorted().count();
        let none = (count == 0).then_some("Nothing waits for the game");
        let reloads = app.pairing.pending.sorted().any(Effect::is_reload);
        let respawns = self.play.can_respawn() || self.play.can_respawn_definitions(app);
        let buttons = [
            (Button::new("patches-send", "Send", "Sends the waiting edits to the game").off(none), Apply::Send),
            (
                Button::new("patches-reload", "Reload the map", "Loads the map again with the edits that need it")
                    .off(none.or((!reloads).then_some("No edit that waits needs it"))),
                Apply::Reload,
            ),
            (
                Button::new("patches-respawn", "Respawn", "Puts the player back in, with what changed about them")
                    .off((!respawns).then_some("No player to put back in")),
                Apply::Respawn,
            ),
        ];
        let unsaved = app.unsaved_count();
        let words = plural(unsaved, "unsaved edit", "unsaved edits");
        let does = format!("Goes to the Changes page of {}", app.working_summary().name);
        let page = (unsaved > 0).then(|| Button::new("sync-changes", &words, &does).icon(Icon::Save).tone(Tone::Link));
        bar::pane_tools(ui, w, page.map_or(0.0, |b| b.natural(ui)), |end| match end {
            End::Left => bar::action_group_spaced(ui, space::icon(), |row| {
                for (button, does) in &buttons {
                    if row.item(button.natural(ui), |ui| bar::centred(ui, size::button(), || button.show(ui))) {
                        action = Some(does.clone());
                    }
                }
                if count > 0 {
                    let words = format!("{} for the game", plural(count, "edit waits", "edits wait"));
                    row.item(ui.calc_text_size(&words)[0].ceil(), |ui| bar::said(ui, &words));
                }
            }),
            End::Right => {
                if page.is_some_and(|page| bar::centred(ui, size::button(), || page.show(ui))) {
                    let rest = app.write_target_name();
                    frame::hop(app, Address::Other { kind: "pkg".into(), rest });
                }
            }
        });
        action
    }

    /// What stops the edits, and what has to be agreed to.
    fn said(&self, ui: &Ui, app: &App, w: f32) -> Option<Apply> {
        let mut action = None;
        let mut said = Vec::new();
        if !app.pairing.pending.is_empty()
            && let Some(why) = self.play.edits_blocked(app)
        {
            said.push((Level::Warning, format!("Not sent yet: {why}")));
        }
        if let Some(why) = self.play.refused_move_at(std::time::Instant::now()) {
            said.push((Level::Error, format!("The player was not moved: {why}")));
        }
        let peers = app.pairing.peer_confirmation;
        if let Some(scope) = &peers {
            said.push((Level::Warning, format!("Only this host would see the edits. Other machines connected: {}", scope.peers - 1)));
        }
        if said.is_empty() {
            return None;
        }
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
        ui.group(|| {
            for (level, words) in &said {
                feedback::explain(ui, *level, words, w - 2.0 * space::EDGE);
            }
            if let Some(scope) = peers
                && Button::new("patches-host-only", "Send to this host only", "The other machines keep what they have").show(ui)
            {
                action = Some(Apply::Confirm(scope));
            }
        });
        end_at(ui, [x, ui.item_rect_max()[1] + space::ICON]);
        action
    }

    /// The running game's own settings, folded away.
    fn game(&mut self, ui: &Ui, app: &mut App) {
        let view = self.play.displayed_link(app);
        if view.own.is_none() && !view.paired {
            return;
        }
        form::band(ui, "waiting-game", "The game", "", &mut self.game_open);
        if self.game_open {
            let _pad = ui.push_style_var(StyleVar::WindowPadding(crate::ui::kit::tokens::density::space().window_padding));
            let flags = ChildFlags::AUTO_RESIZE_Y | ChildFlags::ALWAYS_USE_WINDOW_PADDING | ChildFlags::NAV_FLATTENED;
            crate::ui::kit::pane::window::flagged(ui, "##waiting-game", flags, || self.game_details(ui, app, &view));
        }
    }
}

/// What the game already holds, and what can be done with all of it.
fn held(ui: &Ui, app: &App, focused: bool) -> Option<Apply> {
    let journal = &app.pairing.journal;
    if journal.is_empty() {
        return None;
    }
    row::group(ui, "Already in the game");
    let words = |v: &Value| v.as_str().map_or_else(|| v.to_string(), str::to_owned);
    for (i, c) in journal.iter().enumerate() {
        let (name, holds) = (format!("{}  {}", words(&c["tag"]), words(&c["path"])), words(&c["holds"]));
        Row::new(&format!("journal-{i}"), &name).list().note(&holds).does("The game holds this value").selected(false, focused).show(ui);
    }
    let adopt = Button::new("patches-adopt", "Keep them all", "Takes what the game holds as how it was, so it is not put back");
    let revert = Button::new("patches-revert", "Put them all back", "Gives the game the values it had before").tone(Tone::Danger);
    pair(ui, [(adopt, Apply::Adopt), (revert, Apply::Revert)])
}

/// The waiting edits under what sending them does.
fn waits(ui: &Ui, app: &App, focused: bool) -> Option<Apply> {
    let mut action = None;
    let mut heading = "";
    for (i, r) in app.pairing.pending.sorted().enumerate() {
        let next = Effect::of_row(r).map_or("Waiting.", |e| e.sentence());
        if heading != next {
            row::group(ui, next.trim_end_matches('.'));
            heading = next;
        }
        let name = r["label"].as_str().or(r["path"].as_str()).unwrap_or("?");
        let why = r["why"].as_str().unwrap_or("");
        let settle = conflict(app, r);
        let id = format!("pending-{i}");
        let line = Row::new(&id, name).list().note(why).does(why).selected(false, focused);
        let line = if settle.is_some() { line.icon(Icon::Warning) } else { line };
        line.show(ui);
        if let Some(at) = settle {
            let (take, over) = (format!("pending-take-{at}"), format!("pending-over-{at}"));
            let take = Button::new(&take, "Take the game's value", "Gives up this edit for what the game holds");
            let over = Button::new(&over, "Overwrite", "Sends this edit over what the game holds").tone(Tone::Danger);
            action = pair(ui, [(take, Apply::Take(at)), (over, Apply::Overwrite(at))]).or(action);
        }
    }
    action
}

/// Two answers under the rows they are for.
fn pair(ui: &Ui, answers: [(Button<'_>, Apply); 2]) -> Option<Apply> {
    let [x, y] = ui.cursor_screen_pos();
    let inset = space::edge() + size::ICON + space::icon();
    ui.set_cursor_screen_pos([x + inset, y + space::icon()]);
    let hit = bar::action_group_spaced(ui, space::icon(), |row| {
        let mut hit = None;
        for (button, does) in answers {
            if row.show(button) {
                hit = Some(does);
            }
        }
        hit
    });
    end_at(ui, [x, ui.item_rect_max()[1] + space::icon()]);
    hit
}

/// The question a pairing's end asks while the game holds edits.
fn leaving(ui: &Ui, app: &App) -> Option<Apply> {
    const LEAVE: &str = "Unpair from the game?";
    if app.pairing.leaving && !ui.is_popup_open(LEAVE) {
        ui.open_popup(LEAVE);
    }
    let _modal = crate::ui::kit::dialog::auto_dialog(ui, LEAVE, None)?;
    let w = crate::ui::kit::dialog::dialog_width(ui, size::FORM_W);
    paragraph(ui, "The game holds edits sent from here. It can keep them, or have back the values it had.", t::TEXT, w);
    use crate::ui::kit::menu::{Foot, dialog_foot_buttons};

    let [x, y] = ui.cursor_screen_pos();
    end_at(ui, [x, y + space::word()]);
    let keep = Button::new("leave-keep", "Keep them in the game", "Leaves the game as it is").tone(Tone::Primary);
    let restore = Button::new("leave-restore", "Put the values back", "Gives the game the values it had before");
    let action = match dialog_foot_buttons(ui, &[(Foot::Does, keep), (Foot::Other, restore)], None, None) {
        Some(Foot::Does) => Some(Apply::Keep),
        Some(Foot::Other) => Some(Apply::Restore),
        _ => None,
    };
    if action.is_some() || !app.pairing.leaving {
        ui.close_current_popup();
    }
    action
}
