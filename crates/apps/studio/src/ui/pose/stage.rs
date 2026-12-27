//! The picture of the posed character ([`PoseUi::shot`]): by the game's
//! renderer (`app::pose_stage`), copied into a texture of the page's own,
//! or while that loads or cannot draw him, by the native preview. It is
//! drawn again only when something it shows has changed.

use super::*;
use native_render::frame_graph::targets::COLOUR_FORMAT;

/// How fast the camera closes on where it is sent, per second.
const EASE: f32 = 14.0;
/// The finished frames (none of their pipelines compiling) the game's
/// picture is drawn for in a row before the page keeps it: a frame that
/// reports no pipeline compiling can still lack a part whose pipeline
/// published at its end, so the page draws on until a frame has had one
/// before it, as `pose.render` reads the frame after its warm-up.
const SETTLE: u8 = 3;

/// The picture this frame, and where everything in it is.
pub(in crate::ui) struct Shot {
    pub texture: TextureId,
    pub camera: Camera,
    pub face: FacePose,
}

impl PoseUi {
    /// Draws `c` as he is posed, `size` texels big, `time` seconds after
    /// the last picture. Why there is none, in words and with the cause.
    pub(in crate::ui) fn shot(&mut self, app: &mut App, gpu: &mut Gpu<'_>, c: &pose::Character, size: [u32; 2], time: f32) -> Result<Shot, [String; 2]> {
        let revision = app.anim_doc(c.doc).map_or(0, |d| d.revision());
        let bones = app.bones_mark(c.graph);
        let (bench, weight) = (app.pose.bench, app.pose.mouth.weight.to_bits());
        let clip = if bench == pose::RigBench::Match { app.pose.matching.mark() } else { (0, 0) };
        let key = PictureKey { doc: c.doc, object: c.object, revision, bones, bench, clip, weight };
        if self.picture.as_ref().map(|p| p.0) != Some(key) {
            self.picture = Some((key, app.pose_drawn()));
        }
        let face = match &self.picture.as_ref().expect("made above").1 {
            Ok(face) => face.clone(),
            Err(e) => return Err(["The pose could not be drawn".to_owned(), e.to_string()]),
        };
        let Some(model) = &face.pose.model else {
            return Err(["It has no model to pose".to_owned(), face.pose.notes.join(". ")]);
        };
        // The camera eases toward where it was sent.
        let goal = app.pose.view;
        let shown = self.shown.get_or_insert(goal);
        shown.ease_to(&goal, 1.0 - (-time * EASE).exp());
        if shown.settled(&goal) {
            *shown = goal;
        } else {
            crate::perf::keep_drawing("pose-camera");
        }
        let shown = *shown;
        let (texture, camera) = self.drawn_as(app, gpu, c, model, key, shown, size)?;
        Ok(Shot { texture, camera, face })
    }

    /// `c` as `model` stands, `size` texels big and seen by `view`, by the
    /// preview: the Clip screen's picture until the game's renderer has one.
    /// `pose` is another number for every pose asked for.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::ui) fn plain(
        &mut self, app: &App, gpu: &mut Gpu<'_>, c: &pose::Character, model: &crate::app::anim::PoseModel, pose: u64, view: View, size: [u32; 2],
    ) -> Result<TextureId, [String; 2]> {
        // No document has this number.
        let key = PictureKey { doc: u64::MAX, object: c.object, revision: pose, bones: app.bones_mark(c.graph), bench: pose::RigBench::Pose, clip: (0, 0), weight: 0 };
        let (light, background) = app.stage_lit(Default::default(), Default::default());
        let drawn = Drawn { key, view, size, background, sky: 0, level: 0, light, lit: app.lit(), game: false };
        self.preview(app, gpu, model, &view.camera(model, size), drawn).map(|id| id.texture_id())
    }

    #[allow(clippy::too_many_arguments)]
    fn drawn_as(
        &mut self, app: &mut App, gpu: &mut Gpu<'_>, c: &pose::Character, model: &crate::app::anim::PoseModel, key: PictureKey, view: View, size: [u32; 2],
    ) -> Result<(TextureId, Camera), [String; 2]> {
        let camera = view.camera(model, size);
        let (light, background) = app.stage_lit(app.pose.light.rig, app.pose.background);
        let drawn = Drawn { key, view, size, background, sky: 0, level: 0, light, lit: app.lit(), game: true };
        let id = match game_picture(app, gpu, self, c, model, &camera, drawn) {
            Some(id) => id,
            // The preview stands in; the renderer's chip says why.
            None => self.preview(app, gpu, model, &camera, Drawn { game: false, ..drawn })?,
        };
        if app.pose.shown != self.notice {
            app.pose.shown = self.notice.clone();
            app.pose.lacks = match &self.notice {
                Notice::Game(gaps) => app.tell_lacks(c.object, gaps),
                Notice::Preview(why) => {
                    app.log_refused(why);
                    Vec::new()
                }
                Notice::Loading | Notice::None => Vec::new(),
            };
        }
        Ok((id.texture_id(), camera))
    }

    fn preview(&mut self, app: &App, gpu: &mut Gpu<'_>, model: &crate::app::anim::PoseModel, camera: &Camera, drawn: Drawn) -> Result<ExternalTextureId, [String; 2]> {
        let size = drawn.size;
        // The renderer stays resident for one piece at one size.
        if self.stage.as_ref().is_none_or(|s| !Arc::ptr_eq(&s.piece, &model.piece) || s.size != size) {
            if let Some(old) = self.stage.take() {
                let _ = gpu.renderer.unregister_external_texture(old.id);
            }
            let portrait = preview::Portrait::new(gpu.device, gpu.queue, &model.piece, size);
            let view = portrait.texture().create_view(&Default::default());
            let id = gpu.renderer.register_external_texture(&view).map_err(|_| ["The picture could not be shown".to_owned(), "The graphics card gave it no room".to_owned()])?;
            self.stage = Some(Stage { portrait, id, piece: Arc::clone(&model.piece), size });
            self.drawn = None;
        }
        let stage = self.stage.as_mut().expect("made above");
        if self.drawn != Some(drawn) {
            let key_light = drawn.light.main_toward(camera);
            stage.portrait.set_lit(drawn.lit);
            stage.portrait.render(gpu.device, gpu.queue, &model.nodes, model.sphere, camera, key_light, app.pose.background.clear_f64());
            self.drawn = Some(drawn);
        }
        Ok(stage.id)
    }
}

/// The picture by the game's renderer (`app::pose_stage`), copied into the
/// stage's own texture: its id, or `None` when the preview stands in, the
/// renderer's chip ([`Notice`]) saying why. `drawn` is what the picture
/// shows; a picture already drawn for it is shown again unless a pipeline
/// was still compiling.
#[allow(clippy::too_many_arguments)]
fn game_picture(
    app: &App, gpu: &mut Gpu<'_>, st: &mut PoseUi, c: &pose::Character, model: &crate::app::anim::PoseModel, camera: &Camera, drawn: Drawn,
) -> Option<ExternalTextureId> {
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
        return st.game_target.as_ref().map(|t| t.id);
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
    Some(target.id)
}
