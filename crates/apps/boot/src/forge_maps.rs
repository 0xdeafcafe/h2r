//! The maps the lobby's map variant builds from
//! (docs/extensions/forge/forge-map-variants.md, "Materialising for a match"):
//! `forge_build::build` over this machine's disc, written to
//! `<data>/maps/forge-<first 16 hex of the id>/`. `game` may not use
//! `tools`, so the composition root supplies this, through
//! `game::map_variant::install`.
//!
//! The receipt of a built package is its manifest: a package is reused when
//! its manifest's id is the pick's and its files are there.
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use anyhow::Context;
use content::manifest::{MANIFEST_FILE, Manifest};
use content::{MapId, store};
use content_hash::Sha256;
use forge_doc::ForgeDoc;
use game::map_variant::{Maps, Refusal};
use scenario_edit::MapSource;

pub struct DiscMaps {
    disc: PathBuf,
    data: PathBuf,
    maps: OnceLock<Result<Vec<(String, MapSource)>, String>>,
    hashes: Mutex<HashMap<String, Option<Sha256>>>,
}

impl DiscMaps {
    pub fn new(disc: PathBuf, data: PathBuf) -> Self {
        Self {
            disc,
            data,
            maps: OnceLock::new(),
            hashes: Mutex::new(HashMap::new()),
        }
    }

    /// The disc's maps, read once.
    fn read(&self) -> Result<&[(String, MapSource)], String> {
        self.maps
            .get_or_init(|| {
                MapSource::disc_maps(&self.disc)
                    .map_err(|e| format!("The disc's maps do not read ({e})."))
            })
            .as_deref()
            .map_err(Clone::clone)
    }
}

/// Direct Forge starts have no lobby to prepare the editing kit. Leave
/// custom play copies and non-disc levels on their own source.
pub fn prepare_level(
    level: &game::level_boot::Request,
    disc: &std::path::Path,
    data: &std::path::Path,
) -> anyhow::Result<()> {
    use game::map_variant;
    if level.kind != game::level_boot::Kind::Multiplayer
        || level.options.is_some()
        || level.scenario.contains(':')
        || game::map_override::dir().is_some_and(|d| d.join(format!("{}.map", level.name)).is_file())
    {
        return Ok(());
    }
    let maps = DiscMaps::new(disc.to_owned(), data.to_owned());
    if maps.installed(&level.name).is_none() {
        return Ok(());
    }
    let maps: map_variant::SharedMaps = std::sync::Arc::new(Mutex::new(Box::new(maps)));
    if let Some(worker) = map_variant::pick_kit(&level.name, None, game::skulls::DEFAULT_PROFILE, &maps) {
        worker.join().map_err(|_| anyhow::anyhow!("Forge kit build stopped"))?;
    }
    if let Some(why) = map_variant::hold() {
        anyhow::bail!("{why}");
    }
    Ok(())
}

/// Resolve after the boot has installed the offers, before the level
/// loader records the scenario it waits for.
pub fn select_level(level: &mut game::level_boot::Request) -> anyhow::Result<()> {
    let Some(id) = game::map_variant::kit_start() else { return Ok(()) };
    let catalogue = game::map_select::current().context("Forge needs the multiplayer map list")?;
    let map = catalogue.package_map(id)
        .with_context(|| format!("The Forge kit for {} has no installed map slot", level.name))?;
    level.scenario = map.path.clone();
    level.map = map.id;
    Ok(())
}

impl Maps for DiscMaps {
    fn installed(&self, map: &str) -> Option<Sha256> {
        let (_, source) = self
            .read()
            .ok()?
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(map))?;
        *self
            .hashes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(map.to_ascii_lowercase())
            .or_insert_with(|| hash_of(source))
    }

    fn cached(&self, id: &MapId) -> Option<PathBuf> {
        let dir = store::maps_dir(&self.data).join(format!("forge-{}", &id.to_string()[..16]));
        let text = std::fs::read_to_string(dir.join(MANIFEST_FILE)).ok()?;
        let manifest = Manifest::from_toml(&text).ok()?;
        let present = manifest
            .forge
            .iter()
            .all(|l| dir.join(&l.file).is_file() && dir.join(&l.document_file).is_file());
        (manifest.map_id() == *id && manifest.validate_in(&dir).is_ok() && present).then_some(dir)
    }

    fn build(&mut self, doc: &ForgeDoc) -> Result<PathBuf, Refusal> {
        let maps = self
            .read()
            .map_err(|why| Refusal::new("variant_build", why))?;
        let built = forge_build::build_in(doc, &crate::store_status::root(&self.data), |name| {
            maps.iter()
                .find(|(map, _)| map.eq_ignore_ascii_case(name))
                .map(|(_, source)| source.clone())
        })
        .map_err(|e| refusal_of(&doc.title, &e))?;
        let dir = built
            .write_package(&store::maps_dir(&self.data))
            .map_err(|e| refusal_of(&doc.title, &e))?;
        // The lobby can start as soon as this worker returns. The watcher
        // alone leaves a race between Ready and the new slot being visible.
        game::map_select::publish_packages(&self.disc);
        Ok(dir)
    }
}

fn hash_of(source: &MapSource) -> Option<Sha256> {
    use std::io::{Read, Seek, SeekFrom};
    if let Some(bytes) = &source.bytes {
        return Some(Sha256::of(bytes));
    }
    let mut file = std::fs::File::open(&source.path).ok()?;
    let (start, len) = match source.region {
        Some(region) => region,
        None => (0, file.metadata().ok()?.len()),
    };
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = vec![0; usize::try_from(len).ok()?];
    file.read_exact(&mut bytes).ok()?;
    Some(Sha256::of(&bytes))
}

/// The table's refusal a build error is (docs/extensions/forge/forge-map-variants.md,
/// "Rules and limits").
pub fn refusal_of(title: &str, e: &forge_build::Error) -> Refusal {
    use forge_build::Error as E;
    match e {
        E::ExpectedMapId { .. } => Refusal::new(
            "variant_expect",
            format!("{title} did not build to the map its author saved."),
        ),
        E::Print { block, index } => Refusal::new(
            "variant_print",
            format!("{title} does not match this map ({} {index}).", block.name()),
        ),
        E::MissingMap(map) => Refusal::new(
            "variant_base_missing",
            format!("{title} needs {map}, which is not installed."),
        ),
        E::BaseHash { map, .. } => Refusal::new(
            "variant_base_hash",
            format!("{title} was made for another version of {map}."),
        ),
        e => {
            eprintln!("map variant: {title}: {e}");
            Refusal::new("variant_build", format!("{title} could not be built."))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_errors_are_the_tables_refusals() {
        let a = refusal_of(
            "Castle",
            &forge_build::Error::ExpectedMapId {
                expected: MapId([1; 32]),
                actual: MapId([2; 32]),
            },
        );
        assert_eq!(a.code, "variant_expect");
        let b = refusal_of("Castle", &forge_build::Error::MissingMap("lockout".into()));
        assert_eq!(b.sentence, "Castle needs lockout, which is not installed.");
        let c = refusal_of("Castle", &forge_build::Error::BaseType("lockout".into()));
        assert_eq!(c.code, "variant_build");
    }

    #[test]
    fn a_package_is_cached_only_with_its_manifest() {
        let dir = std::env::temp_dir().join(format!("h2-forge-maps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let maps = DiscMaps::new(PathBuf::new(), dir.clone());
        assert_eq!(maps.cached(&MapId([7; 32])), None);
    }
}
