//! The picture of the posed character ([`PoseUi::shot`]): by the game's
//! renderer (`app::pose_stage`), copied into a texture of the page's own,
//! or while that loads or cannot draw him, by the native preview. It is
//! drawn again only when something it shows has changed.

use super::*;
use crate::app::art_reads::is_reading;

/// How fast the camera closes on where it is sent, per second.
const EASE: f32 = 14.0;

/// The picture this frame, and where everything in it is.
pub(in crate::ui) struct Shot {
    pub texture: TextureId,
    pub camera: Camera,
    pub face: FacePose,
}

impl PictureKey {
    fn of(app: &App, c: &pose::Character) -> Self {
        let revision = app.anim_doc(c.doc).map_or(0, |d| d.revision());
        let bones = app.bones_mark(c.graph);
        let (bench, weight) = (app.pose.bench, app.pose.mouth.weight.to_bits());
        let clip = if bench == pose::RigBench::Match { app.pose.matching.mark() } else { (0, 0) };
        let look = app.pose_looks().ok().map(|(_, on)| on);
        Self { doc: c.doc, object: c.object, revision, bones, look, bench, clip, weight }
    }
}

impl PoseUi {
    fn picture_to_save(&self, app: &App) -> Result<(SavePicture, Drawn), &'static str> {
        if self.finish_picture.is_some() {
            return Err("The picture is being saved");
        }
        const UNDRAWN: &str = "Draw the pose before saving a picture";
        let c = app.pose.character.as_ref().ok_or(UNDRAWN)?;
        let key = PictureKey::of(app, c);
        let ready = self.picture.as_ref().is_some_and(|(cached, face)| {
            *cached == key && face.as_ref().is_ok_and(|face| face.pose.model.is_some())
        });
        if !ready {
            return Err(UNDRAWN);
        }
        let save = self.save_picture.ok_or("Wait for the character renderer to draw this picture")?;
        let (light, background) = app.stage_lit(app.pose.light.rig, app.pose.background);
        let drawn = self.drawn.filter(|d| d.key == key && d.light == light && d.background == background && d.lit == app.lit())
            .ok_or(UNDRAWN)?;
        Ok((save, drawn))
    }

    pub(in crate::ui) fn can_save_picture(&self, app: &App) -> Result<(), &'static str> {
        self.picture_to_save(app).map(|_| ())
    }

    /// Saves the stage's frame. A cancelled picker returns `Ok(false)`.
    pub(in crate::ui) fn save_picture(&mut self, app: &mut App, gpu: &mut Gpu<'_>) -> Result<bool, String> {
        let (save, drawn) = self.picture_to_save(app)?;
        save(self, app, gpu, drawn)
    }

    /// Draws `c` as he is posed, `size` texels big, `time` seconds after
    /// the last picture. Why there is none, in words and with the cause.
    pub(in crate::ui) fn shot(&mut self, app: &mut App, gpu: &mut Gpu<'_>, c: &pose::Character, size: [u32; 2], time: f32) -> Result<Shot, [String; 2]> {
        let key = PictureKey::of(app, c);
        // One whose clips were on their way from the disc is made again.
        let comes = |p: &(PictureKey, Result<FacePose, AnimError>)| p.1.as_ref().is_err_and(|e| is_reading(&e.to_string()));
        if self.picture.as_ref().is_none_or(|p| p.0 != key || comes(p)) {
            self.picture = Some((key, app.pose_drawn()));
        }
        let face = match &self.picture.as_ref().expect("made above").1 {
            Ok(face) => face.clone(),
            Err(e) => {
                let why = e.to_string();
                let what = if is_reading(&why) { "He is on his way" } else { "The pose could not be drawn" };
                return Err([what.to_owned(), why]);
            }
        };
        let Some(model) = &face.pose.model else {
            return Err(["It has no model to pose".to_owned(), face.pose.notes.join(". ")]);
        };
        if app.pose.view.bounds.is_none() {
            // Framed once, so that the picture does not follow his bones.
            app.pose.view.bounds = model.bounds;
        }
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
        let key = PictureKey { doc: u64::MAX, object: c.object, revision: pose, bones: app.bones_mark(c.graph), look: None, bench: pose::RigBench::Pose, clip: (0, 0), weight: 0 };
        let (light, background) = app.stage_lit(Default::default(), app.model_view.backdrop.background());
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
        let texture = match game_picture(app, gpu, self, c, model, &camera, drawn) {
            Some(texture) => texture,
            // The preview stands in; the renderer's chip says why.
            None => self.preview(app, gpu, model, &camera, Drawn { game: false, ..drawn })?.texture_id(),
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
        Ok((texture, camera))
    }

    fn preview(&mut self, app: &App, gpu: &mut Gpu<'_>, model: &crate::app::anim::PoseModel, camera: &Camera, drawn: Drawn) -> Result<ExternalTextureId, [String; 2]> {
        let size = drawn.size;
        // The renderer stays resident for one piece at one size.
        let grid = drawn.background.kind == crate::app::pose_background::Kind::Grid;
        if self.stage.as_ref().is_none_or(|s| !Arc::ptr_eq(&s.piece, &model.piece) || s.size != size || s.grid.is_some() != grid) {
            if let Some(old) = self.stage.take() {
                let _ = gpu.renderer.unregister_external_texture(old.id);
            }
            let portrait = preview::Portrait::new(gpu.device, gpu.queue, &model.piece, size);
            let colour = portrait.texture();
            let grid = grid.then(|| crate::app::pose_backdrop_gpu::grid_target(gpu.device, colour.size(), colour.format()));
            let view = grid.as_ref().unwrap_or(colour).create_view(&Default::default());
            let id = gpu.renderer.register_external_texture(&view).map_err(|_| ["The picture could not be shown".to_owned(), "The graphics card gave it no room".to_owned()])?;
            self.stage = Some(Stage { portrait, grid, id, piece: Arc::clone(&model.piece), size });
            self.drawn = None;
        }
        let stage = self.stage.as_mut().expect("made above");
        if self.drawn != Some(drawn) {
            let key_light = drawn.light.main_toward(camera);
            stage.portrait.set_lit(drawn.lit);
            let clear = drawn.background.clear_f64();
            stage.portrait.render(gpu.device, gpu.queue, &model.nodes, model.sphere, camera, key_light, clear);
            if let Some(grid) = &stage.grid {
                crate::app::pose_backdrop_gpu::composite_grid(gpu.device, gpu.queue, stage.portrait.texture(), stage.portrait.depth(), camera, model.bounds, clear, grid);
            }
            self.drawn = Some(drawn);
        }
        Ok(stage.id)
    }
}
