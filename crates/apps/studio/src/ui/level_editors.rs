//! The level's Encounters, and what another game's map shows in place of
//! the Cinematic and of a tool: read-only rows.

use dear_imgui_rs::{Ui, WindowFlags};

use super::frame::{Rect, pinned};
use crate::ui::kit::tips::{self, Bound};
use crate::viewport::Gpu;

use super::kit::feedback;
use super::kit::icon::Icon;
use super::Studio;
use crate::app::level_tab::LevelTab;
use crate::app::shortcuts::Command;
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

    /// The Cinematics page of another game's map: the level, and a raw
    /// Halo 1 map's camera tracks under it as read-only references. A Halo 2
    /// level has the Cinematic (`screens::cinematic`).
    pub(super) fn cinematics_document(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, rect: Rect, actions: &mut Vec<Action>) {
        let _dense = crate::ui::kit::tokens::density::density(ui, crate::ui::kit::tokens::density::Density::Compact);
        let [x, y] = rect.pos;
        let [w, h] = rect.size;
        let stage_h = (h * 0.42).round();
        let stage = Rect { pos: [x, y], size: [w, stage_h.max(1.0)] };
        let under = Rect { pos: [x, y + stage_h + 1.0], size: [w, (h - stage_h - 1.0).max(1.0)] };
        self.viewport_window(ui, app, gpu, stage, actions);
        self.camera_tracks(ui, app, under);
    }

    /// The dock's Cinematics tool.
    pub(super) fn cinematics_tool(&mut self, ui: &Ui, app: &mut App, rect: Rect) {
        self.camera_tracks(ui, app, rect);
    }

    /// A raw Halo 1 map's camera tracks, read-only, or where a Halo 2
    /// level's cinematics are, in a pinned window at `rect`.
    fn camera_tracks(&self, ui: &Ui, app: &mut App, rect: Rect) {
        let key = self.keys.cinematics.clone();
        pinned(ui.window(&key), rect, WindowFlags::empty()).build(|| {
            if reference_tags(ui, app, "Camera tracks", &[b"trak"]) {
                return;
            }
            let room = ui.content_region_avail();
            if app.campaign_evolved_view().is_some() {
                feedback::empty(ui, "cine-none", Icon::Film, "This game's cinematics do not open here", "Open a Halo 2 level to make one", None, room);
            } else if feedback::empty_keyed(
                ui,
                "cine-open",
                Icon::Film,
                "Cinematics have a page of their own",
                "Shots, people, sound and titles over time",
                Some(("Open it", "Brings the level's cinematics to the front", Bound::Shell(Command::Row("cinematics")))),
                room,
            ) {
                app.choose_level_tab(LevelTab::Cinematics);
            }
        });
    }
}
