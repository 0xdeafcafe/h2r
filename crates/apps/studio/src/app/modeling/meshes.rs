//! Where the open map's meshes are read from.

use scenario_edit::MapSource;
use scenario_edit::geometry::RawFiles;

use crate::app::App;
#[cfg(feature = "native")]
use crate::app::edited_map::{AnyMap, ReadSeek, open_reader};

/// The open map's file and the shared caches it reads, with the models
/// brought in as files built into it (`app::mesh_model`). A worker takes it
/// along.
#[derive(Clone)]
pub(crate) struct LevelMeshes {
    source: MapSource,
    #[cfg(feature = "native")]
    models: Option<std::sync::Arc<crate::app::tag_doc::BroughtMap>>,
}

impl App {
    /// The open map, to read its meshes from.
    pub(crate) fn level_meshes(&self) -> Result<LevelMeshes, String> {
        Ok(LevelMeshes {
            source: self.session.source().cloned().ok_or("no scenario is open")?,
            #[cfg(feature = "native")]
            models: self.tags.brought().cloned(),
        })
    }
}

#[cfg(feature = "native")]
impl LevelMeshes {
    pub(crate) fn open(&self) -> Result<(AnyMap, RawFiles<Box<dyn ReadSeek>>), String> {
        let open = |source: &MapSource, models| {
            let (reader, base, len) = source.reader_region().map_err(|e| e.to_string())?;
            let reader = (Box::new(reader) as Box<dyn ReadSeek>, Some((base, len)), source.path.display().to_string());
            let (reader, region, name) = crate::app::mesh_model::with_models(reader, models)?;
            open_reader(reader, region, &name)
        };
        let models = self.models.as_ref();
        let mut files = vec![(map::ResourceFile::Local, open(&self.source, models)?)];
        // One that is missing is said by what needs it, as `RawFiles::open`
        // has it.
        let shared = scenario_edit::geometry::shared_sources(&self.source);
        files.extend(shared.into_iter().filter_map(|(file, source)| Some((file, open(&source, None).ok()?))));
        Ok((open(&self.source, models)?, RawFiles::new(files)))
    }
}

#[cfg(not(feature = "native"))]
impl LevelMeshes {
    pub(crate) fn open(&self) -> Result<(map::Map<scenario_edit::save::MapReader>, RawFiles<scenario_edit::save::MapReader>), String> {
        let map = self.source.open().map_err(|e| e.to_string())?;
        Ok((map, RawFiles::open(&self.source).map_err(|e| e.to_string())?))
    }
}
