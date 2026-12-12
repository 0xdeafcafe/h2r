//! The VR workspace's **Scene ▾** and **Start VR test** / **Stop**: a test
//! scene picked apart from the editor's open scenario.
use dear_imgui_rs::Ui;

use crate::App;
use crate::play::pair::Request;
use crate::play::vr_scene::Scene;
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
        let fitted = crate::theme::fit(ui, title, (ui.content_region_avail()[0] * 0.45).clamp(100.0, 260.0));
        if controls::picker(ui, &fitted, "vr-test-scene") {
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
        if let Some(scene) = change
            && let Err(why) = self.play.vr_scene.choose(&root, scene)
        {
            app.error(why);
        }
    }

    /// The header's primary verb: **Start VR test**, or **Stop** while the
    /// test runs.
    pub(super) fn vr_start(&mut self, ui: &Ui, app: &mut App) {
        let link = self.play.displayed_link(app);
        if link.paired && link.can_stop {
            if controls::action(ui, "Stop", "stop-vr-test") {
                app.pairing.input.request_release();
                self.play.request(Request::Stop);
            }
            ui.set_item_tooltip("End the VR test and go back to editing");
            return;
        }
        let (request, off) = self.vr_start_plan(app);
        if controls::primary_action_off(ui, "Start VR test", "start-vr-test", off) {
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
                    || app.halo2_map_entries().iter().any(|e| e.stem.eq_ignore_ascii_case(map))
            }
        };
        let request = Request::StartVrScene(chosen);
        let off = if !available {
            Some("Open a Halo 2 source containing this map, or choose another scene")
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
