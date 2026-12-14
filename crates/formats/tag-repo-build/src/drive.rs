//! The driver of `h2 tags extract`, over any reader: which maps, in which
//! order, planned against the store and run (docs/formats/tags/tag-repo.md).
//!
//! The CLI feeds it the files of a disc image it opened by path; the browser
//! feeds it the maps of the page's Halo 2 disc read in place. Both run the
//! same [`extract::plan_sets`] and [`extract::update`] (the work), and this
//! module's choice of which maps and in which order: the shared caches first,
//! so their tags are the main files of the keys the maps share.
use crate::extract::{Layouts, MapWork, Plan, SharedFiles, Updated, plan_sets, update};
use map::{Map, ResourceFile};
use std::collections::BTreeMap;
use std::io::{Read, Seek};
use tags::repo::store::{MapSet, PutReport};
use tags::repo::{Error, Result, TagRepo};
use tags::schema::Schema;

/// The maps that are shared caches: every other map reads resources from them.
pub const SHARED_CACHES: [&str; 3] = ["mainmenu", "shared", "single_player_shared"];

/// The resource file a shared cache's stem names.
pub fn shared_file(stem: &str) -> Option<ResourceFile> {
    match stem {
        "mainmenu" => Some(ResourceFile::MainMenu),
        "shared" => Some(ResourceFile::Shared),
        "single_player_shared" => Some(ResourceFile::SinglePlayerShared),
        _ => None,
    }
}

/// One map of a disc, as the driver plans it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapInfo {
    /// The map's name (`shared` for `shared.map`).
    pub stem: String,
    /// The set it belongs to.
    pub set: MapSet,
    /// SHA-256 of the map file (hex): the disc's identity ([`crate::extract::file_hash`]).
    pub hash: String,
}

/// A map file in a disc image: its stem and where it lies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscEntry {
    /// The map's name.
    pub stem: String,
    /// The file's offset in the image.
    pub base: u64,
    /// The file's length.
    pub len: u64,
}

/// The `.map` files of the XDVDFS image `iso`, in directory order; a name
/// met twice is its first.
pub fn disc_entries<R: Read + Seek>(iso: &mut xiso::Xiso<R>) -> Result<Vec<DiscEntry>> {
    let entries = iso.entries().map_err(|e| Error::Invalid(format!("disc: {e}")))?;
    let mut out: Vec<DiscEntry> = Vec::new();
    for e in entries {
        let file = e.path.rsplit(['/', '\\']).next().unwrap_or("");
        let Some(stem) = file.strip_suffix(".map") else {
            continue;
        };
        if e.is_dir || out.iter().any(|o| o.stem == stem) {
            continue;
        }
        out.push(DiscEntry {
            stem: stem.to_owned(),
            base: iso.partition_offset() + u64::from(e.sector) * xiso::SECTOR,
            len: e.size.into(),
        });
    }
    Ok(out)
}

/// The order maps are extracted in: shared caches first, then by name.
pub fn extraction_order<'a>(all: &'a [MapInfo], wanted: Option<&[String]>) -> Vec<&'a MapInfo> {
    let mut maps: Vec<&MapInfo> = all
        .iter()
        .filter(|s| wanted.is_none_or(|w| w.contains(&s.stem)))
        .collect();
    maps.sort_by_key(|s| (shared_file(&s.stem).is_none(), s.stem.clone()));
    maps
}

/// What a run is asked to do.
#[derive(Clone, Copy, Debug, Default)]
pub struct Run<'a> {
    /// Only these maps (stems); none is all of `all`.
    pub wanted: Option<&'a [String]>,
    /// Check each tag against the map as it is stored.
    pub verify: bool,
    /// Take only the groups whose layout moved from maps already stored
    /// (`--update`), rather than every map again.
    pub only_moved: bool,
}

/// Bring the store `repo` up to date with `all`. `open` gives a map by stem
/// (every stem of `all`: the shared caches are opened up front, for the
/// maps that read them). `on_plan` is told the plan when there is work and
/// `on_map` each map done. `Ok(None)` when the store is current and nothing
/// was opened.
pub fn extract<R: Read + Seek>(
    repo: &mut TagRepo,
    all: &[MapInfo],
    run: Run<'_>,
    open: &mut dyn FnMut(&str) -> Result<Map<R>>,
    on_plan: &mut dyn FnMut(&Plan),
    on_map: &mut dyn FnMut(&MapWork, &PutReport),
) -> Result<Option<Updated>> {
    let schema = Schema::builtin();
    let maps = extraction_order(all, run.wanted);
    if maps.is_empty() {
        return Err(Error::Invalid("no maps to extract".into()));
    }
    let disc: Vec<(String, String)> = maps.iter().map(|m| (m.stem.clone(), m.hash.clone())).collect();
    let sets: BTreeMap<String, MapSet> = maps.iter().map(|m| (m.stem.clone(), m.set)).collect();
    let layouts = Layouts::new(schema);
    let plan = plan_sets(repo, &layouts, &disc, &sets, !run.only_moved)?;
    if plan.is_empty() {
        return Ok(None);
    }
    on_plan(&plan);
    let mut shared = SharedFiles::default();
    for m in all {
        if let Some(f) = shared_file(&m.stem) {
            shared.set(schema, f, open(&m.stem)?)?;
        }
    }
    update(repo, &plan, &layouts, schema, &mut shared, open, run.verify, on_map).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(stem: &str) -> MapInfo {
        MapInfo { stem: stem.into(), set: MapSet::Disc, hash: "00".into() }
    }

    #[test]
    fn shared_caches_come_first_then_names() {
        let all = [info("zanzibar"), info("shared"), info("ascension"), info("mainmenu")];
        let order: Vec<_> = extraction_order(&all, None).iter().map(|m| m.stem.as_str()).collect();
        assert_eq!(order, ["mainmenu", "shared", "ascension", "zanzibar"]);
    }

    #[test]
    fn wanted_names_filter_the_maps() {
        let all = [info("zanzibar"), info("shared"), info("ascension")];
        let w = ["shared".to_owned()];
        let order: Vec<_> = extraction_order(&all, Some(&w)).iter().map(|m| m.stem.as_str()).collect();
        assert_eq!(order, ["shared"]);
    }

    #[test]
    fn only_the_three_caches_are_shared() {
        assert!(SHARED_CACHES.iter().all(|s| shared_file(s).is_some()));
        assert!(shared_file("lockout").is_none());
    }
}
