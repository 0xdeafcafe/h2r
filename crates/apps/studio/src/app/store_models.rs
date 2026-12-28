//! The models of a converted game's things, read out of a converted level
//! as the game builds it (`app::store_levels`), for the pictures
//! ([`super::object_pictures`]) and the ghost ([`super::piece_models`]).
//!
//! A level is built on the thread that asks, never on the UI's, and each
//! thread keeps the one it read last open.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;

use assets::ResourceFiles;
use h1_store::key::Game;
use map::{FourCC, Map, TagId, TagQuery};
use scenario_edit::MapSource as Anchor;
use scenario_edit::save::MapReader;
use tags::object::Context;
use tags::repo::TagKey;

use super::App;
use super::store_levels::StoreLevels;

/// A converted level to read from.
#[derive(Clone)]
pub(crate) struct StoreHome {
    levels: Arc<dyn StoreLevels>,
    data: PathBuf,
    /// Halo 2's shared map, which the level's own is built over.
    anchor: Anchor,
    game: Game,
    stem: String,
    /// The store's revision: a level converted again is another.
    revision: Option<String>,
}

impl PartialEq for StoreHome {
    fn eq(&self, o: &Self) -> bool {
        (self.game, &self.stem, &self.data, &self.revision) == (o.game, &o.stem, &o.data, &o.revision)
    }
}

impl std::fmt::Debug for StoreHome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} at {}", self.game.map_name(&self.stem), self.revision.as_deref().unwrap_or("none"))
    }
}

impl StoreHome {
    /// What tells a picture made from it from an older one.
    pub(crate) fn mark(&self) -> String {
        format!("{self:?}")
    }
}

/// A level open on this thread.
pub(crate) struct Open {
    home: StoreHome,
    pub(crate) map: Map<MapReader>,
    /// Its tags, read for the first model.
    pub(crate) ctx: Option<Context>,
    pub(crate) files: ResourceFiles,
}

impl Open {
    fn read(home: &StoreHome) -> Result<Self, String> {
        let file = home.levels.store_file(&home.data, home.game, &home.stem)?;
        let source = home.anchor.clone().with_store(file);
        let map = source.open().map_err(|e| format!("{}: {e}", home.stem))?;
        let files = scenario_edit::scene::resource_files(&source);
        Ok(Self { home: home.clone(), map, ctx: None, files })
    }

    pub(crate) fn tag(&self, group: FourCC, path: &str) -> Result<TagId, String> {
        self.map.tag(TagQuery::NameInGroup(path, group)).map(|t| t.id).map_err(|e| format!("{path}: {e}"))
    }
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

/// Closes this thread's level.
pub(crate) fn let_go() {
    OPEN.take();
}

/// `f` with the level of `home`, the one that is open if it is that.
pub(crate) fn with<T>(home: &StoreHome, f: impl FnOnce(&mut Open) -> Result<T, String>) -> Result<T, String> {
    OPEN.with(|open| {
        let mut open = open.borrow_mut();
        if open.as_ref().is_none_or(|o| o.home != *home) {
            *open = None;
            *open = Some(Open::read(home)?);
        }
        f(open.as_mut().ok_or("no level is open")?)
    })
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Where the converted thing `key` is read from. `disc` is a Halo 2
    /// disc, whose shared maps the level is built over.
    pub(super) fn store_home(&self, disc: &editor_core::MapSource, key: &TagKey) -> Result<StoreHome, String> {
        let (game, stem) = self.converted_home(key)?;
        let (path, region) = disc.location("shared").map_err(|e| format!("{e:#}"))?;
        Ok(StoreHome {
            levels: self.store_levels(),
            data: self.data_root(),
            anchor: Anchor::region(path, region),
            game,
            stem,
            revision: h1_store::Store::read_revision_of(game, &self.tags_root()),
        })
    }
}
