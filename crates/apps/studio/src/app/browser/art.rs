//! The open map as the page reads it for what a screen draws, under the
//! names of the native build's (`app::tag_browse`): its own file and the
//! disc's shared caches, with the unsaved edits of its tags laid over it. A
//! read of them runs inside `app::art_reads`', which waits for the bytes the
//! page has not got yet (`h2_web::on_demand`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use h2_web::scenario::maps_path;
use map::{Map, MapReader, NativeMap, ResourceFile, TagId};
use scenario_edit::geometry::SHARED_CACHES;
use tags::repo::TagKey;

use super::{App, tag_api};
use super::art_reads::MapKey;
use super::edited_map::{AnyMap, Longer, Reader, edited_reader, open_reader, with_moved};
use super::mesh_model::{with_models, with_resources};
use super::model_view::Painting;
use super::tag_doc::BroughtMap;

/// The open map as it is now, to be opened.
pub(crate) struct ShownMap {
    path: PathBuf,
    /// The files its raw pointers select.
    files: Vec<(ResourceFile, PathBuf)>,
    patches: Vec<(u32, Vec<u8>)>,
    longer: Longer,
    /// What is painted on its pictures.
    painting: Painting,
    /// It with the models brought in from files.
    models: Option<Arc<BroughtMap>>,
    /// The names the edits added, and the index of the first
    /// ([`TagDoc::strings_from`](super::tag_doc::TagDoc::strings_from)).
    strings: (usize, Vec<String>),
}

fn open_file(path: &Path) -> Result<hostfs::portable::File, String> {
    hostfs::portable::File::open(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn reader_at(path: &Path) -> Result<Reader, String> {
    Ok((Box::new(open_file(path)?), None, path.display().to_string()))
}

impl ShownMap {
    /// The same with what is painted on its pictures, and with the pictures
    /// that are new.
    pub(crate) fn with_painting(self, painting: Painting) -> Self {
        Self { painting, ..self }
    }

    /// The same to be opened once more, without what is painted on it.
    pub(crate) fn unpainted(&self) -> Self {
        Self { path: self.path.clone(), files: self.files.clone(), patches: self.patches.clone(), longer: self.longer.clone(), painting: Painting::default(), models: self.models.clone(), strings: self.strings.clone() }
    }

    /// The map, and the files its raw pointers select.
    pub(crate) fn open(self) -> Result<(AnyMap, assets::ResourceFiles), String> {
        let (first, names) = self.strings.clone();
        let ((r, region, name), files) = self.reader()?;
        let mut map = open_reader(r, region, &name)?;
        map.add_strings(first, &names);
        Ok((map, files))
    }

    /// The same, for the game's own loader.
    pub(crate) fn open_native(self) -> Result<(NativeMap, assets::ResourceFiles), String> {
        let (first, names) = self.strings.clone();
        let ((r, _, name), files) = self.reader()?;
        let r: Box<dyn MapReader> = Box::new(r);
        let mut map = Map::from_reader(r).map_err(|e| format!("{name}: {e}"))?;
        map.add_strings(first, &names);
        Ok((map, files))
    }

    /// The files its raw pointers select, with what is painted on its
    /// pictures.
    pub(crate) fn painted_files(self) -> Result<assets::ResourceFiles, String> {
        let mut files = self.files()?;
        self.painting.lay(&mut files)?;
        Ok(files)
    }

    fn files(&self) -> Result<assets::ResourceFiles, String> {
        let mut files = assets::ResourceFiles::new();
        for (which, path) in &self.files {
            let file = open_file(path)?;
            let len = file.metadata().map_err(|e| format!("{}: {e}", path.display()))?.len();
            files.set_reader(*which, file, 0, len);
        }
        Ok(with_resources(files, self.models.as_ref()))
    }

    fn reader(self) -> Result<(Reader, assets::ResourceFiles), String> {
        let mut files = self.files()?;
        let moved = self.painting.lay(&mut files)?;
        let reader = || with_models(reader_at(&self.path)?, self.models.as_ref());
        Ok((with_moved(|| edited_reader(reader, self.patches.clone()), &self.longer, &moved)?, files))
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
        let strings = self.tags.strings_from();
        Ok(ShownMap { path, files, patches: self.tags.patches(), longer: Longer::of(&self.tags), painting: Painting::default(), models: self.tags.brought().cloned(), strings })
    }

    /// The reader of the open map's file, the only one there is.
    pub(super) fn reader_of(&self, _map: &str) -> Result<Reader, String> {
        reader_at(&maps_path(self.start.file.as_deref().ok_or("no map is open")?))
    }

    pub fn open_shown_map_edited(&self) -> Result<AnyMap, String> {
        Ok(self.shown_map()?.open()?.0)
    }

    /// The same as it is in its file, without the edits.
    pub fn open_shown_map(&self) -> Result<AnyMap, String> {
        let map = ShownMap { patches: Vec::new(), longer: Longer::default(), models: None, strings: Default::default(), ..self.shown_map()? };
        Ok(map.open()?.0)
    }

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

    /// The map the art screens read from. A page's sessions each count from
    /// the start, so it is the number of the level.
    pub(crate) fn art_map(&self) -> MapKey {
        (self.level, None)
    }
}
