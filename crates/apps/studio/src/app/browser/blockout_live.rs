//! The page's side of Block-out (docs/apps/studio-web/viewport-desk.md,
//! "Block-out"), by the names of the native build's `app/blockout_live.rs`
//! and `api/blockout_doc.rs`. No game runs here, so a brush is in the level
//! once the map is built again with it, and what a player and a vehicle need
//! is read of the open map, which has its base's own.

use std::path::PathBuf;

use agent_proto::RpcError;
use agent_proto::code::INVALID_PARAMS;
use blockout_build::{Built, Document, Gauges, gauges};
use tags::repo::TagKey;

use super::made_maps::For;
use super::{App, blockout, tag_api};

/// The brushes the level was built with, against those there are.
#[derive(Debug, Default)]
pub struct Live {
    /// What the level was built from, once a brush changed.
    built: Option<Document>,
    now: Option<Document>,
    /// What the build that runs has of it.
    sent: Option<Document>,
}

impl Live {
    /// Notes an edit from `before` to `after`.
    pub fn push(&mut self, before: Document, after: Document, _new: Option<Built>) {
        self.built.get_or_insert(before);
        self.now = Some(after);
    }

    /// The level was built from `doc`.
    pub fn bake(&mut self, doc: Document) {
        (self.built, self.now) = (Some(doc), None);
    }

    /// A build of the level began, with `doc`.
    pub(super) fn send(&mut self, doc: Option<Document>) {
        self.sent = doc;
    }

    /// It is over. What was drawn since it began is not in the level.
    pub(super) fn land(&mut self, done: bool) {
        if let Some(doc) = self.sent.take().filter(|_| done) {
            self.built = Some(doc);
        }
    }

    /// What the pane says while the level lacks a change.
    pub fn line(&self) -> Option<String> {
        let waits = self.now.is_some() && self.now != self.built;
        waits.then(|| "The level has the brushes as it was last built. Build puts these in".to_owned())
    }
}

/// The map package named, else the open one, and its document.
pub(super) fn load(app: &App, map: Option<&str>) -> Result<(String, PathBuf, Document), RpcError> {
    let say = |why: String| RpcError::new(INVALID_PARAMS, why);
    let name = map.or(app.opened_package()).ok_or_else(|| say(blockout::BLOCKOUT_NEEDS_MAP.to_owned()))?.to_owned();
    let (dir, doc) = blockout::document_of(&app.data_root(), &name).map_err(|e| say(e.to_string()))?;
    Ok((name, dir, doc))
}

/// The sizes of the player and the vehicles, by the open map's own tags.
pub(super) fn default_gauges(app: &App) -> Result<Gauges, String> {
    let starter = starter_map::Template::builtin().map_err(|e| e.to_string())?;
    let read = Gauges::read_by(
        &mut |key: &TagKey| {
            let bytes = tag_api::find_key(&app.tags, key).and_then(|id| {
                let tag = app.tags.tag(id)?;
                app.tags.read_source(id, tag.address, tag.size)
            });
            Ok(bytes.map(<[u8]>::to_vec))
        },
        &starter.multiplayer.biped,
        &gauges::VEHICLES,
    );
    read.map_err(|e| e.to_string())
}

impl App {
    /// Why the brushes are not built into the level now, if they are not.
    pub(crate) fn blockout_build_off(&self) -> Option<&'static str> {
        if self.new_map_running().is_some() {
            return Some("A map is being built");
        }
        if self.start.disc.is_none() {
            return Some("Open your Halo 2 disc first");
        }
        if self.blockout.preview.error.is_some() {
            return Some("The brushes do not build as they are: the picture says why");
        }
        self.structures_unsaved().then_some("Save the map first")
    }

    /// Builds the open map again with its brushes as they are.
    pub(crate) fn blockout_build(&mut self) -> Result<(), String> {
        if let Some(why) = self.blockout_build_off() {
            return Err(why.to_owned());
        }
        let map = self.blockout.map().filter(|map| self.opened_package() == Some(*map));
        let map = map.ok_or(blockout::BLOCKOUT_NEEDS_MAP)?.to_owned();
        self.start_build_again(&map, For::Brushes).map_err(|e| e.to_string())
    }

    /// Once a frame: another level that opened is not blocked out, and what
    /// was followed of the last one is not listed for it.
    pub(crate) fn poll_blockout(&mut self) {
        if self.session.is_open() && self.blockout.map().is_some() && self.blockout.map() != self.opened_package() {
            let package = self.opened_package().map(str::to_owned);
            self.blockout_left(package.as_deref());
        }
    }
}
