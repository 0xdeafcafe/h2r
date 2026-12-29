//! Guilty Spark on the window (docs/apps/studio/spark.md): his picture and
//! the beam he points with, over everything but a menu. How he moves is
//! `spark_motion`'s, what he looks like `spark_portrait`'s.

use std::sync::Arc;

use dear_imgui_rs::{TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use spark_motion::beam::{self, Rect};
use spark_motion::{Pose, Shape, monitor, pulse};
use spark_portrait::layer::Put;
use spark_portrait::{Drawn, Him, Size};

use super::tokens as t;
use super::tips::Tip;
use super::touch::{Touch, touch};
use crate::theme;
use crate::viewport::Gpu;

/// What the names of his own windows begin with.
pub(crate) const WINDOW: &str = "##spark";
/// How tall he is while he talks, and at rest.
pub(crate) const TALL: [f32; 2] = [84.0, 62.0];
/// How tall he is on a visit to a page that has a place for him.
pub(crate) const VISITS: f32 = 102.0;

struct Stands {
    /// None is the ball.
    of: Option<Arc<Him>>,
    picture: spark_portrait::Portrait,
    /// His picture as the interface draws it, once it was asked for.
    id: Option<ExternalTextureId>,
    was: Option<(Pose, Size, Drawn)>,
}

/// His picture, drawn again only when he has moved.
#[derive(Default)]
pub(crate) struct Portrait(Option<Stands>);

impl Portrait {
    /// Him, or the ball, at `pose`.
    pub(crate) fn draw(&mut self, gpu: &mut Gpu<'_>, him: Option<Arc<Him>>, pose: &Pose, size: Size) {
        let same = |of: &Option<Arc<Him>>| match (of, &him) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if self.0.as_ref().is_none_or(|s| !same(&s.of)) {
            if let Some(id) = self.0.take().and_then(|s| s.id) {
                gpu.retire(id);
            }
            let picture = match &him {
                Some(him) => spark_portrait::Portrait::new(gpu.device, gpu.queue, him),
                None => spark_portrait::Portrait::new(gpu.device, gpu.queue, &spark_portrait::ball()),
            };
            self.0 = Some(Stands { of: him, picture, id: None, was: None });
        }
        self.again(gpu.device, gpu.queue, pose, size);
    }

    /// The same one at another `pose`.
    pub(crate) fn again(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, pose: &Pose, size: Size) {
        let Some(stands) = &mut self.0 else { return };
        if stands.was.is_some_and(|(p, s, _)| p == *pose && s == size) {
            return;
        }
        let stale = stands.was.is_some_and(|(.., drawn)| drawn.fresh);
        let mut drawn = stands.picture.draw(device, queue, pose, size);
        // Another texture stays news until the interface has taken it.
        drawn.fresh |= stale;
        stands.was = Some((*pose, size, drawn));
    }

    /// For the window to draw over its own picture, `seen` 0 to 1 of him.
    pub(crate) fn put(&self, seen: f32) -> Option<Put<'_>> {
        let stands = self.0.as_ref()?;
        let (_, size, drawn) = stands.was?;
        Some(Put { picture: stands.picture.texture()?, rect: drawn.rect, scale: size.scale, seen, rings: &[], but: None })
    }

    /// Him in the interface's own picture, where no window draws him.
    pub(crate) fn paint(&mut self, gpu: &mut Gpu<'_>, seen: f32) {
        let Some(stands) = &mut self.0 else { return };
        let (Some((.., drawn)), Some(texture)) = (&mut stands.was, stands.picture.texture()) else { return };
        if drawn.fresh || stands.id.is_none() {
            let view = texture.create_view(&Default::default());
            let kept = stands.id.filter(|id| gpu.renderer.update_external_texture(*id, &view).is_ok());
            stands.id = kept.or_else(|| gpu.renderer.register_external_texture(&view).ok());
            drawn.fresh = false;
        }
        let Some(id) = stands.id else { return };
        let picture: TextureId = id.texture_id();
        let [l, top, r, b] = drawn.rect;
        let [red, green, blue, solid] = theme::IMAGE;
        theme::paint_over_all().image(picture, [l, top], [r, b], [0.0; 2], [1.0; 2], theme::value_ink([red, green, blue, solid * seen]));
    }
}

/// His beam on control `on`, `out` of the way there.
pub(crate) fn shine(pose: &Pose, tall: f32, on: Rect, time: f32, out: f32, still: bool) {
    let dl = theme::paint_over_all();
    let light = beam::shine(monitor::eye(pose, tall), on, time, out, still);
    for shape in &light.shapes {
        dl.shaded(&shape.points, &shape.inks);
    }
    for mote in &light.motes {
        dl.add_circle(mote.at, mote.radius, theme::value_ink(mote.ink)).build();
    }
}

/// The light that goes out behind him, but not over `but`, his box.
pub(crate) fn rings(ui: &Ui, rings: &[Shape], seen: f32, but: Option<Rect>) {
    let dl = theme::paint_over_all();
    let [r, b] = ui.io().display_size();
    for [l, top, r, b] in pulse::around([0.0, 0.0, r, b], but) {
        let _piece = dl.clip([l, top], [r, b]);
        for shape in rings {
            dl.shaded(&shape.points, &shape.inks.map(|[r, g, b, solid]| [r, g, b, solid * seen]));
        }
    }
}

/// The light round control `on` while he hovers beside it, `beat` 0 to 1 of
/// the way up, with the line.
pub(crate) fn halo(on: Rect, beat: f32) {
    let dl = theme::paint_over_all();
    for shape in beam::halo(on, beat) {
        dl.shaded(&shape.points, &shape.inks);
    }
    outline(on);
}

/// The line round control `on`, which he means.
pub(crate) fn outline([l, top, r, b]: Rect) {
    theme::paint_over_all().add_rect([l - 1.0, top - 1.0], [r + 1.0, b + 1.0], theme::ink(t::LINK)).thickness(2.0).build();
}

/// The part of him that is pressed, where the cursor is.
pub(crate) fn press(ui: &Ui, tall: f32, tip: &Tip<'_>) -> Touch {
    touch(ui, "###spark-himself", [tall, tall], tip)
}
