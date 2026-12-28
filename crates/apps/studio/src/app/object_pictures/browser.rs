//! Objects in the browser can draw the open level's models. Other levels
//! have names in the index but no model bytes until opened.

use std::sync::Arc;

use tags::repo::TagKey;

use super::App;
use super::map_pack::Picture;

#[path = "assemble.rs"]
mod assemble;
#[path = "cutout.rs"]
mod cutout;
#[path = "draw.rs"]
mod draw;

#[derive(Default)]
pub(crate) struct ObjectPictures {
    cutouts: cutout::Cutouts,
}

impl ObjectPictures {
    /// Whether pictures of the palettes' things are being drawn.
    pub(crate) fn waiting(&self) -> bool {
        false
    }

    /// Goes up when the store of them starts again.
    pub(crate) fn turn(&self) -> u32 {
        0
    }
}

impl App {
    /// The pictures of the palettes' things are read from every level of a
    /// disc, which the page does not do.
    pub(crate) fn object_picture(&mut self, _: &str) -> Option<Arc<Picture>> {
        None
    }

    pub(crate) fn begin_object_cutouts(&mut self) {
        self.start_cutouts();
    }

    fn library_model(&mut self, key: &TagKey, _: impl FnOnce(&App) -> Vec<String>) -> cutout::Stands {
        self.local_model(key)
    }
}
