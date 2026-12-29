//! The Halo 1 disc, the Halo PC maps, Halo 2's disc (the campaign's script
//! tables) and the extracted Halo 2.

use std::path::{Path, PathBuf};

const KNOWN: &str = include_str!("../known.toml");

/// Where everything the tests read is.
pub struct Paths {
    pub iso: PathBuf,
    /// The folders of Halo PC's maps, then the community's.
    pub ce: Vec<PathBuf>,
    pub halo2_disc: PathBuf,
    /// The store with Halo 2 extracted; only read.
    pub halo2: PathBuf,
}

/// Each path from its variable, else from `disc/`, or what is missing.
pub fn paths() -> Result<Paths, String> {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let disc = |var: &str, name: &str| import_check::source::disc(var, name, here);
    Ok(Paths {
        iso: disc("H1_ISO", "halo1.iso")?,
        ce: vec![disc("H1PC", "h1pc")?, disc("H1PCCE", "h1pcce")?],
        halo2_disc: disc("H2_DISC", "halo2.iso")?,
        halo2: import_check::source::halo2_tags(content::store::tags_root(&content::store::default_data_root()))?,
    })
}

/// Runs `check` as the test of `part` of map `stem`.
pub fn judge(part: &str, stem: &str, check: impl FnOnce(&mut import_check::Faults)) {
    import_check::run("halo1", part, stem, KNOWN, check);
}
