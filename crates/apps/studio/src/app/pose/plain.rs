//! The posed character's picture with no window to draw it in: what
//! `pose.render` writes when the game's renderer cannot draw him.

use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview;

use crate::app::anim::PoseModel;

/// `model` drawn by the stage's renderer (the native preview's resident
/// portrait, `preview::Portrait`) at `camera` over `background`'s clear
/// (no sweep and no shadow: the preview has no backdrop pass), lit by
/// `light`'s strongest lamp, as RGBA bytes: what `pose.render` writes when
/// the game's renderer cannot draw. Transparent is drawn over black and
/// over white, the difference its alpha (`pose_background::matte`). Not
/// `lit`, base colours alone (`App::lit`).
pub fn draw(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    model: &PoseModel,
    camera: &Camera,
    background: &crate::app::pose_background::Background,
    light: crate::app::stage_light::Rig,
    lit: bool,
    size: [u32; 2],
) -> Result<(Vec<u8>, u32, u32), String> {
    let mut stage = preview::Portrait::new(device, queue, &model.piece, size);
    stage.set_lit(lit);
    let key = light.main_toward(camera);
    let mut over = |clear: [f64; 3]| {
        stage.render(device, queue, &model.nodes, model.sphere, camera, key, clear);
        let texture = stage.texture();
        let rgba = crate::headless::read_texture(device, queue, texture).map_err(|e| format!("{e:#}"))?;
        Ok::<_, String>((rgba, texture.width(), texture.height()))
    };
    if background.kind == crate::app::pose_background::Kind::Transparent {
        let (black, w, h) = over([0.0; 3])?;
        let (white, ..) = over([1.0; 3])?;
        return Ok((crate::app::pose_background::matte(&black, &white), w, h));
    }
    over(background.clear_f64())
}
