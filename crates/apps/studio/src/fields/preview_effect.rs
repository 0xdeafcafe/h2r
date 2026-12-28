//! The Tag pane's live effects, particles and decals, including on the web.

use std::collections::HashMap;

use dear_imgui_rs::{Key, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;

use crate::App;
use crate::app::art_reads::{MapKey, is_reading};
use crate::app::fx::{self, Read, render};
use crate::app::model_view::{Orbit, framing};
use crate::app::pose_background::Backdrop;
use crate::ui::kit::stage::{Over, Stage};
use crate::ui::kit::{feedback, icon::Icon, tips::Tip};
use crate::viewport::Gpu;

const CLEAR: [f64; 3] = [0.07, 0.08, 0.1];
const DECAL_VIEW: [f32; 2] = [std::f32::consts::PI, 1.5];

enum Preview {
    Particles(render::picture::Subject),
    Decal(fx::Decal),
}

/// Keep the uploaded bitmap across edits to the decal's tint or size.
struct Bitmap {
    tag: TagId,
    image: Result<(ExternalTextureId, wgpu::TextureView), &'static str>,
}

fn bitmap(app: &mut App, gpu: &mut Gpu<'_>, tag: TagId) -> Option<Bitmap> {
    let path = app.shown_tags().tag(tag).filter(|t| t.group.0 == *b"bitm").map(|t| t.name.clone());
    let image = match path {
        None => Err("Choose a bitmap in Form to see this decal"),
        Some(path) => match app.art_image(&path)? {
            Err(why) if is_reading(&why) => return None,
            Err(_) => Err("The decal bitmap could not be read"),
            Ok(image) => {
                let view = native_render::gpu::texture(gpu.device, gpu.queue, &image, "Tag decal");
                gpu.renderer.register_external_texture(&view)
                    .map(|id| (id, view))
                    .map_err(|_| "The decal bitmap could not be shown")
            }
        },
    };
    Some(Bitmap { tag, image })
}

/// The same square and midpoint tint as the Effect timeline at its start.
fn decal_face(d: &fx::Decal) -> ([[f32; 3]; 4], [f32; 4]) {
    let r = d.radius[0].max(d.radius[1]);
    let r = if r.is_finite() && r > 0.0 { r } else { 0.5 };
    let points = [[r, r, 0.0], [r, -r, 0.0], [-r, -r, 0.0], [-r, r, 0.0]];
    let [red, green, blue] = [0, 1, 2].map(|i| {
        let value = (d.colour_lower[i] + d.colour_upper[i]) * 0.5;
        if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 }
    });
    (points, [red, green, blue, d.opacity(0.0)])
}

#[derive(Default)]
pub(crate) struct EffectUi {
    of: Option<(MapKey, u64, TagId)>,
    subject: Option<Result<Preview, String>>,
    bitmap: Option<Bitmap>,
    systems: HashMap<TagId, Result<render::System, String>>,
    frame: Option<(render::Stage, ExternalTextureId)>,
    orbit: Orbit,
    time: Option<f32>,
}

impl EffectUi {
    pub(crate) fn free(&mut self, gpu: &mut Gpu<'_>) {
        self.free_bitmap(gpu);
        self.free_stage(gpu);
    }

    fn free_bitmap(&mut self, gpu: &mut Gpu<'_>) {
        if let Some(Bitmap { image: Ok((id, _)), .. }) = self.bitmap.take() {
            let _ = gpu.renderer.unregister_external_texture(id);
        }
    }

    fn free_stage(&mut self, gpu: &mut Gpu<'_>) {
        if let Some((_, id)) = self.frame.take() {
            let _ = gpu.renderer.unregister_external_texture(id);
        }
    }

    pub(crate) fn show(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        tag: TagId,
        room: [f32; 2],
    ) {
        use render::picture::{self, Subject};
        let key = (app.art_map(), app.shown_tags().rev(), tag);
        if self.of.as_ref() != Some(&key) {
            if self.of.as_ref().is_none_or(|(map, _, of)| *of != tag || *map != key.0) {
                self.free(gpu);
                self.orbit = Orbit::default();
                self.time = None;
            }
            if matches!(self.subject.as_ref(), Some(Ok(Preview::Particles(_)))) {
                // Drop systems removed from this effect, including their GPU resources.
                self.free_stage(gpu);
            }
            self.of = Some(key);
            self.systems.clear();
            self.subject = Some(match fx::read(app.shown_tags(), tag) {
                Ok(Read::Effect(effect)) => Ok(Preview::Particles(Subject::Effect(effect))),
                Ok(Read::Particle(read)) => Ok(Preview::Particles(Subject::Particle {
                    particle: tag,
                    read,
                    within: None,
                })),
                Ok(Read::Decal(d)) => {
                    if self.bitmap.as_ref().is_some_and(|b| b.tag != d.bitmap || b.image.is_err()) {
                        self.free_bitmap(gpu);
                    }
                    Ok(Preview::Decal(d))
                }
                Ok(_) => Err("This kind of tag has no effect preview".to_owned()),
                Err(why) => Err(why),
            });
        }
        let Some(subject) = &self.subject else { return };
        let subject = match subject {
            Ok(subject) => subject,
            Err(why) => {
                feedback::empty(
                    ui,
                    "effect-preview-empty",
                    Icon::Show,
                    "No preview available",
                    why,
                    None,
                    room,
                );
                return;
            }
        };
        let scale = ui.io().display_framebuffer_scale();
        let size = [0, 1].map(|i| (room[i] * scale[i]).round().clamp(1.0, 4096.0) as u32);
        let mut pending = false;
        let mut note = String::new();
        let auto_play = matches!(subject, Preview::Particles(Subject::Effect(_)));
        let (plan, decal) = match subject {
            Preview::Particles(subject) => (
                Some(picture::plan(subject, self.time, picture::Orbit::default(), size)),
                None,
            ),
            Preview::Decal(d) => {
                if self.bitmap.is_none() {
                    self.bitmap = bitmap(app, gpu, d.bitmap);
                }
                let texture = match self.bitmap.as_ref().map(|b| &b.image) {
                    Some(Ok((id, _))) => id.texture_id(),
                    Some(Err(why)) => {
                        feedback::empty(ui, "tag-decal-empty", Icon::Picture, "No decal to preview", why, None, room);
                        return;
                    }
                    None => {
                        feedback::empty(ui, "tag-decal-reading", Icon::Picture, "Reading the decal", "", None, room);
                        crate::perf::keep_drawing("tag decal bitmap");
                        return;
                    }
                };
                let (corners, ink) = decal_face(d);
                (None, Some((texture, corners, ink)))
            }
        };
        let draws = plan.as_ref().map_or(&[][..], |p| p.draws.as_slice());
        for system in render::particles(draws) {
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
                note = crate::plain::reason(why);
            }
        }
        if self
            .frame
            .as_ref()
            .is_none_or(|(stage, _)| stage.size() != size)
        {
            self.free_stage(gpu);
            let stage = render::Stage::new(gpu.device, size);
            self.frame = gpu
                .renderer
                .register_external_texture(stage.colour_view())
                .ok()
                .map(|id| (stage, id));
        }
        let points: Vec<_> = draws
            .iter()
            .flat_map(|b| b.births.iter().map(|p| p.position))
            .collect();
        let (lo, hi) = framing::bounds(&points).unwrap_or(([0.0; 3], [0.0; 3]));
        let rim = draws
            .iter()
            .map(|b| b.look.size * 0.5)
            .fold(0.08f32, f32::max);
        let (bounds, angles) = match decal {
            Some((_, points, _)) => ((points[2], points[0]), DECAL_VIEW),
            None => ((lo.map(|v| v - rim), hi.map(|v| v + rim)), [0.8, 0.30]),
        };
        let camera = self
            .orbit
            .held
            .unwrap_or_else(|| framing::fit(bounds, &[], angles, size, 0.0));
        let view = scenario_edit::native_view::render_camera(&camera, size);
        let picture = self.frame.as_mut().map(|(stage, id)| {
            for system in self.systems.values() {
                if let Ok(system) = system
                    && let Err(why) =
                        stage.prepare(gpu.device, gpu.queue, app.shown_tags().rev(), system)
                {
                    note = crate::plain::reason(&why);
                }
            }
            stage.draw_on(
                gpu.device,
                gpu.queue,
                &view,
                CLEAR,
                draws,
                app.model_view.backdrop == Backdrop::Grid,
            );
            id.texture_id()
        });
        if picture.is_none() {
            note = "The preview could not be shown".to_owned();
        } else if app.model_view.backdrop == Backdrop::Level && note.is_empty() {
            note = "The level backdrop is only available for models".to_owned();
        }
        let face = decal.and_then(|(picture, points, ink)| {
            let aspect = size[0] as f32 / size[1] as f32;
            let [a, b, c, d] = points.map(|p| camera.project(p, aspect));
            Some(Over::Face { picture, corners: [a?, b?, c?, d?], ink })
        });
        let tip = Tip::new(
            if decal.is_some() { "Decal" } else { "Effect" },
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
        .show_with(ui, room, face.as_slice());
        if hit.picked || hit.touch.key(ui, Key::F) {
            self.orbit = Orbit::default();
        } else if hit.moved() {
            super::model_view::turn(&mut self.orbit, camera, bounds, room, &hit, hit.turn, ui);
        }
        if auto_play && let Some(plan) = plan && plan.length > 0.0 {
            self.time =
                Some((plan.time + ui.io().delta_time().clamp(0.0, 0.05)).rem_euclid(plan.length));
            crate::perf::keep_animating("tag effect preview");
        }
        if pending {
            crate::perf::keep_drawing("tag effect read");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_decal_starts_upright_and_fits_both_pane_shapes() {
        struct Blank;
        impl fx::Bytes for Blank {
            fn bytes(&self, _: u32, _: u32) -> Option<Vec<u8>> { None }
        }
        let mut decal = fx::decal(&Blank, 0);
        decal.radius = [0.125, 0.75];
        decal.colour_lower = [0.25, 0.0, 0.0];
        decal.colour_upper = [0.75, 0.5, 1.0];
        let (points, tint) = decal_face(&decal);
        assert_eq!(tint, [0.5, 0.25, 0.5, 1.0]);
        assert_eq!(points[0], [0.75, 0.75, 0.0]);
        for size in [[240, 460], [460, 240]] {
            let camera = framing::fit((points[2], points[0]), &[], DECAL_VIEW, size, 0.0);
            let aspect = size[0] as f32 / size[1] as f32;
            let uv = points.map(|p| camera.project(p, aspect).unwrap());
            assert!(uv.iter().flatten().all(|v| (0.0..=1.0).contains(v)));
            assert!(uv[0][0] < uv[1][0] && uv[0][1] < uv[3][1]);
        }
    }
}
