//! [`build_map`]: [`build`] on a map file's bytes, the one path `h2 package
//! build` and the game's [`PackageRewrite`](crate::PackageRewrite) share, so
//! both write the same bytes for the same inputs.
//!
//! [`build_map_settled`] is the same build for the game
//! (docs/tools/workspace/asset-store.md, "Conflicts"): a package refused for this map,
//! or with an item that fails, is off for it, whole, and the rest still apply. [`build_map_streamed`]
//! is that build on a map read by offset, whose raw data and BSP regions
//! stay in the source.
use std::collections::BTreeSet;
use std::io::Cursor;

use content::package::{MapScope, Refusal};
use content::patch::{Overlay, OverlayView, Reader};
use map::build::{BuildLayout, StreamedBuild, TagSet};
use map::CacheType;

use crate::assets::Assets;
use crate::base::Base;
use crate::build::{
    Loaded, Report, Shading, Target, Unpin, build_over, build_refusing, wants_shading,
};
use crate::unpin::MapUnpin;

/// A map's class, from its header's cache type. The two shared maps are
/// `shared`.
pub fn scope_of(cache_type: CacheType) -> MapScope {
    match cache_type {
        CacheType::Multiplayer => MapScope::Multiplayer,
        CacheType::Campaign => MapScope::Campaign,
        CacheType::MainMenu => MapScope::Mainmenu,
        _ => MapScope::Shared,
    }
}

/// The class `bytes`' header gives, if it reads as a map header.
pub fn scope_of_bytes(bytes: &[u8]) -> Option<MapScope> {
    map::Header::read_region(&mut Cursor::new(bytes), 0, bytes.len() as u64)
        .ok()
        .map(|h| scope_of(h.cache_type))
}

/// Decompose `base`, apply `packages` for `target` through [`build`] and
/// lay the map out again. A tag the base pins is laid out anew through the
/// map's reader ([`MapUnpin`]) when an item changes it; when the reader
/// cannot be made, such an item stops the build instead.
pub fn build_map(
    base: &[u8],
    packages: &[Loaded],
    target: &Target<'_>,
) -> Result<(Vec<u8>, Report), String> {
    build_map_laid_out(base, packages, target).map(|b| (b.bytes, b.report))
}

/// A map [`build_map_laid_out`] built, with where things went in it.
#[derive(Debug)]
pub struct BuiltMap<T = Vec<u8>> {
    pub bytes: T,
    pub report: Report,
    /// The builder's layout of the file.
    pub layout: BuildLayout,
    /// Each raw resource the build placed, as (file offset, length).
    pub raw: Vec<(u64, u64)>,
}

/// [`build_map`], keeping the layout: the level images
/// ([`crate::level`]) name the raw resources a build placed by where they
/// went.
pub fn build_map_laid_out(
    base: &[u8],
    packages: &[Loaded],
    target: &Target<'_>,
) -> Result<BuiltMap, String> {
    let base = base.into();
    let (set, report, _) = settle(base, packages, target, None, None, false)?;
    finish(set, report, base)
}

/// [`build_map`], with what an item asks of the game's other maps read from
/// `assets`.
pub(crate) fn build_map_with(
    base: &[u8],
    packages: &[Loaded],
    target: &Target<'_>,
    assets: Option<&mut dyn Assets>,
) -> Result<(Vec<u8>, Report), String> {
    let base = base.into();
    let (set, report, _) = settle(base, packages, target, None, assets, false)?;
    finish(set, report, base).map(|b| (b.bytes, b.report))
}

/// [`build_map_laid_out`] with the conflict table
/// (docs/tools/workspace/asset-store.md, "Conflicts"). An item that is refused (a
/// `from`, `was` or `replaces` that does not match what the base holds, a
/// key the map lacks, a second override of one asset, a patch of an asset
/// an earlier package overrides whole without naming its hash), or that
/// fails in any other way, turns its package off for this map, whole, with
/// the reason in [`Report::refused`], and so is every package that requires
/// one off; the other packages still apply. A package in `strict` is ours: it
/// stops the build instead, with the item's line. Nothing is applied in
/// part: a package is taken out by building the map again without it.
///
/// `assets` gives the asset hashes of the base, what a `was` or `replaces`
/// names ([`crate::assets`]); with `None` a tag's own hash stands for its
/// asset's, so `h2 package build`'s checks and a build on an invented map
/// run with no store.
pub fn build_map_settled<'a>(
    base: impl Into<Base<'a>>,
    packages: &[Loaded],
    target: &Target<'_>,
    strict: &BTreeSet<String>,
    assets: Option<&mut dyn Assets>,
) -> Result<BuiltMap, String> {
    let base = base.into();
    let (set, report, _) = settle(base, packages, target, Some(strict), assets, false)?;
    finish(set, report, base)
}

/// `build` over `packages`, for a map that must be served: where no item of one
/// is at fault but the map does not build with them all (it is over its size
/// or its tag memory), the last in load order that is not in `strict` is off,
/// and what requires it, until it builds. With none of them left the map's
/// own error stands. What was built, and what is off with why.
pub(crate) fn build_with_fewer<T>(
    packages: &[Loaded],
    strict: &BTreeSet<String>,
    mut build: impl FnMut(&[Loaded]) -> Result<T, String>,
) -> Result<(T, Vec<Refusal>), String> {
    let mut left = packages.to_vec();
    let mut off: Vec<Refusal> = Vec::new();
    loop {
        let why = match build(&left) {
            Ok(built) => return Ok((built, off)),
            Err(why) => why,
        };
        let theirs = left.iter().rev().map(|p| p.package.name()).find(|n| !strict.contains(*n));
        let Some(last) = theirs.map(str::to_owned) else {
            return Err(why);
        };
        crate::build::turn_off(&mut off, &left, &last, format!("the level does not build with it: {why}"));
        left.retain(|p| !off.iter().any(|r| r.package == p.package.name()));
    }
}

/// Resolve package conflicts against a freshly compiled scenario image.
/// The sandbox's slot size can exceed the ordinary multiplayer limit.
/// `tree` is where a `take` item's tag is read.
pub(crate) fn build_sandbox_items(
    base: Base<'_>,
    packages: &[Loaded],
    target: &Target<'_>,
    strict: &BTreeSet<String>,
    limit: Option<u64>,
    tree: &std::path::Path,
    sandboxes: &crate::sandbox::Resolved,
) -> Result<BuiltMap<Overlay>, String> {
    let mut assets = crate::assets::OfMap::of_map(base).with_tree(Some(tree));
    let (mut set, mut report, snapshot) =
        settle(base, packages, target, Some(strict), Some(&mut assets), true)?;
    set.file_size_limit = limit;
    // The base closure is already covered. Plan the final package units
    // only after settle has removed refused items, including the model,
    // physics and graph references the compiler just installed.
    let drives = tags::facets::drives();
    let units = crate::sandbox_source::unbound_units(&set, &drives);
    if !units.is_empty() && drives.makers.iter().any(|m| m.prepare_for_override()
        && sandboxes.sources().any(|s| s.movement.word() == m.model())) {
        let (image, _) = lay_over(&set, base, snapshot.as_ref())?;
        let mut source = base;
        let reader = Reader::new(OverlayView { overlay: &image, base: &mut source });
        let map = map::Map::from_reader(reader).map_err(|e| e.to_string())?;
        let mut shared = tag_repo_build::SharedFiles::default();
        let image = tag_repo_build::MapSource::new(tags::schema::Schema::builtin(), map, &mut shared)
            .map_err(|e| e.to_string())?;
        let donors = tags::repo::TagRepo::open(tree).map_err(|e| e.to_string())?;
        let (added, notes) = crate::sandbox_source::finish_units(&mut set, image, donors, sandboxes, drives, &units)?;
        report.added.extend(added);
        for note in notes {
            logging::info!(target: "vehicle", "{note}");
            report.notes.push(note);
        }
    }
    let (mut bytes, layout) = lay_over(&set, base, snapshot.as_ref())?;
    put_tail(&set, &mut report, &mut bytes, base)?;
    let raw = placements(&set, &layout);
    Ok(BuiltMap { bytes, layout, raw, report })
}

/// A map [`build_map_streamed`] built: `overlay` over the base.
#[derive(Debug)]
pub struct StreamedMap {
    pub overlay: Overlay,
    pub report: Report,
    pub layout: BuildLayout,
}

/// The game's build of a map of any size: [`build_map_settled`] (with
/// `strict`; or, with `None`, every refusal a failure as in
/// [`build_map`]) on a map read by offset, decomposed with its file prefix
/// left in the source (`TagSet::from_map_streamed`). Only the header, the
/// index, the names and the metadata are read into memory; the raw data
/// and BSP regions stay in `base`, which the build reads once more, a
/// megabyte at a time, for the checksum. The output is the buffered
/// build's bytes. A package whose item writes the file prefix in memory is
/// refused for the map by name ([`crate::build`]'s `STREAMED_PREFIX`).
pub fn build_map_streamed(
    base: Base<'_>,
    packages: &[Loaded],
    target: &Target<'_>,
    strict: Option<&BTreeSet<String>>,
    assets: Option<&mut dyn Assets>,
) -> Result<StreamedMap, String> {
    let (set, mut report, snapshot) = settle(base, packages, target, strict, assets, true)?;
    let (mut overlay, layout) = lay_over(&set, base, snapshot.as_ref())?;
    put_tail(&set, &mut report, &mut overlay, base)?;
    Ok(StreamedMap {
        overlay,
        report,
        layout,
    })
}

/// Build the streamed `set` over the file it was decomposed from: `base`,
/// or `snapshot` over it when an item pinned the set again
/// ([`crate::build`]'s `snapshot_over`). The result is one overlay over
/// `base`.
pub(crate) fn lay_over(
    set: &TagSet,
    base: Base<'_>,
    snapshot: Option<&Overlay>,
) -> Result<(Overlay, BuildLayout), String> {
    let mut source = base;
    let built = match snapshot {
        None => set.build_streamed(&mut base.reader()),
        Some(overlay) => set.build_streamed(&mut Reader::new(OverlayView {
            overlay,
            base: &mut source,
        })),
    };
    let (build, layout) = built.map_err(|e| format!("building the map: {e}"))?;
    let len = snapshot.map_or(base.len(), Overlay::len);
    let mine = over(len, build);
    Ok((
        match snapshot {
            Some(s) => s.then(&mine),
            None => mine,
        },
        layout,
    ))
}

/// A streamed build as an overlay over the `base_len` bytes it was built
/// from.
pub(crate) fn over(base_len: u64, build: StreamedBuild) -> Overlay {
    let mut overlay = Overlay::new(base_len);
    overlay.set_len(build.base);
    for (at, bytes) in build.runs {
        overlay.write_owned(at, bytes);
    }
    debug_assert_eq!(overlay.len(), build.len);
    overlay
}

/// Put what follows the map after the one `overlay` makes of `base`.
fn put_tail(set: &TagSet, report: &mut Report, overlay: &mut Overlay, base: Base<'_>) -> Result<(), String> {
    let mut source = base;
    let built = Reader::new(OverlayView { overlay: &*overlay, base: &mut source });
    report.tail = forge_doc::tail::of(base.reader(), built, report.laid.as_ref(), &mut report.skipped)?;
    let at = tail_at(set, report, overlay.len())?;
    if !report.tail.is_empty() {
        overlay.write(at, &report.tail);
    }
    Ok(())
}

/// Where the report's tail goes in a built map of `len` bytes: its end, when
/// the file has the room.
fn tail_at(set: &TagSet, report: &Report, len: u64) -> Result<u64, String> {
    let whole = len + report.tail.len() as u64;
    match set.file_size_limit {
        Some(limit) if set.check_file_size && !report.tail.is_empty() && whole > limit => Err(format!(
            "the map with what follows it (its flags' areas) is {whole} bytes, over the {limit} its place in the game holds"
        )),
        _ => Ok(len),
    }
}

/// Lay the set out in memory.
fn finish(set: TagSet, mut report: Report, base: Base<'_>) -> Result<BuiltMap, String> {
    let (mut bytes, layout) = set
        .build()
        .map_err(|e| format!("building the map: {e}"))?;
    let built = Cursor::new(bytes.as_slice());
    report.tail = forge_doc::tail::of(base.reader(), built, report.laid.as_ref(), &mut report.skipped)?;
    tail_at(&set, &report, bytes.len() as u64)?;
    bytes.extend_from_slice(&report.tail);
    let raw = placements(&set, &layout);
    Ok(BuiltMap {
        bytes,
        report,
        layout,
        raw,
    })
}

fn placements(set: &TagSet, layout: &BuildLayout) -> Vec<(u64, u64)> {
    layout.raw.iter().zip(&set.raw)
        .map(|(&at, r)| (u64::from(at), r.bytes.len() as u64))
        .collect()
}

/// Decompose `base` and apply `packages`. With `strict`, an item that is
/// refused or fails leaves its package off ([`build_map_settled`]) and the map
/// is built again without it; without, it stops the build.
fn settle(
    base: Base<'_>,
    packages: &[Loaded],
    target: &Target<'_>,
    strict: Option<&BTreeSet<String>>,
    mut assets: Option<&mut dyn Assets>,
    streamed: bool,
) -> Result<(TagSet, Report, Option<Overlay>), String> {
    #[cfg(not(feature = "game"))]
    crate::without_game::stop(packages, target)?;
    let Some(strict) = strict else {
        return match attempt(base, packages, target, None, assets, streamed) {
            Ok(built) => Ok(built),
            Err(Broke::Failed(why)) => Err(why),
            // No package is left off here.
            Err(Broke::Off { package, why }) => unreachable!("{package}: {why}"),
        };
    };
    let mut left: Vec<Loaded> = packages.to_vec();
    let mut refused: Vec<Refusal> = Vec::new();
    loop {
        match attempt(
            base,
            &left,
            target,
            Some(strict),
            crate::assets::lend(&mut assets),
            streamed,
        ) {
            Ok((set, mut report, snapshot)) => {
                report.refused = refused;
                return Ok((set, report, snapshot));
            }
            Err(Broke::Failed(why)) => return Err(why),
            Err(Broke::Off { package, why }) => {
                crate::build::turn_off(&mut refused, &left, &package, why);
                left.retain(|p| !refused.iter().any(|r| r.package == p.package.name()));
            }
        }
    }
}

/// Why an attempt to build the map stopped: it does not build, or not with
/// this package.
enum Broke {
    Failed(String),
    Off { package: String, why: String },
}

/// Decompose `base` once and apply `packages`. With `strict`, a package that
/// is not in it can be left off ([`build_map_settled`]).
fn attempt(
    base: Base<'_>,
    packages: &[Loaded],
    target: &Target<'_>,
    strict: Option<&BTreeSet<String>>,
    mut assets: Option<&mut dyn Assets>,
    streamed: bool,
) -> Result<(TagSet, Report, Option<Overlay>), Broke> {
    let mut map = base.map().map_err(|e| Broke::Failed(format!("not a map: {e}")))?;
    let unpin = MapUnpin::new(&mut map);
    let decomposed = if streamed {
        TagSet::from_map_streamed(&mut map)
    } else {
        TagSet::from_map(&mut map)
    };
    let mut set =
        decomposed.map_err(|e| Broke::Failed(format!("decomposing the map: {e}")))?;
    // A tag laid out anew can land past the old metadata's end; the same
    // lift `ui_kit::retail_edits` makes, and the build's size check still
    // runs.
    set.check_tag_memory = false;
    // The base was served from its slot, so the rebuild is held to that
    // slot's limit, not the cache type's.
    set.file_size_limit = served_file_limit(set.cache_type, &set.name);
    if let Some(p) = set.pinned.as_mut() {
        // Room in the index for the tags the packages add.
        p.clear_index_tail();
    }
    let reader = unpin.as_ref().ok().map(|u| u as &dyn Unpin);
    // What a `model` item draws with is read from the base map, once.
    let shading: Option<Result<Shading, String>> = wants_shading(packages, target)
        .then(|| Shading::read(&mut map).map_err(|e| format!("{e:#}")));
    let read = |said: String| match &unpin {
        Ok(_) => said,
        Err(why) => format!("{said} (the map's reader: {why})"),
    };
    let stopped = |e: crate::build::BuildError| Broke::Failed(read(e.to_string()));
    // A streamed set's items lay the map out over the base it reads.
    let streamed = streamed.then_some(base);
    let (report, snapshot) = match strict {
        Some(strict) => build_refusing(
            &mut set,
            packages,
            target,
            reader,
            shading.as_ref(),
            strict,
            crate::assets::lend(&mut assets),
            streamed,
        )
        .map_err(|s| match s {
            crate::build::Stopped::Failed(e) => stopped(e),
            crate::build::Stopped::Off { error, refused } => Broke::Off {
                why: if refused { error.why.clone() } else { read(error.item()) },
                package: error.package,
            },
        })?,
        None => build_over(&mut set, packages, target, reader, shading.as_ref(), assets, streamed)
            .map_err(stopped)?,
    };
    Ok((set, report, snapshot))
}

/// The file size a map of `cache_type` named `name` (the header's) may be
/// rebuilt to, where it is not the cache type's: a converted Halo 1
/// campaign level is read from the native campaign slots, which the header
/// validator answers for by that name (`game::campaign_cache`), so its limit
/// is `NATIVE_CAMPAIGN_FILE_LIMIT`. A loose image has no store entry.
/// Only `level_sandbox::file_size_limit` uses the higher store limit.
pub(crate) fn served_file_limit(cache_type: CacheType, name: &str) -> Option<u64> {
    (cache_type == CacheType::Campaign
        && game_registry::of_campaign_level(name).is_some())
    .then_some(u64::from(map::writer::NATIVE_CAMPAIGN_FILE_LIMIT))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_too_big_with_every_package_is_built_with_fewer() {
        use crate::tests::pkg;
        let set = [
            pkg("ours", &[], &[], &[]),
            pkg("a", &[], &[], &[]),
            pkg("b", &[], &[], &[]),
            pkg("c", &["b"], &[], &[]),
            pkg("ours-too", &[], &[], &[]),
        ];
        let strict: BTreeSet<String> = ["ours".to_owned(), "ours-too".to_owned()].into();
        let holding = |most: usize| {
            build_with_fewer(&set, &strict, |left| {
                let names: Vec<String> = left.iter().map(|p| p.package.name().to_owned()).collect();
                if names.len() > most { Err(format!("{} is too many", names.len())) } else { Ok(names) }
            })
        };
        assert!(holding(5).unwrap().1.is_empty());
        // The last of theirs goes first, then what it leaves too big.
        let (built, off) = holding(3).unwrap();
        assert_eq!(built, ["ours", "a", "ours-too"]);
        assert_eq!(off.iter().map(|r| r.package.as_str()).collect::<Vec<_>>(), ["c", "b"]);
        assert!(off[1].why.contains("does not build with it: 4 is too many"), "{off:?}");
        assert_eq!(holding(2).unwrap().0, ["ours", "ours-too"]);
        assert_eq!(holding(1).unwrap_err(), "2 is too many");
    }

    #[test]
    fn a_halo_1_campaign_image_is_rebuilt_under_the_native_campaign_limit() {
        crate::register_games();
        let native = u64::from(map::writer::NATIVE_CAMPAIGN_FILE_LIMIT);
        assert_eq!(served_file_limit(CacheType::Campaign, "a10"), Some(native));
        assert_eq!(served_file_limit(CacheType::Campaign, "D40"), Some(native));
        // Retail campaigns, other types and other names keep the type's.
        assert_eq!(served_file_limit(CacheType::Campaign, "04a_gasgiant"), None);
        assert_eq!(served_file_limit(CacheType::Multiplayer, "a10"), None);
        assert!(native > map::writer::cache_size_limit(CacheType::Campaign).unwrap());
    }
}
