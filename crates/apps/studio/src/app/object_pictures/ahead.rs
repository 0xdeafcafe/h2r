//! Every picture of the palettes, drawn before a pane asks for it: a list of
//! units for the queue that gets things ready (`app::ready_work`). A pane's
//! own worker draws what is on show meanwhile, and both keep a picture under
//! the same name.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use editor_core::MapSource;
use level_palettes::Catalogue;
use paced_work::{Unit, Units};

use super::{What, draw, drawn, key, let_go};
use crate::app::store_models;
use crate::app::tags_side::{ThumbKey, keep_picture};

struct Ahead {
    disc: String,
    source: Arc<MapSource>,
    /// The palettes of the disc.
    catalogue: PathBuf,
    /// Where pictures are kept.
    dir: PathBuf,
    things: OnceLock<Vec<Thing>>,
}

struct Thing {
    name: String,
    key: ThumbKey,
    what: What,
}

/// The pictures of the disc called `disc`, whose palettes are the file
/// `catalogue`.
pub(in crate::app) fn ahead(disc: String, source: Arc<MapSource>, catalogue: PathBuf) -> Arc<dyn Units> {
    Arc::new(Ahead { disc, source, catalogue, dir: super::kept_in(), things: OnceLock::new() })
}

/// The things of `catalogue` that have a picture, those of one map together:
/// opening a map takes longer than drawing out of it.
fn things(disc: &str, catalogue: &Catalogue) -> Vec<Thing> {
    let mut out: Vec<(Option<&String>, Thing)> = catalogue
        .entries
        .iter()
        .filter_map(|entry| {
            let what = What::thing(entry)?;
            Some((entry.maps.first(), Thing { name: entry.name.clone(), key: key(disc, &entry.id()), what }))
        })
        .collect();
    out.sort_by_key(|(map, _)| *map);
    out.into_iter().map(|(_, thing)| thing).collect()
}

impl Units for Ahead {
    fn list(&self) -> Result<Vec<Unit>, String> {
        let text = std::fs::read(&self.catalogue).map_err(|e| format!("the palettes are not read: {e}"))?;
        let catalogue: Catalogue = serde_json::from_slice(&text).map_err(|e| format!("the palettes do not read: {e}"))?;
        let things = self.things.get_or_init(|| things(&self.disc, &catalogue));
        Ok(things.iter().map(|thing| Unit { name: thing.name.clone(), kept: self.dir.join(thing.key.file_name()).is_file() }).collect())
    }

    fn make(&self, at: usize) -> Result<(), String> {
        let thing = self.things.get().and_then(|things| things.get(at)).ok_or("no such picture")?;
        // A pane may have asked for it since it was listed.
        if self.dir.join(thing.key.file_name()).is_file() {
            return Ok(());
        }
        let picture = drawn(self.disc.clone(), self.source.clone(), &thing.what, draw::SIZE)?;
        keep_picture(&self.dir, &thing.key, picture)
    }

    fn leave(&self) {
        let_go();
        store_models::let_go();
    }
}
