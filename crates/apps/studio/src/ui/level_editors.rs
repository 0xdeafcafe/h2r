//! The Map home's Cinematics page and the dock's Cinematics tool (both
//! `cinematics::document`), and the read-only rows a raw Halo 1 map shows
//! in place of a tool.

use dear_imgui_rs::{Ui, WindowFlags};

use super::frame::{Rect, pinned};
use crate::viewport::Gpu;

use super::{Studio, cinematics, controls};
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

    /// Cinematics owns the space above the drawer. The upper pane is the
    /// same running game as World, never a second scene or camera.
    pub(super) fn cinematics_document(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        rect: Rect,
        actions: &mut Vec<Action>,
    ) {
        let _dense = theme::density(ui, theme::Density::Compact);
        let [x, y] = rect.pos;
        let [w, h] = rect.size;
        if app.halo1_view().is_none() {
            let mut stage_actions = Vec::new();
            let request = cinematics::document(ui, app, [x, y, w, h], actions, &mut |ui, app, stage| {
                let [x, y, w, h] = stage;
                theme::placed_pane(ui, "##cine-stage", [x, y], [w, h],
                    WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE,
                    dear_imgui_rs::ChildFlags::NONE, || {
                        self.play.prepare_world(app);
                        self.play.size_world(ui, app);
                        let now = std::time::Instant::now();
                        if let Some(picture) = app.pairing.picture.as_mut() {
                            picture.show(now);
                            picture.poll(now);
                        }
                        if self.play.show_engine_picture(app) {
                            self.play.level_game(ui, app, gpu, &mut self.viewport, &mut self.hint,
                                false, &mut stage_actions);
                        } else {
                            self.viewport.hide_surface();
                            ui.dummy([w, h]);
                            self.play.overlay(ui, app, Some(stage));
                        }
                        theme::settle_cursor(ui);
                    });
            });
            actions.extend(stage_actions);
            if let Some(cinematics::GameRequest::Start) = request {
                self.play.play.request(crate::play::pair::Request::Play);
            }
            return;
        }
        // Raw Halo 1 exposes camera tracks as read-only references.
        let stage_h = (h * 0.42).round();
        let stage = Rect { pos: [x, y], size: [w, stage_h.max(1.0)] };
        let tracks = Rect { pos: [x, y + stage_h + 1.0], size: [w, (h - stage_h - 1.0).max(1.0)] };
        self.viewport_window(ui, app, gpu, stage, actions);
        self.halo1_camera_tracks(ui, app, tracks);
    }

    /// The dock's Cinematics tool: the same page as the Cinematics body,
    /// with the game view left to the World panel (one running game, one
    /// picture of it).
    pub(super) fn cinematics_tool(&mut self, ui: &Ui, app: &mut App, rect: Rect, actions: &mut Vec<Action>) {
        if app.halo1_view().is_some() {
            self.halo1_camera_tracks(ui, app, rect);
            return;
        }
        let [x, y] = rect.pos;
        let [w, h] = rect.size;
        let request = cinematics::document(ui, app, [x, y, w, h], actions, &mut |ui, _app, stage| {
            let [x, y, w, h] = stage;
            theme::placed_pane(ui, "##cine-stage", [x, y], [w, h], WindowFlags::NO_SCROLLBAR,
                dear_imgui_rs::ChildFlags::NONE, || {
                    ui.text_disabled("The game view is the World panel's.");
                    theme::settle_cursor(ui);
                });
        });
        if let Some(cinematics::GameRequest::Start) = request {
            self.play.play.request(crate::play::pair::Request::Play);
        }
    }

    /// Raw Halo 1's camera tracks, read-only, in a pinned window at `rect`.
    fn halo1_camera_tracks(&self, ui: &Ui, app: &App, rect: Rect) {
        let key = self.keys.cinematics.clone();
        pinned(ui.window(&key), rect, WindowFlags::empty()).build(|| {
            reference_tags(ui, app, "Camera tracks", &[b"trak"]);
        });
    }
}
