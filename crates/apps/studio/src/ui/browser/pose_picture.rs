//! The posed character by the game's renderer, in a page: the picture of one
//! object every screen there has (`app::object_picture`), in the lamps and
//! before the background of the Rig screen.

use super::*;
use crate::app::object_picture::{Floor, Set, Shot, Stands, Stood};
use crate::app::pose_stage::backdrop_scene;

/// `model` as he stands, or `None` while the preview stands in for him: the
/// renderer's chip ([`Notice`]) says why.
pub(super) fn game_picture(
    app: &mut App, gpu: &mut Gpu<'_>, st: &mut PoseUi, c: &pose::Character, model: &crate::app::anim::PoseModel, camera: &Camera, drawn: Drawn,
) -> Option<TextureId> {
    match st.whole.follow(app, &[c.object], gpu.ctx) {
        Stands::Ready { .. } => {}
        Stands::Reading => {
            st.notice = Notice::Loading;
            return None;
        }
        Stands::Refused(why) => {
            st.notice = Notice::Preview(why.to_owned());
            return None;
        }
    }
    let Drawn { size, background, light, lit, .. } = drawn;
    let set = Set { light: light.object_light(camera), background, scene: backdrop_scene(camera, size, model, &light) };
    let shot = Shot { camera: *camera, size, seconds: None, flat: !lit, background: background.clear_f64(), floor: Floor::Under, backdrop: None };
    let stood = Stood { nodes: Some(model.nodes.clone()), ..Stood::alone(c.object) };
    let picture = st.whole.draw_in(app, gpu, shot, &[stood], set);
    st.notice = if picture.is_some() { Notice::Game(st.whole.lacked().to_vec()) } else { Notice::Loading };
    picture
}
