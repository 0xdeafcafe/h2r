//! Pictures of the game's things in the browser. The open level's models are
//! drawn here, from the bytes the page has of it. The palettes' things of
//! every level and the game's own pictures for a card ([`GameArt`]) are drawn
//! by the page's worker, a map of the disc at a time, and kept in the browser
//! (web/src/halo2/studio/pictures.ts).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use level_palettes::{Entry, Kind, Palette, Place, Source};
use tag_pictures::ask::{Ask, What};
use tag_pictures::{art, draw};
use tags::repo::TagKey;

use super::App;
use super::map_pack::Picture;
use crate::ui::kit::game_art::GameArt;
use crate::web::start;
use cutout::{MODELS, Stands};

#[path = "assemble.rs"]
mod assemble;
#[path = "cutout.rs"]
mod cutout;

/// Pictures the worker has waiting at once. What is scrolled past before its
/// turn is then not drawn.
const WAITING: usize = 12;
/// Pictures held before the store starts again (they are in the browser's).
const HELD: usize = 400;

#[derive(Default)]
pub(crate) struct ObjectPictures {
    cutouts: cutout::Cutouts,
    /// The disc these are of, by [`start::Start::discs`].
    of: u32,
    turn: u32,
    /// What came of each: none when there is none to be had.
    came: HashMap<String, Option<Arc<Picture>>>,
    waits: HashSet<String>,
    /// Those to hand over with this frame's others.
    asks: Vec<Ask>,
}

impl ObjectPictures {
    /// Whether pictures of the palettes' things are being drawn.
    pub(crate) fn waiting(&self) -> bool {
        !self.waits.is_empty()
    }

    /// Goes up when the store of them starts again.
    pub(crate) fn turn(&self) -> u32 {
        self.turn
    }

    fn start_again(&mut self) {
        self.turn += 1;
        self.came.clear();
        self.waits.clear();
        self.asks.clear();
    }
}

impl App {
    /// The picture of `id` of the palettes, or of the object `<group>:<path>`.
    /// None until it is there, and for what has none.
    pub(crate) fn object_picture(&mut self, id: &str) -> Option<Arc<Picture>> {
        let state = self.worker_picture(id, |app| {
            let known = app.palettes.known();
            let entry = known.and_then(|all| all.get(id).or_else(|| all.get(&format!("tag:{id}"))));
            match entry {
                Some(entry) => thing(entry),
                None => app.tag_ask(&super::place_bring::key_of(id)?),
            }
        });
        match state {
            Stands::Ready(picture) => Some(picture),
            Stands::Coming(_) | Stands::Never => None,
        }
    }

    /// The game's picture for a kind of thing, asked for when it is new.
    /// None until it is there, and while there is no disc with it.
    pub(crate) fn game_art(&mut self, art: GameArt) -> Option<Arc<Picture>> {
        let id = art.key();
        match self.worker_picture(id, |_| Some((vec![art::place(id)?.map.to_owned()], What::Art))) {
            Stands::Ready(picture) => Some(picture),
            Stands::Coming(_) => {
                crate::perf::keep_drawing("The game's pictures");
                None
            }
            Stands::Never => None,
        }
    }

    /// How the picture `id` stands. The first time, `what` says what the
    /// worker draws for it and the maps that have it.
    fn worker_picture(&mut self, id: &str, what: impl FnOnce(&App) -> Option<(Vec<String>, What)>) -> Stands {
        if self.start.disc.is_none() {
            return Stands::Never;
        }
        let kept = &mut self.object_thumbnails;
        if kept.of != self.start.discs || kept.came.len() >= HELD {
            kept.of = self.start.discs;
            kept.start_again();
        }
        match kept.came.get(id) {
            Some(Some(picture)) => return Stands::Ready(Arc::clone(picture)),
            Some(None) => return Stands::Never,
            None if kept.waits.contains(id) || kept.waits.len() >= WAITING => return Stands::Coming(None),
            None => {}
        }
        let ask = what(self).and_then(|(maps, what)| {
            let maps: Vec<String> = maps.into_iter().filter(|map| self.disc_has(map)).collect();
            (!maps.is_empty()).then(|| Ask { id: id.to_owned(), maps, what })
        });
        let kept = &mut self.object_thumbnails;
        let Some(ask) = ask else {
            kept.came.insert(id.to_owned(), None);
            return Stands::Never;
        };
        kept.waits.insert(id.to_owned());
        kept.asks.push(ask);
        Stands::Coming(None)
    }

    /// Hands the page the pictures this frame asked for, together: those of
    /// one map are read at once.
    pub(crate) fn send_picture_asks(&mut self) {
        let asks = std::mem::take(&mut self.object_thumbnails.asks);
        if asks.is_empty() {
            return;
        }
        match serde_json::to_string(&asks) {
            Ok(text) => self.start.ask(start::Ask::Pictures(text)),
            Err(why) => asks.into_iter().for_each(|ask| self.disc_picture_came(ask.id, Err(why.to_string()))),
        }
    }

    /// The worker drew `id`, or says why there is none.
    pub(crate) fn disc_picture_came(&mut self, id: String, got: Result<Picture, String>) {
        let whole = got.and_then(|p| {
            let room = u64::from(p.width) * u64::from(p.height) * 4;
            if room > 0 && room == p.rgba.len() as u64 { Ok(p) } else { Err("it did not come whole".to_owned()) }
        });
        if !self.object_thumbnails.waits.remove(&id) {
            return;
        }
        let picture = match whole {
            Ok(picture) => Some(Arc::new(picture)),
            Err(why) => {
                // A thing with none shows its icon. A card's is a surprise.
                if art::place(&id).is_some() {
                    self.info(format!("The game's picture {id} was not read: {why}"));
                }
                None
            }
        };
        self.object_thumbnails.came.insert(id, picture);
    }

    pub(crate) fn begin_object_cutouts(&mut self) {
        self.start_cutouts();
    }

    /// The open level's own when it has the tag, else the disc's.
    fn library_model(&mut self, key: &TagKey, maps: impl FnOnce(&App) -> Vec<String>) -> Stands {
        let id = format!("tag:{}:{}", key.group, key.path);
        // One that waits must not take the open level's turn every frame.
        let kept = &self.object_thumbnails;
        if kept.waits.contains(&id) || kept.came.contains_key(&id) {
            return self.worker_picture(&id, |_| None);
        }
        match self.local_model(key) {
            Stands::Never => {
                self.worker_picture(&id, |app| {
                    let known = app.palettes.known().and_then(|all| all.get(&id)).and_then(thing);
                    known.or_else(|| Some((maps(app), object(key)?)))
                })
            }
            state => state,
        }
    }

    /// What is drawn of the tag `key`, and the maps of the disc that have it.
    fn tag_ask(&self, key: &TagKey) -> Option<(Vec<String>, What)> {
        let mut maps = self.maps_with(key);
        if maps.is_empty() {
            maps.extend(self.loaded_map().map(str::to_owned));
        }
        Some((maps, object(key)?))
    }
}

fn object(key: &TagKey) -> Option<What> {
    MODELS.contains(&&key.group.0).then(|| What::Object { group: key.group.to_string(), path: key.path.clone(), leafy: false })
}

/// What is drawn of a thing of the palettes, and the maps that have it. None
/// for what is not seen, or has no picture.
fn thing(entry: &Entry) -> Option<(Vec<String>, What)> {
    let sheet = |group: &str| Some(What::Sheet { group: group.to_owned(), path: entry.materials.first()?.clone() });
    let what = match &entry.source {
        Source::Level(spots) => {
            let maps = spots.iter().map(|s| s.level.clone()).collect();
            return Some((maps, What::Loose { spots: spots.iter().map(|s| (s.level.clone(), s.bsp, s.object)).collect() }));
        }
        Source::Tag { .. } if entry.kind == Kind::Sound => return None,
        Source::Tag { .. } if entry.kind == Kind::Decorator => sheet("shad")?,
        Source::Tag { .. } if entry.kind == Kind::Decal => sheet("bitm")?,
        Source::Tag { group, path } => {
            let leafy = entry.place == Place::Palette(Palette::Plants);
            What::Object { group: group.clone(), path: path.clone(), leafy }
        }
    };
    Some((entry.maps.clone(), what))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_nobody_waits_for_or_that_is_cut_short_is_not_shown() {
        let mut app = App::new();
        let picture = || Picture { width: 2, height: 1, rgba: vec![9; 8] };
        app.disc_picture_came("game:sound".into(), Ok(picture()));
        assert!(app.object_thumbnails.came.is_empty(), "it is of a disc that is closed");
        for (id, got) in [("game:sound", Ok(picture())), ("game:voice", Ok(Picture { width: 3, ..picture() })), ("game:hud", Err("cut".into()))] {
            app.object_thumbnails.waits.insert(id.into());
            app.disc_picture_came(id.into(), got);
        }
        let came = |id: &str| app.object_thumbnails.came[id].is_some();
        assert_eq!([came("game:sound"), came("game:voice"), came("game:hud")], [true, false, false]);
        assert!(!app.object_thumbnails.waiting());
    }

    #[test]
    fn with_no_disc_nothing_is_asked_for() {
        let mut app = App::new();
        for art in GameArt::ALL {
            assert!(app.game_art(art).is_none());
        }
        assert!(app.object_picture("tag:vehi:objects/vehicles/warthog/warthog").is_none());
        assert!(!app.object_thumbnails.waiting() && app.object_thumbnails.asks.is_empty());
    }
}
