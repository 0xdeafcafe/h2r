//! The model of a piece before it is in the level
//! (docs/apps/studio/editor-scenario.md, "The ghost"): what `viewport::ghost`
//! draws for the one in hand, and for a thing of another map once it is
//! placed. Its picture is [`super::object_pictures`]'s.
//!
//! A piece is a tag (`tag:<group>:<path>`), read from a map of the disc that
//! has it, from the open level's, or for a thing of Halo 1 or Halo 3 from a
//! converted level ([`super::store_models`]). A worker reads one at a time
//! and keeps the map it read last open.

use std::sync::{Arc, mpsc};

use assets::ResourceFiles;
use editor_core::MapSource;
use map::{FourCC, Map, TagId};
use scenario_edit::native_view::preview::{self, Piece};
use tags::object::Context;

use super::App;
use super::being_read::BeingRead;
use super::pose_thumbs::{self, Home};
use super::store_models::{self, StoreHome};
use super::tag_browse::source_raw_files;

/// Models held: the piece in hand, those tried just before it, and those
/// placed from other maps.
pub(crate) const HELD: usize = 24;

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
    at: At,
    group: FourCC,
    path: String,
}

enum At {
    Map(Home, ResourceFiles),
    /// A converted level, built where it is read.
    Store(StoreHome),
}

struct Ask {
    id: String,
    found: Found,
    being_read: BeingRead,
}

type Read = (String, Result<Piece, String>);

#[derive(Default)]
pub(crate) struct PieceModels {
    /// The whole disc, under the key it was looked for by.
    disc: Option<(String, Option<Arc<MapSource>>)>,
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

fn find<R: std::io::Read + std::io::Seek>(map: &Map<R>, group: FourCC, path: &str) -> Result<TagId, String> {
    let is = |t: &&map::Tag| t.group == group && t.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(path));
    map.tags().iter().find(is).map(|t| t.id).ok_or_else(|| format!("the map does not hold {path}"))
}

impl Found {
    fn read(self) -> Result<Piece, String> {
        let piece = match self.at {
            At::Map(home, files) => {
                let object = pose_thumbs::in_map(home, files, |map| find(map, self.group, &self.path))?;
                pose_thumbs::model(object)?
            }
            At::Store(home) => store_models::with(&home, |open| {
                let object = open.tag(self.group, &self.path)?;
                if open.ctx.is_none() {
                    open.ctx = Some(Context::read(&mut open.map).map_err(|e| format!("the level's tags: {e}"))?);
                }
                preview::object(&mut open.map, open.ctx.as_ref().ok_or("no tags")?, &mut open.files, object, None)
            })?,
        };
        match piece.bounds() {
            Some(_) => Ok(piece),
            None => Err("its model has no vertices".to_owned()),
        }
    }
}

/// Reads models until there is nobody to give them to.
fn reader() -> (mpsc::Sender<Ask>, mpsc::Receiver<Read>) {
    let (ask, asks) = mpsc::channel::<Ask>();
    let (give, read) = mpsc::channel();
    let _ = std::thread::Builder::new().name("studio-piece-models".into()).spawn(move || {
        while let Ok(Ask { id, found, being_read: _being_read }) = asks.recv() {
            if give.send((id, found.read())).is_err() {
                return;
            }
        }
    });
    (ask, read)
}

impl App {
    /// The whole disc, looked for again when another one is at hand.
    fn piece_disc(&mut self) -> Option<Arc<MapSource>> {
        let key = self.palettes.disc()?.to_owned();
        if self.piece_models.disc.as_ref().is_none_or(|(was, _)| *was != key) {
            self.piece_models.disc = Some((key, self.whole_disc().map(Arc::new)));
        }
        self.piece_models.disc.as_ref()?.1.clone()
    }

    fn find_piece(&mut self, id: &str) -> Result<Found, String> {
        let (group, path) = tag_of(id).ok_or("it is not a tag")?;
        // The open level's own, then whatever map of the disc has it.
        if super::interact::asset_tag(&self.tags, id).is_ok()
            && let (Some(map), Some(source)) = (self.loaded_map(), self.source())
            && let Ok(home) = Home::of(source, map)
        {
            return Ok(Found { at: At::Map(home, source_raw_files(source, map)), group, path });
        }
        let key = tags::repo::TagKey::new(group, &path);
        if super::cross_game::is_converted(&key) {
            let disc = self.piece_disc().ok_or("no whole Halo 2 disc is at hand")?;
            return Ok(Found { at: At::Store(self.store_home(&disc, &key)?), group, path });
        }
        let listed = self.palettes.known().and_then(|c| c.get(id)).map(|e| e.maps.clone());
        let maps = listed.or_else(|| self.foreign_tag(id).map(|(_, maps)| maps)).unwrap_or_default();
        let disc = self.piece_disc().ok_or("no whole disc is at hand")?;
        let last = self.piece_models.map.as_ref().filter(|last| maps.contains(last));
        let map = last.or(maps.first()).ok_or("no map has it")?.clone();
        let found = Found { at: At::Map(Home::of(&disc, &map)?, source_raw_files(&disc, &map)), group, path };
        self.piece_models.map = Some(map);
        Ok(found)
    }

    /// Half the longer side of piece `id`'s model across the floor, once it
    /// is read.
    pub(crate) fn piece_reach(&self, id: &str) -> Option<f32> {
        let (_, model) = self.piece_models.models.iter().find(|(of, _)| of.eq_ignore_ascii_case(id))?;
        let Model::Ready(piece) = model else { return None };
        let (min, max) = piece.bounds()?;
        Some(0.5 * (max[0] - min[0]).max(max[1] - min[1]))
    }

    /// The model of piece `id`, asked for the first time it is wanted.
    pub(crate) fn piece_model(&mut self, id: &str) -> Model {
        while let Some((id, read)) = self.piece_models.worker.as_ref().and_then(|(_, read)| read.try_recv().ok()) {
            if let Some((_, model)) = self.piece_models.models.iter_mut().find(|(of, _)| *of == id) {
                *model = match read {
                    Ok(piece) => Model::Ready(Arc::new(piece)),
                    Err(why) => Model::None(why),
                };
            }
        }
        if let Some(at) = self.piece_models.models.iter().position(|(of, _)| of == id) {
            let kept = self.piece_models.models.remove(at);
            let model = kept.1.clone();
            self.piece_models.models.push(kept);
            return model;
        }
        let model = match self.find_piece(id) {
            Ok(found) => {
                let (ask, _) = self.piece_models.worker.get_or_insert_with(reader);
                match ask.send(Ask { id: id.to_owned(), found, being_read: BeingRead::begin() }) {
                    Ok(()) => Model::Reading,
                    Err(_) => Model::None("models cannot be read in the background".to_owned()),
                }
            }
            Err(why) => Model::None(why),
        };
        let held = &mut self.piece_models.models;
        if held.len() >= HELD {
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
    fn a_piece_is_named_by_its_group_and_path() {
        assert_eq!(tag_of("tag:scen:objects/rock"), Some((FourCC(*b"scen"), "objects\\rock".to_owned())));
        assert_eq!(tag_of("kind:weapons"), None);
    }

    #[test]
    fn one_that_is_nowhere_says_so_and_is_looked_for_once() {
        let mut app = App::new();
        for _ in 0..2 {
            assert!(matches!(app.piece_model("tag:scen:objects\\nothing"), Model::None(_)));
        }
        assert_eq!(app.piece_models.models.len(), 1);
        for n in 0..HELD + 3 {
            app.piece_model(&format!("tag:scen:objects\\{n}"));
        }
        assert_eq!(app.piece_models.models.len(), HELD);
    }
}
