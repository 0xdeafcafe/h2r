//! The tag's model under the picture a row of numbers opens
//! ([`crate::fields::picture`]): the panel asks for one so big, this draws
//! it for the next frame, and frees it when no picture wants it.

use crate::app::model_view::{Orbit, camera_for};
use crate::fields::model_view::Shots;
use crate::fields::picture::ModelGround;
use crate::ui::shell::Cx;

use super::steer::lens;

/// Draw what was asked for this frame. A picture whose handle is held keeps
/// the model it has: every step of a drag is an edit of the tag.
pub(super) fn follow(cx: &mut Cx<'_, '_>) {
    let pictures = &mut cx.studio.tags.panel.pictures;
    let asked = pictures.asked.take();
    let held = pictures.held && pictures.ground.as_ref().is_some_and(|g| asked == Some((g.tag, g.size)));
    if held {
        return;
    }
    let was = pictures.ground.take();
    let mut shots: Shots = std::mem::take(&mut cx.studio.tags.ground);
    match asked {
        Some((tag, size)) => {
            let drawn = shots.posed(cx.app, tag).and_then(|posed| {
                let camera = camera_for(&posed, &Orbit::default(), size.map(|v| v.max(1.0) as u32));
                let lit = cx.app.lit();
                shots
                    .shot(cx.ui, cx.gpu, &mut cx.studio.map_list, "field-ground", &posed, &camera, size, lit)
                    .map(|picture| (picture, lens(&camera, [0.0; 2], size)))
                    .ok_or_else(|| "its picture could not be drawn".to_owned())
            });
            if was.is_none_or(|g| (g.tag, g.size, g.drawn.is_ok()) != (tag, size, drawn.is_ok())) {
                crate::perf::keep_drawing("the model under a field's picture");
            }
            cx.studio.tags.panel.pictures.ground = Some(ModelGround { tag, size, drawn });
        }
        None => shots.forget(cx.gpu, &mut cx.studio.map_list),
    }
    cx.studio.tags.ground = shots;
}
