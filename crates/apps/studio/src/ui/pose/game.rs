//! The posed character by the game's renderer, in h2studio.

use native_render::frame_graph::targets::COLOUR_FORMAT;

use super::*;

/// The finished frames (none of their pipelines compiling) the game's
/// picture is drawn for in a row before the page keeps it: a frame that
/// reports no pipeline compiling can still lack a part whose pipeline
/// published at its end, so the page draws on until a frame has had one
/// before it, as `pose.render` reads the frame after its warm-up.
const SETTLE: u8 = 3;

/// The picture by the game's renderer (`app::pose_stage`), copied into the
/// stage's own texture: its id, or `None` when the preview stands in, the
/// renderer's chip ([`Notice`]) saying why. `drawn` is what the picture
/// shows; a picture already drawn for it is shown again unless a pipeline
/// was still compiling.
#[allow(clippy::too_many_arguments)]
pub(super) fn game_picture(
    app: &App, gpu: &mut Gpu<'_>, st: &mut PoseUi, c: &pose::Character, model: &crate::app::anim::PoseModel, camera: &Camera, drawn: Drawn,
) -> Option<TextureId> {
    use crate::app::pose_stage::{Route, SkyRoute};
    let Some(ctx) = gpu.ctx else {
        st.notice = Notice::Preview("this window has no GPU context for the game's renderer".to_owned());
        return None;
    };
    let layer = match st.game.route(app, c, ctx) {
        Route::Game(layer) => layer,
        Route::Loading => {
            st.notice = Notice::Loading;
            crate::perf::keep_drawing("pose-game-load");
            return None;
        }
        Route::Preview(why) => {
            st.notice = Notice::Preview(why);
            return None;
        }
    };
    // The Sky background's sky, loaded off the UI thread; the character
    // stands over the clear until it is in, the card saying so.
    st.sky_line = None;
    if drawn.background.kind == crate::app::pose_background::Kind::Sky {
        match app.pose_sky_map() {
            None => st.sky_line = Some("Pick a map whose sky to show".to_owned()),
            Some(map) => match st.game.sky_route(app, &map, ctx, false) {
                SkyRoute::Ready => {}
                SkyRoute::Loading => {
                    st.sky_line = Some(format!("Loading {}'s sky\u{2026}", app.pose_sky_title(&map)));
                    crate::perf::keep_drawing("pose-sky-load");
                }
                SkyRoute::Failed(why) => st.sky_line = Some(format!("{}'s sky did not load: {why}", app.pose_sky_title(&map))),
            },
        }
    }
    // The Level background's level, loaded off the UI thread; the
    // character stands over the clear until it is in.
    st.level_line = None;
    if drawn.background.kind == crate::app::pose_background::Kind::Level {
        match app.pose_level_map() {
            None => st.level_line = Some("Pick a map whose level to stand in".to_owned()),
            Some(map) => match st.game.level_route(app, &map, app.pose.spot.as_ref(), ctx, false) {
                SkyRoute::Ready => {}
                SkyRoute::Loading => {
                    st.level_line = Some(format!("Loading {}\u{2026}", app.pose_sky_title(&map)));
                    crate::perf::keep_drawing("pose-level-load");
                }
                SkyRoute::Failed(why) => st.level_line = Some(format!("{} did not load: {why}", app.pose_sky_title(&map))),
            },
        }
    }
    let drawn = Drawn { sky: st.game.sky_id(), level: st.game.level_id(), ..drawn };
    if st.drawn == Some(drawn) && !st.game.warming && st.settled >= SETTLE {
        return st.game_target.as_ref().map(|t| t.id.texture_id());
    }
    if st.drawn != Some(drawn) {
        st.settled = 0;
    }
    // A frame the game's renderer refused for this picture is not tried
    // again until the picture changes.
    if matches!(st.notice, Notice::Preview(_)) && st.drawn == Some(Drawn { game: false, ..drawn }) {
        return None;
    }
    let drew = match st.game.draw(ctx, &layer, model, camera, drawn.background, drawn.light, drawn.size) {
        Ok(drew) => drew,
        Err(why) => {
            st.notice = Notice::Preview(why);
            return None;
        }
    };
    if drew.warming {
        st.settled = 0;
        crate::perf::keep_drawing("pose-game");
    } else if drew.any {
        st.settled = st.settled.saturating_add(1);
        if st.settled < SETTLE {
            crate::perf::keep_drawing("pose-game-settle");
        }
    }
    if !drew.any {
        // Its pipelines are compiling: the preview stands in meanwhile.
        st.notice = Notice::Loading;
        return None;
    }
    // The first finished picture of a load and a size is read back: one
    // that holds none of the character is not the game's quality.
    if !drew.warming
        && let Err(why) = st.game.check(ctx, &layer, model, camera, drawn.background, drawn.light, drawn.size)
    {
        st.notice = Notice::Preview(why);
        return None;
    }
    let size = drawn.size;
    if st.game_target.as_ref().is_none_or(|t| t.size != size) {
        if let Some(old) = st.game_target.take() {
            let _ = gpu.renderer.unregister_external_texture(old.id);
        }
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("pose stage (game)"),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // The frame's colour as the graph leaves it: gamma space, shown
            // as the World viewport shows its own (no sRGB decode).
            format: COLOUR_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let Ok(id) = gpu.renderer.register_external_texture(&view) else {
            st.notice = Notice::Preview("the GPU gave the game's picture no texture".to_owned());
            return None;
        };
        st.game_target = Some(GameTarget { texture, view, id, size });
    }
    let target = st.game_target.as_ref().expect("made above");
    // The backdrop pass: the frame with the background behind it (the
    // sweep and its contact shadow, a colour, or the checker), opaque: the
    // game leaves its own data in the colour's alpha (Chief's pixels under
    // 1, some 0), so the picture is its RGB, not blended over the panel.
    let scene = crate::app::pose_stage::backdrop_scene(camera, size, model, &drawn.light);
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    if let Err(why) = st.game.encode_over(gpu.device, &mut encoder, &target.view, COLOUR_FORMAT, size, &drawn.background, &scene) {
        st.notice = Notice::Preview(why);
        return None;
    }
    gpu.queue.submit([encoder.finish()]);
    st.notice = Notice::Game(drew.gaps);
    st.drawn = Some(drawn);
    Some(target.id.texture_id())
}
