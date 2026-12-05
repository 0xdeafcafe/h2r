//! Pick and start a VR test without navigating the editor's open scenario.
use dear_imgui_rs::Ui;
use editor_core::map_groups::MapGroup;

use crate::App;
use crate::play::pair::Request;
use crate::play::vr_scene::Scene;
use crate::theme;
use crate::ui::controls;

const SCENES: &str = "VR test scenes###vr-scenes";

impl super::PlayUi {
    pub(super) fn vr_scene(&mut self, ui: &Ui, app: &mut App) {
        let root = app.data_root();
        let chosen = self.play.vr_scene.chosen(&root).clone();
        let entries = app.halo2_map_entries();
        let maps = entries
            .iter()
            .filter(|e| e.group != MapGroup::SharedAndMenu);
        let current = app.session.map_name();
        let choose_current =
            current.filter(|name| !maps.clone().any(|e| e.stem.eq_ignore_ascii_case(name)));
        let title = match &chosen {
            Scene::ContentStage => "Content stage",
            Scene::Map(map) => maps
                .clone()
                .find(|e| e.stem.eq_ignore_ascii_case(map))
                .map_or(map.as_str(), |e| e.label),
        };
        if controls::picker(ui, &format!("Test scene · {title}"), "vr-test-scene") {
            ui.open_popup(SCENES);
        }
        let mut change = None;
        if let Some(_popup) = ui.begin_popup(SCENES) {
            if ui
                .selectable_config("Content stage")
                .selected(chosen == Scene::ContentStage)
                .build()
            {
                change = Some(Scene::ContentStage);
            }
            if let Some(map) = choose_current
                && ui
                    .selectable_config(format!("{map} · Open scenario###vr-scene-current"))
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
        let available = match &chosen {
            Scene::ContentStage => true,
            Scene::Map(map) => {
                current.is_some_and(|open| open.eq_ignore_ascii_case(map))
                    || maps
                        .clone()
                        .any(|entry| entry.stem.eq_ignore_ascii_case(map))
            }
        };
        let request = Request::StartVrScene(chosen);
        let link = self.play.displayed_link(app);
        let preparing = self.play.vr_scene.preparing();
        let starting = self.play.vr_scene.starting();
        let off = if !available {
            Some("Open a Halo 2 source containing this map, or choose another scene")
        } else if preparing || starting {
            Some("The VR test is starting")
        } else {
            request
                .refusal(&link)
                .or_else(|| app.pairing.resolver.may_replace_map().err())
        };
        ui.same_line();
        if controls::action_off(ui, "Start VR test", "start-vr-test", off) {
            self.play.request(request);
        }
        if let Some(scene) = change
            && let Err(why) = self.play.vr_scene.choose(&root, scene)
        {
            app.error(why);
        }
        if preparing {
            ui.text_disabled("Preparing the VR test scene…");
        } else if starting {
            ui.text_disabled("Starting the VR test…");
        } else if let Some(why) = &self.play.vr_scene.failure {
            ui.text_colored(theme::WARN, why);
        }
    }
}
