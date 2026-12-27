//! What each material on the Geometry pane's cards looks like: the material
//! on a ball in the level's light, drawn as the Material screen draws one of
//! the disc. It is read on a worker the first time its card is shown and kept
//! while the tool is in hand.

use std::collections::HashMap;

use dear_imgui_rs::TextureId;
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;
use scenario_edit::native_view::preview::{self, MaterialPreview, Shape, material_draws};

use crate::app::App;
use crate::app::art_reads::{LightKey, MapKey};
use crate::app::shader::BACKGROUND;
use crate::viewport::Gpu;

/// How much of the picture the ball takes.
const FILL: f32 = 0.86;

/// How a card shows a material.
pub(super) enum Look {
    /// Still being read.
    Reading,
    Drawn(TextureId),
    /// It does not read, or nothing of it draws on its own.
    None,
}

/// A material ready to draw, and the picture made of it.
struct Ball {
    look: MaterialPreview,
    size: [u32; 2],
    id: ExternalTextureId,
}

#[derive(Default)]
pub(super) struct Looks {
    /// The map and the light they are of.
    of: Option<(MapKey, String)>,
    /// The count of the map's changes, and the light's floor, when the first
    /// of them was asked for: the World's own light follows its camera.
    first: (u64, LightKey),
    all: HashMap<TagId, Option<Ball>>,
}

impl Looks {
    /// `shader` in a picture of `size` pixels.
    pub(super) fn show(&mut self, app: &mut App, gpu: &mut Gpu<'_>, shader: TagId, size: [u32; 2]) -> Look {
        app.follow_object_lights();
        let of = (app.art_map(), app.object_light().name);
        if self.of.as_ref() != Some(&of) {
            self.forget(gpu);
            self.of = Some(of);
            self.first = (app.shown_tags().rev(), app.light_key());
        }
        let (rev, light) = self.first;
        if !self.all.contains_key(&shader) {
            let Some(got) = app.art_look(&(shader, rev, Shape::Sphere, light)) else { return Look::Reading };
            let look = got.and_then(|got| got.drawn).ok().filter(|look| !material_draws(look).drawn.is_empty());
            self.all.insert(shader, look.and_then(|look| Ball::new(gpu, look, size)));
        }
        match self.all.get_mut(&shader) {
            Some(Some(ball)) => {
                ball.fit(gpu, size);
                Look::Drawn(ball.id.texture_id())
            }
            _ => Look::None,
        }
    }

    pub(super) fn forget(&mut self, gpu: &mut Gpu<'_>) {
        for (_, ball) in self.all.drain() {
            if let Some(ball) = ball {
                let _ = gpu.renderer.unregister_external_texture(ball.id);
            }
        }
        self.of = None;
    }
}

impl Ball {
    fn new(gpu: &mut Gpu<'_>, mut look: MaterialPreview, size: [u32; 2]) -> Option<Self> {
        let view = draw(gpu, &mut look, size);
        let id = gpu.renderer.register_external_texture(&view).ok()?;
        Some(Self { look, size, id })
    }

    /// Draws it again when the card is of another size: a picture that is
    /// stretched has no round ball.
    fn fit(&mut self, gpu: &mut Gpu<'_>, size: [u32; 2]) {
        if self.size == size {
            return;
        }
        let view = draw(gpu, &mut self.look, size);
        if gpu.renderer.update_external_texture(self.id, &view).is_ok() {
            self.size = size;
        }
    }
}

fn draw(gpu: &Gpu<'_>, look: &mut MaterialPreview, size: [u32; 2]) -> wgpu::TextureView {
    let (yaw, pitch) = look.shape.view();
    look.camera = preview::framing_whole(look.shape, look.bounds, [yaw, pitch], size, FILL);
    preview::render_material(gpu.device, gpu.queue, look, size, BACKGROUND).create_view(&Default::default())
}
