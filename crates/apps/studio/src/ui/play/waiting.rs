//! Edits for the game, on the Running game page.

use dear_imgui_rs::Ui;
use serde_json::Value;

use super::{PlayUi, changes};
use crate::app::App;
use crate::app::frame::plural;
use crate::app::panel_state::{Panel, State};
use crate::play::Apply;
use crate::play::pair::Request;
use crate::play::tag_sync::{self, Effect};
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{self, Row, Table};
use crate::ui::kit::tokens::{density, size, space};
use crate::ui::kit::{menu, tips, words};
use crate::ui::kit::layout::{self, Area, Dock, Pad};
use crate::ui::states;

/// The conflict of a waiting edit the game changed too, by its place in
/// the game, when it can be settled here.
fn conflict(app: &App, row: &Value) -> Option<u32> {
    let open = row["conflict"] == true && row["resolvable"] != false && tag_sync::check_conflict_path(&app.tags, row).is_ok();
    open.then(|| row["at"].as_u64()).flatten().map(|at| at as u32)
}

impl PlayUi {
    /// Draw the pane over `room`. `focused`: it has the keyboard.
    pub(in crate::ui) fn waiting(&mut self, ui: &Ui, app: &mut App, [w, h]: [f32; 2], focused: bool) {
        let mut page = Dock::new(ui, Area::here(ui, [w, h]));
        let mut action = page.top(size::PANE_TOOLS, |bar| self.waiting_tools(ui, app, bar.width())).flatten();
        let body = page.rest();
        body.scroll(ui, "##waiting", |column| {
            if let Some(agreed) = column.put(|width| self.said(ui, app, width)) {
                action = Some(agreed);
            }
            column.put(|width| {
                if app.pairing.pending.is_empty() && app.pairing.journal.is_empty() {
                    let state = match app.panel_state(Panel::Patches) {
                        State::Ready => State::empty("Nothing waits for the game"),
                        state => state,
                    };
                    let height = ui.content_region_avail()[1].max(6.0 * size::row());
                    states::pane(ui, &state, "waiting-none", Icon::Undo, [width, height]);
                    return;
                }
                // Both are drawn, whichever is answered.
                let answers = [held(ui, app), waits(ui, app, focused)];
                if let Some(answer) = answers.into_iter().flatten().next() {
                    action = Some(answer);
                }
            });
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
                Button::new("patches-respawn", "Respawn", "Puts the player back in, with what changed about them")
                    .off((!respawns).then_some("No player to put back in")),
                Apply::Respawn,
            ),
        ];
        let unsaved = app.unsaved_count();
        let words = plural(unsaved, "unsaved edit", "unsaved edits");
        let does = format!("Shows unsaved edits on the page for {}", app.working_summary().name);
        let page = (unsaved > 0).then(|| Button::new("sync-changes", &words, &does).icon(Icon::Save).tone(Tone::Link));
        let reload = Button::new("patches-reload", "Reload level", "Loads the level again with the edits that need it")
            .icon(Icon::Refresh).off(none.or((!reloads).then_some("No edit that waits needs it")));
        bar::pane_bar(ui, "waiting-more", w, reload.natural(ui), |end, _| match end {
            End::Left => bar::action_group_spaced(ui, space::icon(), |row| {
                if let Some(page) = page
                    && row.item(page.natural(ui), |ui| bar::centred(ui, size::button(), || page.show(ui)))
                {
                    app.open_working_package();
                }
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
                if bar::centred(ui, size::button(), || reload.show(ui)) {
                    action = Some(Apply::Reload);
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
        layout::column_wide(ui, w, |column| {
            column.inset(Pad::sides(space::edge(), space::icon()), |notes| {
                for (level, words) in &said {
                    notes.put(|w| feedback::explain(ui, *level, words, w));
                }
                if let Some(scope) = peers
                    && notes.put(|_| Button::new("patches-host-only", "Send to this host only", "The other machines keep what they have").show(ui))
                {
                    action = Some(Apply::Confirm(scope));
                }
            });
        });
        action
    }

}

/// What the game already holds, and what can be done with all of it.
fn held(ui: &Ui, app: &App) -> Option<Apply> {
    let journal = &app.pairing.journal;
    if journal.is_empty() {
        return None;
    }
    row::group(ui, "Already in the game");
    let wide = ui.content_region_avail()[0] >= size::FORM_W;
    let columns = if wide { 4 } else { 2 };
    let destination = app.working_summary().name;
    if let Some(table) = Table::data(ui, "patches-held-values", columns, [0.0; 2]) {
        table.column("Edit", None);
        table.column("In the game", None);
        if wide {
            table.column("When you stop", None);
            table.column("Where to keep it", None);
        }
        table.head(&[]);
        for change in journal {
            let name = changes::journal_name(app, change);
            let held = change["holds"].as_str().map_or_else(|| change["holds"].to_string(), str::to_owned);
            let status = changes::journal_label(change);
            let detail = format!("{status} · {held}");
            table.row(density::row_h());
            for value in [name.as_str(), &detail, "Choose when unpairing", destination.as_str()].into_iter().take(columns) {
                table.next_cell();
                words::body(ui, words::fit(ui, value, ui.content_region_avail()[0]));
                tips::tooltip_data(ui, &[value]);
            }
        }
        drop(table);
        if !wide {
            words::muted(ui, "Choose when unpairing");
            tips::says(ui, format!("Save level edits to {destination}"));
        }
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
        let status = changes::waiting_label(r, true);
        let why = r["why"].as_str().filter(|why| !why.is_empty()).unwrap_or(status);
        let settle = conflict(app, r);
        let id = format!("pending-{i}");
        let line = Row::new(&id, name).list().note(status).does(why).selected(false, focused);
        let line = if settle.is_some() {
            line.icon(Icon::Warning).trail(Icon::More, "Resolve conflict", "Keep this edit or take the game's value")
        } else {
            line
        };
        let row = line.show(ui);
        if let Some(at) = settle {
            let popup = format!("patch-conflict-{at}");
            if row.trail || row.opened {
                menu::open_below(ui, &popup, false);
            }
            if let Some(_menu) = menu::popup(ui, &popup) {
                if menu::MenuRow::new("take", "Take the game's value").does("Gives up this edit for what the game holds").show(ui) {
                    action = Some(Apply::Take(at));
                }
                if menu::MenuRow::new("overwrite", "Overwrite").does("Sends this edit over what the game holds").show(ui) {
                    action = Some(Apply::Overwrite(at));
                }
            }
        }
    }
    action
}

/// Two answers under the rows they are for.
fn pair(ui: &Ui, answers: [(Button<'_>, Apply); 2]) -> Option<Apply> {
    let inset = Pad { left: space::edge() + size::ICON + space::icon(), ..Pad::sides(0.0, space::icon()) };
    layout::column(ui, |column| {
        column.inset(inset, |buttons| buttons.put(|_| bar::action_group_spaced(ui, space::icon(), |row| {
            let mut hit = None;
            for (button, does) in answers {
                if row.show(button) { hit = Some(does); }
            }
            hit
        })))
    })
}

/// The question a pairing's end asks while the game holds edits.
fn leaving(ui: &Ui, app: &mut App) -> Option<Apply> {
    use crate::ui::kit::dialog::{Dialog, Foot};
    let mut action = None;
    let mut want = app.pairing.leaving;
    Dialog::new("Unpair from the game?").show(ui, &mut want, |d| {
        d.body(|| d.ask("The game holds edits sent from here.", "Keep them in the game or put the original values back."));
        let keep = Button::new("leave-keep", "Keep edits", "Leaves the game as it is").tone(Tone::Primary);
        let restore = Button::new("leave-restore", "Restore values", "Gives the game the values it had before").tone(Tone::Danger);
        let cancel = Button::new("leave-cancel", "Cancel", "Stays paired to the game");
        match d.buttons(&[(Foot::Does, keep), (Foot::Other, restore), (Foot::Leaves, cancel)]) {
            Some(Foot::Does) => action = Some(Apply::Keep),
            Some(Foot::Other) => action = Some(Apply::Restore),
            Some(Foot::Leaves) => app.pairing.leaving = false,
            None => return false,
        }
        true
    });
    action
}
