//! Wick, the lantern who helps in ick, and the light he points with
//! (docs/apps/studio/spark.md). His shape and motion are `spark_motion`'s;
//! here they are put on the window, over everything but a menu.

use dear_imgui_rs::{Ui, sys};
use spark_motion::beam::{self, Rect};
use spark_motion::{Pose, lantern};

use super::tokens as t;
use super::tips::Tip;
use super::touch::{Touch, touch};
use crate::theme::{self, Paint};

/// What the names of his own windows begin with.
pub(crate) const WINDOW: &str = "##wick";
/// How tall he is while he talks, and at rest.
pub(crate) const TALL: [f32; 2] = [64.0, 46.0];

/// Over every window.
fn over_all() -> Paint {
    // SAFETY: the main viewport's list of the frame being built, on the UI
    // thread.
    Paint(unsafe { sys::igGetForegroundDrawList_ViewportPtr(sys::igGetMainViewport()) })
}

/// Him at `pose`, over every window.
pub(crate) fn draw(pose: &Pose, tall: f32) {
    let dl = over_all();
    for shape in lantern::shapes(pose, tall) {
        dl.shaded(&shape.points, &shape.inks);
    }
}

/// His light on control `on`, `out` of the way there, and the outline round
/// it once it has landed.
pub(crate) fn shine(pose: &Pose, tall: f32, on: Rect, time: f32, out: f32, still: bool) {
    let dl = over_all();
    let light = beam::shine(lantern::flame(pose, tall), on, time, out, still);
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
    touch(ui, "###wick-himself", [tall, tall], tip)
}
