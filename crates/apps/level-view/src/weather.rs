//! The weather a map wears (docs/apps/studio/weather.md, "In the picture").
//! Under Evolve it is ours, by the code the game draws it with ([`InTheAir`],
//! docs/engine/native-render/post/weather.md). Under Retail it is the sheets of
//! the disc's own weather tag with the document's numbers, as a build writes
//! them, before the eye ([`Weather`]); the renderer draws them as it does the
//! game's (`native_render::weather_scene`). A picture has one of the two.
//!
//! ```text
//!  the document ─┬► LevelAir, the level's roofs ─► level_picture::Level::falling
//!                └► level_weather::now ─┐
//!  the tag tree ─► a thread: the tag ───┴─► Tag, Moving ─► SceneLayer
//! ```
//!
//! The drops and flakes between the sheets are not drawn, here or by the
//! renderer in a game.

use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::Arc;
use std::time::Instant;

use frame_scene::effect::{EffectItem, WeatherPlate};
use frame_types::{RenderCamera, Slot};
use level_air::LevelAir;
use level_frame::SceneLayer;
use level_picture::dress::Falls;
use level_weather::Falling;
use map::FourCC;
use native_render::Stage;
use native_render::falling::{Level, Roofs};
use native_render::particle_set::SpriteBitmap;
use scenario_edit::MapSource;
use scenario_edit::collision_view::{LevelCollision, SurfaceClass};
use weather_plates::{ELEMENT, Eye, Moving, ROOT, Tag};

use crate::scene;
use crate::wire::OpenParams;

/// Where the sheets' pictures are registered: no tag of a map has these.
const PICTURES: u32 = 0x5ea7_0000;
/// Where a sheet has its three pictures, its layers' scales, the depths it is
/// blended between and its colour.
const TEXTURES: [usize; 3] = [0x4, 0xc, 0x14];
const SCALES: usize = 0x48;
const BLENDED: usize = 0x80;
const COLOUR: usize = 0x98;

/// The disc's tag as it is there, its pictures registered.
struct Read {
    root: Vec<u8>,
    elements: Vec<u8>,
}

/// The disc's tag read, or on its way.
enum Of {
    Coming(Receiver<Result<Read, String>>),
    Here(Read),
    Not(String),
}

/// The weather of a document as our own renderer draws it, over the roofs of
/// the open level.
#[derive(Default)]
pub struct InTheAir {
    worn: Option<Falls>,
    air: Option<LevelAir>,
    /// The hour the map stands at.
    hour: f32,
    /// The level whose roofs it has.
    over: Option<Arc<LevelCollision>>,
    why: Option<String>,
}

impl InTheAir {
    /// Wears `falls` from here on, over `level`.
    pub fn wear(&mut self, falls: Option<&Falls>, level: Option<&Arc<LevelCollision>>) {
        let other = falls != self.worn.as_ref();
        if other {
            self.worn = falls.cloned();
            self.hour = falls.map_or(0.0, |f| f.sky.day.hour(0.0));
            let read = falls.map(|f| air_of(&f.sky)).transpose();
            self.why = read.as_ref().err().cloned();
            self.air = read.unwrap_or_default();
        }
        let Some(air) = &mut self.air else {
            self.over = None;
            return;
        };
        let same = match (&self.over, level) {
            (Some(had), Some(now)) => Arc::ptr_eq(had, now),
            (None, None) => true,
            _ => false,
        };
        if other || !same {
            self.over = level.cloned();
            air.over(level.and_then(|l| roofs(l.as_ref())).map(Arc::new));
        }
    }

    /// It as it is so many seconds in.
    pub fn at(&self, seconds: f64) -> Option<Level> {
        // The lamps of a level are the game's to light.
        self.air.as_ref().map(|air| air.at(self.hour, []).at(seconds))
    }

    /// Whether the picture changes by itself.
    pub fn moves(&self) -> bool {
        self.air.as_ref().is_some_and(|air| air.weather(self.hour).draws())
    }

    /// Why nothing falls, when it should.
    pub fn gaps(&self) -> Option<String> {
        self.why.as_ref().map(|why| format!("the weather: {why}"))
    }
}

/// The document read as the game reads it from the level's package.
fn air_of(sky: &sky_edit::Sky) -> Result<LevelAir, String> {
    let text = serde_json::to_vec(sky).map_err(|e| e.to_string())?;
    LevelAir::read(&text)
}

/// What keeps rain out of a level: the surfaces of its collision that are
/// drawn. An unseen ceiling is none.
fn roofs(level: &LevelCollision) -> Option<Roofs> {
    let drawn = level.surfaces.iter().filter(|s| s.class == SurfaceClass::Drawn);
    Roofs::new(drawn.flat_map(|s| s.triangles()))
}

/// What falls in the picture under Retail, as the original has it.
#[derive(Default)]
pub struct Weather {
    worn: Option<Falls>,
    falling: Option<Falling>,
    /// The tag of `falling`, by its map and path.
    read: Option<((&'static str, &'static str), Of)>,
    /// The document's numbers in it, the bytes they were read from, and where
    /// its sheets are.
    now: Option<(Tag, Vec<u8>, Moving)>,
    at: Option<Instant>,
}

impl Weather {
    /// Wears `falls` from here on. The tag is read on a thread of its own.
    pub fn wear(&mut self, falls: Option<&Falls>, open: Option<&OpenParams>) {
        if falls != self.worn.as_ref() {
            self.worn = falls.cloned();
            self.falling = falls.and_then(|f| level_weather::now(&f.sky).0);
            self.now = None;
        }
        let (Some(falls), Some(falling), Some(open)) = (&self.worn, &self.falling, open) else {
            self.read = None;
            return;
        };
        let of = (falling.tag.map, falling.tag.path);
        if self.read.as_ref().is_none_or(|(had, _)| *had != of) {
            let (tell, told) = channel();
            let (tags, open) = (falls.tags.clone(), open.clone());
            std::thread::spawn(move || tell.send(read(&tags, of, &open)));
            self.read = Some((of, Of::Coming(told)));
        }
        let Some((_, state)) = &mut self.read else { return };
        let told = match state {
            Of::Coming(told) => told.try_recv(),
            _ => Err(TryRecvError::Empty),
        };
        match told {
            Ok(read) => *state = read.map_or_else(Of::Not, Of::Here),
            Err(TryRecvError::Disconnected) => *state = Of::Not(format!("reading {} stopped", of.1)),
            Err(TryRecvError::Empty) => {}
        }
        if let (None, Of::Here(disc)) = (&self.now, &*state) {
            let (mut root, mut elements) = (disc.root.clone(), disc.elements.clone());
            let same = falling.blow(&disc.root, &mut root) && falling.plates(&disc.elements, &mut elements);
            match Tag::read(&root, &elements).filter(|_| same) {
                Some(tag) => self.now = Some((tag.clone(), elements, Moving::new(&tag))),
                None => *state = Of::Not(format!("{} is cut short", of.1)),
            }
        }
    }

    /// Whether the picture changes by itself: something falls, or is about to.
    pub fn moves(&self) -> bool {
        self.now.is_some() || matches!(self.read, Some((_, Of::Coming(_))))
    }

    /// Why nothing falls, when it should.
    pub fn gaps(&self) -> Vec<String> {
        match &self.read {
            Some((_, Of::Not(why))) => vec![format!("the rain or snow: {why}")],
            _ => Vec::new(),
        }
    }
}

impl SceneLayer for Weather {
    fn name(&self) -> &'static str {
        "weather"
    }

    fn build(&mut self, scene: &mut frame_scene::SceneBuilder, camera: &RenderCamera) -> Vec<(Slot, Box<dyn Stage>)> {
        let now = Instant::now();
        let dt = self.at.replace(now).map_or(0.0, |at| now.saturating_duration_since(at).as_secs_f32());
        let (Some(worn), Some((tag, elements, moving))) = (&self.worn, &mut self.now) else { return Vec::new() };
        // Nothing is seen falling from inside a dry place of the document.
        if worn.sky.weather.dry.iter().any(|v| v.depth(camera.position) > 0.0) {
            return Vec::new();
        }
        let eye = Eye { at: camera.position, forward: camera.forward, up: camera.up, fov: camera.fov };
        let sheets: Vec<_> = moving.step(tag, &eye, dt).collect();
        for (n, (element, sheet)) in elements.chunks_exact(ELEMENT).zip(sheets).enumerate() {
            let float = |at: usize| f32::from_le_bytes(element[at..at + 4].try_into().expect("four bytes"));
            let three = |at: usize| std::array::from_fn(|i| float(at + 4 * i));
            let [top, left, bottom, right] = camera.viewport;
            let plate = WeatherPlate {
                element: n as u16,
                player: 0,
                window: [left, top, right, bottom],
                bitmaps: std::array::from_fn(|i| picture(n, i)),
                layer_scale: three(SCALES),
                scroll: sheet.scroll,
                extent: [float(BLENDED), float(BLENDED + 4)],
                size: sheet.size,
                tint: sheet.seen,
                fill: three(COLOUR).map(|v: f32| v.clamp(0.0, 1.0)),
                // The view's far and near ends, `0x0048565c` and `0x00485658`.
                scale: camera.far,
                limit: camera.near,
            };
            // A frame with no room for one more draws without it.
            if scene.push_effect(EffectItem::WeatherPlate(plate)).is_err() {
                break;
            }
        }
        // The frame graph's own stage draws a view's sheets.
        Vec::new()
    }
}

/// The id of picture `i` of sheet `n`.
fn picture(n: usize, i: usize) -> u32 {
    PICTURES + (n * TEXTURES.len() + i) as u32
}

/// Reads the weather tag `path` of the disc's map `name`, and registers its
/// sheets' pictures.
fn read(tags: &Path, (name, path): (&str, &str), open: &OpenParams) -> Result<Read, String> {
    let said = |e: map::Error| format!("{name}: {e}");
    let file = tags::repo::StoreFile::open(tags, name).map_err(|e| format!("{name}: {e}"))?;
    let source = MapSource::file(&open.map).with_shared(open.shared.clone()).with_store(file);
    let (mut map, mut files) = scene::files(&source)?;
    let found = map.tags().iter().find(|t| t.group == FourCC(*b"weat") && t.name.as_deref() == Some(path));
    let (id, at) = found.and_then(|t| Some((t.id, t.location?.address))).ok_or_else(|| format!("{name} has no {path}"))?;
    let bytes = map.read_tag_bytes(id).map_err(said)?;
    let view = tags::geometry::TagView::new(&bytes, at);
    let short = |e: tags::Error| format!("{path}: {e}");
    let root = view.at(0, ROOT).map_err(short)?.to_vec();
    let elements: Vec<Vec<u8>> =
        view.block(&root, 0x8, ELEMENT).map_err(short)?.iter().map(|e| e.to_vec()).collect();
    if elements.is_empty() {
        return Err(format!("{path} has no sheets"));
    }
    for (n, element) in elements.iter().enumerate() {
        for (i, at) in TEXTURES.into_iter().enumerate() {
            let id = map::TagId(u32::from_le_bytes(element[at..at + 4].try_into().expect("four bytes")));
            let image = native_render::load::decode_first(&mut map, &mut files, id);
            let image = image.ok_or_else(|| format!("a picture of {path} does not read"))?;
            let tag = picture(n, i);
            native_render::effect_bitmaps::register(tag, 0, Arc::new(SpriteBitmap { tag, image }));
        }
    }
    Ok(Read { root, elements: elements.concat() })
}

#[cfg(test)]
#[path = "weather_tests.rs"]
mod tests;
