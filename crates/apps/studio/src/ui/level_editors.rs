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

/// What the Cinematics page's stage shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    /// The game's picture, once it has a frame in this level
    /// (`PlayUi::show_engine_picture`), with Studio's overlays over it.
    Game,
    /// Studio's own view: the World camera's overlays over an empty pane.
    Studio,
}

impl Stage {
    pub(super) fn of(play: &super::play::PlayUi, app: &App) -> Self {
        if play.show_engine_picture(app) { Stage::Game } else { Stage::Studio }
    }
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
    /// same running game as World, never a second scene or camera, once
    /// its picture has a frame here; until then, or with no game, it is
    /// Studio's own view from the World camera, so the cutscene's camera
    /// path and the playhead's frustum show without a game ([`Stage`]).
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
                        // The script lights the scene: no time-of-day bar
                        // over the picture, which sits on the transport.
                        self.viewport.tools.no_daylight = true;
                        // Live in a frame: the stage looks through the
                        // shot camera at the shown tick (the skim's, else
                        // the playhead's) until it steps out to a free
                        // camera over the camera setups. The switch's press
                        // goes in first, so the picture does not take it.
                        let (step_clicked, step_hot) = super::cinematic_frame::step_press(ui, app, stage);
                        let shot = super::cinematic_frame::aim(app, w / h.max(1.0));
                        app.cinematics.in_shot = shot;
                        self.play.prepare_world(app);
                        self.play.size_world(ui, app);
                        let now = std::time::Instant::now();
                        if let Some(picture) = app.pairing.picture.as_mut() {
                            picture.show(now);
                            picture.poll(now);
                        }
                        match Stage::of(&self.play, app) {
                            Stage::Game => self.play.level_game(ui, app, gpu, &mut self.viewport,
                                &mut self.hint, false, &mut stage_actions),
                            Stage::Studio => {
                                // Studio's own view from the World camera: no
                                // picture of the level, the overlays Studio
                                // draws while no game does (the cutscene's
                                // path and the playhead's frustum among them,
                                // `viewport::cinematics::overlay`), and the
                                // camera flies as over the game's picture.
                                let origin = ui.cursor_screen_pos();
                                ui.invisible_button("##cine-studio-view", [w, h]);
                                // Through the shot the camera is the
                                // script's: it does not fly.
                                let world = crate::viewport::World {
                                    origin,
                                    size: [w, h],
                                    camera: *app.session.camera(),
                                    steer: !shot,
                                    cancel: false,
                                    marks_by_game: false,
                                    gizmo_by_game: false,
                                };
                                let mut asked = Vec::new();
                                self.viewport.draw(ui, app, gpu, &world, &mut asked);
                                stage_actions.extend(crate::viewport::action::queued(asked));
                                self.play.overlay(ui, app, Some(stage));
                            }
                        }
                        super::cinematic_frame::frame(ui, app, stage, shot, step_hot);
                        if step_clicked {
                            stage_actions.push(super::cinematic_frame::step_action(app));
                        }
                        app.cinematics.in_shot = false;
                        self.viewport.tools.no_daylight = false;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// With no game the Cinematics stage is Studio's own view, so the
    /// cutscene's camera path and frustum are seen; asking for the game
    /// does not change that until its picture has a frame here.
    #[test]
    fn the_cinematics_stage_is_studios_own_view_with_no_game() {
        let mut app = App::new();
        let mut play = super::super::play::PlayUi::default();
        assert_eq!(Stage::of(&play, &app), Stage::Studio);
        // World asks for the game: the stage waits for a frame of it, and
        // shows Studio's view meanwhile.
        app.frame.world.asked = crate::app::world::Source::Game;
        play.prepare_world(&mut app);
        assert!(play.level_game_visible());
        assert_eq!(Stage::of(&play, &app), Stage::Studio);
    }
}
