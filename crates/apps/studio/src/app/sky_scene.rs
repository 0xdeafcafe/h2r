//! The sky as a scene (docs/apps/studio/design/skybox.md): the pieces of the
//! open level's own sky, cut from the open disc, drawn, picked and added; and
//! the game's own skies to take them from.
//!
//! The document is `environment::level_sky`'s and every change is one of its
//! ops. What is here reads the disc, and keeps what it has read for as long
//! as that disc is open ([`Skies`]). Natively a level is read whole as it is
//! asked for. The page has the parts of one that were sent
//! ([`super::sky_parts`]): what needs others answers
//! [`super::art_reads::READING`], and comes when it is asked for again. A
//! thing that was done to the sky and has to read first waits for that
//! ([`Deed`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use sky_edit::{Cut, GameCut, Kind, Layer, Op, Piece, Sky};
use skybox::scene::Paint;
use skybox::{Camera, Canvas, Cutter, Entry, Files, Opened, Picture, Scene, Sources, draw, edit, library, open};
use starter_map::sky as built;

use super::App;
use super::art_reads::{MapKey, READING, is_reading};
use super::kept_read::Kept;

/// Reads a map of the disc by its file's name.
type Whole = Box<dyn Fn(&str) -> Result<Vec<u8>, String> + Send>;

/// Where the levels are.
enum Disc {
    Whole(Whole),
    #[cfg(not(feature = "native"))]
    Parts(super::sky_parts::Parts),
}

/// Rows of the paint behind a picture of the sky.
const PAINT_ROWS: usize = 512;
/// The most a picture has a side.
pub const LARGEST: usize = 2_048;

/// The skies of the open disc, each map read when a piece of it is first
/// asked for.
pub struct Skies {
    held: Mutex<Held>,
    /// Counts the levels that came in from elsewhere: what was drawn without
    /// one can be drawn again.
    landed: AtomicU64,
}

struct Held {
    disc: Disc,
    cutter: Cutter,
    /// The level's own files that the cutter has some of.
    own: Arc<Files>,
    library: BTreeMap<String, Arc<Vec<Entry>>>,
    /// The pieces that were asked for as they stand in their own skies.
    homes: BTreeMap<GameCut, Piece>,
    /// The sky that was opened last, by its map and the path asked for.
    opened: Option<((String, Option<String>), (Opened, String))>,
}

/// The pieces of a sky at an hour, with what each is drawn with.
#[derive(Clone, Debug, Default)]
pub struct Shown {
    pub scene: Scene,
    pub paints: Vec<Paint>,
    /// The pieces whose level is being read, by id: they are not in the scene
    /// yet, and nothing is wrong with them.
    pub reading: Vec<String>,
}

/// A picture of a sky with its pieces in it.
pub struct Over {
    pub picture: Picture,
    /// What of it is not as its document has it, a line each.
    pub notes: Vec<String>,
    /// The pieces that are being read ([`Shown::reading`]).
    pub reading: Vec<String>,
}

/// What a build says of a sky before there is one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Checked {
    pub pieces: usize,
    pub triangles: usize,
    /// What the build leaves out or does otherwise, a line each.
    pub notes: Vec<String>,
    /// Why there is no build at all.
    pub refused: Option<String>,
}

/// Scene and paints of `sky` at `hour`. One that cannot be cut or drawn is in
/// the scene's `missing`.
fn shown(cutter: &mut Cutter, sources: &mut dyn Sources, sky: &Sky, hour: f32) -> Shown {
    let mut scene = Scene::at(sky, hour, cutter, sources);
    let mut paints = Vec::new();
    for piece in std::mem::take(&mut scene.pieces) {
        match piece.paint(cutter, sources) {
            Ok(paint) => {
                paints.push(paint);
                scene.pieces.push(piece);
            }
            Err(why) => scene.missing.push((piece.id, why.to_string())),
        }
    }
    let all = std::mem::take(&mut scene.missing).into_iter();
    let (reading, missing): (Vec<_>, Vec<_>) = all.partition(|(_, why)| is_reading(why));
    scene.missing = missing;
    Shown { scene, paints, reading: reading.into_iter().map(|(id, _)| id).collect() }
}

/// The sky with nothing in it but `piece`, as it stands.
fn alone(piece: Piece) -> Sky {
    let layers = vec![Layer::new("piece", Kind::Piece(piece))];
    Sky { layers, turn: 0.0, ..Sky::default() }
}

impl Skies {
    /// The skies of a disc whose maps `read` has whole.
    pub(super) fn new(read: Whole) -> Skies {
        Skies::on(Disc::Whole(read))
    }

    fn on(disc: Disc) -> Skies {
        let held = Held {
            disc,
            cutter: Cutter::default(),
            own: Arc::default(),
            library: BTreeMap::new(),
            homes: BTreeMap::new(),
            opened: None,
        };
        Skies { held: Mutex::new(held), landed: AtomicU64::new(0) }
    }

    /// The skies of a disc that is read a part at a time.
    #[cfg(not(feature = "native"))]
    pub(super) fn in_parts(bytes: h2_web::on_demand::DiscBytes) -> Skies {
        Skies::on(Disc::Parts(super::sky_parts::Parts::new(bytes)))
    }

    /// Reads the same disc through `bytes`: another level of it was opened.
    #[cfg(not(feature = "native"))]
    pub(super) fn follow(&self, bytes: &h2_web::on_demand::DiscBytes) {
        if let Disc::Parts(parts) = &mut self.lock().disc {
            parts.follow(bytes);
            self.landed.store(parts.landed, Ordering::Relaxed);
        }
    }

    /// Asks again for the levels that did not open. Whole ones are read again
    /// each time.
    #[cfg(not(feature = "native"))]
    pub(super) fn again(&self) {
        if let Disc::Parts(parts) = &mut self.lock().disc {
            parts.again();
            self.landed.store(parts.landed, Ordering::Relaxed);
        }
    }

    /// Goes up as levels come in that something was drawn without.
    pub fn landed(&self) -> u64 {
        self.landed.load(Ordering::Relaxed)
    }

    /// Lets go of what was cut and read so far, but for the library.
    pub(super) fn forget(&self) {
        self.lock().cutter = Cutter::default();
    }

    fn lock(&self) -> MutexGuard<'_, Held> {
        // All of it is read from the disc and stays true.
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `f` with the disc beside `files`, the level's own; so many maps of it
    /// are open at once at the most. It may run more than once, each time on
    /// what the one before cut.
    fn with<T>(
        &self,
        most: usize,
        files: Option<&Arc<Files>>,
        f: impl Fn(&mut Cutter, &mut dyn Sources) -> T,
    ) -> T {
        let mut held = self.lock();
        let Held { disc, cutter, own, .. } = &mut *held;
        if let Some(files) = files.filter(|files| !Arc::ptr_eq(files, own)) {
            cutter.forget_own();
            *own = Arc::clone(files);
        }
        let own = Arc::clone(own);
        match disc {
            Disc::Whole(read) => built::with_sources(most.max(1), &own, &**read, |sources| f(cutter, sources)),
            #[cfg(not(feature = "native"))]
            Disc::Parts(parts) => {
                let made = parts.with(cutter, &own, &f);
                self.landed.store(parts.landed, Ordering::Relaxed);
                made
            }
        }
    }

    /// The pieces of `sky` at `hour`. One that cannot be cut or drawn is in
    /// the scene's `missing`.
    pub fn shown(&self, sky: &Sky, files: &Arc<Files>, hour: f32) -> Shown {
        self.with(built::maps_of(sky), Some(files), |cutter, sources| shown(cutter, sources, sky, hour))
    }

    /// The pieces over `painted`, the paint all round.
    pub fn over(&self, sky: &Sky, files: &Arc<Files>, hour: f32, painted: &Picture) -> Over {
        let Shown { scene, paints, reading } = self.shown(sky, files, hour);
        Over { picture: draw::all_round(&scene, &paints, painted), notes: said_of(&scene), reading }
    }

    /// The pieces the skies of `map` have, in the order they are drawn.
    pub fn library(&self, map: &str) -> Result<Arc<Vec<Entry>>, String> {
        if let Some(known) = self.lock().library.get(map) {
            return Ok(Arc::clone(known));
        }
        let read = self.with(1, None, |cutter, sources| library::of_map(cutter, sources, map));
        let read = Arc::new(read.map_err(|e| e.to_string())?);
        self.lock().library.insert(map.to_owned(), Arc::clone(&read));
        Ok(read)
    }

    /// The sky tags of `map`, by path.
    pub fn skies(&self, map: &str) -> Result<Vec<String>, String> {
        let read = self.with(1, None, |_, sources| library::skies(sources.map(map)?));
        Ok(read.map_err(|e| e.to_string())?.into_iter().map(|(key, _, _)| key.path).collect())
    }

    /// The sky `path` of `map` as a document of pieces, or the map's first,
    /// and that sky's path.
    pub fn open(&self, map: &str, path: Option<&str>) -> Result<(Opened, String), String> {
        let of = (map.to_owned(), path.map(str::to_owned));
        if let Some((_, known)) = self.lock().opened.as_ref().filter(|(was, _)| *was == of) {
            return Ok(known.clone());
        }
        let read = self.with(1, None, |cutter, sources| opened(cutter, sources, map, path))?;
        self.lock().opened = Some((of, read.clone()));
        Ok(read)
    }

    /// The same with its pieces as they stand at `hour`, for a look at them.
    pub fn look(&self, map: &str, path: Option<&str>, hour: Option<u8>) -> Result<(Opened, String, Shown), String> {
        self.with(1, None, |cutter, sources| {
            let (opened, path) = opened(cutter, sources, map, path)?;
            let shown = shown(cutter, sources, &opened.sky, hour.map_or_else(|| opened.sky.day.hour(0.0), f32::from));
            Ok((opened, path, shown))
        })
    }

    /// Each of `cuts`, all of one map, by itself as it stands in its own sky,
    /// or why not.
    pub fn each_alone(&self, cuts: &[GameCut], hour: f32) -> Vec<Result<Shown, String>> {
        self.with(1, None, |cutter, sources| {
            let one = |cut: &GameCut| {
                let piece = edit::at_home(cutter, sources, cut).map_err(|e| e.to_string())?;
                Ok(shown(cutter, sources, &alone(piece), hour))
            };
            cuts.iter().map(one).collect()
        })
    }

    /// The piece `cut` as it stands in the sky it is from.
    pub fn at_home(&self, cut: &GameCut) -> Result<Piece, String> {
        if let Some(piece) = self.lock().homes.get(cut) {
            return Ok(piece.clone());
        }
        let piece = self.with(1, None, |cutter, sources| edit::at_home(cutter, sources, cut));
        let piece = piece.map_err(|e| e.to_string())?;
        self.lock().homes.insert(cut.clone(), piece.clone());
        Ok(piece)
    }

    /// Reads and cuts what `what` is made of, so that it can be done to `own`
    /// without the disc.
    fn read_for(&self, what: &Deed, own: Option<&(Sky, Arc<built::Loaded>)>, hour: f32) -> Result<(), String> {
        let put = |cut: &GameCut| -> Result<(), String> {
            let alone = alone(self.at_home(cut)?);
            self.with(1, None, |cutter, sources| drop(shown(cutter, sources, &alone, hour)));
            Ok(())
        };
        match (what, own) {
            (Deed::Add { new: New::Game(cut), .. }, _) => put(cut),
            (Deed::Swap { id, cut }, own) => {
                // The one it takes the place of is measured too, if it can be.
                if let Some(Kind::Piece(was)) = own.and_then(|(sky, _)| sky.layer(id)).map(|layer| &layer.kind)
                    && let Cut::Game(was) = &was.from
                {
                    let _ = put(was);
                }
                put(cut)
            }
            (Deed::Split(id), Some((sky, _))) => self.split(sky, id).map(|_| ()),
            (Deed::Face { id, on }, Some((sky, loaded))) => self.faced(sky, &loaded.files, id, *on, hour).map(|_| ()),
            (Deed::Take { map: Some(map), path }, _) => self.open(map, path.as_deref()).map(|_| ()),
            _ => Ok(()),
        }
    }

    /// The changes that take the piece `id` apart.
    pub fn split(&self, sky: &Sky, id: &str) -> Result<Vec<Op>, String> {
        self.with(1, None, |cutter, sources| edit::split(cutter, sources, sky, id)).map_err(|e| e.to_string())
    }

    /// How wide and tall the piece `id` is seen, in units.
    pub fn seen_size(&self, sky: &Sky, files: &Arc<Files>, id: &str, hour: f32) -> Result<[f32; 2], String> {
        let size = |cutter: &mut Cutter, sources: &mut dyn Sources| edit::seen_size(cutter, sources, sky, id, hour);
        self.with(1, Some(files), size).map_err(|e| e.to_string())
    }

    /// The change that has the piece `id` turn to the eye, or no longer.
    pub fn faced(&self, sky: &Sky, files: &Arc<Files>, id: &str, on: bool, hour: f32) -> Result<Op, String> {
        self.with(1, Some(files), |cutter, sources| edit::faced(cutter, sources, sky, id, on, hour))
            .map_err(|e| e.to_string())
    }

    /// What a build makes of `sky`, short of writing it.
    pub fn check(&self, sky: &Sky, loaded: &built::Loaded, hour: f32) -> Result<Checked, String> {
        // How fine the paint is changes nothing of what fits.
        let painted = skybox::files::painted(sky, hour, 64, loaded.pictures()).map_err(|e| e.to_string())?;
        let made = self.with(built::maps_of(sky), Some(&loaded.files), |cutter, sources| {
            skybox::build::prepare(sky, hour, painted.clone(), "check", cutter, sources)
        });
        let pieces = sky.pieces().count();
        Ok(match made {
            Ok(made) => Checked { pieces, triangles: made.triangles(), notes: made.notes.clone(), refused: None },
            Err(why) => Checked { pieces, refused: Some(why.to_string()), ..Checked::default() },
        })
    }
}

fn opened(
    cutter: &mut Cutter,
    sources: &mut dyn Sources,
    map: &str,
    path: Option<&str>,
) -> Result<(Opened, String), String> {
    let path = match path {
        Some(path) => path.to_owned(),
        None => {
            let all = sources.map(map).and_then(library::skies).map_err(|e| e.to_string())?;
            all.into_iter().next().map(|(key, _, _)| key.path).ok_or_else(|| format!("{map} has no sky"))?
        }
    };
    let opened = open::open(cutter, sources, map, &path).map_err(|e| e.to_string())?;
    Ok((opened, path))
}

fn left_out((id, why): &(String, String)) -> String {
    format!("{id} is left out of the sky: {why}")
}

/// What of `scene` is not as its document has it, a line each.
fn said_of(scene: &Scene) -> Vec<String> {
    let notes = scene.notes.iter().map(|(id, why)| format!("{id}: {why}"));
    scene.missing.iter().map(left_out).chain(notes).collect()
}

/// What `note` says of `id`, when it is one of [`said_of`]'s on something
/// that is there.
pub(super) fn said<'a>(note: &'a str, id: &str) -> Option<&'a str> {
    note.strip_prefix(id)?.strip_prefix(": ")
}

/// Why `id` is left out, when that is what `note` says.
pub(super) fn why_out<'a>(note: &'a str, id: &str) -> Option<&'a str> {
    note.strip_prefix(id)?.strip_prefix(" is left out of the sky: ")
}

/// The disc's skies, for as long as that disc is open.
#[derive(Default)]
pub struct State {
    skies: Option<Arc<Skies>>,
    /// Which disc they are of (`web::start::Start::discs`).
    #[cfg(not(feature = "native"))]
    disc: u32,
    /// What waits for the disc, and the level it was done to.
    waiting: (MapKey, Vec<Deed>),
    /// What the first of them needs of the disc, read on a thread.
    read: Kept<(MapKey, Deed), Result<(), String>>,
}

/// Something done to the level's sky that may have to read the disc first.
#[derive(Clone, Debug, PartialEq)]
pub enum Deed {
    /// Puts a piece in, and picks it.
    Add { new: New, goes: Goes },
    /// Puts a piece in the place of another.
    Swap { id: String, cut: GameCut },
    /// Takes a piece apart, and picks what it falls into.
    Split(String),
    Face { id: String, on: bool },
    /// Gives the level a sky of the disc in pieces, its own with neither.
    Take { map: Option<String>, path: Option<String> },
}

/// What a piece is made of, for [`App::sky_add_piece`].
#[derive(Clone, Debug, PartialEq)]
pub enum New {
    Game(GameCut),
    /// A mesh in the level's package.
    Own(String),
}

/// Where a new piece goes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Goes {
    /// Degrees round and up from the eye; as its own sky has it when not
    /// given.
    pub to: Option<[f32; 2]>,
    /// Units from the eye.
    pub far: Option<f32>,
    /// Its place in the order; the nearest when not given.
    pub order: Option<usize>,
    pub id: Option<String>,
}

/// Why nothing can be read.
pub const NO_DISC: &str = "Open your Halo 2 disc first: the pieces of a sky are cut from its levels";

impl App {
    /// The skies of the open disc. What was cut stays while other levels of
    /// it are opened.
    #[cfg(not(feature = "native"))]
    pub fn skies(&mut self) -> Option<Arc<Skies>> {
        let bytes = self.start.bytes.as_ref()?;
        let disc = self.start.discs;
        match &self.sky_scene.skies {
            Some(skies) if self.sky_scene.disc == disc => skies.follow(bytes),
            _ => {
                self.sky_scene.skies = Some(Arc::new(Skies::in_parts(bytes.clone())));
                self.sky_scene.disc = disc;
            }
        }
        self.sky_scene.skies.clone()
    }

    /// Does `what`, or has it wait for the disc: [`App::sky_waits_tick`] does
    /// it once the level it needs is read, and says what became of it.
    pub fn sky_do(&mut self, what: Deed) -> Result<(), String> {
        match self.sky_reads_for(&what).and_then(|()| self.sky_did(&what)) {
            Err(why) if is_reading(&why) => {
                let level = self.art_map();
                let (of, waiting) = &mut self.sky_scene.waiting;
                if *of != level {
                    (*of, *waiting) = (level, Vec::new());
                }
                if !waiting.contains(&what) {
                    waiting.push(what);
                }
                Ok(())
            }
            done => done,
        }
    }

    /// Reads what `what` needs of the disc, on a thread for a window that is
    /// drawn: it is [`super::art_reads::READING`] until that is in, and the
    /// deed after it finds all of it read.
    fn sky_reads_for(&mut self, what: &Deed) -> Result<(), String> {
        if !self.reads_kept_aside() {
            return Ok(());
        }
        // One that cannot be done says why itself.
        let Some(skies) = self.skies() else { return Ok(()) };
        let own = self.sky_and_files().ok();
        let hour = self.sky_hour();
        let what = match what {
            Deed::Take { map, path } => match self.sky_of(map.as_deref(), path.as_deref()) {
                Ok((map, path)) => Deed::Take { map: Some(map), path },
                Err(_) => return Ok(()),
            },
            what => what.clone(),
        };
        let key = (self.art_map(), what);
        let what = key.1.clone();
        let read = &mut self.sky_scene.read;
        let read_now = read.get(&key, true, || move || skies.read_for(&what, own.as_ref(), hour));
        match read_now.filter(|(of, _)| **of == key).map(|(_, done)| (**done).clone()) {
            Some(done) => done,
            None if read.stopped(&key) => Err("Reading the level it is from stopped".to_owned()),
            None => Err(READING.to_owned()),
        }
    }

    fn sky_did(&mut self, what: &Deed) -> Result<(), String> {
        use super::sky_list::Item;
        match what {
            Deed::Add { new, goes } => {
                let id = self.sky_add_piece(new.clone(), goes)?;
                self.sky_pick(vec![Item::Layer(id)]);
                self.sky_list.show = true;
            }
            Deed::Swap { id, cut } => self.sky_swap(id, cut)?,
            Deed::Split(id) => {
                let made = self.sky_split_piece(id)?;
                self.sky_pick(made.into_iter().map(Item::Layer).collect());
            }
            Deed::Face { id, on } => self.sky_face(id, *on)?,
            Deed::Take { map, path } => {
                for note in self.sky_take(map.as_deref(), path.as_deref())? {
                    self.info(note);
                }
            }
        }
        Ok(())
    }

    /// Whether something done to the sky waits for the disc.
    pub fn sky_waits(&self) -> bool {
        !self.sky_scene.waiting.1.is_empty() && self.sky_scene.waiting.0 == self.art_map()
    }

    /// Does what waited and can be done. One that is of no use any more says
    /// why.
    pub(super) fn sky_waits_tick(&mut self) {
        if self.sky_scene.waiting.1.is_empty() {
            return;
        }
        let waiting = std::mem::take(&mut self.sky_scene.waiting.1);
        if self.sky_scene.waiting.0 != self.art_map() {
            return;
        }
        for what in waiting {
            if let Err(why) = self.sky_do(what) {
                self.info(why);
            }
        }
        if self.sky_waits() {
            crate::perf::keep_drawing("a piece of the disc");
        }
    }

    /// The skies of the open disc.
    #[cfg(feature = "native")]
    pub fn skies(&mut self) -> Option<Arc<Skies>> {
        if self.sky_scene.skies.is_none() {
            let source = self.source.as_ref()?;
            self.sky_scene.skies = Some(Arc::new(Skies::new(super::new_map::reader(source))));
        }
        self.sky_scene.skies.clone()
    }

    /// Another disc was opened.
    #[cfg(feature = "native")]
    pub(super) fn forget_skies(&mut self) {
        self.sky_scene = State::default();
    }

    pub(super) fn need_skies(&mut self) -> Result<Arc<Skies>, String> {
        self.skies().ok_or_else(|| NO_DISC.to_owned())
    }

    /// The level's own sky, and the files it names.
    pub(super) fn sky_and_files(&self) -> Result<(Sky, Arc<built::Loaded>), String> {
        let sky = self.level_sky().ok_or(super::environment::level_sky::NONE)?.clone();
        Ok((sky, Arc::clone(self.pairing.environment.own.loaded())))
    }

    /// The sky `path` of `map` as a document: the open level's when neither
    /// is given, the map's first when the path is not.
    pub fn sky_open(&mut self, map: Option<&str>, path: Option<&str>) -> Result<Opened, String> {
        let skies = self.need_skies()?;
        let (map, path) = self.sky_of(map, path)?;
        skies.open(&map, path.as_deref()).map(|(opened, _)| opened)
    }

    /// The map, and the path when it is known, that [`App::sky_open`] opens.
    fn sky_of(&self, map: Option<&str>, path: Option<&str>) -> Result<(String, Option<String>), String> {
        let own = super::light_sets::map_of(self);
        let map = map.map(str::to_owned).or_else(|| own.clone()).ok_or("Open a level, or name one")?;
        let first = || {
            let own = own.as_deref() == Some(&*map);
            own.then(|| self.pairing.environment.own.sky_tags().first().cloned()).flatten()
        };
        let path = path.map(str::to_owned).or_else(first);
        Ok((map, path))
    }

    /// The pieces of the level's own sky at `hour`, the hour it stands at
    /// with none.
    pub fn sky_shown(&mut self, hour: Option<f32>) -> Result<Shown, String> {
        let (sky, loaded) = self.sky_and_files()?;
        let hour = hour.unwrap_or_else(|| sky.day.hour(0.0));
        Ok(self.need_skies()?.shown(&sky, &loaded.files, hour))
    }

    /// The level's own sky from `camera`, the pieces called `marked` washed
    /// over; and what is not in it, a line each.
    pub fn sky_picture(
        &mut self,
        camera: &Camera,
        [width, height]: [usize; 2],
        hour: Option<f32>,
        marked: &[String],
    ) -> Result<(Canvas, Vec<String>), String> {
        const MARK: [f32; 3] = [1.0, 0.62, 0.1];
        if !(1..=LARGEST).contains(&width) || !(1..=LARGEST).contains(&height) {
            return Err(format!("a picture has 1 to {LARGEST} pixels a side"));
        }
        let (sky, loaded) = self.sky_and_files()?;
        let hour = hour.unwrap_or_else(|| sky.day.hour(0.0));
        let paint = sky
            .drawn(hour, 0.0, loaded.pictures())
            .and_then(|now| now.panorama(PAINT_ROWS, true))
            .map_err(|e| e.to_string())?;
        let paint = Picture { width: paint.width() as u32, height: paint.height() as u32, rgba: paint.to_rgba8() };
        let mut canvas = Canvas::new(width, height, [0.0; 3]);
        canvas.backdrop(camera, |way| draw::towards(&paint, way));
        if sky.pieces().next().is_none() {
            return Ok((canvas, Vec::new()));
        }
        let Shown { scene, paints, .. } = self.need_skies()?.shown(&sky, &loaded.files, hour);
        canvas.scene(camera, &scene, &paints);
        for piece in scene.pieces.iter().filter(|p| marked.contains(&p.id)) {
            canvas.mark(camera, &piece.shape, MARK, 0.35);
        }
        Ok((canvas, said_of(&scene)))
    }

    /// The pieces a click at `at` in such a picture would pick, the nearest
    /// first, each with how far off it is there.
    pub fn sky_hits(
        &mut self,
        camera: &Camera,
        size: [usize; 2],
        at: [f32; 2],
        hour: Option<f32>,
    ) -> Result<Vec<(String, f32)>, String> {
        let Shown { scene, paints, .. } = self.sky_shown(hour)?;
        let hits = scene.hits_from(camera.eye, &paints, camera.way(at, size));
        Ok(hits.into_iter().map(|(i, far)| (scene.pieces[i].id.clone(), far)).collect())
    }

    /// Puts a piece in the level's own sky, one step of Undo. Answers its id.
    pub fn sky_add_piece(&mut self, new: New, goes: &Goes) -> Result<String, String> {
        let (sky, _) = self.sky_and_files()?;
        let (mut piece, name) = match new {
            New::Game(cut) => {
                let name = cut.shader.rsplit('\\').next().unwrap_or_default().to_owned();
                (self.need_skies()?.at_home(&cut)?, name)
            }
            New::Own(mesh) => (edit::own(&mesh), mesh),
        };
        if goes.to.is_some() || goes.far.is_some() {
            let there = piece.at.each_ref().map(|n| n.at(0.0));
            // The whole sky is turned after its pieces are put.
            let to = goes.to.map_or_else(|| sky_edit::angles(there), |[round, up]| [round - sky.turn, up]);
            piece = edit::seen_at(piece, to, goes.far);
        }
        let id = goes.id.clone().unwrap_or_else(|| sky.free_id(&name));
        if sky.layer(&id).is_some() {
            return Err(format!("the sky has a {id} already"));
        }
        let layer = Layer::new(id.clone(), Kind::Piece(piece));
        self.level_sky_edit(&Op::PutLayer { layer, at: goes.order })?;
        Ok(id)
    }

    /// Makes the piece `id` one piece for each of its separate bits, one step
    /// of Undo. Answers their ids.
    pub fn sky_split_piece(&mut self, id: &str) -> Result<Vec<String>, String> {
        let (sky, _) = self.sky_and_files()?;
        let ops = self.need_skies()?.split(&sky, id)?;
        self.level_sky_edit_all(&ops)?;
        let put = |op: &Op| if let Op::PutLayer { layer, .. } = op { Some(layer.id.clone()) } else { None };
        Ok(ops.iter().filter_map(put).collect())
    }

    /// What a build makes of the level's own sky.
    pub fn sky_check(&mut self) -> Result<Checked, String> {
        let (sky, loaded) = self.sky_and_files()?;
        let mut out = self.need_skies()?.check(&sky, &loaded, sky.day.hour(0.0))?;
        out.notes.extend(loaded.missing.iter().cloned());
        Ok(out)
    }

    /// Puts the mesh `from` (`.glb`) in the package, for a piece to name.
    /// Answers the name.
    #[cfg(feature = "native")]
    pub fn sky_add_mesh(&mut self, from: &Path) -> Result<String, String> {
        let said = |e: &dyn std::fmt::Display| format!("{}: {e}", from.display());
        let bytes = std::fs::read(from).map_err(|e| said(&e))?;
        if content::disc_mark::holds(&bytes) {
            let why = "it is geometry of the disc. Take the piece from the Library: it goes in by its name";
            return Err(said(&why));
        }
        structure_import::sky::piece(&bytes).map_err(|e| said(&e))?;
        super::environment::level_sky::keep_file(self, from, "glb", &bytes)
    }
}

/// The names of `sky`'s own files, each with where it is in `sources`.
pub(super) fn own_files(sources: &Path, sky: &Sky) -> Result<Vec<PathBuf>, String> {
    let at = |(name, ending): (String, &str)| {
        let at = if ending == "glb" { built::mesh_file(sources, &name) } else { built::picture_file(sources, &name) };
        at.map_err(|e| e.to_string())
    };
    skybox::files::named(sky).into_iter().map(at).collect()
}

#[cfg(test)]
#[path = "sky_scene_tests.rs"]
mod tests;
