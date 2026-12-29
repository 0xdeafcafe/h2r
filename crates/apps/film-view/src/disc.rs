//! Where the levels are read from.

use std::path::{Path, PathBuf};

use level_view::wire::OpenParams;
use scenario_edit::MapSource;

/// Finds a level by its name. Studio gives the open level with its edits, and
/// the rest from the disc.
pub trait Discs: Send + Sync {
    fn level(&self, map: &str) -> Result<OpenParams, String>;
}

/// The levels of a disc image.
pub struct Iso {
    path: PathBuf,
    maps: Vec<(String, MapSource)>,
}

impl Iso {
    pub fn open(path: &Path) -> Result<Self, String> {
        let maps = MapSource::disc_maps(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self { path: path.to_owned(), maps })
    }
}

impl Discs for Iso {
    fn level(&self, map: &str) -> Result<OpenParams, String> {
        let found = self.maps.iter().find(|(name, _)| name.eq_ignore_ascii_case(map));
        let (name, source) = found.ok_or_else(|| format!("the disc has no level {map}"))?;
        Ok(OpenParams {
            name: name.clone(),
            map: source.path.clone(),
            region: source.region,
            store: None,
            shared: None,
            discs: vec![self.path.clone()],
            bakes: None,
            data: None,
            custom: false,
            objects: Vec::new(),
            keep: false,
        })
    }
}
