//! Read-only character, camera track and geometry lists for reference levels.

use dear_imgui_rs::Ui;
use super::Studio;
use crate::app::App;
use crate::ui::kit::tips;

/// Retail Halo 1 is opened as a read-only reference, without a Halo 2 tag document.
pub(super) fn reference_tags(ui: &Ui, app: &App, label: &str, groups: &[&[u8; 4]]) -> bool {
    let Some(view) = app.halo1_view() else {
        return false;
    };
    let rows = view
        .editor_tags
        .iter()
        .filter(|(group, _)| groups.contains(&group));
    crate::ui::kit::words::group_header(ui, &format!("{label} ({})", rows.clone().count()));
    for (group, name) in rows {
        crate::ui::kit::row::facts::kv(ui, std::str::from_utf8(group).unwrap_or_default(), name);
    }
    tips::told(ui, crate::ui::kit::button::action_off(
        ui,
        "Open full editor",
        "level-reference-full",
        Some("The original Halo 1 map is read-only"),
    ), "Opens the tag with every field it has");
    true
}

impl Studio {
    /// The characters of a map of another game. A level of Halo 2 has the
    /// Squad tool of the World (`ui::screens::world::squads`).
    pub(super) fn level_encounters(&mut self, ui: &Ui, app: &mut App) {
        reference_tags(ui, app, "Characters", &[b"actv"]);
    }
}
