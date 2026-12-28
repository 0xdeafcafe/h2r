use dear_imgui_rs::Ui;
use dear_imgui_wgpu::ExternalTextureId;

use crate::app::past::{Page, Way};
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::card::Shown;
use crate::ui::kit::compare::{self, Sight};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::viewport::Gpu;

const MODES: [(&str, &str); 2] = [
    ("On the model", "Shows the texture on the same model on both sides"),
    ("Texture", "Shows the image itself before and after"),
];

#[derive(Default, Debug, PartialEq, Eq)]
pub(super) enum View {
    #[default]
    Model,
    Texture,
}

impl View {
    pub(super) fn model(&self, off: Option<&str>) -> bool {
        *self == Self::Model && off.is_none()
    }

    pub(super) fn width(ui: &Ui) -> f32 {
        tabs::switch_width(ui, &MODES)
    }

    pub(super) fn switch(&mut self, ui: &Ui, off: Option<&str>) {
        let on = usize::from(!self.model(off));
        let words = MODES.map(|(word, _)| word);
        let tips = MODES.map(|(_, tip)| tip);
        if let Some(n) = tabs::segmented_all(ui, &words, &tips, &[off, None], "changes-texture-view", on) {
            *self = if n == 0 { Self::Model } else { Self::Texture };
        }
    }
}

#[derive(Default)]
pub(super) struct Model {
    sight: Sight,
    pictures: Option<Pictures>,
}

struct Pictures {
    generation: u64,
    ids: [ExternalTextureId; 2],
    size: [u32; 2],
    _textures: [wgpu::Texture; 2],
}

impl Model {
    pub(super) fn reset(&mut self, gpu: &mut Gpu<'_>) {
        self.sight = Sight::default();
        self.free(gpu);
    }

    fn free(&mut self, gpu: &mut Gpu<'_>) {
        if let Some(pictures) = self.pictures.take() {
            for id in pictures.ids {
                let _ = gpu.renderer.unregister_external_texture(id);
            }
        }
    }

    pub(super) fn nudge(&mut self, by: f32) {
        self.sight.line = (self.sight.line + by * 0.02).clamp(0.0, 1.0);
    }

    pub(super) fn prepare(
        &mut self,
        gpu: &mut Gpu<'_>,
        generation: u64,
        render: impl FnOnce(&wgpu::Device, &wgpu::Queue) -> [wgpu::Texture; 2],
    ) -> Result<[Option<Shown>; 2], &'static str> {
        if self.pictures.as_ref().is_none_or(|pictures| pictures.generation != generation) {
            self.free(gpu);
            let [left, right] = render(gpu.device, gpu.queue);
            let size = [left.width(), left.height()];
            let mut up = |texture: &wgpu::Texture| gpu.renderer.register_external_texture(&texture.create_view(&Default::default()));
            const FAILED: &str = "The model pictures could not be shown";
            let before = up(&left).map_err(|_| FAILED)?;
            let after = match up(&right) {
                Ok(after) => after,
                Err(_) => {
                    let _ = gpu.renderer.unregister_external_texture(before);
                    return Err(FAILED);
                }
            };
            self.pictures = Some(Pictures { generation, ids: [before, after], size, _textures: [left, right] });
        }
        let pictures = self.pictures.as_ref().unwrap();
        Ok(pictures.ids.map(|id| Some((id.texture_id(), pictures.size))))
    }

    pub(super) fn tools(&mut self, ui: &Ui, page: &mut Page) {
        const WAYS: [(&str, &str); 3] = [
            ("Line", "One over the other, with a line to drag"),
            ("Side by side", "Both at once"),
            ("Blink", "One after the other, so that what changed stands out"),
        ];
        let way = Way::ALL.iter().position(|way| *way == page.way).unwrap_or(0);
        if let Some(n) = tabs::switch(ui, "changes-model-way", &WAYS, way) {
            page.way = Way::ALL[n];
        }
        bar::gap(ui);
        if Tool::new("changes-model-nearer", Icon::Add, "Nearer", "Shows less of both models, larger").key(Bound::Focused("+")).show(ui) {
            self.sight.step(true);
        }
        bar::next(ui);
        let far = (!self.sight.is_near()).then_some("All of it is in sight");
        if Tool::new("changes-model-farther", Icon::Remove, "Farther", "Shows more of both models, smaller").key(Bound::Focused("-")).off(far).show(ui) {
            self.sight.step(false);
        }
        bar::next(ui);
        if Tool::new("changes-model-fit", Icon::Fit, "All of it", "Fits both models into their room").key(Bound::Focused("0")).off(far).show(ui) {
            self.sight.fit();
        }
    }

    pub(super) fn draw(&mut self, ui: &Ui, way: Way, name: &str, names: [&str; 2], pictures: [Option<Shown>; 2], room: [f32; 2]) {
        let way = match way {
            Way::Line => compare::Way::Line,
            Way::Beside => compare::Way::Beside,
            Way::Blink => compare::Way::Blink,
        };
        compare::Compare {
            id: "changes-model-compare",
            tip: Tip::new(name, "Both sides use the same camera, rest pose and studio lighting"),
            names,
            pictures,
            missing: ["The model could not be shown"; 2],
            pixels: false,
            ghosts: &[],
            way,
        }
        .show(ui, room, &mut self.sight);
    }
}

#[cfg(test)]
mod tests {
    use dear_imgui_rs::Condition;

    use super::*;
    use crate::headless::{Headless, ONE_CONTEXT};

    #[test]
    fn the_view_buttons_switch_and_an_unavailable_model_keeps_the_texture() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([480.0, 260.0], 1.0).unwrap();
        let mut view = View::default();
        let frame = |h: &mut Headless, view: &mut View, off: Option<&str>| {
            h.draw(|ui| {
                crate::ui::kit::begin_frame(ui);
                ui.window("Package comparison").position([0.0; 2], Condition::Always).size([440.0, 220.0], Condition::Always).build(|| {
                    view.switch(ui, off);
                    let shown = if view.model(off) { "model-picture" } else { "flat-picture" };
                    crate::ui::kit::touch::touch(ui, &format!("##{shown}"), [100.0, 80.0], &Tip::new("Picture", "Shows the current comparison"));
                });
                crate::ui::kit::end_frame(ui);
            }).unwrap();
        };
        let click = |h: &mut Headless, view: &mut View, item: &str, off: Option<&str>| {
            let (_, at) = h.scene.find(item).unwrap();
            for down in [false, true, false] {
                h.mouse(at, down);
                frame(h, view, off);
            }
        };
        frame(&mut h, &mut view, None);
        frame(&mut h, &mut view, None);
        assert!(h.scene.find("##model-picture").is_ok());
        click(&mut h, &mut view, "##changes-texture-view-1", None);
        assert_eq!(view, View::Texture);
        assert!(h.scene.find("##flat-picture").is_ok());
        click(&mut h, &mut view, "##changes-texture-view-0", None);
        assert_eq!(view, View::Model);
        assert!(h.scene.find("##model-picture").is_ok());

        let off = Some("No model uses this texture");
        frame(&mut h, &mut view, off);
        assert!(h.scene.find("##model-picture").is_err());
        assert!(h.scene.find("##flat-picture").is_ok());
        click(&mut h, &mut view, "##changes-texture-view-1", off);
        click(&mut h, &mut view, "##changes-texture-view-0", off);
        assert_eq!(view, View::Texture);
        assert!(h.scene.find("##flat-picture").is_ok());
    }
}
