//! The open map as the page reads it for what a screen draws, under the
//! names of the native build's (`app::tag_browse`): its own file and the
//! disc's shared caches, with the unsaved edits of its tags laid over it. A
//! read of them runs inside `app::art_reads`', which waits for the bytes the
//! page has not got yet (`h2_web::on_demand`).

use std::path::{Path, PathBuf};

use h2_web::scenario::maps_path;
use map::{Map, MapReader, NativeMap, ResourceFile, TagId};
use scenario_edit::geometry::SHARED_CACHES;
use tags::repo::TagKey;

use super::{App, tag_api};
use super::art_reads::{LightKey, MapKey};
use super::edited_map::{AnyMap, Reader, edited_reader, open_reader};
use super::model_view::{OwnHealth, Setup};

const NO_OWN_HEALTH: &str = "Not in the browser: the copy is a new tag, which a package's build adds to a level";

/// The open map as it is now, to be opened.
pub(crate) struct ShownMap {
    path: PathBuf,
    /// The files its raw pointers select.
    files: Vec<(ResourceFile, PathBuf)>,
    patches: Vec<(u32, Vec<u8>)>,
}

fn open_file(path: &Path) -> Result<hostfs::portable::File, String> {
    hostfs::portable::File::open(path).map_err(|e| format!("{}: {e}", path.display()))
}

impl ShownMap {
    /// The map, and the files its raw pointers select.
    pub(crate) fn open(self) -> Result<(AnyMap, assets::ResourceFiles), String> {
        let ((r, region, name), files) = self.reader()?;
        Ok((open_reader(r, region, &name)?, files))
    }

    /// The same, for the game's own loader.
    pub(crate) fn open_native(self) -> Result<(NativeMap, assets::ResourceFiles), String> {
        let ((r, _, name), files) = self.reader()?;
        let r: Box<dyn MapReader> = Box::new(r);
        Ok((Map::from_reader(r).map_err(|e| format!("{name}: {e}"))?, files))
    }

    fn files(&self) -> Result<assets::ResourceFiles, String> {
        let mut files = assets::ResourceFiles::new();
        for (which, path) in &self.files {
            let file = open_file(path)?;
            let len = file.metadata().map_err(|e| format!("{}: {e}", path.display()))?.len();
            files.set_reader(*which, file, 0, len);
        }
        Ok(files)
    }

    fn reader(self) -> Result<(Reader, assets::ResourceFiles), String> {
        let name = self.path.display().to_string();
        let files = self.files()?;
        let reader = || -> Result<Reader, String> { Ok((Box::new(open_file(&self.path)?), None, name.clone())) };
        Ok((edited_reader(reader, self.patches)?, files))
    }
}

impl App {
    pub(crate) fn shown_map(&self) -> Result<ShownMap, String> {
        let file = self.start.file.as_deref().ok_or("no map is open")?;
        let path = maps_path(file);
        let mut files = vec![(ResourceFile::Local, path.clone())];
        if let Some(disc) = &self.start.bytes {
            let shared = SHARED_CACHES.iter().map(|(which, name)| (*which, format!("{name}.map")));
            files.extend(shared.filter(|(_, name)| disc.has(name)).map(|(which, name)| (which, maps_path(&name))));
        }
        Ok(ShownMap { path, files, patches: self.tags.patches() })
    }

    pub fn open_shown_map_edited(&self) -> Result<AnyMap, String> {
        Ok(self.shown_map()?.open()?.0)
    }

    /// The same as it is in its file, without the edits.
    pub fn open_shown_map(&self) -> Result<AnyMap, String> {
        let map = ShownMap { patches: Vec::new(), ..self.shown_map()? };
        Ok(map.open()?.0)
    }

    /// The sky's light is the only one here ([`super::object_light`]).
    pub(crate) fn light_key(&self) -> LightKey {
        LightKey::default()
    }

    /// No picture is painted on here.
    pub(crate) fn painted_now(&mut self) -> Vec<(TagId, u64)> {
        Vec::new()
    }

    pub(super) fn is_painting(&self) -> bool {
        false
    }

    /// How many pictures the bitmap at `path` has: none is added here.
    pub(crate) fn image_count(&self, path: &str) -> u16 {
        tag_api::bitmap_images(self.shown_tags(), path)
    }

    pub(super) fn grown_now(&self) -> u64 {
        0
    }

    pub(crate) fn painted_shown_map(&mut self) -> Result<ShownMap, String> {
        self.shown_map()
    }

    /// No picture goes with a step of the meshes here.
    pub(super) fn carried_refusal(&self, _serial: u64, _undo: bool) -> Option<String> {
        None
    }

    pub(super) fn carried_follow(&mut self, _serial: u64, _undo: bool) {}

    /// The files its raw pointers select.
    pub fn shown_raw_files(&self) -> Result<assets::ResourceFiles, String> {
        self.shown_map()?.files()
    }

    /// What a preview of `key` is read from.
    pub(crate) fn tag_preview_source(&mut self, key: &TagKey) -> Result<(AnyMap, assets::ResourceFiles, TagId), String> {
        let tag = format!("{}:{}", tags::defs::fourcc_text(key.group), key.path);
        let id = tag_api::find_tag(&self.tags, &tag).ok_or("This level does not have it")?;
        let (map, files) = self.shown_map()?.open()?;
        Ok((map, files, id))
    }

    /// Why a mesh file can't be brought in as a model on a page.
    pub(crate) fn mesh_refusal(&self, _: TagId) -> Option<String> {
        Some("A model made of a file is a new tag, which a package's build adds to a level".to_owned())
    }

    /// Why a look can't have a health of its own on a page.
    pub fn own_health_refusal(&self, _: &Setup, _: usize) -> Option<String> {
        Some(NO_OWN_HEALTH.to_owned())
    }

    pub fn own_health_of(&self, _: &Setup, _: usize) -> Option<OwnHealth> {
        None
    }

    pub fn own_health(&mut self, _: TagId, _: usize) -> Result<OwnHealth, String> {
        Err(NO_OWN_HEALTH.to_owned())
    }

    pub fn wear_own_health(&mut self, _: &Setup, _: usize) -> Result<usize, String> {
        Err(NO_OWN_HEALTH.to_owned())
    }

    /// The map the art screens read from. A page's sessions each count from
    /// the start, so it is the number of the level.
    pub(crate) fn art_map(&self) -> MapKey {
        (self.level, None)
    }
}
