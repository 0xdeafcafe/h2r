//! A whole object as the game draws it, for a pane beside a document
//! (docs/apps/studio/design/material.md, "Preview"): the game's object
//! loader reads it from the shown map with its unsaved edits laid over it,
//! its object stage plans every part (the opaque ones, the lights' and the
//! sorted ones), and the frame goes through the game's renderer and its post
//! chain into a picture of its own. It stands at rest, in its own colours,
//! in the light of the level's sun and sky ([`level_light`]).
//!
//! An edit reads the object again, one read at a time. The picture stays as
//! it was until the new object has all its pipelines, which the read builds:
//! the compile workers have the lowest priority there is, and a level that
//! loads leaves them next to nothing. The last few objects are kept, so one
//! that is gone back to is there at once.

use std::sync::{Arc, Mutex};

use dear_imgui_rs::TextureId;
use dear_imgui_wgpu::ExternalTextureId;
use game_render::native_objects_glue::SEAMS;
use game_render::native_objects_glue::host::{self, HostObjects, HostPlacement, ObjectLight};
use level_frame::{LevelFrame, Look, SceneLayer, SharedScene};
use map::TagId;
use native_render::debug_mode::DebugMode;
use native_render::frame_graph::targets::{COLOUR_FORMAT, DEPTH_FORMAT};
use native_render::{HostedFrame, RenderOptions, Renderer};
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview::{Lamp, ShapeLight};
use scenario_edit::render::lock;

use super::App;
use super::art_reads::MapKey;
use super::pose_backdrop_gpu::{self as backdrop, Scene};
use super::pose_background::Background;
use super::pose_stage::stage_view;
use super::stage_light::Rig;
use crate::viewport::Gpu;
use crate::viewport::level::Loading;

/// The scene key of the object: the frame holds it alone.
const OBJECT: u32 = 0x6d74_0001;

/// How many objects are kept besides the one that shows. Each holds its
/// model and its pictures on the device.
const KEPT: usize = 3;

/// The sun of a map with none, or of one that is only browsed: a bright
/// late morning.
const SUN: ([f32; 3], [f32; 3]) = ([1.0, 0.95, 0.87], [0.45, -0.45, 0.77]);

/// The light of the open level's sun and sky on an object in the open, as
/// the World lights one with no floor under it.
pub(crate) fn level_light(app: &App) -> ObjectLight {
    let open = app.browsing().is_none();
    let sun = app
        .session
        .scene()
        .filter(|_| open)
        .and_then(|s| s.atmosphere.sun);
    let light = host::floor_light(None, Some(sun.map_or(SUN, |s| s.light())));
    light.unwrap_or_else(|| Rig::default().object_light(&Camera::default()))
}

/// The same on a shape that is not an object.
pub(crate) fn shape_light(light: &ObjectLight) -> ShapeLight {
    let lamp = |colour, from: [f32; 3]| Lamp {
        colour,
        toward: from.map(|v| -v),
    };
    ShapeLight {
        ambient: light.ambient,
        lamps: [
            lamp(light.primary, light.primary_direction),
            lamp(light.secondary, light.secondary_direction),
        ],
    }
}

/// The object as the game's object stage draws it, the one layer of its
/// frame.
struct Whole {
    objects: HostObjects,
    definition: TagId,
    defaults: Option<frame_scene::Defaults>,
    device: wgpu::Device,
    light: ObjectLight,
    /// Where the materials' clock stands.
    seconds: f64,
    /// What came of the last frame: why it drew nothing, whether some of
    /// its pipelines still compile, and what of the object it left out.
    error: Option<String>,
    warming: bool,
    left_out: Vec<String>,
}

impl Whole {
    fn placement(&self) -> HostPlacement {
        HostPlacement {
            key: OBJECT,
            definition: self.definition,
            placement: frame_scene::NodeMatrix::IDENTITY,
            light: Some(self.light),
            nodes: None,
            colours: self.objects.change_colours(self.definition),
        }
    }
}

impl SceneLayer for Whole {
    fn name(&self) -> &'static str {
        "object picture"
    }

    fn build(
        &mut self,
        scene: &mut frame_scene::SceneBuilder,
        camera: &frame_types::RenderCamera,
    ) -> Vec<(frame_types::Slot, Box<dyn native_render::Stage>)> {
        self.build_ops(scene, camera)
            .into_iter()
            .filter_map(|(slot, op)| match op {
                native_render::FrameOp::Stage { stage, .. } => Some((slot, stage)),
                _ => None,
            })
            .collect()
    }

    fn build_ops(
        &mut self,
        scene: &mut frame_scene::SceneBuilder,
        _: &frame_types::RenderCamera,
    ) -> Vec<(frame_types::Slot, native_render::FrameOp)> {
        let placement = self.placement();
        let target = (self.device.clone(), COLOUR_FORMAT, DEPTH_FORMAT);
        match self.objects.stage_sorted(
            scene,
            &[placement],
            self.defaults,
            Some(self.seconds),
            target,
        ) {
            Ok(mut drawn) => {
                self.error = None;
                self.warming = drawn.warming;
                self.left_out = std::mem::take(&mut drawn.placed.left_out);
                drawn.into_ops()
            }
            Err(why) => {
                self.error = Some(why);
                self.warming = false;
                Vec::new()
            }
        }
    }
}

/// What the load of `object` takes of `app` on the UI thread, and the load.
fn load(
    app: &App,
    object: TagId,
    ctx: &gfx::GfxContext,
) -> Result<impl FnOnce() -> Result<Whole, String> + Send + 'static, String> {
    let palette = app.session.scene_palette.as_ref();
    if palette.is_none() {
        return Err(
            "the game's own tables did not read, so its renderer cannot draw this".to_owned(),
        );
    }
    let map = app.shown_map()?;
    let palettes = scenario_edit::native_view::ScenePalette::stage_palettes(palette);
    let formats = app.session.stream_formats.clone();
    let defaults = app.session.object_defaults;
    let light = level_light(app);
    let (device, queue) = (ctx.device.clone(), ctx.queue.clone());
    Ok(move || {
        let (mut map, files) = map.open_native()?;
        // A collection stands for its first entry.
        let tags = tags::object::Context::read(&mut map).map_err(|e| e.to_string())?;
        let (definition, _) = scenario_edit::object_collision::resolve(&tags, object)?;
        let objects = HostObjects::load(
            map,
            files,
            palettes,
            formats,
            &[definition],
            &device,
            &queue,
            SEAMS,
        )?;
        if let Some(gap) = objects.gaps().first() {
            return Err(gap.clone());
        }
        if objects
            .sphere_of(definition)
            .is_none_or(|(_, radius)| radius <= 0.0)
        {
            return Err("it has no model to draw".to_owned());
        }
        let whole = Whole {
            objects,
            definition,
            defaults,
            device,
            light,
            seconds: 0.0,
            error: None,
            warming: false,
            left_out: Vec::new(),
        };
        // One that does not build is said by the frame that wants it.
        let target = (whole.device.clone(), COLOUR_FORMAT, DEPTH_FORMAT);
        let _ = whole.objects.build_pipelines(
            &whole.placement(),
            defaults,
            Some(whole.seconds),
            target,
        );
        Ok(whole)
    })
}

/// Where the object asked for is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stands<'a> {
    Reading,
    /// It is drawn. `fresh` when that is with its newest edits.
    Ready {
        fresh: bool,
    },
    /// Why the game's renderer does not draw it.
    Refused(&'a str),
}

/// How the picture is taken.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shot {
    pub camera: Camera,
    pub size: [u32; 2],
    pub seconds: f64,
    /// By its base maps alone.
    pub flat: bool,
    /// Behind it, as the screen shows it.
    pub background: [f64; 3],
}

struct Target {
    view: wgpu::TextureView,
    size: [u32; 2],
}

/// The last few things that were let go, by what they are of.
struct Kept<K, V>(Vec<(K, V)>);

impl<K, V> Default for Kept<K, V> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<K: PartialEq, V> Kept<K, V> {
    /// Keeps `last`, and gives back the one of `key`.
    fn swap(&mut self, last: Option<(K, V)>, key: &K) -> Option<V> {
        self.0.extend(last);
        let back = self.0.iter().position(|(k, _)| k == key);
        let back = back.map(|at| self.0.remove(at).1);
        let over = self.0.len().saturating_sub(KEPT);
        self.0.drain(..over);
        back
    }
}

/// One object's picture, and the renderer that draws it.
#[derive(Default)]
pub(crate) struct ObjectPicture {
    of: Option<(MapKey, TagId)>,
    /// The count of the document's changes each was read at.
    load: Option<(u64, Loading<Whole>)>,
    whole: Option<(u64, Arc<Mutex<Whole>>)>,
    refused: Option<(u64, String)>,
    /// The ones shown before it, of the same map, the last one last.
    kept: Kept<(MapKey, TagId), (u64, Arc<Mutex<Whole>>)>,
    renderer: Option<Box<Renderer>>,
    frame: Option<HostedFrame>,
    tick: u32,
    target: Option<Target>,
    id: Option<ExternalTextureId>,
    /// What the picture shows; none before the object's first.
    shows: Option<(u64, Shot)>,
}

impl ObjectPicture {
    /// The object to draw is `object` of the shown map as it is now.
    pub(crate) fn follow(
        &mut self,
        app: &App,
        object: TagId,
        ctx: Option<&gfx::GfxContext>,
    ) -> Stands<'_> {
        let of = (app.art_map(), object);
        if self.of.as_ref() != Some(&of) {
            // Tags of another map have other numbers.
            self.kept.0.retain(|((map, _), _)| *map == of.0);
            let last = self.of.take().zip(self.whole.take());
            let last = last.filter(|((map, _), _)| *map == of.0);
            let back = self.kept.swap(last, &of);
            self.of = Some(of);
            (self.load, self.whole, self.refused, self.shows) = (None, back, None, None);
        }
        let now = app.shown_tags().rev();
        if let Some((rev, loading)) = &mut self.load
            && let Some(done) = loading.poll()
        {
            match done {
                Ok(whole) => (self.whole, self.refused) = (Some((*rev, Arc::clone(whole))), None),
                Err(why) => (self.whole, self.refused) = (None, Some((*rev, why.clone()))),
            }
            self.load = None;
        }
        let read = self
            .whole
            .as_ref()
            .map(|w| w.0)
            .or(self.refused.as_ref().map(|r| r.0));
        if self.load.is_none() && read != Some(now) {
            let started = match ctx
                .ok_or_else(|| "there is no renderer".to_owned())
                .and_then(|ctx| load(app, object, ctx))
            {
                Ok(load) if app.aside() => Loading::start(load),
                Ok(load) => Loading::Done(load().map(|w| Arc::new(Mutex::new(w)))),
                Err(why) => Loading::Done(Err(why)),
            };
            self.load = Some((now, started));
        }
        if self.load.is_some() {
            crate::perf::keep_drawing("object read");
        }
        match (&self.whole, &self.refused) {
            (Some((rev, _)), _) => Stands::Ready { fresh: *rev == now },
            (None, Some((_, why))) => Stands::Refused(why),
            (None, None) => Stands::Reading,
        }
    }

    /// The object's box, once it is read.
    pub(crate) fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let whole = lock(&self.whole.as_ref()?.1);
        let (at, _) = whole.objects.sphere_of(whole.definition)?;
        let half = whole.objects.half_extent_of(whole.definition)?;
        Some((
            std::array::from_fn(|a| at[a] - half[a]),
            std::array::from_fn(|a| at[a] + half[a]),
        ))
    }

    /// What the last frame left out of it, each named.
    pub(crate) fn left_out(&self) -> Vec<String> {
        self.whole
            .as_ref()
            .map(|(_, w)| lock(w).left_out.clone())
            .unwrap_or_default()
    }

    /// The size of the picture as it is.
    pub(crate) fn size(&self) -> Option<[u32; 2]> {
        self.target
            .as_ref()
            .filter(|_| self.shows.is_some())
            .map(|t| t.size)
    }

    /// The picture, taken again when it is not of `shot`. None before the
    /// object has drawn once, or when the object stage refuses it, which the
    /// next [`Self::follow`] says.
    pub(crate) fn draw(&mut self, app: &App, gpu: &mut Gpu<'_>, shot: Shot) -> Option<TextureId> {
        let (Some((rev, whole)), Some(ctx)) = (&self.whole, gpu.ctx) else {
            return None;
        };
        let rev = *rev;
        if self.shows != Some((rev, shot)) {
            let (w, h) = (shot.size[0].max(1), shot.size[1].max(1));
            {
                let mut whole = lock(whole);
                (whole.light, whole.seconds) = (level_light(app), shot.seconds);
            }
            let options = RenderOptions::default();
            let renderer = self.renderer.get_or_insert_with(|| {
                Box::new(Renderer::with_options(ctx.clone(), (w, h), options))
            });
            let clear = shot.background.map(|v| v as f32);
            let debug = if shot.flat {
                DebugMode::Flat
            } else {
                DebugMode::default()
            };
            let look = Look {
                sky: [clear[0], clear[1], clear[2], 1.0],
                debug,
                ..Look::noon()
            };
            let view = stage_view(&shot.camera, [w, h]);
            let scene = vec![Arc::clone(whole) as SharedScene];
            let frame = LevelFrame {
                camera: view,
                opaque: Vec::new(),
                after_lights: Vec::new(),
                scene,
                look,
            };
            self.tick = self.tick.wrapping_add(1);
            self.frame = Some(frame.draw(renderer, (w, h), self.tick));
            let (error, warming) = {
                let whole = lock(whole);
                (whole.error.clone(), whole.warming)
            };
            if let Some(why) = error {
                (self.whole, self.refused, self.shows) = (None, Some((rev, why)), None);
                return None;
            }
            if warming {
                // Half an object is no picture of it: the last one stays.
                crate::perf::keep_drawing("object pipelines");
            } else {
                self.keep(gpu, view, &Background::colour(clear), [w, h]);
                self.shows = Some((rev, shot));
            }
        }
        self.id
            .filter(|_| self.shows.is_some())
            .map(|id| id.texture_id())
    }

    /// Lays the frame over the background, whole: the game leaves data of
    /// its own in the colour's alpha.
    fn keep(
        &mut self,
        gpu: &mut Gpu<'_>,
        view: frame_types::RenderCamera,
        background: &Background,
        size: [u32; 2],
    ) {
        let Some(frame) = &self.frame else { return };
        if self.target.as_ref().is_none_or(|t| t.size != size) {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("object picture"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: COLOUR_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            let kept = self
                .id
                .filter(|id| gpu.renderer.update_external_texture(*id, &view).is_ok());
            self.id = kept.or_else(|| gpu.renderer.register_external_texture(&view).ok());
            self.target = Some(Target { view, size });
        }
        let Some(target) = &self.target else { return };
        let scene = Scene {
            view,
            bounds: None,
            key: [0.0, 0.0, 1.0],
            soles: [None, None],
        };
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        backdrop::encode(
            gpu.device,
            &mut encoder,
            &frame.colour,
            &frame.depth,
            None,
            &target.view,
            COLOUR_FORMAT,
            size,
            background,
            &scene,
        );
        gpu.queue.submit([encoder.finish()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With no level open an object is lit as by day, from above, and a
    /// shape takes the very same light.
    #[test]
    fn with_no_level_it_is_a_bright_morning() {
        let light = level_light(&App::new());
        let shape = shape_light(&light);
        let brightest = shape.lamps[0];
        assert!(brightest.toward[2] > 0.2, "{brightest:?} is above");
        let whole =
            |c: usize| shape.ambient[c] + shape.lamps.iter().map(|l| l.colour[c]).sum::<f32>();
        assert!(
            (0..3).all(|c| whole(c) > 0.4 && whole(c) < 1.0),
            "{shape:?} draws the base map near whole"
        );
        assert_eq!(shape.ambient, light.ambient);
    }

    #[test]
    fn the_last_few_are_kept_and_given_back() {
        let mut kept: Kept<u32, char> = Kept::default();
        assert_eq!(kept.swap(None, &1), None);
        for (key, last) in [(1, 'a'), (2, 'b'), (3, 'c'), (4, 'd')] {
            assert_eq!(kept.swap(Some((key, last)), &(key + 1)), None);
        }
        assert_eq!(kept.0.len(), KEPT);
        assert_eq!(kept.swap(Some((5, 'e')), &1), None, "the first is gone");
        assert_eq!(kept.swap(None, &4), Some('d'));
        assert_eq!(kept.swap(None, &4), None, "it is the one that shows");
    }

    #[test]
    fn an_object_with_no_map_is_refused_and_says_why() {
        let app = App::new();
        let mut picture = ObjectPicture::default();
        // The answer is there the next time it is asked.
        assert_eq!(
            picture.follow(&app, TagId(0xe000_0001), None),
            Stands::Reading
        );
        assert_eq!(
            picture.follow(&app, TagId(0xe000_0001), None),
            Stands::Refused("there is no renderer")
        );
        assert!(picture.bounds().is_none() && picture.left_out().is_empty());
    }
}
