//! The Map home's Cinematics tool, and the read-only rows a raw Halo 1
//! map shows in place of a tool.

use dear_imgui_rs::Ui;

use super::{Studio, cinematic_drafts, cinematics, controls};
use crate::app::{Action, App};
use crate::theme;

/// Retail Halo 1 is opened as a read-only reference, without a Halo 2 tag document.
pub(super) fn reference_tags(ui: &Ui, app: &App, label: &str, groups: &[&[u8; 4]]) -> bool {
    let Some(view) = app.halo1_view() else {
        return false;
    };
    let rows = view
        .editor_tags
        .iter()
        .filter(|(group, _)| groups.contains(&group));
    theme::group_header(ui, &format!("{label} ({})", rows.clone().count()));
    for (group, name) in rows {
        ui.text_disabled(std::str::from_utf8(group).unwrap_or_default());
        ui.same_line();
        ui.text(name);
    }
    controls::action_off(
        ui,
        "Open full editor",
        "level-reference-full",
        Some("The original Halo 1 map is read-only"),
    );
    true
}

impl Studio {
    /// The Encounters editor (docs/apps/studio/encounters.md).
    pub(super) fn level_encounters(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        if reference_tags(ui, app, "Characters", &[b"actv"]) {
            return;
        }
        super::encounters::draw(ui, app, actions);
    }

    pub(super) fn level_cinematics(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        if reference_tags(ui, app, "Camera tracks", &[b"trak"]) {
            return;
        }
        if theme::fold(ui, "Drafts", true) {
            cinematic_drafts::draw(ui, app, actions);
        }
        app.sync_cinematics();
        if let Some(cinematics::GameRequest::Start) = cinematics::draw(ui, app, actions) {
            self.play.play.request(crate::play::pair::Request::Play);
        }
    }
}
