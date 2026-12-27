//! The open map as the page reads it for what a screen draws, under the
//! names of the native build's (`app::tag_browse`): its own file and the
//! disc's shared caches, with the unsaved edits of its tags laid over it. A
//! read of them runs inside `app::art_reads`', which waits for the bytes the
//! page has not got yet (`h2_web::on_demand`).

use std::path::PathBuf;

use h2_web::scenario::maps_path;
use map::{Map, MapReader, NativeMap, ResourceFile};
use scenario_edit::geometry::SHARED_CACHES;

use super::App;
use super::art_reads::MapKey;
use super::edited_map::{AnyMap, Reader, edited_reader, open_reader};

/// The open map as it is now, to be opened.
pub(crate) struct ShownMap {
    path: PathBuf,
    /// The files its raw pointers select.
    files: Vec<(ResourceFile, PathBuf)>,
    patches: Vec<(u32, Vec<u8>)>,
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

    fn reader(self) -> Result<(Reader, assets::ResourceFiles), String> {
        let name = self.path.display().to_string();
        let open = |path: &PathBuf| hostfs::portable::File::open(path).map_err(|e| format!("{}: {e}", path.display()));
        let mut files = assets::ResourceFiles::new();
        for (which, path) in &self.files {
            let file = open(path)?;
            let len = file.metadata().map_err(|e| format!("{}: {e}", path.display()))?.len();
            files.set_reader(*which, file, 0, len);
        }
        let reader = || -> Result<Reader, String> { Ok((Box::new(open(&self.path)?), None, name.clone())) };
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

    /// The map the art screens read from. A page's sessions each count from
    /// the start, so it is the number of the level.
    pub(crate) fn art_map(&self) -> MapKey {
        (self.level, None)
    }
}
