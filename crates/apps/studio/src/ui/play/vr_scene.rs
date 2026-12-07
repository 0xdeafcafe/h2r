//! The VR workspace's **Scene ▾** and **Start VR test** / **Stop**: a test
//! scene picked apart from the editor's open scenario.
use dear_imgui_rs::Ui;
use editor_core::map_groups::MapGroup;

use crate::App;
use crate::play::pair::Request;
use crate::play::vr_scene::Scene;
use crate::ui::controls;

impl super::PlayUi {
    /// **Scene ▾**: the content stage, the open scenario and the Halo 2 maps.
    pub(super) fn vr_scene_menu(&mut self, ui: &Ui, app: &mut App) {
        let root = app.data_root();
        let chosen = self.play.vr_scene.chosen(&root).clone();
        let entries = app.halo2_map_entries();
        let maps = entries.iter().filter(|e| e.group != MapGroup::SharedAndMenu);
        let current = app.session.map_name();
        let choose_current = current.filter(|name| !maps.clone().any(|e| e.stem.eq_ignore_ascii_case(name)));
        let title = match &chosen {
            Scene::ContentStage => "Content stage",
            Scene::Map(map) => maps.clone().find(|e| e.stem.eq_ignore_ascii_case(map)).map_or(map.as_str(), |e| e.label),
        };
        let mut change = None;
        if let Some(_list) = controls::menu(ui, title, "vr-test-scene", "The scene the VR test runs in") {
            if ui.selectable_config("Content stage").selected(chosen == Scene::ContentStage).build() {
                change = Some(Scene::ContentStage);
            }
            if let Some(map) = choose_current
                && ui
                    .selectable_config(format!("{map} · open scenario###vr-scene-current"))
                    .selected(chosen == Scene::Map(map.into()))
                    .build()
            {
                change = Some(Scene::Map(map.into()));
            }
            let mut section = None;
            for entry in maps.clone() {
                if section != Some(entry.group) {
                    section = Some(entry.group);
                    ui.text_disabled(entry.group.label());
                }
                if ui
                    .selectable_config(format!("{}###vr-scene-{}", entry.label, entry.stem))
                    .selected(chosen == Scene::Map(entry.stem.into()))
                    .build()
                {
                    change = Some(Scene::Map(entry.stem.into()));
                }
            }
            if choose_current.is_none() && maps.clone().next().is_none() {
                ui.text_disabled("Open a Halo 2 source to list its maps.");
            }
        }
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
        if controls::primary_action_off(ui, "Start VR test", "start-vr-test", off) {
            self.play.request(request);
        }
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
