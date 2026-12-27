//! What the art screens (Material, Model) read of the open map in the
//! browser, under the names of the native build's (`app::art_reads`,
//! `app::tag_browse`). The page has the map's tags, so what they say is read
//! as the native build reads it; pictures and models are not sent, so each
//! read of one says so. The page has no workers of its own: a read runs in
//! the frame that asks for it.

use std::path::PathBuf;

use h2_web::scenario::maps_path;
use map::TagId;
use native_render::gpu::Image;

use super::App;
use super::art_reads::{DiscLook, Got, LightKey, LookKey, MapKey};
use super::edited_map::{AnyMap, Reader, open_edited};
use super::graph_picture::Mesh;

/// Said where a picture or a model of the disc would show.
pub(crate) const NO_PICTURES: &str = "Not in the browser: the page has no pictures";
pub(crate) const NO_MODELS: &str = "Not in the browser: the page has no models";
/// Said of a material of the disc drawn on a shape.
pub(crate) const NO_LOOK: &str = "The page is sent a map's tags without the pictures a material is drawn with";

/// The open map as it is now, to be opened.
pub(crate) struct ShownMap {
    path: PathBuf,
    patches: Vec<(u32, Vec<u8>)>,
}

impl ShownMap {
    /// The map with its tags' edits laid over it, and the files its raw
    /// pointers select: none.
    pub(crate) fn open(self) -> Result<(AnyMap, assets::ResourceFiles), String> {
        let Self { path, patches } = self;
        let name = path.display().to_string();
        let reader = || -> Result<Reader, String> {
            let file = hostfs::portable::File::open(&path).map_err(|e| format!("{name}: {e}"))?;
            Ok((Box::new(file), None, name.clone()))
        };
        Ok((open_edited(reader, patches)?, assets::ResourceFiles::new()))
    }
}

impl App {
    /// Reads run in the frame that asks for them.
    pub(super) fn aside(&self) -> bool {
        false
    }

    pub(crate) fn shown_map(&self) -> Result<ShownMap, String> {
        let file = self.start.file.as_deref().ok_or("no map is open")?;
        Ok(ShownMap { path: maps_path(file), patches: self.tags.patches() })
    }

    pub fn open_shown_map_edited(&self) -> Result<AnyMap, String> {
        Ok(self.shown_map()?.open()?.0)
    }

    /// The map the art screens read from. A page's sessions each count from
    /// the start, so it is the number of the level.
    pub(crate) fn art_map(&self) -> MapKey {
        (self.level, None)
    }

    /// A page has no level's light.
    pub(crate) fn light_key(&self) -> LightKey {
        LightKey::default()
    }

    pub(crate) fn art_image(&mut self, _path: &str) -> Option<Got<Image>> {
        Some(Err(NO_PICTURES.to_owned()))
    }

    pub(crate) fn art_mesh(&mut self, _object: TagId) -> Option<Got<Mesh>> {
        Some(Err(NO_MODELS.to_owned()))
    }

    /// What the tag of a material says, and that it is not drawn.
    pub(crate) fn art_look(&mut self, &(shader, ..): &LookKey) -> Option<Got<DiscLook>> {
        Some(Ok(DiscLook { drawn: Err(NO_LOOK.to_owned()), read: self.shader_read(shader) }))
    }
}
