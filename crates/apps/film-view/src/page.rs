//! The film in a browser page: no thread and no whole disc. The page gives
//! the open map's files, runs each read again until its bytes are here, and
//! hands over the level it has read for a film that stands in one.
//!
//! ```text
//!  Wardrobe::thing, ::clip ─> Discs::read ─(None: its bytes are coming)─> Got::Asked
//!                                 └─(whole)─> kept, and not read again
//! ```

use std::cell::{Cell, RefCell};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex};

use film_stage::math::Vec3;
use level_frame::SharedScene;
use level_view::scene::{Files, Lit, Sky, Tables};
use scenario_edit::geometry::Camera;
use scenario_edit::render::SharedWorlds;

use crate::wardrobe::{Clip, Dress, Got, Named, Open, Shelf, Thing};

/// The page's side of a read.
pub trait Discs {
    /// The level `map`, opened to read, or why the page does not have it.
    fn files(&self, map: &str) -> Result<Files, String>;
    /// What the executable says of its objects and its sky.
    fn tables(&self) -> Result<Tables, String>;
    /// Runs `job`, which is of `what`, and gives what came of it once every
    /// byte it read was here. None while they are on their way: what `job`
    /// made then is of zeroes.
    fn read(&self, what: u64, job: &mut dyn FnMut() -> Result<(), String>) -> Option<Result<(), String>>;
}

/// What a page has read of the level a film stands in, as far as it is.
#[derive(Clone, Default)]
pub struct Behind {
    pub worlds: Option<SharedWorlds>,
    /// The faces of its floors and walls, for the mouse.
    pub faces: Option<Arc<[[Vec3; 3]]>>,
    /// The view it opens on.
    pub opening: Option<Camera>,
    pub fog: frame_scene::ViewFog,
    pub sun: Option<[f32; 3]>,
    pub lit: Option<Arc<Mutex<Lit>>>,
    pub sky: Option<Arc<Mutex<Sky>>>,
    /// Its decals, its plants and its haze, in the order they are drawn.
    pub decals: Option<SharedScene>,
    pub plants: Option<SharedScene>,
    pub haze: Option<SharedScene>,
    /// More of it is on its way.
    pub reading: bool,
    /// What of it is left out, in words.
    pub gaps: Vec<String>,
}

/// One map's people, props and animations. A frame has room for one read of
/// them: the rest wait for the next.
pub struct Wardrobe {
    ctx: gfx::GfxContext,
    discs: Arc<dyn Discs>,
    map: String,
    busy: Arc<Cell<bool>>,
    open: RefCell<Option<Open>>,
    shelf: RefCell<Shelf>,
}

impl Wardrobe {
    pub fn open(ctx: gfx::GfxContext, discs: Arc<dyn Discs>, map: &str, busy: Arc<Cell<bool>>) -> Self {
        Self { ctx, discs, map: map.to_owned(), busy, open: RefCell::default(), shelf: RefCell::default() }
    }

    /// What `job` makes of the open map. None while its bytes come.
    fn read<T>(&self, what: &impl Hash, mut job: impl FnMut(&mut Open) -> Result<T, String>) -> Option<Result<T, String>> {
        if self.busy.replace(true) {
            return None;
        }
        let key = |part: &str| {
            let mut hash = DefaultHasher::new();
            (part, &self.map).hash(&mut hash);
            what.hash(&mut hash);
            hash.finish()
        };
        let mut open = self.open.borrow_mut();
        if open.is_none() {
            let mut hash = DefaultHasher::new();
            ("the map", &self.map).hash(&mut hash);
            let mut made = None;
            let read = self.discs.read(hash.finish(), &mut || {
                let (discs, map) = (Arc::clone(&self.discs), self.map.clone());
                made = Some(Open::new(&self.ctx, Box::new(move || discs.files(&map)), self.discs.tables()?)?);
                Ok(())
            })?;
            if let Err(why) = read {
                return Some(Err(why));
            }
            *open = made;
        }
        let Some(open) = open.as_mut() else { return Some(Err(format!("{} did not open", self.map))) };
        let mut made = None;
        let read = self.discs.read(key("one"), &mut || {
            made = Some(job(open)?);
            Ok(())
        });
        if read.is_none() {
            // One read of zeroes is no graph of the map's.
            open.forget();
        }
        read.map(|read| read.and_then(|()| made.ok_or_else(|| format!("{} gave nothing", self.map))))
    }

    /// The model of `object` in `variant`.
    pub fn thing(&self, object: &str, variant: Option<&str>) -> Got<Thing> {
        let key: Dress = (object.to_owned(), variant.map(str::to_owned));
        if let Some(got) = self.shelf.borrow().things.get(&key) {
            return got.clone();
        }
        let Some(read) = self.read(&key, |open| open.thing(object, variant)) else { return Got::Asked };
        let got = read.map_or_else(|why| Got::Not(format!("{object}: {why}")), |t| Got::Ready(Arc::new(t)));
        self.shelf.borrow_mut().things.insert(key, got.clone());
        got
    }

    /// The animation `name` of the graph `object` plays.
    pub fn clip(&self, object: &str, name: &str) -> Got<Clip> {
        let key: Named = (object.to_owned(), name.to_owned());
        if let Some(got) = self.shelf.borrow().clips.get(&key) {
            return got.clone();
        }
        let Some(read) = self.read(&key, |open| open.clip(object, name)) else { return Got::Asked };
        let got = read.map_or_else(|why| Got::Not(format!("{name}: {why}")), |c| Got::Ready(Arc::new(c)));
        self.shelf.borrow_mut().clips.insert(key, got.clone());
        got
    }
}
