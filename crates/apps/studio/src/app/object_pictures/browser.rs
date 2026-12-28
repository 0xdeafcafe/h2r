//! Objects in the browser can draw the open level's models. Other levels
//! have names in the index but no model bytes until opened.

use tags::repo::TagKey;
use super::App;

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

impl App {
    pub(crate) fn begin_object_cutouts(&mut self) {
        self.start_cutouts();
    }

    fn library_model(&mut self, key: &TagKey, _: impl FnOnce(&App) -> Vec<String>) -> cutout::Stands {
        self.local_model(key)
    }
}
