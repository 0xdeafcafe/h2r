//! The sky and the water a level has of its own
//! (docs/apps/studio/water-and-sky.md): where the two documents are kept, when
//! they are written, and what Studio's picture and the game get of them.
//!
//! ```text
//!  a pane, level_sky.*, level_water.* ─> level_sky, level_water ─> Kept
//!                                                                    │
//!   sources/<map>/sky.json, water.json <── written ──────────────────┤
//!   what the map wears in Studio (level_inputs) <── a thread ────────┤
//!   water/<map>-document.water.yaml, for the game <── when still ────┘
//! ```
//!
//! A map made here is opened as a package of its own and has its documents in
//! it, where a build looks for them (`starter_map::sky`). Another level's are
//! in the package edits go to, as its placed water is.
//!
//! The mist of a map made here (`starter_map::fog`) is changed as any level's
//! is, in its session ([`crate::app::level_fog`]), and written here as it goes.
//! So is every level's in the browser, which has no Save for it: there it is
//! the fog document `h2studio` saves, in the package edits go to
//! ([`keep_mist`]), beside the level's clouds with depth ([`level_clouds`]).
//!
//! What the level has of a mood (`app::mood`) is a document beside them, which
//! nothing is drawn from.

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use content::fog_doc::{self, FogDoc, LevelFog};
use content::package::{Item, Kind, Maps};
use ground_edit::Ground;
use hostfs::{self as fs, PathExt};
use level_packs::water_authored::Placed;
use level_picture::dress::{Dressing, Falls};
use sky_clouds::SkyClouds;
use sky_edit::{Sky, Veils};
use timeline::host_clock::Instant;
use water_edit::Waters;

use super::super::environment_undo::MERGE;
use super::super::mood::{self, Held};
use super::super::package_doc;
use super::{level_clouds, level_look, level_sky, level_water};
use crate::app::{App, light_sets, sky_scene};
use crate::viewport::water_picture;
use crate::viewport::worn::Worn;

/// How long a document is left alone before it is drawn finely and the game
/// gets it.
const STILL: Duration = Duration::from_millis(300);

/// The package a level's documents are in.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Home {
    /// The map package that is open, by its folder.
    Map(String),
    /// The package edits go to.
    Edits(String),
}

/// The levels whose water the game has an older copy of, though they were
/// closed.
#[derive(Debug, Default)]
pub struct Owed(Vec<Debt>);

/// One of them.
#[derive(Debug)]
struct Debt {
    key: Key,
    /// Its water's file, which a thread makes, and the package it goes to.
    /// `None` for one that is given when the level has been open for long
    /// enough to draw it.
    comes: Option<(String, mpsc::Receiver<Result<String, String>>)>,
}

impl Owed {
    /// In place of what was owed of the level before; with nothing `edited`
    /// since, what is being made of that is still what the game lacks.
    fn add(&mut self, debt: Debt, edited: bool) {
        if !edited && debt.comes.is_none() && self.has(&debt.key) {
            return;
        }
        self.paid(&debt.key);
        self.0.push(debt);
    }

    fn has(&self, key: &Key) -> bool {
        self.0.iter().any(|debt| debt.key == *key)
    }

    fn paid(&mut self, key: &Key) {
        self.0.retain(|debt| debt.key != *key);
    }

    /// The first that is ready.
    fn ready(&mut self) -> Option<(Key, String, Result<String, String>)> {
        for (n, debt) in self.0.iter().enumerate() {
            let Some((_, rx)) = &debt.comes else { continue };
            let done = match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => continue,
                Err(mpsc::TryRecvError::Disconnected) => Err("drawing it stopped".into()),
                Ok(done) => done,
            };
            let Debt { key, comes } = self.0.remove(n);
            return comes.map(|(package, _)| (key, package, done));
        }
        None
    }

    fn waits(&self) -> bool {
        self.0.iter().any(|debt| debt.comes.is_some())
    }
}

/// Whose documents are held.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Key {
    map: String,
    home: Home,
}

impl Key {
    /// Where the documents are; `None` while their package is not there.
    fn sources(&self, data: &Path) -> Option<PathBuf> {
        match &self.home {
            Home::Map(name) => Some(content::store::maps_dir(data).join(name).join("sources").join(name)),
            Home::Edits(id) => Some(package_doc::local_dir(data, id).ok()?.join("sources").join(&self.map)),
        }
    }

    /// [`Self::sources`] to write to: the first edit makes Unsorted.
    fn sources_made(&self, data: &Path) -> Result<PathBuf, String> {
        if let Home::Edits(id) = &self.home {
            package_doc::package_dir(data, id)?;
        }
        self.sources(data).ok_or_else(|| "the package of this level's sky and water is gone".to_owned())
    }
}

/// One document, and how far it is written.
#[derive(Debug)]
pub(super) struct Kept<T> {
    pub doc: Option<T>,
    /// Why its file did not read. Nothing is written over such a file.
    pub unread: Option<String>,
    /// Goes up with every change: what is made of it is made again.
    pub rev: u64,
    edited: Option<Instant>,
    unwritten: bool,
}

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Kept { doc: None, unread: None, rev: 0, edited: None, unwritten: false }
    }
}

impl<T> Kept<T> {
    pub(super) fn read(read: Result<Option<T>, String>) -> Self {
        match read {
            Ok(doc) => Kept { doc, ..Kept::default() },
            Err(why) => Kept { unread: Some(why), ..Kept::default() },
        }
    }

    pub fn put(&mut self, doc: Option<T>) {
        self.doc = doc;
        self.touch();
    }

    /// It is to be written and drawn again.
    pub fn touch(&mut self) {
        self.edited = Some(Instant::now());
        self.unwritten = true;
        self.rev += 1;
    }

    /// Nothing changed it for so long.
    fn rests(&self, now: Instant, long: Duration) -> bool {
        self.edited.is_none_or(|at| now.saturating_duration_since(at) >= long)
    }

    /// The last change is in no file yet.
    pub fn waits(&self) -> bool {
        self.unwritten
    }

    /// The document, or why it cannot be changed.
    pub fn open(&self) -> Result<Option<&T>, String> {
        match &self.unread {
            Some(why) => Err(format!("{why}. Mend the file or take it away, then open the level again")),
            None => Ok(self.doc.as_ref()),
        }
    }
}

/// Which ground it is: the sheet's revision, where and how high it was laid,
/// and its blocks. One laid in place of another counts from the start again.
type Lay = (u64, [i32; 2], u32, [usize; 2]);

/// What a picture was made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Of {
    /// The document's revision, and the water's ground's or how many levels
    /// came in for the sky's pieces.
    pub rev: [u64; 2],
    /// As the map is built, not as it is shown under a drag.
    pub fine: bool,
}

/// Something made on a thread of its own, one at a time: what changes while
/// one is made is in the next. The page has no threads, and makes it in the
/// frame that asks.
#[derive(Debug)]
pub(super) struct Bake<T> {
    pub made: Option<T>,
    /// What was last tried, whether or not it came to anything.
    of: Option<Of>,
    out: Option<(Of, mpsc::Receiver<Result<T, String>>)>,
    pub failed: Option<String>,
}

impl<T> Default for Bake<T> {
    fn default() -> Self {
        Bake { made: None, of: None, out: None, failed: None }
    }
}

impl<T: Send + 'static> Bake<T> {
    /// Takes what is ready. Answers whether anything is.
    pub(super) fn poll(&mut self) -> bool {
        let Some((of, rx)) = &self.out else { return false };
        let done = match rx.try_recv() {
            Ok(done) => done,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => Err("drawing it stopped".into()),
        };
        (self.of, self.out) = (Some(*of), None);
        match done {
            Ok(made) => (self.made, self.failed) = (Some(made), None),
            // The last one that could be drawn stays.
            Err(why) => self.failed = Some(why),
        }
        true
    }

    /// One is being made.
    pub(super) fn busy(&self) -> bool {
        self.out.is_some()
    }

    pub(super) fn wants(&self, of: Of) -> bool {
        self.out.is_none() && self.of != Some(of)
    }

    pub(super) fn start(&mut self, of: Of, work: impl FnOnce() -> Result<T, String> + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        let make = move || {
            let _ = tx.send(work());
        };
        #[cfg(feature = "native")]
        std::thread::spawn(make);
        #[cfg(not(feature = "native"))]
        make();
        self.out = Some((of, rx));
    }

    /// Whether there was anything to clear.
    fn clear(&mut self) -> bool {
        let had = self.made.is_some();
        *self = Bake::default();
        had
    }
}

/// The open level's documents, and what is made of them.
#[derive(Debug, Default)]
pub struct Own {
    key: Option<Key>,
    pub(super) sky: Kept<Sky>,
    pub(super) water: Kept<Waters>,
    mood: Kept<Held>,
    /// The mist that is written as it goes, as the session last had it.
    mist: Kept<FogDoc>,
    /// The mist in its built map.
    mist_built: Option<LevelFog>,
    /// The clouds with depth the page keeps for the level ([`level_clouds`]).
    pub(super) clouds: Kept<SkyClouds>,
    /// What they are put back to.
    pub(super) clouds_were: Option<SkyClouds>,
    /// The clouds the game has in the level itself, which are shown in place
    /// of those.
    pub(super) clouds_given: Option<SkyClouds>,
    /// They stand in for clouds its sky has painted.
    pub(super) clouds_in_the_painting: bool,
    /// The files the sky names.
    pub(super) loaded: Arc<starter_map::sky::Loaded>,
    /// The sky tags of a level of the disc, by path, the one it opens under
    /// first; none of a map made here.
    sky_tags: Vec<String>,
    /// How strong the light of the first of them is.
    pub(super) tag_power: f32,
    /// The package has the sky as an item, so the game puts it in the level.
    pub(super) given: bool,
    /// The map is one made here, which a build puts under its own sky.
    pub(super) made: Option<level_sky::Made>,
    pub(super) sky_drawn: Bake<level_sky::Drawn>,
    pub(super) water_drawn: Bake<level_water::Drawn>,
    /// How many dry places a map is given ([`super::level_roofs`]).
    pub(super) roofs: Bake<usize>,
    /// The ready-made look that is pointed at.
    pub(super) tried: Option<level_look::Tried>,
    ground: Option<(Lay, Arc<Ground>)>,
    /// Goes up with every other ground.
    grounds: u64,
    dressing: Worn,
    /// The placed rectangles `dressing` has in it.
    placed: Vec<Placed>,
    /// The revisions of the last failed autosave. A later edit or an
    /// explicit save can try again.
    failed_write: Option<[u64; 5]>,
    /// The game's own copy of the water is older than what is drawn.
    to_game: bool,
    /// Why the last write went wrong.
    problem: Option<String>,
    /// The World screen's Sky or Water pane is in front, so Undo is theirs.
    pub in_front: bool,
}

impl Own {
    /// The game has the document's sky over the level's water, which then
    /// mirrors it: a disc level has its own, until the document's is given to
    /// it.
    fn mirrors(&self, key: &Key) -> bool {
        self.given || matches!(key.home, Home::Map(_))
    }

    /// The map whose documents these are.
    pub(super) fn map(&self) -> Option<&str> {
        self.key.as_ref().map(|key| key.map.as_str())
    }

    /// What it keeps of a mood.
    pub(super) fn mood(&self) -> Option<&Held> {
        self.mood.doc.as_ref()
    }

    /// What the map wears in Studio's picture.
    pub(crate) fn dressing(&self) -> Worn {
        self.dressing.clone()
    }

    /// The air a build gives a map made here from its sky.
    pub(in crate::app) fn built_air(&self) -> Option<&Veils> {
        self.sky_drawn.made.as_ref()?.air.as_ref()
    }

    /// The level's own map, which a build puts under its own sky.
    pub fn made_here(&self) -> bool {
        self.made.is_some()
    }

    /// The level's mist is written as it goes: a map's made here, and in the
    /// browser every level's.
    fn keeps_mist(&self) -> bool {
        cfg!(not(feature = "native")) || self.made_here()
    }

    /// Why the mist the page keeps for the level is not shown.
    #[cfg(not(feature = "native"))]
    pub(in crate::app) fn mist_unread(&self) -> Option<&str> {
        self.mist.unread.as_deref()
    }

    pub(in crate::app) fn loaded(&self) -> &Arc<starter_map::sky::Loaded> {
        &self.loaded
    }

    /// The mist in the built map of a map made here.
    pub(in crate::app) fn built_mist(&self) -> Option<&LevelFog> {
        self.mist_built.as_ref()
    }

    /// The sky tags of a level of the disc, by path, the one it opens under
    /// first.
    pub fn sky_tags(&self) -> &[String] {
        &self.sky_tags
    }

    #[cfg(test)]
    pub(in crate::app) fn has_a_sky_tag(&mut self) {
        self.sky_tags = vec![r"sky\test\test".into()];
    }

    /// The sky's light is in the level's own sky tag once the game has it.
    pub(super) fn tag_has_light(&self) -> bool {
        self.made.is_none() && self.tag_power > 0.0
    }

    /// Goes up with every change of the documents, and never down while a
    /// level is open.
    pub(crate) fn rev(&self) -> u64 {
        self.sky.rev + self.water.rev
    }

    /// A change of one of the documents is in no file yet.
    fn unwritten(&self) -> bool {
        self.sky.unwritten || self.water.unwritten || self.mood.unwritten || self.mist.unwritten || self.clouds.unwritten
    }

    fn write_revisions(&self) -> [u64; 5] {
        [self.sky.rev, self.water.rev, self.mood.rev, self.mist.rev, self.clouds.rev]
    }

    pub(super) fn autosave_pending(&self) -> bool {
        self.unwritten() && self.failed_write != Some(self.write_revisions())
    }

    /// Something of the documents is still being drawn.
    pub fn drawing(&self) -> bool {
        self.sky_drawn.out.is_some() || self.water_drawn.out.is_some()
    }

    /// What could not be written or drawn.
    pub fn problem(&self) -> Option<&str> {
        [&self.problem, &self.sky_drawn.failed, &self.water_drawn.failed].into_iter().find_map(|p| p.as_deref())
    }

    pub(super) fn sky_moved(&mut self) {
        // The water mirrors it, and has its light. Its own water may not be
        // drawn yet, just after the level opened.
        self.to_game = true;
    }

    pub(super) fn water_moved(&mut self) {
        self.to_game = true;
    }
}

/// The folder of the level's documents, made when it is not there.
pub(super) fn folder(app: &mut App) -> Result<PathBuf, String> {
    follow(app)?;
    let key = app.pairing.environment.own.key.clone().ok_or(NO_LEVEL)?;
    key.sources_made(&app.data_root())
}

/// Why nothing can be done with no level.
const NO_LEVEL: &str = "Open a level first: its sky and its water are its own";

/// What the open level keeps of a mood.
pub(in crate::app) fn mood(app: &App) -> Option<&Held> {
    let own = &app.pairing.environment.own;
    own.mood.doc.as_ref().filter(|_| own.key == open_key(app))
}

/// Why the open level can be given no mood: what it keeps of one did not read.
pub(in crate::app) fn mood_unread(app: &App) -> Option<String> {
    let own = &app.pairing.environment.own;
    own.mood.open().err().filter(|_| own.key == open_key(app))
}

/// Has the open level keep `held`, or no file when there is nothing in it.
pub(in crate::app) fn keep_mood(app: &mut App, held: Held) -> Result<(), String> {
    follow(app)?;
    let own = &mut app.pairing.environment.own;
    own.mood.open()?;
    own.mood.put(Some(held).filter(|held| !held.is_empty()));
    Ok(())
}

/// The documents are the open level's: read again when another opens, or when
/// the package edits go to is another. What was not written yet is written
/// where it came from.
pub(in crate::app) fn follow(app: &mut App) -> Result<(), String> {
    let key = open_key(app);
    if app.pairing.environment.own.key == key {
        return if key.is_some() { Ok(()) } else { Err(NO_LEVEL.to_owned()) };
    }
    flush(app);
    leave(app);
    let environment = &mut app.pairing.environment;
    let in_front = environment.own.in_front;
    environment.history.forget_level_docs();
    let to_game = key.as_ref().is_some_and(|key| environment.owed.has(key));
    environment.own = Own { in_front, key: key.clone(), to_game, ..Own::default() };
    let Some(key) = key else { return Err(NO_LEVEL.to_owned()) };
    // The light the sky sets goes over what is saved for this map.
    super::ensure(app)?;
    let sources = key.sources(&app.data_root());
    #[cfg(not(feature = "native"))]
    let unread = lay_kept_mist(app, &key).err();
    let (tags, power) = match key.home {
        Home::Map(_) => Default::default(),
        Home::Edits(_) => tagged(app),
    };
    let own = &mut app.pairing.environment.own;
    (own.sky_tags, own.tag_power) = (tags, power);
    if let Some(sources) = &sources {
        own.sky = Kept::read(starter_map::sky::read(sources).map_err(|e| e.to_string()));
        own.water = Kept::read(level_water::read(sources));
        own.mood = Kept::read(mood::read(sources));
        own.given = own.sky.doc.is_some() && !own.sky_tags.is_empty();
        if let Home::Map(name) = &key.home {
            own.made = level_sky::Made::of(sources, name);
        }
        own.mist_built = own.made.as_ref().and_then(|_| starter_map::fog::read_built(sources));
    }
    mist_opened(app);
    #[cfg(not(feature = "native"))]
    if let Some(why) = unread {
        app.error(format!("{}: the fog kept for it is not shown ({why}). It is left as it is", key.map));
        app.pairing.environment.own.mist.unread = Some(why);
    }
    #[cfg(not(feature = "native"))]
    // A map made here has its clouds in its sky.
    if let Home::Edits(package) = &key.home {
        level_clouds::opened(app, package, &key.map);
    }
    level_sky::opened(app, sources.as_deref(), &key.map);
    Ok(())
}

/// Whose documents the open level's are; `None` with none open.
/// Notes what the game has not got yet of the level whose documents these are.
fn leave(app: &mut App) {
    if let Some(debt) = debt(app) {
        let environment = &mut app.pairing.environment;
        let edited = environment.own.sky.rev + environment.own.water.rev > 0;
        environment.owed.add(debt, edited);
    }
}

/// What the game is owed of the level that is left: its water, drawn to the
/// end on a thread of its own.
fn debt(app: &App) -> Option<Debt> {
    let own = &app.pairing.environment.own;
    let key = own.key.clone().filter(|_| own.to_game)?;
    let sky = own.sky.doc.clone().filter(|_| own.mirrors(&key));
    // The page has no threads. The ground of a level that was only just
    // opened is not read yet, nor are the levels a sky has pieces of.
    let grounded = key.sources(&app.data_root()).is_some_and(|dir| dir.join(ground_edit::recipe::FILE).is_file());
    let whole = own.ground.is_some() == grounded && sky.as_ref().is_none_or(|sky| sky.pieces().next().is_none());
    if cfg!(not(feature = "native")) || !whole {
        return Some(Debt { key, comes: None });
    }
    let package = match &key.home {
        Home::Edits(package) => package.clone(),
        Home::Map(_) => app.patch_package(None),
    };
    let (waters, loaded, eye) = (own.water.doc.clone(), Arc::clone(&own.loaded), own.made.as_ref().map(|m| m.eye));
    let ground = own.ground.as_ref().map(|(_, ground)| Arc::clone(ground));
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let draw = || {
            let wet = waters.as_ref().is_some_and(|w| !w.bodies.is_empty()) || ground.as_ref().is_some_and(|g| g.water().is_some());
            if !wet {
                return Ok(String::new());
            }
            let sky = sky.map(|sky| level_sky::draw(&sky, &loaded, eye, None, true)).transpose()?;
            let water = level_water::draw(&waters.unwrap_or_default(), ground, true)?;
            water_text(sky.as_ref(), Some(&water))
        };
        let _ = tx.send(draw());
    });
    Some(Debt { key, comes: Some((package, rx)) })
}

fn open_key(app: &App) -> Option<Key> {
    let map = light_sets::map_of(app).filter(|_| app.session.is_open())?;
    let home = match app.opened_package() {
        Some(name) => Home::Map(name.to_owned()),
        #[cfg(feature = "native")]
        None => Home::Edits(app.write_target_name()),
        #[cfg(not(feature = "native"))]
        None => Home::Edits(app.patch_package(None)),
    };
    Some(Key { map, home })
}

/// The package that has the sky or the clouds with depth of the open level, one
/// of the disc, and the level's name: its build puts them in the level. `None`
/// when the level has neither, or it is a map made here.
#[cfg(not(feature = "native"))]
pub(in crate::app) fn sky_home(app: &App) -> Option<(&str, &str)> {
    let own = &app.pairing.environment.own;
    let Some(Key { map, home: Home::Edits(package) }) = &own.key else { return None };
    let sky = own.sky.doc.is_some() && !own.sky_tags.is_empty() && (own.given || own.sky.waits());
    (sky || own.clouds.doc.is_some()).then_some((package.as_str(), map.as_str()))
}

/// Whether a change of the documents is in no file yet.
#[cfg(not(feature = "native"))]
pub(in crate::app) fn waits(app: &App) -> bool {
    app.pairing.environment.own.unwritten()
}

/// Where the map made here that is open keeps its documents; `None` for any
/// other level.
pub(in crate::app) fn made_sources(app: &App) -> Option<PathBuf> {
    let key = open_key(app)?;
    let Home::Map(name) = &key.home else { return None };
    let sources = key.sources(&app.data_root())?;
    level_sky::Made::of(&sources, name).map(|_| sources)
}

/// Whether the level that is open is a map made here: as it was read, or by its
/// files while it was not yet.
pub(in crate::app) fn is_made_here(app: &App) -> bool {
    let own = &app.pairing.environment.own;
    if own.key.is_some() && own.key == open_key(app) { own.made_here() } else { made_sources(app).is_some() }
}

/// The session's mist is as its file has it.
pub(in crate::app) fn mist_opened(app: &mut App) {
    let doc = app.session.fog_doc().ok().flatten();
    app.pairing.environment.own.mist = Kept { doc, ..Kept::default() };
}

/// Lays the fog the page keeps for the level just opened over it: a map made
/// here has it among its sources, as its build read it. Mist it has already stays: the files of the last visit came after it was laid.
#[cfg(not(feature = "native"))]
fn lay_kept_mist(app: &mut App, key: &Key) -> Result<(), String> {
    if app.session.fog().is_none_or(|fog| !fog.is_empty()) {
        return Ok(());
    }
    let package = match &key.home {
        Home::Edits(package) => package,
        Home::Map(_) => {
            let Some(sources) = made_sources(app) else { return Ok(()) };
            let Some(doc) = FogDoc::made_here(&sources)? else { return Ok(()) };
            return app.session.open_fog(&doc).map_err(|e| e.to_string());
        }
    };
    let Some(doc) = kept_mist(&app.data_root(), package, &key.map)? else { return Ok(()) };
    app.session.open_fog(&doc).map_err(|e| e.to_string())?;
    let home = app.package_name(package);
    app.info(format!("{}: with the fog this browser keeps for it, in {home}", key.map));
    Ok(())
}

/// The fog document `package` has for the disc's level `map`.
#[cfg(any(test, not(feature = "native")))]
fn kept_mist(data: &Path, package: &str, map: &str) -> Result<Option<FogDoc>, String> {
    if package_doc::local_dir(data, package).is_err() {
        // The first edit makes it.
        return Ok(None);
    }
    let text = package_doc::item_file(data, package, Kind::Fog, &fog_doc::file(map)).map_err(|e| e.to_string())?;
    text.map(|text| FogDoc::parse(&text)).transpose()
}

/// Has `package` keep `doc` for the disc's level `map`, as a save of
/// `h2studio` does (`App::save_fog`), or keep none.
fn keep_mist(data: &Path, package: &str, map: &str, doc: Option<&FogDoc>) -> Result<(), String> {
    let text = doc.map(FogDoc::to_toml).transpose()?.unwrap_or_default();
    let maps = Maps::Names(vec![map.to_owned()]);
    let put = package_doc::put_item_file(data, package, Kind::Fog, &fog_doc::file(map), maps, &text);
    put.map(drop).map_err(|e| e.to_string())
}

/// Notes what the session did with mist that is written as it goes, an edit
/// or an Undo.
fn note_mist(app: &mut App) {
    let own = &app.pairing.environment.own;
    if !own.keeps_mist() || own.mist.unread.is_some() || own.key != open_key(app) {
        return;
    }
    let Some(now) = app.session.fog() else { return };
    if own.mist.doc.as_ref().map_or_else(|| now.is_empty(), |was| was.fog == *now) {
        return;
    }
    match app.session.fog_doc() {
        Ok(doc) => app.pairing.environment.own.mist.put(doc),
        Err(why) => app.pairing.environment.own.problem = Some(why.to_string()),
    }
}

/// The package that has the level's sky, clouds, water and fog, where any of
/// them is there and a copy of the map has none of it.
#[cfg(not(feature = "native"))]
pub(crate) fn kept_in(app: &App) -> Option<&str> {
    let own = &app.pairing.environment.own;
    let Home::Edits(package) = &own.key.as_ref()?.home else { return None };
    let any = own.sky.doc.is_some() || own.water.doc.is_some() || own.mist.doc.is_some() || own.clouds.doc.is_some();
    any.then_some(package)
}

/// The sky tags the open level has, and how strong the light of the first is.
fn tagged(app: &mut App) -> (Vec<String>, f32) {
    app.sync_tags();
    let named = |id| app.tags.tag(id).map(|t| t.name.clone());
    let tags = crate::ui::sky::sky_tags(&app.tags).into_iter().filter_map(named).collect();
    let sun = crate::ui::sky::live_atmosphere(&app.tags).and_then(|a| a.sun);
    (tags, sun.map_or(0.0, |s| s.power))
}

/// The next frame reads the documents again: a build wrote what the map wears.
pub(crate) fn read_again(app: &mut App) {
    flush(app);
    leave(app);
    app.pairing.environment.own.key = None;
}

/// Writes what is not written yet: before a build, a save, and another level.
pub(crate) fn flush(app: &mut App) {
    if let Err(why) = flush_for_build(app) {
        app.error(format!("The level's sky, clouds, water and mist: {why}"));
    }
}

/// A build needs the current documents on disk before it reads them.
pub(crate) fn flush_for_build(app: &mut App) -> Result<(), String> {
    note_mist(app);
    write(app).inspect_err(|why| {
        let own = &mut app.pairing.environment.own;
        own.problem = Some(why.clone());
        own.failed_write = Some(own.write_revisions());
    })
}

fn write(app: &mut App) -> Result<(), String> {
    let data = app.data_root();
    let still_open = app.pairing.environment.own.key == open_key(app);
    let own = &mut app.pairing.environment.own;
    if !own.unwritten() {
        return Ok(());
    }
    let key = own.key.clone().ok_or(NO_LEVEL)?;
    let sources = key.sources_made(&data)?;
    // Before the sky, which can be refused.
    if own.mood.unwritten {
        write_doc(&sources.join(mood::FILE), own.mood.doc.as_ref())?;
        level_sky::keep_picture(app)?;
        app.pairing.environment.own.mood.unwritten = false;
    }
    let own = &mut app.pairing.environment.own;
    if own.water.unwritten {
        write_doc(&sources.join(level_water::FILE), own.water.doc.as_ref())?;
        own.water.unwritten = false;
    }
    if own.clouds.unwritten {
        if let Home::Edits(package) = &key.home {
            level_clouds::keep(&data, package, &key.map, own.clouds.doc.as_ref())?;
            app.package_sets.changed();
        }
        own.clouds.unwritten = false;
    }
    if own.mist.unwritten {
        match &key.home {
            Home::Map(_) => starter_map::fog::write(&sources, own.mist.doc.as_ref()).map_err(|e| e.to_string())?,
            Home::Edits(package) => {
                keep_mist(&data, package, &key.map, own.mist.doc.as_ref())?;
                app.package_sets.changed();
            }
        }
        own.mist.unwritten = false;
        if still_open {
            app.session.mark_fog_saved();
        }
    }
    if own.sky.unwritten {
        let Key { map, home } = key;
        let at = sources.join(starter_map::sky::FILE);
        let given = match home {
            Home::Edits(package) if !own.sky_tags.is_empty() => {
                let had = own.given;
                let given = give_level(&data, &package, &map, &sources, own);
                // The water mirrors it from here on, or no more.
                own.to_game |= own.given != had;
                app.packages_changed();
                given
            }
            _ => write_doc(&at, own.sky.doc.as_ref()),
        };
        given?;
        level_sky::keep_light(app, &map)?;
        app.pairing.environment.own.sky.unwritten = false;
    }
    let own = &mut app.pairing.environment.own;
    own.problem = None;
    own.failed_write = None;
    Ok(())
}

/// Writes the sky of a level of the disc, and has the package say that the
/// game is to put it in the level: an item of kind `skybox` with the sky's own
/// files. A package that names a file it lacks is none, so the item is there
/// for no longer than all of its files are.
fn give_level(data: &Path, package: &str, map: &str, sources: &Path, own: &mut Own) -> Result<(), String> {
    let folder = format!("sources/{map}");
    let (at, source) = (sources.join(starter_map::sky::FILE), format!("{folder}/{}", starter_map::sky::FILE));
    let item = |item| package_doc::keep_item(data, package, Kind::Skybox, &source, item).map_err(|e| e.to_string());
    own.given = false;
    let Some(sky) = &own.sky.doc else {
        // Before the file it names goes, and again to lock what is left.
        item(None)?;
        write_doc::<Sky>(&at, None)?;
        return item(None).map(drop);
    };
    let files = sky_scene::own_files(sources, sky)?;
    let lacks = files.iter().find(|f| !f.fs_is_file()).and_then(|f| f.file_name());
    if let Some(name) = lacks {
        let why = format!("The game does not have this sky: its package lacks {}", name.to_string_lossy());
        item(None)?;
        write_doc(&at, Some(sky))?;
        item(None)?;
        return Err(why);
    }
    write_doc(&at, Some(sky))?;
    let named = |f: &PathBuf| {
        f.strip_prefix(sources).ok().map(|f| format!("{folder}/{}", hostfs::slash_path(f)))
    };
    // A level with one sky needs no name for it.
    let tag = own.sky_tags.first().filter(|_| own.sky_tags.len() > 1).map(|path| format!("sky :{path}"));
    item(Some(Item {
        kind: Kind::Skybox,
        source: Some(source.clone()),
        inputs: files.iter().filter_map(named).collect(),
        tag,
        maps: Maps::Names(vec![map.to_owned()]),
        replaces: None,
        was: None,
        like: None,
        preset: None,
    }))?;
    own.given = true;
    Ok(())
}

/// `doc` in the file `at`, or no such file.
fn write_doc<T: serde::Serialize>(at: &Path, doc: Option<&T>) -> Result<(), String> {
    let done = match doc {
        Some(doc) => serde_json::to_vec_pretty(doc)
            .map_err(std::io::Error::other)
            .and_then(|text| content::store::write_atomic(at, &text)),
        None => match fs::remove_file(at) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
    };
    done.map_err(|e| format!("{}: {e}", at.display()))
}

/// Each frame: a drag's last state is written, what the map wears is drawn
/// again when anything of it changed, and the game gets the water once it
/// rests.
pub(crate) fn tick(app: &mut App, now: Instant) {
    let open = follow(app).is_ok();
    pay(app);
    if !open {
        return;
    }
    note_mist(app);
    let own = &app.pairing.environment.own;
    let rests = own.sky.rests(now, MERGE) && own.water.rests(now, MERGE) && own.mood.rests(now, MERGE) && own.mist.rests(now, MERGE) && own.clouds.rests(now, MERGE);
    if own.autosave_pending() && rests {
        flush(app);
    }
    follow_ground(app);
    // A level that no build puts under a sky of its own: the page's picture
    // takes the fog where one looks.
    #[cfg(not(feature = "native"))]
    let seen = Some(app.session.camera().target);
    #[cfg(feature = "native")]
    let seen = None;
    let pieces = app.pairing.environment.own.sky.doc.as_ref().is_some_and(|s| s.pieces().next().is_some());
    let skies = if pieces { app.skies() } else { None };
    app.sky_waits_tick();
    app.mood_give_tick();
    let tags = content::store::tags_root(&app.data_root());
    let looks = level_look::follow(app, seen, skies.clone());
    let own = &app.pairing.environment.own;
    // Asking on is what brings a piece's level in.
    if let (Some(skies), Some(sky), Some(drawn)) = (&skies, &own.sky.doc, &own.sky_drawn.made)
        && !drawn.reading.is_empty()
    {
        skies.shown(sky, &own.loaded.files, sky.day.hour(0.0));
    }
    let landed = skies.as_ref().map_or(0, |skies| skies.landed());
    let own = &mut app.pairing.environment.own;
    let mut new = looks | own.sky_drawn.poll() | own.water_drawn.poll();
    let sky_rests = own.sky.rests(now, STILL);
    let water_rests = own.water.rests(now, STILL);

    if let Some(sky) = &own.sky.doc {
        let of = Of { rev: [own.sky.rev, landed], fine: sky_rests };
        if own.sky_drawn.wants(of) {
            let (sky, loaded, eye) = (sky.clone(), Arc::clone(&own.loaded), own.made.as_ref().map(|m| m.eye).or(seen));
            own.sky_drawn.start(of, move || level_sky::draw(&sky, &loaded, eye, skies.as_deref(), of.fine));
        }
    } else if own.sky_drawn.out.is_some() || own.sky_drawn.of.is_some() {
        new |= own.sky_drawn.clear();
    }

    let ground = own.ground.as_ref().map(|(_, g)| g);
    let waters = own.water.doc.as_ref();
    if waters.is_some_and(|w| !w.bodies.is_empty()) || ground.is_some_and(|g| g.water().is_some()) {
        let of = Of { rev: [own.water.rev, own.grounds], fine: water_rests };
        if own.water_drawn.wants(of) {
            let (waters, ground) = (waters.cloned().unwrap_or_default(), ground.cloned());
            own.water_drawn.start(of, move || level_water::draw(&waters, ground, of.fine));
        }
    } else if own.water_drawn.out.is_some() || own.water_drawn.of.is_some() {
        new |= own.water_drawn.clear();
    }

    // The page's own picture lays the placed rectangles itself.
    let placed = if cfg!(feature = "native") { app.water.shown() } else { Vec::new() };
    if own.placed != placed {
        own.placed = placed;
        new = true;
    }

    // The ground may have water of its own, once it is whole.
    let busy = own.drawing() || app.terrain.opening().is_some();
    if new {
        let sky = own.look_drawn().or(own.sky_drawn.made.as_ref());
        own.dressing = dress(sky, own.water_drawn.made.as_ref(), &own.placed, &tags);
    }
    if busy || !sky_rests || !water_rests || own.autosave_pending() {
        crate::perf::keep_drawing("the level's sky, water and mist");
    } else if own.to_game && own.water_drawn.failed.is_none() {
        app.pairing.environment.own.to_game = false;
        if let Err(why) = give_game(app) {
            app.error(format!("The level's water did not reach the game: {why}"));
            app.pairing.environment.own.problem = Some(why);
        }
    }
    shores(app);
}

/// The ground paints its shores round the level's lakes, rivers and pools
/// once they rest, as it does round its own water level.
fn shores(app: &mut App) {
    let own = &app.pairing.environment.own;
    let drawn = &own.water_drawn;
    if own.ground.is_none() || own.water.unread.is_some() || drawn.out.is_some() || drawn.failed.is_some() {
        return;
    }
    let now = Of { rev: [own.water.rev, own.grounds], fine: true };
    if drawn.of.map_or(drawn.made.is_some(), |of| of != now) {
        return;
    }
    let stands = drawn.made.as_ref().map_or(&[][..], level_water::Drawn::stands);
    if app.terrain.sheet().is_none_or(|s| s.recipe().pools == stands) {
        return;
    }
    let stands = stands.to_vec();
    if let Err(why) = app.desk_mut().terrain_pools(stands) {
        app.error(format!("The ground has no shores round the level's water: {why}"));
        app.pairing.environment.own.water_drawn.failed = Some(why);
    }
}

/// The ground water lies on: the level's height sheet, once it is whole.
fn follow_ground(app: &mut App) {
    if app.terrain.opening().is_some() {
        return;
    }
    let own = &mut app.pairing.environment.own;
    let sheet = app.terrain.sheet();
    let lay = sheet.map(|s| (s.rev(), s.ground().at(), s.recipe().z.to_bits(), s.ground().blocks()));
    if lay == own.ground.as_ref().map(|(lay, _)| *lay) {
        return;
    }
    // The first is the level's as it was saved, which the game has.
    own.to_game |= own.ground.is_some();
    own.grounds += 1;
    own.ground = lay.zip(sheet).map(|(lay, s)| (lay, Arc::new(s.ground().clone())));
}

/// The ground the level's water lies on; `None` where it has no height sheet.
pub(super) fn ground(app: &mut App) -> Option<Arc<Ground>> {
    follow_ground(app);
    app.pairing.environment.own.ground.as_ref().map(|(_, g)| Arc::clone(g))
}

/// `tags` is the tag tree the disc's weather is read from.
fn dress(sky: Option<&level_sky::Drawn>, water: Option<&level_water::Drawn>, placed: &[Placed], tags: &Path) -> Worn {
    let light = sky.map(|s| s.on_level);
    let mut water = water.map(|w| w.pools(light)).unwrap_or_default();
    water.extend(water_picture::pools(placed));
    let dressing = Dressing {
        sky: sky.and_then(|s| s.dome.clone()),
        water,
        weather: sky.and_then(|s| s.falls.clone()).map(|sky| Falls { sky, tags: tags.to_owned() }),
    };
    Worn((!dressing.is_empty()).then(|| Arc::new(dressing)))
}

/// Writes the water as the game's water stage reads it: an item of the
/// package edits go to, beside the one placed rectangles are in.
fn give_game(app: &mut App) -> Result<(), String> {
    let own = &app.pairing.environment.own;
    let Some(key) = &own.key else { return Ok(()) };
    let key = key.clone();
    let sky = own.sky_drawn.made.as_ref().filter(|_| own.mirrors(&key));
    let text = water_text(sky, own.water_drawn.made.as_ref())?;
    app.pairing.environment.owed.paid(&key);
    let package = app.patch_package(None);
    keep_water(app, &package, &key.map, &text)
}

/// Gives the game the water of levels that were closed before it was drawn.
fn pay(app: &mut App) {
    while let Some((key, package, text)) = app.pairing.environment.owed.ready() {
        let kept = text.and_then(|text| keep_water(app, &package, &key.map, &text));
        if let Err(why) = kept {
            app.error(format!("{}: its water did not reach the game: {why}", key.map));
        }
    }
    if app.pairing.environment.owed.waits() {
        crate::perf::keep_drawing("the water of a level that was closed");
    }
}

/// The file the game's water stage reads; empty for no water.
fn water_text(sky: Option<&level_sky::Drawn>, water: Option<&level_water::Drawn>) -> Result<String, String> {
    let doc = water.map(|w| w.doc(sky)).unwrap_or_default();
    if doc.sheets.is_empty() {
        return Ok(String::new());
    }
    doc.check()?;
    doc.to_yaml()
}

/// Puts `text` in `package` as the water of `map`.
fn keep_water(app: &mut App, package: &str, map: &str, text: &str) -> Result<(), String> {
    let data = app.data_root();
    if text.is_empty() && package_doc::local_dir(&data, package).is_err() {
        return Ok(());
    }
    package_doc::package_dir(&data, package)?;
    let maps = Maps::Names(vec![map.to_owned()]);
    let changed = package_doc::put_item_file(&data, package, Kind::Water, &level_water::item_file(map), maps, text)
        .map_err(|e| e.to_string())?;
    if changed {
        app.packages_changed();
    }
    // A paired game loads its world again, as it does for placed water.
    app.water.reload_outbox |= changed;
    Ok(())
}

#[cfg(test)]
#[path = "level_docs_tests.rs"]
mod tests;
