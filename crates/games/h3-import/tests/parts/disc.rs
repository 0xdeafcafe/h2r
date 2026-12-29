//! The disc, the map packs and Halo 2's names, each read once for all the
//! tests of a process.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use h1_objects::particles::ParticleShader;
use h3_convert::scenario;
use h3_import::DiscRef;
use h3_import::h3_store_import::SourceReader;
use h3_import::h3_store_maps::{Maps, loose_maps};
use h3_map::resource::MapSet;
use h3_map::resource_index::ResourceIndex;
use import_check::Faults;
use tags::repo::TagKey;

const KNOWN: &str = include_str!("../known.toml");

/// What every test reads.
pub struct Source {
    disc: DiscRef,
    loose: Vec<PathBuf>,
    /// Halo 2's global material names, which a conversion maps to.
    halo2: Vec<String>,
    /// The two particle shaders a converted effect names.
    particles: Result<Vec<ParticleShader>, String>,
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
    let particles = h3_import::h3_store_import::halo2_particle_shaders(&repo).map_err(|e| format!("{e:#}"));
    Ok(Source { disc: DiscRef::Path(iso), loose: loose_maps(&packs), halo2, particles })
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
            .get_or_init(|| self.maps().resource_index(|line| eprintln!("{line}")).map(Arc::new).map_err(|e| format!("the resource index: {e:#}")))
            .clone()
    }

    /// Map `stem` with its shared maps and the resource index, a reader of
    /// its own.
    pub fn set(&self, stem: &str) -> Result<MapSet<SourceReader>, String> {
        let mut set = self.maps().open_set(stem).map_err(|e| e.to_string())?;
        set.resources = Some(self.index()?);
        Ok(set)
    }

    /// Halo 2's global material names.
    pub fn halo2(&self) -> &[String] {
        &self.halo2
    }

    /// Halo 2's particle shaders, for the effects.
    pub fn particles(&self) -> Result<&[ParticleShader], String> {
        self.particles.as_deref().map_err(Clone::clone)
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

/// What every key of an imported Halo 3 tag starts with.
pub const PREFIX: &str = "halo3\\";

/// A map with its shared maps.
pub type Set = MapSet<SourceReader>;

/// The scenario of `set` as the import reads it, with what of its
/// structures' own objects did not read.
pub fn scenario_source(set: &mut Set) -> h3_convert::Result<(scenario::Source, Vec<(TagKey, String)>)> {
    let id = set.main.singleton(h3_map::FourCc::new("scnr").expect("fourcc"))?;
    let path = set.main.tag_name(id).unwrap_or("").to_owned();
    let tag = set.main.read_typed(id)?;
    let mut src = scenario::read(&set.main, &tag.root, &path)?;
    scenario::read_flock_params(&mut set.main, &mut src);
    let lost = h3_import::h3_store_level::environment_objects(set, &mut src, &scenario::placed_ids(&tag.root));
    Ok((src, lost))
}

/// The checkout's `content/`, where a level's own fog and sky are.
pub fn content() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3).expect("the repository").join("content")
}
