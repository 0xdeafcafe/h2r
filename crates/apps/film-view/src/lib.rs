//! A short film's scene at one moment as a picture
//! (docs/apps/film-view/film-view.md).
//!
//! ```text
//!  Moment ─> Wardrobe: models, animations ─> pose::stand ─> CastLayer ─┐
//!        ├─> Ground: the floor and its shadows, or Place: a level ─────┼─> one frame, one depth
//!        └─> View: lens, tilt, shake ───────────────────────────────────┘        │
//!            Picture <─ Finish: focus, outline, marks, fade, bars <──────────────┘
//! ```

#[cfg(not(feature = "levels"))]
use std::cell::Cell;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
#[cfg(feature = "levels")]
use std::time::{Duration, Instant};

use film_stage::light::{drawn, on_body};
use film_stage::math::Frame;
use film_stage::{Backdrop, Bodies, Id, Moment, Solid, View, What};
use level_frame::{LevelFrame, Look, SharedScene};
#[cfg(feature = "levels")]
use level_view::wire::OpenParams;
use native_render::{HostedFrame, RenderOptions, Renderer};
use scenario_edit::render::lock;

mod cast;
#[cfg(feature = "levels")]
mod disc;
mod finish;
mod ground;
#[cfg(not(feature = "levels"))]
mod page;
#[cfg(not(feature = "levels"))]
mod taken;
mod place;
mod pose;
mod shape;
mod wardrobe;

#[cfg(feature = "levels")]
pub use disc::{Discs, Iso};
#[cfg(not(feature = "levels"))]
pub use page::{Behind, Discs};
#[cfg(not(feature = "levels"))]
pub use taken::Taken;

use cast::{CastLayer, SharedCast};
use finish::{Block, Finish};
use ground::Ground;
use place::Place;
use pose::Cast;
#[cfg(not(feature = "levels"))]
use page::Wardrobe;
use wardrobe::Got;
#[cfg(feature = "levels")]
use wardrobe::Wardrobe;

/// How far the stage goes, and how far a level does.
const STAGE_FAR: f32 = 1000.0;
const LEVEL_FAR: f32 = 4000.0;
/// The widest blur, as a share of the picture's height.
const WIDEST: f32 = 0.022;
#[cfg(feature = "levels")]
const WAIT: Duration = Duration::from_millis(15);
/// Frames in a row with nothing left to wait for before a whole picture is
/// taken: a program that one frame asks for draws in a later one.
const SETTLED: u32 = 3;
/// The longest side a picture is drawn at before it is made smaller.
const LONGEST: u32 = 4800;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    /// For the mouse and the timeline.
    Quick,
    #[default]
    Good,
    /// For the film.
    Best,
}

impl Quality {
    fn taps(self) -> u32 {
        match self {
            Self::Quick => 32,
            Self::Good => 64,
            Self::Best => 160,
        }
    }

    fn shadow_taps(self) -> u32 {
        match self {
            Self::Quick => 12,
            Self::Good => 24,
            Self::Best => 64,
        }
    }

    /// The size the scene is drawn at for a picture of `size`.
    fn drawn_at(self, size: [u32; 2]) -> [u32; 2] {
        let by = if self == Self::Best { (f64::from(LONGEST) / f64::from(size[0].max(size[1]).max(1))).clamp(1.0, 2.0) } else { 1.0 };
        size.map(|v| (f64::from(v) * by).round() as u32)
    }
}

/// How a picture is drawn, which is no part of the film.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct How {
    pub quality: Quality,
    /// Has the blue outline.
    pub outline: Option<Id>,
    /// Shows where the lights are.
    pub marks: bool,
}

pub struct Picture {
    /// `Rgba8Unorm`, as it is to be shown.
    pub texture: wgpu::Texture,
    pub size: [u32; 2],
    /// What is still being read or made ready: a later picture has it.
    pub reading: Vec<String>,
    /// What is not in the picture and will not be, each in plain words.
    pub missing: Vec<String>,
    /// What somebody was asked and has no part for, as a jaw under a helmet.
    /// The picture is whole.
    pub without: Vec<String>,
}

pub struct FilmView {
    ctx: gfx::GfxContext,
    discs: Arc<dyn Discs>,
    wardrobes: HashMap<String, Result<Wardrobe, String>>,
    place: Option<Result<Place, (String, String)>>,
    renderer: Option<Box<Renderer>>,
    ground: Arc<Mutex<Ground>>,
    cast: SharedCast,
    finish: Finish,
    bodies: Bodies,
    tick: u32,
    /// One thing of the disc is read a picture.
    #[cfg(not(feature = "levels"))]
    busy: Arc<Cell<bool>>,
    /// Whole pictures in a row, of the moment that is waited for.
    #[cfg(not(feature = "levels"))]
    settled: u32,
}

impl FilmView {
    pub fn new(ctx: gfx::GfxContext, discs: Arc<dyn Discs>) -> Self {
        Self {
            finish: Finish::new(&ctx.device),
            cast: Arc::new(Mutex::new(CastLayer::new(ctx.device.clone()))),
            ctx,
            discs,
            wardrobes: HashMap::new(),
            place: None,
            renderer: None,
            ground: Arc::default(),
            bodies: Bodies::default(),
            tick: 0,
            #[cfg(not(feature = "levels"))]
            busy: Arc::default(),
            #[cfg(not(feature = "levels"))]
            settled: 0,
        }
    }

    /// What the last picture had in it, for the mouse.
    pub fn bodies(&self) -> &Bodies {
        &self.bodies
    }

    #[cfg(feature = "levels")]
    fn wardrobe(&mut self, map: &str) -> Result<&Wardrobe, String> {
        let (ctx, discs) = (&self.ctx, &self.discs);
        let open = || discs.level(map).map(|open| Wardrobe::open(ctx.clone(), open));
        self.wardrobes.entry(map.to_owned()).or_insert_with(open).as_ref().map_err(Clone::clone)
    }

    #[cfg(not(feature = "levels"))]
    fn wardrobe(&mut self, map: &str) -> Result<&Wardrobe, String> {
        let (ctx, discs, busy) = (&self.ctx, &self.discs, &self.busy);
        let open = || Ok(Wardrobe::open(ctx.clone(), Arc::clone(discs), map, Arc::clone(busy)));
        self.wardrobes.entry(map.to_owned()).or_insert_with(open).as_ref().map_err(Clone::clone)
    }

    /// The level a film may stand in, as far as the page has read it.
    #[cfg(not(feature = "levels"))]
    pub fn behind(&mut self, map: &str, given: Result<Behind, String>) {
        match &mut self.place {
            Some(Ok(place)) if place.map == map => place.take(given),
            _ => self.place = Some(Ok(Place::given(map, given))),
        }
    }

    #[cfg(not(feature = "levels"))]
    fn place(&mut self, map: &str) -> Result<&mut Place, String> {
        match &mut self.place {
            Some(Ok(place)) if place.map == map => Ok(place),
            _ => Err(format!("{map} is not the level that is open here")),
        }
    }

    #[cfg(feature = "levels")]
    fn place(&mut self, map: &str) -> Result<&mut Place, String> {
        let open = match &self.place {
            Some(Ok(place)) => place.map == map,
            Some(Err((failed, _))) => failed == map,
            None => false,
        };
        if !open {
            let place = self.discs.level(map).and_then(|mut open| {
                // The names of the reader and of the film are one.
                open.name = map.to_owned();
                Place::open(&self.ctx, open)
            });
            self.place = Some(place.map_err(|why| (map.to_owned(), why)));
        }
        match &mut self.place {
            Some(Ok(place)) => Ok(place),
            Some(Err((_, why))) => Err(why.clone()),
            None => Err(format!("{map} is not open")),
        }
    }

    /// The scene as far as it is ready. It never waits for a file or for a
    /// program: `Picture::reading` says what is on its way.
    pub fn draw(&mut self, moment: &Moment, size: [u32; 2], how: &How) -> Result<Picture, String> {
        let most = self.ctx.device.limits().max_texture_dimension_2d;
        if size.iter().any(|v| *v == 0 || *v > most) {
            return Err(format!("a picture of {} by {} cannot be drawn: each side is 1 to {most}", size[0], size[1]));
        }
        #[cfg(not(feature = "levels"))]
        self.busy.set(false);
        let (mut reading, mut missing) = (BTreeSet::new(), BTreeSet::new());
        let view = View::of(&moment.camera, moment.seconds, size);
        let mut cast = Cast { moment, view, people: Vec::new(), props: Vec::new() };
        for person in &moment.people {
            match self.wardrobe(&person.map).map(|w| w.thing(&person.object, person.variant.as_deref())) {
                Ok(Got::Ready(thing)) => cast.people.push((person, thing)),
                Ok(Got::Asked) => {
                    reading.insert(person.object.clone());
                }
                Ok(Got::Not(why)) | Err(why) => {
                    missing.insert(why);
                }
            }
        }
        for prop in &moment.props {
            match self.wardrobe(&prop.map).map(|w| w.thing(&prop.object, prop.variant.as_deref())) {
                Ok(Got::Ready(thing)) => cast.props.push((prop, thing)),
                Ok(Got::Asked) => {
                    reading.insert(prop.object.clone());
                }
                Ok(Got::Not(why)) | Err(why) => {
                    missing.insert(why);
                }
            }
        }
        let set = pose::stand(&cast, &mut |person, name| match self.wardrobe(&person.map).map(|w| w.clip(&person.object, name)) {
            Ok(Got::Ready(clip)) => Some(clip),
            Ok(Got::Asked) => {
                reading.insert(format!("the animation {name}"));
                None
            }
            Ok(Got::Not(why)) | Err(why) => {
                missing.insert(why);
                None
            }
        });
        missing.extend(set.cannot);
        let shapes: Vec<shape::Shape> = set.standing.iter().map(shape::shape).collect();
        let lights: Vec<_> = set.standing.iter().map(|s| on_body(&moment.lights, moment.ambient, s.middle())).collect();
        let at = how.quality.drawn_at(size);
        let (frame, far) = match &moment.backdrop {
            Backdrop::Level { map, at: spot, facing } => {
                let drawn = self.in_level((map, *spot, *facing), &view, &set.standing, &lights, moment.seconds, at, &mut reading);
                match drawn {
                    Ok(frame) => (frame, LEVEL_FAR),
                    Err(why) => {
                        missing.insert(why);
                        (None, LEVEL_FAR)
                    }
                }
            }
            _ => (Some(self.on_stage(moment, &view, &set.standing, &lights, &shapes, how.quality, at)), STAGE_FAR),
        };
        {
            let cast = lock(&self.cast);
            missing.extend(cast.lacks().cloned());
            if cast.is_warming() {
                reading.insert("the materials".to_owned());
            }
        }
        // Before any of a level is there the picture is the empty stage: a
        // black one would look like a fault.
        let (frame, far) = match frame {
            Some(frame) => (frame, far),
            None => {
                let empty = Moment { backdrop: Backdrop::Grid, ..moment.clone() };
                (self.on_stage(&empty, &view, &set.standing, &lights, &shapes, how.quality, at), STAGE_FAR)
            }
        };
        let block = block(moment, &view, size, how, set.sharp, far);
        let outlined = how.outline.and_then(|id| shapes.iter().find(|s| s.what == What::Person(id) || s.what == What::Prop(id)));
        let corners = outlined.map(|s| shape::corners(std::iter::once(s)));
        let picked = corners.as_deref().map(|c| (c, ground::seen_by(&view)));
        let texture = self.finish.draw(&self.ctx, &frame, size, &block, picked);
        self.bodies.floor = !matches!(moment.backdrop, Backdrop::Level { .. });
        self.bodies.solids = shapes.into_iter().map(|s| Solid::new(s.what, s.faces)).collect();
        if let (Backdrop::Level { at, facing, .. }, Some(Ok(place))) = (&moment.backdrop, &mut self.place) {
            self.bodies.solids.extend(place.ground(*at, *facing));
        }
        let lines = |set: BTreeSet<String>| set.into_iter().collect();
        Ok(Picture { texture, size, reading: lines(reading), missing: lines(missing), without: set.without })
    }

    /// The whole scene, when all it is made of is here: none until then, and
    /// it is asked again in the next frame, of the same moment.
    #[cfg(not(feature = "levels"))]
    pub fn draw_when_whole(&mut self, moment: &Moment, size: [u32; 2], how: &How) -> Result<Option<Picture>, String> {
        // Small until all is there: only what is asked for is drawn large.
        let small = size.map(|v| (v / 4).max(16));
        let first = self.draw(moment, small, &How { quality: Quality::Quick, ..*how })?;
        self.settled = if first.reading.is_empty() { self.settled + 1 } else { 0 };
        if self.settled < SETTLED {
            return Ok(None);
        }
        let whole = self.draw(moment, size, how)?;
        // The next moment may need only what this one had.
        self.settled = SETTLED - 1;
        Ok(whole.reading.is_empty().then_some(whole))
    }

    /// Starts to read `picture` back.
    #[cfg(not(feature = "levels"))]
    pub fn take(&self, picture: &Picture) -> Taken {
        Taken::start(&self.ctx, &picture.texture, picture.size)
    }

    /// Where a stage may stand in `map`, once its floor and its view are read.
    #[cfg(not(feature = "levels"))]
    pub fn opening(&mut self, map: &str) -> Option<Result<([f32; 3], f32), String>> {
        let place = match self.place(map) {
            Ok(place) => place,
            Err(why) => return Some(Err(why)),
        };
        match (place.failed(), place.opening()) {
            (Some(why), _) => Some(Err(why.to_owned())),
            (None, None) if !place.is_reading() => Some(Err(format!("{map} gave no view that it opens on"))),
            (None, found) => found,
        }
    }

    #[cfg(feature = "levels")]
    /// The whole scene: waits, at most `limit`, for all it is made of.
    pub fn draw_whole(&mut self, moment: &Moment, size: [u32; 2], how: &How, limit: Duration) -> Result<Picture, String> {
        let since = Instant::now();
        let mut settled = 0;
        // Small until all is there: only what is asked for is drawn large.
        let small = size.map(|v| (v / 4).max(16));
        while settled < SETTLED {
            let first = self.draw(moment, small, &How { quality: Quality::Quick, ..*how })?;
            settled = if first.reading.is_empty() { settled + 1 } else { 0 };
            if settled == 0 && since.elapsed() > limit {
                return Err(format!("still waiting after {} seconds for {}", limit.as_secs(), first.reading.join(", ")));
            }
            if settled < SETTLED {
                std::thread::sleep(WAIT);
            }
        }
        self.draw(moment, size, how)
    }

    #[cfg(feature = "levels")]
    /// `picture` as rows of red, green, blue and alpha.
    pub fn read(&self, picture: &Picture) -> Result<Vec<u8>, String> {
        gfx::readback::try_read_texture(&self.ctx, &picture.texture, wgpu::TextureAspect::All, 4, (picture.size[0], picture.size[1]))
    }

    #[allow(clippy::too_many_arguments)]
    fn on_stage(
        &mut self, moment: &Moment, view: &View, standing: &[pose::Standing], lights: &[film_stage::light::OnBody], shapes: &[shape::Shape],
        quality: Quality, size: [u32; 2],
    ) -> HostedFrame {
        let corners = shape::corners(shapes.iter());
        lock(&self.ground).set(&self.ctx, moment, view, &corners, quality.shadow_taps());
        lock(&self.cast).set(standing, lights, &Frame::default(), None, moment.seconds);
        let size = (size[0], size[1]);
        let ctx = &self.ctx;
        let renderer = self.renderer.get_or_insert_with(|| Box::new(Renderer::with_options(ctx.clone(), size, RenderOptions::default())));
        let frame = LevelFrame {
            camera: camera(view, STAGE_FAR),
            opaque: vec![Arc::clone(&self.ground) as level_frame::Shared],
            after_lights: Vec::new(),
            scene: vec![Arc::clone(&self.cast) as SharedScene],
            look: Look { sky: [0.0, 0.0, 0.0, 1.0], ..Look::noon() },
        };
        self.tick = self.tick.wrapping_add(1);
        frame.draw(renderer, size, self.tick)
    }

    #[allow(clippy::too_many_arguments)]
    fn in_level(
        &mut self, (map, at, facing): (&str, [f32; 3], f32), view: &View, standing: &[pose::Standing], lights: &[film_stage::light::OnBody], seconds: f64,
        size: [u32; 2], reading: &mut BTreeSet<String>,
    ) -> Result<Option<HostedFrame>, String> {
        let (ctx, cast) = (self.ctx.clone(), Arc::clone(&self.cast));
        let place = self.place(map)?;
        place.poll();
        if let Some(why) = place.failed() {
            return Err(why.to_owned());
        }
        if place.is_reading() {
            reading.insert(format!("the level {map}"));
        }
        let stage = Frame::standing(at, facing, [0.0; 2], 1.0);
        {
            let lit = place.lit().map(|lit| lock(lit));
            lock(&cast).set(standing, lights, &stage, lit.as_deref(), seconds);
        }
        let frame = place.draw(&ctx, camera(&view.carried(&stage), LEVEL_FAR), cast, seconds, size);
        if place.is_compiling() {
            reading.insert("the level's materials".to_owned());
        }
        Ok(frame)
    }

    #[cfg(feature = "levels")]
    /// Where a stage may stand in `map`: the floor in the view the level opens
    /// on, and the way the stage is turned to have that view before it. Waits
    /// for the level, at most `limit`.
    pub fn opening_place(&mut self, map: &str, limit: Duration) -> Result<([f32; 3], f32), String> {
        let since = Instant::now();
        loop {
            let place = self.place(map)?;
            place.poll();
            if let Some(why) = place.failed() {
                return Err(why.to_owned());
            }
            if let Some(found) = place.opening() {
                return found;
            }
            if !place.is_reading() || since.elapsed() > limit {
                return Err(format!("{map} gave no view that it opens on"));
            }
            std::thread::sleep(WAIT);
        }
    }

    /// What of the open level cannot be drawn, each in the renderer's words.
    pub fn level_gaps(&self) -> &[String] {
        match &self.place {
            Some(Ok(place)) => place.gaps(),
            _ => &[],
        }
    }
}

fn camera(view: &View, far: f32) -> frame_types::RenderCamera {
    frame_types::RenderCamera { far, ..level_frame::camera(view.eye, view.axes[0], view.axes[2], view.fov_y) }
}

fn block(moment: &Moment, view: &View, size: [u32; 2], how: &How, sharp: Option<f32>, far: f32) -> Block {
    let [w, h] = size.map(|v| v as f32);
    let blur = moment.focus.as_ref().map_or(0.0, |f| f.blur.clamp(0.0, 1.0));
    let line = if how.outline.is_some() { (w.min(h) / 720.0 * 2.5).max(1.5) } else { 0.0 };
    let bars = film_stage::lens::between_bars(view.aspect, moment.bars);
    let mut block = Block {
        size: [w, h, far, moment.seconds as f32],
        lens: [sharp.unwrap_or(0.0), blur * WIDEST, how.quality.taps() as f32, line],
        fade: moment.fade.map_or([0.0; 4], |f| [f.colour[0], f.colour[1], f.colour[2], f.amount]),
        ..Block::default()
    };
    let mut marks = 0;
    if how.marks {
        for light in drawn(&moment.lights) {
            let Some((at, _)) = view.project(light.at) else { continue };
            block.marks[marks] = [at[0], at[1], 0.0, 0.0];
            let picked = f32::from(u8::from(how.outline == Some(light.id)));
            block.tints[marks] = [light.colour[0], light.colour[1], light.colour[2], picked];
            marks += 1;
        }
    }
    block.bars = [bars[0], bars[1], marks as f32, 0.0];
    block
}

/// The files `map` is read from.
#[cfg(feature = "levels")]
pub type Open = OpenParams;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_best_picture_is_drawn_larger_as_far_as_that_goes() {
        assert_eq!(Quality::Best.drawn_at([1280, 720]), [2560, 1440]);
        assert_eq!(Quality::Best.drawn_at([3840, 2160]), [4800, 2700]);
        assert_eq!(Quality::Quick.drawn_at([1280, 720]), [1280, 720]);
    }

    #[test]
    fn a_picked_light_has_its_mark_in_blue() {
        let light = film_stage::Light { id: 7, at: [0.0, 0.0, 0.45], ..Default::default() };
        let moment = Moment { lights: vec![light], bars: Some(2.35), ..Moment::default() };
        let size = [1600, 900];
        let view = View::of(&moment.camera, 0.0, size);
        let how = How { outline: Some(7), marks: true, ..How::default() };
        let b = block(&moment, &view, size, &how, None, STAGE_FAR);
        assert_eq!((b.bars[2], b.tints[0][3], b.lens[0]), (1.0, 1.0, 0.0));
        assert!((b.marks[0][0] - 0.5).abs() < 1e-3 && b.bars[0] > 0.1);
    }
}
