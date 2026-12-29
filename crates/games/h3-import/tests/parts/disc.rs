//! The disc, the map packs and Halo 2's names, each read once for all the
//! tests of a process.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use h3_import::DiscRef;
use h3_import::h3_store_import::SourceReader;
use h3_import::h3_store_maps::{Maps, loose_maps};
use h3_map::resource::MapSet;
use h3_map::resource_index::ResourceIndex;
use import_check::Faults;

const KNOWN: &str = include_str!("../known.toml");

/// What every test reads.
pub struct Source {
    disc: DiscRef,
    loose: Vec<PathBuf>,
    /// Halo 2's global material names, which a conversion maps to.
    halo2: Vec<String>,
}

/// The one of this process, or what is missing.
pub fn source() -> Result<&'static Source, String> {
    static SOURCE: OnceLock<Result<Source, String>> = OnceLock::new();
    SOURCE.get_or_init(read).as_ref().map_err(Clone::clone)
}

fn read() -> Result<Source, String> {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let iso = import_check::source::disc("H3_ISO", "halo3.iso", here)?;
    let packs = import_check::source::disc("H3X", "h3x", here)?;
    let tags = import_check::source::halo2_tags(content::store::tags_root(&content::store::default_data_root()))?;
    let mut repo = tags::repo::TagRepo::gameplay(&tags, map::CacheType::Multiplayer).map_err(|e| e.to_string())?;
    let halo2 = h1_objects::base::stored_materials(&mut repo).map_err(|e| format!("Halo 2's global materials: {e}"))?;
    Ok(Source { disc: DiscRef::Path(iso), loose: loose_maps(&packs), halo2 })
}

impl Source {
    pub fn disc(&self) -> &DiscRef {
        &self.disc
    }

    pub fn maps(&self) -> Maps<'_> {
        Maps { disc: &self.disc, loose: &self.loose }
    }

    /// Every map's textures, models and sounds by name: a map's own page may
    /// be in another one. It opens all the maps, so it is made once.
    fn index(&self) -> Result<Arc<ResourceIndex<SourceReader>>, String> {
        static INDEX: OnceLock<Result<Arc<ResourceIndex<SourceReader>>, String>> = OnceLock::new();
        INDEX
            .get_or_init(|| self.maps().resource_index(|_| {}).map(Arc::new).map_err(|e| format!("the resource index: {e:#}")))
            .clone()
    }

    /// Map `stem` with its shared maps and the resource index, a reader of
    /// its own.
    pub fn set(&self, stem: &str) -> Result<MapSet<SourceReader>, String> {
        let mut set = self.maps().open_set(stem).map_err(|e| e.to_string())?;
        set.resources = Some(self.index()?);
        Ok(set)
    }

    /// The global material names a conversion of `set` indexes: Halo 2's,
    /// then the map's own.
    pub fn globals(&self, set: &mut MapSet<SourceReader>) -> h3_convert::Result<Vec<String>> {
        let own = h3_convert::materials::read_globals(&mut set.main)?;
        Ok(h3_convert::materials::globals(&self.halo2, &own))
    }
}

/// Runs `check` as the test of `part` of map `stem`.
pub fn run(part: &str, stem: &str, check: fn(&Source, &str, &mut Faults)) {
    import_check::run("halo3", part, stem, KNOWN, |faults| {
        if let Some(source) = faults.ok("not run", source()) {
            check(source, stem, faults);
        }
    });
}
