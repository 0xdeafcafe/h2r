//! Guilty Spark on the window (docs/apps/studio/spark.md): his picture, the
//! light in his eye and the beam he points with, over everything but a menu.
//! How he moves and where the light lies are `spark_motion`'s.

use std::sync::Arc;

use dear_imgui_rs::{TextureId, Ui, sys};
use dear_imgui_wgpu::ExternalTextureId;
use scenario_edit::geometry::{Camera, Exact};
use scenario_edit::native_view::preview::{Acting, Ghost};
use native_render::model::NodeMatrix;
use spark_motion::beam::{self, Rect};
use spark_motion::{Pose, monitor};

use super::tokens as t;
use super::tips::Tip;
use super::touch::{Touch, touch};
use crate::app::spark_model::Monitor;
use crate::theme::{self, Paint};
use crate::viewport::Gpu;

/// What the names of his own windows begin with.
pub(crate) const WINDOW: &str = "##spark";
/// How tall he is while he talks, and at rest.
pub(crate) const TALL: [f32; 2] = [64.0, 46.0];
/// The side of his picture, in pixels: twice its points on the window.
const SIDE: u32 = 256;

/// Over every window.
fn over_all() -> Paint {
    // SAFETY: the main viewport's list of the frame being built, on the UI
    // thread.
    Paint(unsafe { sys::igGetForegroundDrawList_ViewportPtr(sys::igGetMainViewport()) })
}

struct Stands {
    of: Arc<Monitor>,
    ghost: Ghost,
    id: ExternalTextureId,
    drawn: Option<[[f32; 3]; 3]>,
}

/// His model on a clear picture, drawn again only when he has turned.
#[derive(Default)]
pub(crate) struct Portrait(Option<Stands>);

impl Portrait {
    pub(crate) fn picture(&mut self, gpu: &mut Gpu<'_>, him: &Arc<Monitor>, pose: &Pose) -> Option<TextureId> {
        if self.0.as_ref().is_none_or(|s| !Arc::ptr_eq(&s.of, him)) {
            if let Some(was) = self.0.take() {
                let _ = gpu.renderer.unregister_external_texture(was.id);
            }
            let ghost = Ghost::new(gpu.device, gpu.queue, &[&*him.piece], [SIDE; 2]);
            let id = gpu.renderer.register_external_texture(&ghost.texture().create_view(&Default::default())).ok()?;
            self.0 = Some(Stands { of: him.clone(), ghost, id, drawn: None });
        }
        let stands = self.0.as_mut()?;
        let turn = monitor::basis(pose);
        if stands.drawn != Some(turn) {
            let [forward, left, up] = turn;
            let m = him.middle;
            let position = std::array::from_fn(|i| -(forward[i] * m[0] + left[i] * m[1] + up[i] * m[2]));
            let node = NodeMatrix { scale: 1.0, forward, left, up, position };
            let him = Acting { piece: 0, nodes: vec![node], sphere: ([0.0; 3], 2.0 * monitor::HALF) };
            stands.ghost.render_acting(gpu.device, gpu.queue, &[him], &camera());
            stands.drawn = Some(turn);
        }
        Some(stands.id.texture_id())
    }
}

/// It stands along +x and looks back at him, as `monitor::basis` has it.
fn camera() -> Camera {
    let away = monitor::AWAY * monitor::HALF;
    let exact = Exact { eye: [away, 0.0, 0.0], forward: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], near: 0.1 * away, far: 3.0 * away };
    Camera { target: [0.0; 3], yaw: 0.0, pitch: 0.0, distance: away, fov_y: 2.0 * monitor::half_view(), exact: Some(exact), ortho: None }
}

/// Him at `pose`, over every window: his `picture`, else the ball.
pub(crate) fn draw(pose: &Pose, tall: f32, picture: Option<TextureId>) {
    let dl = over_all();
    match picture {
        Some(picture) => {
            let [l, top, r, b] = monitor::square(pose, tall);
            dl.image(picture, [l, top], [r, b], [0.0; 2], [1.0; 2], theme::value_ink(theme::IMAGE));
        }
        None => {
            for shape in monitor::ball(pose, tall) {
                dl.shaded(&shape.points, &shape.inks);
            }
        }
    }
    for shape in monitor::light(pose, tall) {
        dl.shaded(&shape.points, &shape.inks);
    }
}

/// His beam on control `on`, `out` of the way there, and the outline round
/// it once it has landed.
pub(crate) fn shine(pose: &Pose, tall: f32, on: Rect, time: f32, out: f32, still: bool) {
    let dl = over_all();
    let light = beam::shine(monitor::eye(pose, tall), on, time, out, still);
    for shape in &light.shapes {
        dl.shaded(&shape.points, &shape.inks);
    }
    for mote in &light.motes {
        dl.add_circle(mote.at, mote.radius, theme::value_ink(mote.ink)).build();
    }
    if out >= 1.0 {
        let [l, top, r, b] = on;
        dl.add_rect([l - 1.0, top - 1.0], [r + 1.0, b + 1.0], theme::ink(t::LINK)).thickness(2.0).build();
    }
}

/// The part of him that is pressed, where the cursor is.
pub(crate) fn press(ui: &Ui, tall: f32, tip: &Tip<'_>) -> Touch {
    touch(ui, "###spark-himself", [tall, tall], tip)
}
