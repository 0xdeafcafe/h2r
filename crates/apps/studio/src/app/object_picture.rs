//! Objects as the game draws them, for a pane beside a document
//! (docs/apps/studio/level-lights.md, "The light of an object's picture"):
//! the Model screen's and the Tag screen's model, the object a material is
//! on, and the hover card's. The game's object loader reads them from the
//! shown map with its unsaved edits laid over it, its object stage plans
//! every part, and the frame goes through the game's renderer and its post
//! chain into a picture of its own. The renderer and what was read are the
//! same for all of them ([`shared`]); an agent's picture is drawn the same
//! way on a device of its own ([`offscreen`]).
//!
//! ```text
//!  Studio: camera-relative fill, key and rim
//!  Daylight and level spots: floor texels through the map's light rules
//!  Stood: the object, its look, its pose ─> stage_sorted ─┐
//!  ShadowGround::flat, at its foot ──────> its shadow ────┴─> the picture
//! ```
//!
//! An edit reads the objects again, one read at a time. The picture stays as
//! it was until the new objects have all their pipelines, which the read
//! builds: the compile workers have the lowest priority there is, and a level
//! that loads leaves them next to nothing. The last few reads are kept, so an
//! object that is gone back to is there at once. What is painted on their
//! pictures shows with no read ([`painted`]).
//!
//! The browser's is its own (`app/browser/object_picture.rs`).

use std::sync::{Arc, Mutex};

use assets::ResourceFiles;
use dear_imgui_rs::TextureId;
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;
use native_render::frame_graph::targets::COLOUR_FORMAT;
use scenario_edit::GeometryChanges;
use scenario_edit::geometry::Camera;
use scenario_edit::render::lock;

use super::App;
use super::anim::BACKGROUND;
use super::art_reads::MapKey;
use super::edited_map::AnyMap;
use super::model_view::{Posed, Shading, UNSAVED};
use super::object_light::{DEFAULT_BRIGHTNESS, LightKey};
use super::picture_lacks::{self, Lack};
use super::pose_background::Backdrop;
use super::pose_level::{PoseLevel, preview_level};
use crate::viewport::level::Loading;
use crate::viewport::Gpu;

mod offscreen;
mod painted;
mod shared;
mod stood;
mod told;

pub(crate) use offscreen::{ASKED_PLAIN, Asked, Still, told};
pub(crate) use shared::Of;
use shared::{Missed, Read, Taken, Whole};
pub(crate) use stood::{Floor, Picks, Shot, Stood, Worn};
#[cfg(test)]
use stood::picks_of;

/// How many reads are kept besides the one that shows. Each holds its models
/// and its pictures on the device.
const KEPT: usize = 3;

/// What the pictures of the app have besides their own.
#[derive(Default)]
pub(crate) struct Pictures {
    /// Of the window's device.
    shared: shared::Shared,
    offscreen: offscreen::Offscreen,
    shapes: Shapes,
    told: told::Told,
    level: Option<(u64, wgpu::Device, Loading<PoseLevel>)>,
}

#[cfg(test)]
impl Pictures {
    /// How many frames of the game's renderer the window's pictures took.
    pub(crate) fn frames(&self) -> u32 {
        self.shared.frames()
    }
}

/// The unsaved shapes of the open map's models.
#[derive(Default)]
struct Shapes {
    /// The level and the count of changes they are of.
    at: Option<(u64, u64)>,
    changes: Option<Arc<GeometryChanges>>,
    /// Why a save would not write them, so no map can be read with them.
    refused: Option<String>,
}

/// The open level as its objects are drawn from it by whoever reads them
/// itself ([`App::drawn_map`]).
pub(crate) struct DrawnMap {
    /// What is unsaved in it, but for its paint: another when that changes.
    pub of: Of,
    /// None while it is as it is on the disc.
    pub opened: Option<(AnyMap, ResourceFiles)>,
    /// Why its models have the shapes that were saved, while others can't be
    /// written.
    pub saved_shapes: Option<String>,
}

/// Where the objects asked for are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stands<'a> {
    Reading,
    /// They are drawn. `fresh` when that is with their newest edits.
    Ready {
        fresh: bool,
    },
    /// Why the game's renderer does not draw the first.
    Refused(&'a str),
}

/// Everything a picture is of: the read, the shot, the objects and their light.
#[derive(Clone, Debug, PartialEq)]
struct Shows {
    number: u32,
    /// How often its textures were painted.
    painted: u64,
    shot: Shot,
    stood: Vec<Stood>,
    light: LightKey,
    lighting: native_render::Lighting,
}

struct Target {
    view: wgpu::TextureView,
    size: [u32; 2],
}

/// A picture of one object and what it carries. Its own are which objects
/// it follows, what it shows, and the texture that shows it.
#[derive(Default)]
pub(crate) struct ObjectPicture {
    /// The first object: the picture of another starts empty.
    of: Option<(MapKey, TagId)>,
    load: Option<Arc<Read>>,
    whole: Option<(Arc<Read>, Arc<Mutex<Whole>>)>,
    /// The ones shown before it, of the same map, each by its first object,
    /// the last one last.
    kept: Vec<(TagId, (Arc<Read>, Arc<Mutex<Whole>>))>,
    refused: Option<(Arc<Read>, String)>,
    target: Option<Target>,
    id: Option<ExternalTextureId>,
    /// What the picture shows; none before the object's first.
    shows: Option<Shows>,
    /// What it lacks, once it is told, and in words.
    told: Option<Vec<Lack>>,
    lacks: Vec<String>,
    /// How long what moves in it takes to come round, in seconds.
    swing: Option<f64>,
    /// Why it cannot be shown as it is now, though the object itself can.
    unshown: Option<String>,
    level_issue: Option<String>,
    /// It was asked for the last time a screen drew.
    asked: bool,
    /// What was read is of the map as it is now.
    fresh: bool,
    /// The picture is of what was last asked for, not what it was before.
    now: bool,
}

impl ObjectPicture {
    /// The objects to draw are `objects` of the shown map as it is now, the
    /// first the one the picture is of.
    pub(crate) fn follow(&mut self, app: &mut App, objects: &[TagId], ctx: Option<&gfx::GfxContext>) -> Stands<'_> {
        self.asked = true;
        self.now = false;
        self.unshown = None;
        app.follow_object_lights();
        let Some(&first) = objects.first() else { return Stands::Refused("there is nothing to draw") };
        let of = (app.art_map(), first);
        if self.of.as_ref() != Some(&of) {
            // Tags of another map have other numbers.
            if self.of.as_ref().is_some_and(|(map, _)| *map != of.0) {
                (self.whole, self.kept) = (None, Vec::new());
            }
            self.kept.extend(self.of.as_ref().map(|(_, last)| *last).zip(self.whole.take()));
            let back = self.kept.iter().position(|(object, _)| *object == first).map(|at| self.kept.remove(at).1);
            let over = self.kept.len().saturating_sub(KEPT);
            self.kept.drain(..over);
            self.of = Some(of);
            (self.load, self.whole, self.refused, self.shows) = (None, back, None, None);
            self.swing = None;
            (self.told, self.lacks) = (None, Vec::new());
        }
        if let Some(got) = self.load.as_ref().and_then(|read| read.got())
            && let Some(read) = self.load.take()
        {
            let drawn = got.and_then(|whole| {
                let draws = lock(&whole).draws(first);
                draws.map(|()| whole)
            });
            match drawn {
                Ok(whole) => (self.whole, self.refused) = (Some((read, whole)), None),
                Err(why) => {
                    app.log_refused(&why);
                    (self.whole, self.refused) = (None, Some((read, why)));
                }
            }
        }
        let now = app.shown_objects();
        let read = self.whole.as_ref().map(|w| &w.0).or(self.refused.as_ref().map(|r| &r.0));
        let fresh = read.is_some_and(|read| read.holds(&now, objects));
        self.fresh = fresh;
        if self.load.is_none() && !fresh {
            let mut wanted = objects.to_vec();
            wanted.sort_unstable_by_key(|tag| tag.0);
            wanted.dedup();
            self.load = Some(app.read_objects(now, wanted, ctx));
        }
        if self.load.is_some() {
            crate::perf::keep_drawing("object read");
        }
        match (&self.whole, &self.refused) {
            (Some(_), _) => Stands::Ready { fresh },
            (None, Some((_, why))) => Stands::Refused(why),
            (None, None) => Stands::Reading,
        }
    }

    /// The box of the object the picture is of at rest, once it is read.
    pub(crate) fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        lock(&self.whole.as_ref()?.1).bounds(self.of.as_ref()?.1)
    }

    /// What the picture lacks, in words.
    pub(crate) fn lacks(&self) -> &[String] {
        &self.lacks
    }

    /// How long what moves by itself in it takes to come round, the slowest
    /// of it, in seconds; none when nothing does, or it is not drawn yet.
    pub(crate) fn swing(&self) -> Option<f64> {
        self.swing.filter(|_| self.shows.is_some() && !self.is_refused())
    }

    /// Whether it is known that the game's renderer does not draw it.
    pub(crate) fn is_refused(&self) -> bool {
        self.refused.is_some() || self.unshown.is_some()
    }

    /// The picture as it last was.
    pub(crate) fn last(&self) -> Option<TextureId> {
        self.id.filter(|_| self.shows.is_some()).map(|id| id.texture_id())
    }

    /// The model of `tag` in the look `picks` as `posed` has it, with what
    /// it carries. None too for a shading that is not the game's, and until
    /// what is unsaved of its shape is read.
    pub(crate) fn model(
        &mut self,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        (tag, picks): (TagId, Picks),
        posed: &Posed,
        camera: Camera,
        size: [u32; 2],
    ) -> Option<TextureId> {
        self.asked = app.model_view.state.shading == Shading::Textured;
        if !self.asked {
            return None;
        }
        let wears = Worn { picks, far: app.model_view_far() };
        self.posed(app, gpu, (tag, wears), posed, camera, size, (Floor::Fitted(posed.visible_bounds()), None, false))
    }

    /// The model of `tag` as `posed` has it, with what it carries, on a floor
    /// and at a time ([`Shot`]).
    #[allow(clippy::too_many_arguments)]
    fn posed(
        &mut self,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        (tag, wears): (TagId, Worn),
        posed: &Posed,
        camera: Camera,
        size: [u32; 2],
        (floor, seconds, thumbnail): (Floor, Option<f64>, bool),
    ) -> Option<TextureId> {
        let stood = stood_as(tag, wears, posed);
        let objects: Vec<TagId> = stood.iter().map(|s| s.object).collect();
        self.follow(app, &objects, gpu.ctx);
        let shapes = app.unsaved_shapes();
        if let Some(why) = app.unsaved_refused(posed) {
            self.unshown = Some(why);
            return None;
        }
        // The lines over the picture are of the shape as it is.
        if self.whole.as_ref().is_some_and(|(read, _)| read.of.shapes() != shapes.as_ref()) {
            return None;
        }
        let shot = Shot { camera, size, seconds, flat: !app.lit(), background: BACKGROUND, floor, backdrop: Some(app.model_view.backdrop) };
        if thumbnail {
            self.draw_thumbnail(app, gpu, shot, &stood)
        } else {
            self.draw(app, gpu, shot, &stood)
        }
    }

    /// `stood` as `shot` has them, read again as their map is edited. None
    /// until they are read, and when the game's renderer refuses the first.
    pub(crate) fn stands(&mut self, app: &mut App, gpu: &mut Gpu<'_>, shot: Shot, stood: &[Stood]) -> Option<TextureId> {
        let objects: Vec<TagId> = stood.iter().map(|s| s.object).collect();
        self.follow(app, &objects, gpu.ctx);
        self.draw(app, gpu, shot, stood)
    }

    /// The part that `posed` is, by itself, once the picture is of it as it
    /// is now. It does not run: it is one of a row of small ones.
    pub(crate) fn part(&mut self, app: &mut App, gpu: &mut Gpu<'_>, posed: &Posed, camera: Camera, size: [u32; 2]) -> Option<TextureId> {
        let Stood { object, wears, .. } = Stood::of(&posed.piece);
        let at = (Floor::None, Some(0.0), true);
        let picture = self.posed(app, gpu, (object, wears.unwrap_or_default()), posed, camera, size, at);
        picture.filter(|_| self.now)
    }

    /// What a screen says of its picture: why it shows a plainer one in place
    /// of this, which [`Self::draw`] has not `drawn`.
    pub(crate) fn said(&self, drawn: bool) -> Option<String> {
        if !self.asked {
            return None;
        }
        if let Some(why) = &self.level_issue {
            return Some(why.clone());
        }
        match (self.unshown.as_ref().or(self.refused.as_ref().map(|(_, why)| why)), drawn) {
            (Some(why), _) => Some(picture_lacks::plainly(why)),
            (None, true) => None,
            (None, false) => Some("Shown plainly while the game's picture is made".to_owned()),
        }
    }

    /// What the picture that is `drawn` leaves out, each in words. A plainer
    /// one in its place leaves out nothing of this.
    pub(crate) fn left_out(&self, drawn: bool) -> &[String] {
        let own = drawn && self.asked && self.unshown.is_none() && self.refused.is_none();
        if own { &self.lacks } else { &[] }
    }

    /// The size of the picture as it is.
    pub(crate) fn size(&self) -> Option<[u32; 2]> {
        self.target.as_ref().filter(|_| self.shows.is_some()).map(|t| t.size)
    }

    /// The picture, taken again when it is not of `stood` as `shot` has
    /// them. None before they have drawn once, or when the object stage
    /// refuses them, which the next [`Self::follow`] says.
    pub(crate) fn draw(&mut self, app: &mut App, gpu: &mut Gpu<'_>, shot: Shot, stood: &[Stood]) -> Option<TextureId> {
        let metered = self.metered(stood);
        app.preview_auto_brightness = metered;
        let light = app.preview_light_key(shot.backdrop.unwrap_or(app.model_view.backdrop), shot.flat, metered);
        self.draw_lit(app, gpu, shot, stood, light)
    }

    /// Small pictures always stand in Studio light on a plain background.
    pub(crate) fn draw_thumbnail(&mut self, app: &mut App, gpu: &mut Gpu<'_>, shot: Shot, stood: &[Stood]) -> Option<TextureId> {
        let shot = Shot { backdrop: Some(Backdrop::Plain), flat: false, ..shot };
        let light = LightKey::studio(self.metered(stood));
        self.draw_lit(app, gpu, shot, stood, light)
    }

    fn metered(&self, stood: &[Stood]) -> f32 {
        self.whole.as_ref().zip(stood.first()).map_or(DEFAULT_BRIGHTNESS, |((_, whole), root)| {
            lock(whole).auto_brightness(root.object)
        })
    }

    fn draw_lit(&mut self, app: &mut App, gpu: &mut Gpu<'_>, mut shot: Shot, stood: &[Stood], light: LightKey) -> Option<TextureId> {
        let (Some((_, whole)), Some(ctx)) = (&self.whole, gpu.ctx) else { return None };
        self.level_issue = None;
        let level = if shot.backdrop == Some(Backdrop::Level) {
            match app.preview_level(ctx) {
                Some(Ok(level)) => Some(level),
                Some(Err(why)) => {
                    self.level_issue = Some(format!("Level backdrop unavailable: {why}"));
                    shot.backdrop = Some(Backdrop::Plain);
                    None
                }
                None => {
                    self.level_issue = Some("Loading the level backdrop".to_owned());
                    crate::perf::keep_drawing("preview level backdrop");
                    return self.id.filter(|_| self.shows.is_some()).map(|id| id.texture_id());
                }
            }
        } else { None };
        app.paint_objects(whole, &ctx.queue, false);
        let lighting = app.preview_lighting();
        let (number, painted, swing) = {
            let whole = lock(whole);
            (whole.number, whole.painted.times, whole.swing(stood))
        };
        self.swing = swing;
        if swing.is_some() && shot.seconds.is_none() && app.object_clock.runs() {
            crate::perf::keep_animating("a material moves");
        }
        // One in which nothing moves is the same at any time.
        let seconds = swing.map_or(0.0, |_| shot.seconds.unwrap_or_else(|| app.object_clock.now()));
        let shot = Shot { seconds: Some(seconds), ..shot };
        let same = |s: &Shows| (s.number, s.painted) == (number, painted) && s.shot == shot && s.light == light && s.stood == stood && s.lighting == lighting;
        if !self.shows.as_ref().is_some_and(same) {
            match app.object_pictures.shared.take(ctx, whole, stood, &shot, light, level.as_ref(), lighting) {
                Ok(taken) if taken.warming => {
                    // Half an object is no picture of it: the last one stays.
                    crate::perf::keep_drawing("object pipelines");
                    return self.last();
                }
                Ok(mut taken) => {
                    let lacks = std::mem::take(&mut taken.left_out);
                    if self.told.as_ref() != Some(&lacks) {
                        if let Some(object) = self.of.as_ref().map(|(_, object)| *object) {
                            self.lacks = app.tell_lacks(object, &lacks);
                        }
                        self.told = Some(lacks);
                    }
                    self.keep(gpu, &taken, shot.size.map(|v| v.max(1)));
                    self.shows = Some(Shows { number, painted, shot, stood: stood.to_vec(), light, lighting });
                }
                Err(Missed::Look(why)) => {
                    app.log_refused(&why);
                    self.unshown = Some(why);
                    return None;
                }
                Err(Missed::Stage(why)) => {
                    app.log_refused(&why);
                    self.refused = self.whole.take().map(|(read, _)| (read, why));
                    self.shows = None;
                    return None;
                }
            }
        }
        self.now = self.fresh;
        self.last()
    }

    /// Lays the frame into the picture's own texture.
    fn keep(&mut self, gpu: &mut Gpu<'_>, taken: &Taken, size: [u32; 2]) {
        if self.target.as_ref().is_none_or(|t| t.size != size) {
            let usage = wgpu::TextureUsages::TEXTURE_BINDING;
            let view = picture_texture(gpu.device, size, usage).create_view(&Default::default());
            let kept = self.id.filter(|id| gpu.renderer.update_external_texture(*id, &view).is_ok());
            self.id = kept.or_else(|| gpu.renderer.register_external_texture(&view).ok());
            self.target = Some(Target { view, size });
        }
        let Some(target) = &self.target else { return };
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        taken.encode(gpu.device, &mut encoder, &target.view);
        gpu.queue.submit([encoder.finish()]);
    }

    /// Lets go of the picture's texture.
    pub(crate) fn free(self, gpu: &mut Gpu<'_>) {
        if let Some(id) = self.id {
            let _ = gpu.renderer.unregister_external_texture(id);
        }
    }
}

/// `tag` as `posed` has it, and what it carries.
fn stood_as(tag: TagId, wears: Worn, posed: &Posed) -> Vec<Stood> {
    let model = Stood { wears: Some(wears), nodes: Some(posed.nodes.clone()), ..Stood::alone(tag) };
    let things = posed.things.iter().map(|t| Stood { place: t.place, ..Stood::alone(t.piece.model.object) });
    std::iter::once(model).chain(things).collect()
}

/// A texture a frame is laid into ([`Taken::encode`]), for `usage` too.
fn picture_texture(device: &wgpu::Device, size: [u32; 2], usage: wgpu::TextureUsages) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("object picture"),
        size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: COLOUR_FORMAT,
        usage: usage | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    })
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(super) fn preview_lighting(&self) -> native_render::Lighting {
        match self.pairing.engine.lighting_shown() {
            crate::play::engine::Lighting::Retail => native_render::Lighting::Retail,
            crate::play::engine::Lighting::Dynamic => native_render::Lighting::Dynamic,
        }
    }

    fn preview_level(&mut self, ctx: &gfx::GfxContext) -> Option<Result<Arc<Mutex<PoseLevel>>, String>> {
        let rev = self.session.world_rev();
        if self.object_pictures.level.as_ref().is_none_or(|(was, device, _)| *was != rev || device != &ctx.device) {
            let load = match preview_level(self, ctx) {
                Ok(load) => Loading::start(load),
                Err(why) => Loading::Done(Err(why)),
            };
            self.object_pictures.level = Some((rev, ctx.device.clone(), load));
        }
        self.object_pictures.level.as_mut()?.2.poll().cloned()
    }

    /// The unsaved shapes of the shown map's models, as a save would write
    /// them: what the objects are read with.
    fn unsaved_shapes(&mut self) -> Option<Arc<GeometryChanges>> {
        // Another map is shown, which has none.
        if self.browsing().is_some() {
            return None;
        }
        let now = (self.session.world_rev(), self.modeling.session.rev());
        if self.object_pictures.shapes.at != Some(now) {
            let (changes, refused) = match self.model_shape_changes() {
                Some(Ok(changes)) => (Some(changes), None),
                Some(Err(why)) => (None, Some(why)),
                None => (None, None),
            };
            let shapes = &mut self.object_pictures.shapes;
            (shapes.at, shapes.refused) = (Some(now), refused);
            // What was only picked changes nothing that is drawn.
            if shapes.changes.as_deref() != changes.as_ref() {
                shapes.changes = changes.map(Arc::new);
            }
        }
        self.object_pictures.shapes.changes.clone()
    }

    /// The open level with everything in it that is not saved, opened: its
    /// tags, its paint and the shapes of its models.
    pub(crate) fn drawn_map(&mut self) -> Result<DrawnMap, String> {
        let of = self.shown_objects();
        let shapes = of.shapes().cloned();
        let mut saved_shapes = self.object_pictures.shapes.refused.clone();
        let map = self.painted_shown_map()?;
        if shapes.is_none() && map.is_bare() {
            return Ok(DrawnMap { of, opened: None, saved_shapes });
        }
        let shaped = shapes.is_some();
        let opened = match map.with_shapes(shapes).open() {
            Err(why) if shaped => {
                saved_shapes = Some(why);
                self.painted_shown_map()?.open()?
            }
            opened => opened?,
        };
        Ok(DrawnMap { of, opened: Some(opened), saved_shapes })
    }

    /// The Model screen's picture of `posed`, read back, with what moves in
    /// it as it is at `seconds`; `flat` by its colours alone.
    pub(crate) fn posed_still(
        &mut self,
        posed: &Posed,
        camera: Camera,
        size: [u32; 2],
        flat: bool,
        seconds: f64,
    ) -> Result<Still, String> {
        self.unsaved_shapes();
        if let Some(why) = self.unsaved_refused(posed) {
            return Err(why);
        }
        let Stood { object, wears, .. } = Stood::of(&posed.piece);
        let wears = Worn { far: self.model_view_far(), ..wears.unwrap_or_default() };
        let floor = Floor::Fitted(posed.visible_bounds());
        let shot = Shot { camera, size, seconds: Some(seconds), flat, background: BACKGROUND, floor, backdrop: Some(self.model_view.backdrop) };
        self.object_still(None, &stood_as(object, wears, posed), &shot)
    }

    /// Why what `posed` has that is not saved cannot be read.
    fn unsaved_refused(&self, posed: &Posed) -> Option<String> {
        let refused = self.object_pictures.shapes.refused.as_ref()?;
        posed.notes.iter().any(|n| n == UNSAVED).then(|| refused.clone())
    }
}

#[cfg(test)]
mod tests {
    use game_render::native_objects_glue::host::LightRules;
    use serde_json::json;

    use super::*;
    use crate::app::object_light::shape_light;
    use crate::app::picture_lacks::tests::{HEADLIGHTS, pass};

    /// A shape takes the very light an object does.
    #[test]
    fn a_shape_is_lit_as_an_object_is() {
        let camera = Camera::default();
        let light = LightKey::default().resolve(&camera, |floor| LightRules::default().over(floor, 1));
        let shape = shape_light(&light.light);
        assert_eq!(shape.ambient, light.light.ambient);
        assert_eq!(shape.lamps[0].colour, light.light.primary);
        assert!(scenario_edit::geometry::dot(shape.lamps[0].toward, camera.basis()[2]) > 0.4, "{shape:?} is lit from above");
    }

    #[test]
    fn an_object_with_no_map_is_refused_and_says_why() {
        let mut app = App::new();
        let mut picture = ObjectPicture::default();
        assert_eq!(picture.said(false), None, "nobody asked for it");
        let asked = [TagId(0xe000_0001)];
        // The answer is there the next time it is asked.
        assert_eq!(picture.follow(&mut app, &asked, None), Stands::Reading);
        assert_eq!(picture.said(false).as_deref(), Some("Shown plainly while the game's picture is made"));
        assert_eq!(picture.follow(&mut app, &asked, None), Stands::Refused("there is no renderer"));
        assert!(picture.bounds().is_none() && picture.lacks().is_empty());
        assert_eq!(picture.said(false).as_deref(), Some("Shown plainly: there is no renderer"));
        assert_eq!(picture.follow(&mut app, &[], None), Stands::Refused("there is nothing to draw"));
    }

    /// What a screen shows under its picture has no address, no value of the
    /// code and no number of a piece in it, whatever the renderer said.
    #[test]
    fn what_is_said_holds_no_debug_text() {
        let mut app = App::new();
        let raw = "model 0xe75c05e7 section 108 part 2 pass 0 (layer 7): ObjectAnimation { property: 0 }";
        let lacks = [pass(HEADLIGHTS, 108, 0), pass(HEADLIGHTS, 108, 1)];
        let lacks = app.tell_lacks(TagId(0xe000_0001), &lacks);
        let drawn = ObjectPicture { asked: true, lacks, ..ObjectPicture::default() };
        let unshown = ObjectPicture { asked: true, unshown: Some(raw.to_owned()), ..ObjectPicture::default() };
        assert_eq!(drawn.left_out(true), ["2 moving layers of a material are not drawn"]);
        assert!(drawn.said(true).is_none() && drawn.left_out(false).is_empty() && unshown.left_out(true).is_empty());
        for line in [drawn.said(false), unshown.said(false)].map(Option::unwrap) {
            assert!(!["0x", "{", "section"].iter().any(|raw| line.contains(raw)), "{line}");
        }
    }

    /// A shape that can't be saved is not drawn from a map, and that is
    /// said; a map with nothing unsaved in it is read as it is.
    #[test]
    fn a_shape_that_cannot_be_saved_is_said_with_the_map() {
        let dir = std::env::temp_dir().join(format!("h2s-drawn-map-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("objects.map");
        std::fs::write(&path, scenario_edit::fixture::fixture_with_object_collision()).unwrap();
        let mut app = App::new();
        app.set_data_root(dir.join("data"));
        app.session.build_scenes = false;
        app.inline(|app| app.dispatch(crate::app::Action::OpenSource(path)));
        let bare = app.drawn_map().unwrap();
        assert!(bare.opened.is_none() && bare.saved_shapes.is_none());

        let at = Some((app.session.world_rev(), app.modeling.session.rev()));
        app.object_pictures.shapes = Shapes { at, changes: None, refused: Some("it has too many faces".into()) };
        assert_eq!(app.drawn_map().unwrap().saved_shapes.as_deref(), Some("it has too many faces"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A region the look hides is hidden by name, not left to draw its first
    /// permutation.
    #[test]
    fn a_look_hides_what_the_piece_leaves_off() {
        let named = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        let picks = picks_of(&[named("hull", "base"), named("", "base"), named("glass", "")], &["turret".to_owned()]);
        assert_eq!(picks, [("hull".to_owned(), Some("base".to_owned())), ("turret".to_owned(), None)]);
    }

    /// An agent's picture says why it is plain too, and asks for no device
    /// before it knows that the objects can be read.
    #[test]
    fn an_agents_picture_says_why_it_is_plain() {
        let shot = Shot {
            camera: Camera::default(),
            size: [64, 48],
            seconds: None,
            flat: false,
            background: BACKGROUND,
            floor: Floor::Under,
            backdrop: None,
        };
        let why = App::new().object_still(None, &[Stood::alone(TagId(0xe000_0001))], &shot).unwrap_err();
        assert!(why.contains("the game's own tables did not read"), "{why}");
        let said = told(Some(&Err(why.clone())));
        let none = json!(null);
        let want = [("light", none.clone()), ("plain", json!(why)), ("left_out", json!([])), ("seconds", none.clone()), ("swing", none.clone()), ("brightness", none.clone()), ("brightness_used", none)];
        assert_eq!(said, want);
        assert_eq!(told(None)[1].1, json!(null), "no picture is not a plain one");
    }
}
