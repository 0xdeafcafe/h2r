//! Halo 2's shared tags extracted into the data root's tag store in the
//! browser (docs/apps/web-runtime/web-content.md, "Halo 2's tags"): the
//! store the Halo 1 import reads its templates from.
//!
//! The extraction is `h2 tags extract`'s: `tag_repo_build::drive::extract`
//! over the maps of the page's Halo 2 disc, read in place
//! (`h1_import::disc::DiscRef`). Some of the AI styles, character and shader
//! templates live outside the shared caches. Extract their loose tags too.
//! Halo 1 levels still build their own scenarios from their own disc.
//!
//! A store extracted from this disc stays: [`stamp`] names the disc and the
//! extractor, `<tags>/web-extract.stamp` records it after a run, and a run
//! that finds the same stamp and a recorded store reads no map
//! ([`Outcome::Kept`]).

use h1_import::disc::DiscRef;
use h1_import::import::halo2_extracted;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use tag_repo_build::drive::{DiscEntry, MapInfo, Run, SHARED_CACHES, disc_entries, extract};
use tag_repo_build::{EXTRACT_VERSION, extract::file_hash};
use tags::repo::TagRepo;
use tags::repo::store::MapSet;

/// The record of the disc a store was extracted from.
pub const STAMP_FILE: &str = "web-extract.stamp";

/// What an extraction did.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The store holds this disc's tags from an earlier visit; no map was read.
    Kept,
    /// Maps read and stored.
    Extracted {
        /// Maps extracted.
        maps: usize,
        /// Tags new to the store.
        new: usize,
        /// Raw resource bytes new to the store.
        raw_bytes: u64,
    },
}

impl Outcome {
    /// The outcome as a line for the visitor.
    pub fn line(&self) -> String {
        match self {
            Outcome::Kept => "Halo 2 tags: kept from an earlier visit (the disc is the same), nothing read".into(),
            Outcome::Extracted { maps, new, raw_bytes } => format!(
                "Halo 2 tags: {new} tags from {maps} maps stored ({} MB of resources)",
                raw_bytes >> 20
            ),
        }
    }
}

/// What names the disc and the extractor: the disc's size, the wanted maps'
/// places on it, the extractor's version and the tag file format's.
pub fn stamp(disc_len: u64, wanted: &[DiscEntry]) -> String {
    let mut text = format!(
        "halo2 disc {disc_len}\nextractor {EXTRACT_VERSION}\nformat {}\n",
        tags::repo::format::VERSION
    );
    for e in wanted {
        text.push_str(&format!("map {} {} {}\n", e.stem, e.base, e.len));
    }
    text
}

// These exports supply AI styles (including the Sentinel), Marine ranks
// and terrain shaders missing from the shared caches.
const TEMPLATE_MAPS: [&str; 4] = ["01a_tutorial", "03a_oldmombasa", "04b_floodlab", "07a_highcharity"];

/// The extraction order also determines the stamp. A store made with an
/// incomplete set of templates must be extended before the next import.
pub fn wanted(entries: &[DiscEntry]) -> Result<Vec<DiscEntry>, String> {
    SHARED_CACHES
        .iter()
        .chain(&TEMPLATE_MAPS)
        .map(|s| {
            entries
                .iter()
                .find(|e| e.stem == *s)
                .cloned()
                .ok_or_else(|| format!("the Halo 2 disc has no {s}.map"))
        })
        .collect()
}

fn region_hash(disc: &DiscRef, e: &DiscEntry) -> Result<String, String> {
    let mut s = disc.stream().map_err(|x| format!("{}: {x}", disc.label()))?;
    s.seek(SeekFrom::Start(e.base)).map_err(|x| format!("{}.map: {x}", e.stem))?;
    file_hash(s.take(e.len)).map_err(|x| format!("hashing {}.map: {x}", e.stem))
}

/// Extract Halo 2's shared tags from `halo2` into the store under `data`,
/// unless the store already holds them from this disc. `say` takes the
/// plan, each map done and the outcome; `progress(done, total, stem)` each
/// map as the extraction first opens it.
pub fn extract_shared(
    halo2: &DiscRef,
    data: &Path,
    say: &mut dyn FnMut(String),
    progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<Outcome, String> {
    let name = |e: String| format!("Halo 2 tags: not extracted: {e}");
    let mut iso = halo2.open().map_err(|e| name(e.to_string()))?;
    let entries = disc_entries(&mut iso).map_err(|e| name(e.to_string()))?;
    let wanted = wanted(&entries).map_err(name)?;
    let disc_len = vfs_len(halo2);
    let want_stamp = stamp(disc_len, &wanted);
    let root = content::store::tags_root(data);
    let stamp_path = root.join(STAMP_FILE);
    if halo2_extracted(&root)
        && hostfs::read_to_string(&stamp_path).is_ok_and(|have| have == want_stamp)
    {
        return Ok(Outcome::Kept);
    }
    say(format!("Halo 2 tags: reading {} maps from the disc", wanted.len()));
    let mut infos = Vec::new();
    for e in &wanted {
        infos.push(MapInfo {
            stem: e.stem.clone(),
            set: MapSet::Disc,
            hash: region_hash(halo2, e)?,
        });
    }
    let mut repo = TagRepo::create(&root).map_err(|e| name(e.to_string()))?;
    let mut opened: Vec<String> = Vec::new();
    let mut open = |stem: &str| -> tags::repo::Result<map::Map<h1_import::disc::Stream>> {
        if !opened.iter().any(|o| o == stem) {
            progress(opened.len(), wanted.len(), stem);
            opened.push(stem.to_owned());
        }
        let e = wanted
            .iter()
            .find(|e| e.stem == stem)
            .ok_or_else(|| tags::repo::Error::Invalid(format!("{stem}.map is not wanted")))?;
        let stream = halo2
            .stream()
            .map_err(|x| tags::repo::Error::Invalid(format!("{}: {x}", halo2.label())))?;
        map::Map::from_region(stream, e.base, e.len)
            .map_err(|x| tags::repo::Error::Invalid(format!("{stem}.map: {x}")))
    };
    let mut new = 0usize;
    let mut raw = 0u64;
    let mut maps = 0usize;
    let mut on_plan = |_: &tag_repo_build::Plan| {};
    let mut on_map = |w: &tag_repo_build::extract::MapWork, r: &tags::repo::store::PutReport| {
        maps += 1;
        new += r.new;
        raw += r.raw_new.1;
        say(format!(
            "Halo 2 tags: {}: {} new, {} refused, {} MB of resources",
            w.map,
            r.new,
            r.refused.len(),
            r.raw_new.1 >> 20
        ));
    };
    let done = extract(
        &mut repo,
        &infos,
        Run::default(),
        &mut open,
        &mut on_plan,
        &mut on_map,
    )
    .map_err(|e| name(e.to_string()))?;
    // Current for the maps' hashes though the stamp was not (a store from
    // another route): the stamp is written, and nothing was read but hashes.
    hostfs::write(&stamp_path, &want_stamp).map_err(|e| name(format!("{}: {e}", stamp_path.display())))?;
    if done.is_none() {
        return Ok(Outcome::Kept);
    }
    Ok(Outcome::Extracted { maps, new, raw_bytes: raw })
}

fn vfs_len(disc: &DiscRef) -> u64 {
    match disc {
        DiscRef::Reader { reader, .. } => reader.size(),
        DiscRef::Path(p) => hostfs::metadata(p).map_or(0, |m| m.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(stem: &str, base: u64, len: u64) -> DiscEntry {
        DiscEntry { stem: stem.into(), base, len }
    }

    #[test]
    fn shared_caches_precede_the_character_and_shader_templates() {
        let mut all = vec![e("ascension", 1, 2), e("shared", 3, 4), e("single_player_shared", 5, 6), e("mainmenu", 7, 8)];
        let caches = stamp(100, &[all[3].clone(), all[1].clone(), all[2].clone()]);
        assert_eq!(wanted(&all).unwrap_err(), "the Halo 2 disc has no 01a_tutorial.map");
        all.extend(TEMPLATE_MAPS.iter().rev().map(|name| e(name, 10, 1)));
        let w = wanted(&all).unwrap();
        assert_eq!(
            w.iter().map(|x| x.stem.as_str()).collect::<Vec<_>>(),
            ["mainmenu", "shared", "single_player_shared", "01a_tutorial", "03a_oldmombasa", "04b_floodlab", "07a_highcharity"]
        );
        assert_ne!(caches, stamp(100, &w));
    }

    #[test]
    fn a_disc_without_a_cache_names_it() {
        let all = [e("mainmenu", 1, 2), e("shared", 3, 4)];
        assert_eq!(wanted(&all).unwrap_err(), "the Halo 2 disc has no single_player_shared.map");
    }

    #[test]
    fn the_stamp_changes_with_the_disc_and_the_maps_place() {
        let a = stamp(100, &[e("shared", 1, 2)]);
        assert_eq!(a, stamp(100, &[e("shared", 1, 2)]));
        assert_ne!(a, stamp(101, &[e("shared", 1, 2)]));
        assert_ne!(a, stamp(100, &[e("shared", 1, 3)]));
        assert!(a.contains("map shared 1 2\n"));
    }

    #[test]
    fn the_outcome_lines_say_what_a_visit_skipped() {
        assert!(Outcome::Kept.line().contains("kept from an earlier visit"));
        let x = Outcome::Extracted { maps: 3, new: 10, raw_bytes: 5 << 20 };
        assert_eq!(x.line(), "Halo 2 tags: 10 tags from 3 maps stored (5 MB of resources)");
    }
}
