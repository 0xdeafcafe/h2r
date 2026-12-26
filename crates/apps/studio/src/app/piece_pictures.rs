//! What a piece looks like before it is placed
//! (docs/apps/studio/level-palettes.md, "In the editor"): its picture for
//! the Library and Place, and its model for the ghost in the level.
//!
//! A piece is a tag of the disc (`tag:<group>:<path>`), read from a map the
//! catalogue says it is in, or a tag of the open level the catalogue lacks.
//! Both are read on workers that keep the map they read last open. Pictures
//! are kept on disk ([`ThumbCache`]) under the disc and the piece's name, so
//! one drawn before opens no map.

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};

use assets::ResourceFiles;
use editor_core::MapSource;
use level_palettes::Kind;
use map::{FourCC, Map, TagId};
use scenario_edit::native_view::preview::Piece;

use super::App;
use super::pose_thumbs::{self, Home};
use super::tag_browse::source_raw_files;
use super::tags_side::{Job, Located, Thumb, ThumbCache, ThumbKey};

/// A picture's size in pixels: a picture row's (`ui::kit::card`) at a scale
/// of 2.
const SIZE: [u32; 2] = [184, 104];
/// Pictures the worker has waiting at once: a scroll past a thousand rows
/// draws those it stops on.
const WAITING: usize = 6;
/// Pictures held before the store starts again (they are on disk).
const HELD: usize = 512;
/// Models held: the piece in hand, those tried just before it, and those
/// that wait for the level to be opened again.
const MODELS: usize = 12;
/// Rises when a picture is drawn another way, so that none kept is shown.
const DRAWN: u8 = 1;

/// A piece's model, as far as it is read.
#[derive(Clone)]
pub(crate) enum Model {
    Reading,
    Ready(Arc<Piece>),
    /// It has none, and why.
    None(String),
}

/// Where a piece is read from.
struct Found {
    /// The disc or the folder.
    from: PathBuf,
    home: Home,
    files: ResourceFiles,
    group: FourCC,
    path: String,
}

struct Ask {
    id: String,
    found: Found,
}

type Read = (String, Result<Piece, String>);

#[derive(Default)]
pub(crate) struct PiecePictures {
    cache: Option<ThumbCache>,
    asked: usize,
    /// The whole disc, and the sources it was looked for in.
    disc: Option<(Vec<PathBuf>, Option<Arc<MapSource>>)>,
    /// The map last read from: another piece that is in it is read there too.
    map: Option<String>,
    worker: Option<(mpsc::Sender<Ask>, mpsc::Receiver<Read>)>,
    /// The last asked for last.
    models: Vec<(String, Model)>,
}

/// The tag piece `id` is.
fn tag_of(id: &str) -> Option<(FourCC, String)> {
    let (group, path) = id.strip_prefix("tag:")?.split_once(':')?;
    Some((tags::defs::parse_fourcc(group)?, path.replace('/', "\\")))
}

/// Whether a piece of this kind has a model.
pub(crate) fn has_model(kind: Kind) -> bool {
    !matches!(kind, Kind::Sound | Kind::Decorator | Kind::Decal | Kind::Geometry)
}

/// The name a picture is kept under: the same on every run.
fn key(from: &Path, id: &str) -> ThumbKey {
    let words = from.to_string_lossy().to_lowercase();
    let bytes = words.bytes().chain([0]).chain(id.to_lowercase().into_bytes()).chain([DRAWN]);
    let hash = bytes.fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    ThumbKey { checksum: (hash >> 32) as u32, tag: hash as u32 }
}

fn find<R: std::io::Read + std::io::Seek>(map: &Map<R>, group: FourCC, path: &str) -> Result<TagId, String> {
    let is = |t: &&map::Tag| t.group == group && t.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(path));
    map.tags().iter().find(is).map(|t| t.id).ok_or_else(|| format!("the map does not hold {path}"))
}

impl Found {
    /// The tag's number in its map, which stays open on this thread.
    fn open(self) -> Result<TagId, String> {
        pose_thumbs::in_map(self.home, self.files, |map| find(map, self.group, &self.path))
    }
}

/// Reads models until there is nobody to give them to.
fn reader() -> (mpsc::Sender<Ask>, mpsc::Receiver<Read>) {
    let (ask, asks) = mpsc::channel::<Ask>();
    let (give, read) = mpsc::channel();
    let _ = std::thread::Builder::new().name("studio-piece-models".into()).spawn(move || {
        while let Ok(Ask { id, found }) = asks.recv() {
            let piece = found.open().and_then(pose_thumbs::model).and_then(|piece| match piece.bounds() {
                Some(_) => Ok(piece),
                None => Err("its model has no vertices".to_owned()),
            });
            if give.send((id, piece)).is_err() {
                return;
            }
        }
    });
    (ask, read)
}

impl App {
    /// The whole disc, looked for again when the sources at hand change.
    fn piece_disc(&mut self) -> Option<Arc<MapSource>> {
        let at = self.halo2_sources();
        if self.piece_pictures.disc.as_ref().is_none_or(|(was, _)| *was != at) {
            let disc = self.whole_disc().map(Arc::new);
            self.piece_pictures.disc = Some((at, disc));
        }
        self.piece_pictures.disc.as_ref()?.1.clone()
    }

    fn find_piece(&mut self, id: &str) -> Result<Found, String> {
        let (group, path) = tag_of(id).ok_or("it is not a tag")?;
        let entry = self.palettes.known().and_then(|c| c.get(id)).map(|e| (has_model(e.kind), e.maps.clone()));
        if let Some((false, _)) = entry {
            return Err("it has no model".to_owned());
        }
        if let Some((_, maps)) = entry
            && let Some(disc) = self.piece_disc()
        {
            let last = self.piece_pictures.map.as_ref().filter(|last| maps.contains(last));
            let map = last.or(maps.first()).ok_or("no map holds it")?.clone();
            let found = Found { from: disc.path().to_owned(), home: Home::of(&disc, &map)?, files: source_raw_files(&disc, &map), group, path };
            self.piece_pictures.map = Some(map);
            return Ok(found);
        }
        let map = self.loaded_map().ok_or("no level is open")?.to_owned();
        let source = self.source().ok_or("the level is not of a disc or a folder")?;
        let home = Home::of(source, &map)?;
        let from = source.path().join(&map);
        Ok(Found { from, home, files: source_raw_files(source, &map), group, path })
    }

    /// The picture of piece `id`, asked of the worker when it is new and the
    /// worker has few waiting.
    pub(crate) fn piece_picture(&mut self, id: &str) -> Thumb<'_> {
        let held = &mut self.piece_pictures;
        if held.asked >= HELD {
            (held.cache, held.asked) = (None, 0);
        }
        let cache = held
            .cache
            .get_or_insert_with(|| if cfg!(test) { ThumbCache::default() } else { ThumbCache::at(agent_proto::cache_dir().join("studio").join("piece-pictures")) });
        cache.poll();
        if matches!(cache.get(id), Thumb::Unasked) && cache.pending() < WAITING {
            let job = self.find_piece(id).map(|found| -> Job {
                let key = key(&found.from, id);
                Box::new(move || Ok(Located { key, render: Box::new(move || pose_thumbs::draw(found.open()?, SIZE)) }))
            });
            let held = &mut self.piece_pictures;
            held.asked += 1;
            let cache = held.cache.as_mut().expect("made above");
            match job {
                Ok(job) => cache.request(id, job),
                Err(why) => cache.fail(id, &why),
            }
        }
        self.piece_pictures.cache.as_ref().expect("made above").get(id)
    }

    /// Whether a picture or a model is on its way.
    pub(crate) fn piece_pictures_waiting(&self) -> bool {
        let held = &self.piece_pictures;
        held.cache.as_ref().is_some_and(|c| c.pending() > 0) || held.models.iter().any(|(_, m)| matches!(m, Model::Reading))
    }

    /// The model of piece `id`, asked for the first time it is wanted.
    pub(crate) fn piece_model(&mut self, id: &str) -> Model {
        while let Some((id, read)) = self.piece_pictures.worker.as_ref().and_then(|(_, read)| read.try_recv().ok()) {
            if let Some((_, model)) = self.piece_pictures.models.iter_mut().find(|(of, _)| *of == id) {
                *model = match read {
                    Ok(piece) => Model::Ready(Arc::new(piece)),
                    Err(why) => Model::None(why),
                };
            }
        }
        if let Some(at) = self.piece_pictures.models.iter().position(|(of, _)| of == id) {
            let kept = self.piece_pictures.models.remove(at);
            let model = kept.1.clone();
            self.piece_pictures.models.push(kept);
            return model;
        }
        let model = match self.find_piece(id) {
            Ok(found) => {
                let (ask, _) = self.piece_pictures.worker.get_or_insert_with(reader);
                match ask.send(Ask { id: id.to_owned(), found }) {
                    Ok(()) => Model::Reading,
                    Err(_) => Model::None("models cannot be read in the background".to_owned()),
                }
            }
            Err(why) => Model::None(why),
        };
        let held = &mut self.piece_pictures.models;
        if held.len() >= MODELS {
            held.remove(0);
        }
        held.push((id.to_owned(), model.clone()));
        model
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_is_a_tag_by_its_group_and_its_path() {
        let (group, path) = tag_of("tag:scen:objects/rocks/rock").unwrap();
        assert_eq!((&group.0, path.as_str()), (b"scen", "objects\\rocks\\rock"));
        assert!(tag_of("kind:weapons").is_none() && tag_of("level:zanzibar:0:3").is_none());
    }

    #[test]
    fn a_picture_is_kept_under_its_disc_and_its_name() {
        let at = |disc: &str, id: &str| key(Path::new(disc), id);
        assert_eq!(at("/discs/H2", "tag:scen:A\\b"), at("/discs/h2", "tag:scen:a\\B"), "case is not part of a name");
        assert_ne!(at("/discs/h2", "tag:scen:a\\b"), at("/discs/h2", "tag:bloc:a\\b"));
        assert_ne!(at("/discs/h2", "tag:scen:a\\b"), at("/discs/other", "tag:scen:a\\b"));
    }

    #[test]
    fn a_piece_that_cannot_be_read_says_why_once() {
        let mut app = App::new();
        assert!(matches!(app.piece_picture("tag:scen:objects\\rock"), Thumb::Failed("no level is open")));
        assert!(matches!(app.piece_model("kind:weapons"), Model::None(why) if why == "it is not a tag"));
        assert!(!app.piece_pictures_waiting());
        for kind in [Kind::Sound, Kind::Decal, Kind::Decorator, Kind::Geometry] {
            assert!(!has_model(kind), "{kind:?}");
        }
        assert!(has_model(Kind::Scenery) && has_model(Kind::Vehicle));
    }
}
