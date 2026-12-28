//! Structure browsing for the raw level dock.

use dear_imgui_rs::Ui;

use crate::app::{Action, App};
use crate::ui::kit::disclosure::fold_count;
use crate::ui::kit::row::facts;
use crate::ui::kit::words;
use crate::viewport::Gpu;

use super::Studio;

/// Retail Halo 1 has a read-only tag list and drawn geometry counts.
pub(super) fn reference(ui: &Ui, app: &App) -> bool {
    let Some(view) = app.halo1_view() else {
        return false;
    };
    facts::kv(ui, "Faces", &words::thousands(view.tris.len()));
    facts::kv(ui, "Material parts", &words::thousands(view.art.parts.len()));
    let tags = view.editor_tags.iter().filter(|(group, _)| group == b"sbsp");
    if fold_count(ui, "Structure tags", tags.clone().count(), true) {
        words::muted(ui, "The original Halo 1 map is read-only");
        for (_, path) in tags {
            words::wrapped(ui, path);
        }
    }
    true
}

impl Studio {
    pub(in crate::ui) fn geometry_structure(cx: &mut super::shell::Cx<'_, '_>) {
        super::areas::structure_body(cx.ui, cx.app, cx.actions);
    }

    pub(in crate::ui) fn geometry_receipt(cx: &mut super::shell::Cx<'_, '_>, part: Option<geometry_edit::Target>) {
        use crate::app::modeling::InGame;
        use super::kit::feedback::Level;

        let state = match part {
            Some(t) => cx.app.modeling_in_game(t),
            None => cx.app.geometry_in_game(),
        };
        if let Some(state) = state {
            let level = match state {
                InGame::Taken { .. } => Level::Done,
                InGame::Sending { .. } => Level::Info,
                _ => Level::Warning,
            };
            super::modeling::game_receipt(cx.ui, &state.line(), state.hint(), level);
        }
    }

    pub(super) fn level_bsp(&mut self, ui: &Ui, app: &mut App, _gpu: &mut Gpu<'_>, actions: &mut Vec<Action>) {
        super::areas::structure_body(ui, app, actions);
    }
}
