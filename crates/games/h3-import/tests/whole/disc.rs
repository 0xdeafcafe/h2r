//! The disc, the map packs and the extracted Halo 2.

use std::path::{Path, PathBuf};

use h3_import::DiscRef;
use h3_import::h3_store_maps::loose_maps;
use import_check::Faults;
use import_check::store::{Data, linked};

const KNOWN: &str = include_str!("../known.toml");

/// What every test reads.
pub struct Source {
    disc: DiscRef,
    loose: Vec<PathBuf>,
    halo2: PathBuf,
}

impl Source {
    fn find() -> Result<Self, String> {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let iso = import_check::source::disc("H3_ISO", "halo3.iso", here)?;
        let packs = import_check::source::disc("H3X", "h3x", here)?;
        let halo2 = import_check::source::halo2_tags(content::store::tags_root(&content::store::default_data_root()))?;
        Ok(Self { disc: DiscRef::Path(iso), loose: loose_maps(&packs), halo2 })
    }

    pub fn disc(&self) -> &DiscRef {
        &self.disc
    }

    /// The map packs' files.
    pub fn loose(&self) -> &[PathBuf] {
        &self.loose
    }

    /// A data directory for `name` whose store reads the extracted games
    /// and holds nothing of Halo 3.
    pub fn store(&self, name: &str) -> std::io::Result<Data> {
        let data = Data::new(name)?;
        linked(&self.halo2, &content::store::tags_root(data.path()), &["halo3"])?;
        Ok(data)
    }
}

/// Runs `check` as the test of `part` of map `stem`.
pub fn run(part: &str, stem: &str, check: fn(&Source, &str, &mut Faults)) {
    import_check::run("halo3", part, stem, KNOWN, |faults| {
        if let Some(source) = faults.ok("not run", Source::find()) {
            check(&source, stem, faults);
        }
    });
}
