//! The VR workspace's **Scene ▾** and **Start VR test** / **Stop**: a test
//! scene picked apart from the editor's open scenario.
use dear_imgui_rs::Ui;

use crate::App;
use crate::play::pair::Request;
use crate::play::vr_scene::Scene;
use crate::theme;
use crate::ui::{chain_row, controls};
use crate::viewport::Gpu;

impl super::PlayUi {
    /// **Scene…**: the Maps picker's grouped, searchable level cards, with
    /// the content stage at its top right.
    pub(super) fn vr_scene_menu(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        pictures: &mut crate::ui::map_list::MapListUi,
    ) {
        let root = app.data_root();
        let chosen = self.play.vr_scene.chosen(&root).clone();
        let entries = app.halo2_map_entries();
        let title = match &chosen {
            Scene::ContentStage => "Content stage",
            Scene::Map(map) => entries.iter().find(|e| e.stem.eq_ignore_ascii_case(map)).map_or(map.as_str(), |e| e.label),
        };
        let link = self.play.displayed_link(app);
        let next = link.paired || link.can_stop || self.play.vr_scene.preparing();
        let role = if next { "Next scene" } else { "Scene" };
        let width = (ui.content_region_avail()[0] - if link.can_stop { 96.0 } else { 36.0 }).clamp(84.0, 240.0);
        let fitted = theme::fit(ui, &format!("{role} · {title}"), width);
        if controls::picker(ui, fitted.trim_end_matches(theme::ELLIPSIS), "vr-test-scene") {
            ui.open_popup(chain_row::SCENE_POPUP);
        }
        ui.set_item_tooltip(format!("VR test scene: {title}"));
        let at = [ui.item_rect_min()[0], ui.item_rect_max()[1] + 4.0];
        let stem = match &chosen {
            Scene::Map(map) => Some(map.as_str()),
            Scene::ContentStage => None,
        };
        let change = chain_row::scene_popup(ui, app, &mut self.vr_picker, pictures, gpu, at, stem)
            .map(|picked| picked.map_or(Scene::ContentStage, |stem| Scene::Map(stem.as_str().into())));
        if let Some(scene) = change {
            self.play.vr_scene.failure = None;
            if let Err(why) = self.play.vr_scene.choose(&root, scene) {
                app.error(why);
            }
        }
    }

    /// Only Studio's own game has a Stop command. A game connected
    /// from outside keeps its current map and its own controls.
    pub(super) fn vr_stop(&mut self, ui: &Ui, app: &mut App) {
        if self.play.displayed_link(app).can_stop {
            controls::same_line_if_fits(ui, "Stop");
            if controls::action(ui, "Stop", "stop-vr-test") {
                app.pairing.input.request_release();
                self.play.request(Request::Stop);
            }
            ui.set_item_tooltip("Stop the game Studio started");
        }
    }

    /// The chosen scene is ready to launch without first opening a map.
    /// A pending launch owns its message until it succeeds or fails.
    pub(super) fn vr_setup(&mut self, ui: &Ui, app: &App, area: [f32; 2]) {
        let (request, off) = self.vr_start_plan(app);
        let status = self.vr_scene_line();
        let (title, hint, action) = match (status.as_ref(), off) {
            (Some((line, false)), _) => {
                controls::empty_view(ui, area, theme::icon::EYE, line, "VR turns on when the game connects.", None);
                return;
            }
            (_, Some(why)) => ("VR test unavailable", why, "Start VR test"),
            (Some((why, true)), None) => ("VR test couldn't start", why.as_str(), "Retry VR test"),
            (None, None) => ("Ready for a VR test", "The selected scene opens in VR without changing your document.", "Start VR test"),
        };
        let cmd = controls::EmptyAction { label: action, id: "start-vr-test", off };
        if controls::empty_view(ui, area, theme::icon::EYE, title, hint, Some(cmd)) {
            self.play.request(request);
        }
    }

    /// The request that starts the chosen scene, and why it can't now.
    pub(super) fn vr_start_plan(&mut self, app: &App) -> (Request, Option<&'static str>) {
        let link = self.play.displayed_link(app);
        let root = app.data_root();
        let chosen = self.play.vr_scene.chosen(&root).clone();
        let current = app.session.map_name();
        let available = match &chosen {
            Scene::ContentStage => true,
            Scene::Map(map) => {
                current.is_some_and(|open| open.eq_ignore_ascii_case(map))
                    || app.halo2_map_entries().iter().any(|e| {
                        e.group != editor_core::map_groups::MapGroup::SharedAndMenu && e.stem.eq_ignore_ascii_case(map)
                    })
            }
        };
        let request = Request::StartVrScene(chosen);
        let off = if !available {
            Some("Choose Content stage from Scene or open a Halo 2 source containing this map.")
        } else if self.play.vr_scene.preparing() || self.play.vr_scene.starting() {
            Some("The VR test is starting")
        } else {
            request.refusal(&link).or_else(|| app.pairing.resolver.may_replace_map().err())
        };
        (request, off)
    }

    /// The scene's own line while it is made or fails, for the canvas.
    pub(super) fn vr_scene_line(&self) -> Option<(String, bool)> {
        if self.play.vr_scene.preparing() {
            Some(("Preparing the VR test scene…".into(), false))
        } else if self.play.vr_scene.starting() {
            Some(("Starting the VR test…".into(), false))
        } else {
            self.play.vr_scene.failure.as_ref().map(|why| (why.clone(), true))
        }
    }
}
