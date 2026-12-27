//! The shared Tag pane's live particle preview, including on the web.

use std::collections::HashMap;

use dear_imgui_rs::{Key, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;

use crate::App;
use crate::app::art_reads::{MapKey, is_reading};
use crate::app::fx::{self, Read, preview, render};
use crate::app::model_view::{Orbit, framing};
use crate::app::pose_background::Backdrop;
use crate::ui::kit::{feedback, icon::Icon, stage::Stage, tips::Tip};
use crate::viewport::Gpu;

const CLEAR: [f64; 3] = [0.07, 0.08, 0.1];

#[derive(Default)]
pub(crate) struct EffectUi {
    of: Option<(MapKey, u64, TagId)>,
    subject: Option<Result<render::picture::Subject, String>>,
    systems: HashMap<TagId, Result<render::System, String>>,
    frame: Option<(render::Stage, ExternalTextureId)>,
    orbit: Orbit,
    time: Option<f32>,
}

impl EffectUi {
    pub(crate) fn free(&mut self, gpu: &mut Gpu<'_>) {
        if let Some((_, id)) = self.frame.take() {
            let _ = gpu.renderer.unregister_external_texture(id);
        }
    }

    pub(crate) fn show(
        &mut self,
        ui: &Ui,
        app: &App,
        gpu: &mut Gpu<'_>,
        tag: TagId,
        room: [f32; 2],
    ) {
        use render::picture::{self, Subject};
        let key = (app.art_map(), app.shown_tags().rev(), tag);
        if self.of.as_ref() != Some(&key) {
            self.of = Some(key);
            self.systems.clear();
            self.subject = Some(match fx::read(app.shown_tags(), tag) {
                Ok(Read::Effect(effect)) => Ok(Subject::Effect(effect)),
                Ok(Read::Particle(read)) => Ok(Subject::Particle {
                    particle: tag,
                    read,
                    within: None,
                }),
                Ok(_) => Err("This preview draws the effect's particle systems".to_owned()),
                Err(why) => Err(why),
            });
            self.free(gpu);
        }
        let Some(subject) = &self.subject else { return };
        let subject = match subject {
            Ok(subject) => subject,
            Err(why) => {
                feedback::empty(
                    ui,
                    "effect-preview-empty",
                    Icon::Show,
                    "No particles to preview",
                    why,
                    None,
                    room,
                );
                return;
            }
        };
        let scale = ui.io().display_framebuffer_scale();
        let size = [0, 1].map(|i| (room[i] * scale[i]).round().clamp(1.0, 4096.0) as u32);
        let auto_play = matches!(subject, Subject::Effect(_));
        let plan = picture::plan(subject, self.time, picture::Orbit::default(), size);
        let mut pending = false;
        let mut note = String::new();
        for system in render::particles(&plan.draws) {
            let needs = self
                .systems
                .get(&system)
                .is_none_or(|r| r.as_ref().is_err_and(|e| is_reading(e)));
            if needs {
                let built = app
                    .disc()
                    .read(("tag preview particle", u64::from(system.0)), || {
                        let mut map = app.open_shown_map_edited()?;
                        let mut files = app.shown_raw_files()?;
                        render::build(&mut map, &mut files, system)
                    });
                self.systems.insert(system, built);
            }
            if let Some(Err(why)) = self.systems.get(&system) {
                pending |= is_reading(why);
                note.clone_from(why);
            }
        }
        if self
            .frame
            .as_ref()
            .is_none_or(|(stage, _)| stage.size() != size)
        {
            self.free(gpu);
            let stage = render::Stage::new(gpu.device, size);
            self.frame = gpu
                .renderer
                .register_external_texture(stage.colour_view())
                .ok()
                .map(|id| (stage, id));
        }
        let points: Vec<_> = plan
            .draws
            .iter()
            .flat_map(|b| b.births.iter().map(|p| p.position))
            .collect();
        let (lo, hi) = framing::bounds(&points).unwrap_or(([0.0; 3], [0.0; 3]));
        let rim = plan
            .draws
            .iter()
            .map(|b| b.look.size * 0.5)
            .fold(0.08f32, f32::max);
        let bounds = (lo.map(|v| v - rim), hi.map(|v| v + rim));
        let camera = self
            .orbit
            .held
            .unwrap_or_else(|| framing::fit(bounds, &[], [0.8, 0.30], size, 0.0));
        let view = scenario_edit::native_view::render_camera(&camera, size);
        let picture = self.frame.as_mut().map(|(stage, id)| {
            for (&tag, system) in &self.systems {
                if let Ok(system) = system
                    && let Err(why) =
                        stage.prepare(gpu.device, gpu.queue, app.shown_tags().rev(), system)
                {
                    note = format!("{tag:?}: {why}");
                }
            }
            stage.draw_on(
                gpu.device,
                gpu.queue,
                &view,
                CLEAR,
                &plan.draws,
                app.model_view.backdrop == Backdrop::Grid,
            );
            id.texture_id()
        });
        if app.model_view.backdrop == Backdrop::Level && note.is_empty() {
            note = "Level backdrops are unavailable for particles".to_owned();
        }
        let tip = Tip::new(
            "Effect",
            "Drag to orbit, scroll towards the pointer, or press F to frame",
        );
        let hit = Stage {
            id: "tag-effect-stage",
            tip,
            picture,
            icon: Icon::Show,
            words: &note,
            busy: pending,
        }
        .show(ui, room);
        if hit.picked || hit.touch.key(ui, Key::F) {
            self.orbit = Orbit::default();
        } else if hit.moved() {
            super::model_view::turn(&mut self.orbit, camera, bounds, room, &hit, hit.turn, ui);
        }
        if auto_play && plan.length > 0.0 {
            self.time =
                Some((plan.time + ui.io().delta_time().clamp(0.0, 0.05)).rem_euclid(plan.length));
            crate::perf::keep_drawing("tag effect preview");
        }
        if pending {
            crate::perf::keep_drawing("tag effect read");
        }
    }
}
