//! BSP folders an earlier import left (docs/games/h3/import.md, "Stale
//! BSP folders").
//!
//! An import writes each BSP's texture and water packs to
//! `<data>/materials/<stem>-bsp<N>/` (a composed campaign's slots) and
//! `<data>/materials/<stem>-source-bsp<N>/` (a composed campaign's source
//! BSPs). A converter that composes a level differently, or a level with
//! fewer BSPs, leaves folders the new import does not write. After an
//! import that wrote a pack for every BSP of its output, [`sweep`] removes
//! the map's folders it wrote nothing into. An incomplete import (a BSP's
//! lighting or pack did not write) removes nothing. The same import
//! removes the map's Halo 3 import lightmap bundles it did not write.
//!
//! A map with no level entry (its import failed, or its entry is gone)
//! keeps no folders: [`sweep_unlisted`] removes them after every run.
//! Nothing in an import reads a folder of an earlier run: a skipped map is
//! known by the store's recorded hash, and a resumed or batched run
//! converts the maps it is given from the disc.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use level_packs::lightmap_bundle::{self, Bundle};
use level_packs::texture_pack::DIRECTORY;

/// The BSP number of a folder `<stem>-bsp<N>` or `<stem>-source-bsp<N>`
/// of `stem`, or `None` for another folder.
fn of_map(name: &str, stem: &str) -> Option<u32> {
    let rest = name.strip_prefix(stem)?;
    let rest = rest.strip_prefix("-source").unwrap_or(rest);
    let n = rest.strip_prefix("-bsp")?;
    (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then(|| n.parse().ok())?
}

/// Whether a file directly in `dir` was written at or after `since`.
fn written_since(dir: &Path, since: SystemTime) -> bool {
    hostfs::read_dir(dir).into_iter().flatten().flatten().any(|e| {
        e.metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t >= since)
    })
}

/// After a map's import: when every BSP `0..bsps` of `output` (the stem
/// its deferred packs are written under, `<stem>` or `<stem>-source`) has
/// a folder written at or after `since`, remove each folder of `stem`
/// under `<data>/materials/` written before it. Returns the folders
/// removed; none when the import was incomplete.
pub fn sweep(
    data: &Path,
    stem: &str,
    output: &str,
    bsps: usize,
    since: SystemTime,
) -> std::io::Result<Vec<PathBuf>> {
    let root = data.join(DIRECTORY);
    let complete = (0..bsps).all(|n| written_since(&root.join(format!("{output}-bsp{n}")), since));
    if bsps == 0 || !complete {
        return Ok(Vec::new());
    }
    let mut gone = Vec::new();
    let Ok(entries) = hostfs::read_dir(&root) else {
        return Ok(gone);
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if of_map(&name, stem).is_none() || !e.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let dir = e.path();
        if written_since(&dir, since) {
            continue;
        }
        hostfs::remove_dir_all(&dir)?;
        gone.push(dir);
    }
    sweep_bundles(&data.join(lightmap_bundle::DIRECTORY), stem, since, &mut gone)?;
    gone.sort();
    Ok(gone)
}

/// The map `stem` of a folder `<stem>-bsp<N>` or `<stem>-source-bsp<N>`.
fn stem_of(name: &str) -> Option<&str> {
    let (stem, n) = name.rsplit_once("-bsp")?;
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let stem = stem.strip_suffix("-source").unwrap_or(stem);
    (!stem.is_empty()).then_some(stem)
}

/// The folders of `stem`'s own under `<data>/<directory>/`.
fn dirs_of(data: &Path, directory: &str, stem: &str) -> Vec<PathBuf> {
    let entries = hostfs::read_dir(data.join(directory)).into_iter().flatten().flatten();
    let own = entries.filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && of_map(&e.file_name().to_string_lossy(), stem).is_some());
    own.map(|e| e.path()).collect()
}

/// What the import wrote for the level `stem` outside the tag store: the
/// files of its pack folders and its import lightmap bundles. Our own
/// bakes are not among them.
pub fn files_of_level(data: &Path, stem: &str) -> Vec<PathBuf> {
    let packs = dirs_of(data, DIRECTORY, stem).into_iter().flat_map(|dir| {
        let files = hostfs::read_dir(dir).into_iter().flatten().flatten();
        files.filter(|e| e.file_type().is_ok_and(|t| t.is_file())).map(|e| e.path()).collect::<Vec<_>>()
    });
    let mut out: Vec<PathBuf> = packs.chain(dirs_of(data, lightmap_bundle::DIRECTORY, stem).iter().flat_map(|d| import_bundles(d))).collect();
    out.sort();
    out
}

/// The files directly in `dir` that are Halo 3 import lightmap bundles
/// (`<hash>.h2lm` whose manifest is [`Manifest::is_import`]); our own bakes
/// and any file that does not read are not.
fn import_bundles(dir: &Path) -> Vec<PathBuf> {
    hostfs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == lightmap_bundle::EXTENSION))
        .filter(|p| Bundle::read_manifest(p).is_ok_and(|m| m.is_import()))
        .collect()
}

fn modified(path: &Path) -> Option<SystemTime> {
    hostfs::metadata(path).ok()?.modified().ok()
}

/// The newest write to `dir` or a file directly in it.
fn newest_write(dir: &Path) -> SystemTime {
    hostfs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| modified(&e.path()))
        .chain(modified(dir))
        .max()
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

/// After an import run: remove what maps with no level entry
/// (`<data>/tags/halo3/levels/<stem>.toml`) left behind. For each such
/// map, its `<data>/materials/<stem>[-source]-bsp<N>/` folders and the Halo 3
/// import bundles in its `<data>/lightmaps/<stem>-bsp<N>/` (our own bakes
/// stay) go when
///
/// - the map is in `failed` (this run tried it and left it unlisted), or
/// - nothing was written there in the last `grace`, so a map another
///   process is converting now (its entry is written at its end) stays.
///
/// Nothing is removed when the store lists no Halo 3 level. Returns the
/// paths removed.
pub fn sweep_unlisted(
    data: &Path,
    failed: &[String],
    now: SystemTime,
    grace: Duration,
) -> std::io::Result<Vec<PathBuf>> {
    let tags = content::store::tags_root(data);
    // A deleted level can come back while its files are there.
    let listed: BTreeSet<String> = h1_store::LevelEntry::list_in(h1_store::key::Game::Halo3, &tags)
        .into_iter()
        .chain(h1_store::away::held(h1_store::key::Game::Halo3, &tags))
        .map(|e| e.stem.to_ascii_lowercase())
        .collect();
    let mut gone = Vec::new();
    if listed.is_empty() {
        return Ok(gone);
    }
    let old = now.checked_sub(grace).unwrap_or(SystemTime::UNIX_EPOCH);
    for (root, is_materials) in [(DIRECTORY, true), (lightmap_bundle::DIRECTORY, false)] {
        let Ok(entries) = hostfs::read_dir(data.join(root)) else {
            continue;
        };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(stem) = stem_of(&name) else { continue };
            if listed.contains(&stem.to_ascii_lowercase()) || !e.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let dir = e.path();
            let ours = failed.iter().any(|f| f.eq_ignore_ascii_case(stem));
            if !ours && newest_write(&dir) > old {
                continue;
            }
            if is_materials {
                hostfs::remove_dir_all(&dir)?;
                gone.push(dir);
            } else {
                for bundle in import_bundles(&dir) {
                    hostfs::remove_file(&bundle)?;
                    gone.push(bundle);
                }
                // An emptied folder goes; one holding a bake stays.
                let _ = hostfs::remove_dir(&dir);
            }
        }
    }
    gone.sort();
    Ok(gone)
}

/// Remove the Halo 3 import bundles of `stem` under `<data>/lightmaps/`
/// that were written before `since`: ones an earlier import wrote for a
/// structure checksum or a BSP this import does not write.
fn sweep_bundles(root: &Path, stem: &str, since: SystemTime, gone: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let Ok(entries) = hostfs::read_dir(root) else {
        return Ok(());
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with(&format!("{stem}-source")) || of_map(&name, stem).is_none() || !e.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let dir = e.path();
        for bundle in import_bundles(&dir) {
            if modified(&bundle).is_some_and(|t| t < since) {
                hostfs::remove_file(&bundle)?;
                gone.push(bundle);
            }
        }
        let _ = hostfs::remove_dir(&dir);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn pack(dir: &Path, when: Option<SystemTime>) {
        std::fs::create_dir_all(dir).unwrap();
        let f = std::fs::File::create(dir.join("textures.h2tp")).unwrap();
        if let Some(t) = when {
            f.set_modified(t).unwrap();
            age_dir(dir, t);
        }
    }

    #[test]
    fn names_of_the_map() {
        assert_eq!(of_map("guardian-bsp0", "guardian"), Some(0));
        assert_eq!(of_map("guardian-source-bsp12", "guardian"), Some(12));
        assert_eq!(of_map("guardian-bspx", "guardian"), None);
        assert_eq!(of_map("guardian-bsp", "guardian"), None);
        assert_eq!(of_map("guardians-bsp0", "guardian"), None);
        assert_eq!(of_map("riverworld-bsp0", "guardian"), None);
    }

    #[test]
    fn a_complete_import_removes_the_folders_it_did_not_write() {
        let data = tempfile::tempdir().unwrap();
        let m = data.path().join(DIRECTORY);
        let since = SystemTime::now() - Duration::from_secs(60);
        let old = Some(since - Duration::from_secs(3600));
        // This run: a composed campaign's two slots and two source BSPs.
        for d in ["c-bsp0", "c-bsp1", "c-source-bsp0", "c-source-bsp1"] {
            pack(&m.join(d), None);
        }
        // An earlier import: a third slot, a third source BSP, and another
        // map's folder.
        for d in ["c-bsp2", "c-source-bsp2", "other-bsp0"] {
            pack(&m.join(d), old);
        }
        let gone = sweep(data.path(), "c", "c-source", 2, since).unwrap();
        assert_eq!(gone, vec![m.join("c-bsp2"), m.join("c-source-bsp2")]);
        for d in ["c-bsp0", "c-bsp1", "c-source-bsp0", "c-source-bsp1", "other-bsp0"] {
            assert!(m.join(d).is_dir(), "{d} stays");
        }
    }

    #[test]
    fn a_levels_own_files_are_its_packs() {
        let data = tempfile::tempdir().unwrap();
        let m = data.path().join(DIRECTORY);
        for d in ["c-bsp0", "c-source-bsp1", "cold-bsp0"] {
            pack(&m.join(d), None);
        }
        // Not an import's bundle, so not the import's to give.
        let bakes = data.path().join(lightmap_bundle::DIRECTORY).join("c-bsp0");
        std::fs::create_dir_all(&bakes).unwrap();
        std::fs::write(bakes.join("own.h2lm"), b"a bake").unwrap();
        let want = [m.join("c-bsp0/textures.h2tp"), m.join("c-source-bsp1/textures.h2tp")];
        assert_eq!(files_of_level(data.path(), "c"), want);
    }

    #[test]
    fn an_incomplete_import_removes_nothing() {
        let data = tempfile::tempdir().unwrap();
        let m = data.path().join(DIRECTORY);
        let since = SystemTime::now() - Duration::from_secs(60);
        let old = Some(since - Duration::from_secs(3600));
        pack(&m.join("c-bsp0"), None);
        // BSP 1's pack did not write this run.
        pack(&m.join("c-bsp1"), old);
        pack(&m.join("c-bsp2"), old);
        assert!(sweep(data.path(), "c", "c", 2, since).unwrap().is_empty());
        assert!(m.join("c-bsp2").is_dir());
    }

    /// A bundle file in `dir` of `tier`, written at `when` (now when `None`).
    /// A folder last written at `t`, as an old leftover's is: the sweep
    /// reads the folder's own time beside its files'.
    fn age_dir(dir: &Path, t: SystemTime) {
        std::fs::File::open(dir).unwrap().set_modified(t).unwrap();
    }

    fn bundle(dir: &Path, name: &str, tier: &str, when: Option<SystemTime>) -> PathBuf {
        use level_packs::lightmap_bundle::{Bundle, Manifest};
        use content_hash::Sha256;
        std::fs::create_dir_all(dir).unwrap();
        let manifest = Manifest::new("m", 1, 2, 0, Sha256::of(name.as_bytes()), tier, 1, Vec::new());
        let path = dir.join(format!("{name}.h2lm"));
        Bundle::halo2(manifest, Vec::new()).write(&path).unwrap();
        if let Some(t) = when {
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(t).unwrap();
            age_dir(dir, t);
        }
        path
    }

    #[test]
    fn a_complete_import_removes_the_import_bundles_it_did_not_write() {
        let data = tempfile::tempdir().unwrap();
        let m = data.path().join(DIRECTORY);
        let l = data.path().join(lightmap_bundle::DIRECTORY);
        let since = SystemTime::now() - Duration::from_secs(60);
        let old = Some(since - Duration::from_secs(3600));
        pack(&m.join("c-bsp0"), None);
        let kept = bundle(&l.join("c-bsp0"), "new", "import", None);
        let stale = bundle(&l.join("c-bsp0"), "old", "import", old);
        let bake = bundle(&l.join("c-bsp0"), "bake", "standard", old);
        // A BSP this import does not have: only an import bundle there.
        let extra = bundle(&l.join("c-bsp3"), "extra", "import", old);
        let other = bundle(&l.join("other-bsp0"), "other", "import", old);
        let gone = sweep(data.path(), "c", "c", 1, since).unwrap();
        assert_eq!(gone, {
            let mut v = vec![stale.clone(), extra.clone()];
            v.sort();
            v
        });
        assert!(kept.is_file() && bake.is_file() && other.is_file());
        assert!(!l.join("c-bsp3").exists(), "the emptied folder goes");
    }

    /// A level entry file of the Halo 3 store.
    fn listed(data: &Path, stem: &str) {
        let tags = content::store::tags_root(data);
        let entry = h1_store::LevelEntry {
            stem: stem.into(),
            kind: h1_store::LevelKind::Multiplayer,
            source: h1_store::SourceKind::Disc,
            sandbox: "halo3".into(),
            scenario: tags::repo::TagKey::new(map::FourCC(*b"scnr"), stem),
            variants: Default::default(),
            info: h1_store::LevelInfo::default(),
        };
        let dir = tags.join("halo3").join("levels");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{stem}.toml")), entry.to_toml()).unwrap();
    }

    #[test]
    fn a_map_with_no_level_entry_keeps_no_folders() {
        let data = tempfile::tempdir().unwrap();
        let m = data.path().join(DIRECTORY);
        let l = data.path().join(lightmap_bundle::DIRECTORY);
        let now = SystemTime::now();
        let old = Some(now - Duration::from_secs(3 * 3600));
        let grace = Duration::from_secs(3600);
        listed(data.path(), "guardian");
        pack(&m.join("guardian-bsp0"), old);
        // A failed map this run wrote just now; an old leftover of another;
        // one another process is writing now.
        for d in ["010_jungle-bsp0", "010_jungle-source-bsp1"] {
            pack(&m.join(d), None);
        }
        pack(&m.join("gone-bsp0"), old);
        pack(&m.join("busy-bsp0"), None);
        let bundle_of_failed = bundle(&l.join("010_jungle-bsp0"), "j", "import", None);
        let bundle_of_gone = bundle(&l.join("gone-bsp0"), "g", "import", old);
        let bake_of_gone = bundle(&l.join("gone-bsp1"), "b", "standard", old);
        let listed_bundle = bundle(&l.join("guardian-bsp0"), "k", "import", old);
        let failed = vec!["010_jungle".to_owned()];
        let gone = sweep_unlisted(data.path(), &failed, now, grace).unwrap();
        assert_eq!(gone.len(), 5, "{gone:?}");
        for d in ["010_jungle-bsp0", "010_jungle-source-bsp1", "gone-bsp0"] {
            assert!(!m.join(d).exists(), "{d} goes");
        }
        assert!(!bundle_of_failed.exists() && !bundle_of_gone.exists());
        assert!(m.join("guardian-bsp0").is_dir() && m.join("busy-bsp0").is_dir(), "listed and busy stay");
        assert!(bake_of_gone.is_file() && listed_bundle.is_file(), "a bake and a listed map's bundle stay");
    }

    #[test]
    fn a_store_with_no_halo_3_level_removes_nothing() {
        let data = tempfile::tempdir().unwrap();
        let m = data.path().join(DIRECTORY);
        pack(&m.join("x-bsp0"), Some(SystemTime::UNIX_EPOCH));
        let none = sweep_unlisted(data.path(), &["x".into()], SystemTime::now(), Duration::ZERO).unwrap();
        assert!(none.is_empty() && m.join("x-bsp0").is_dir());
    }
}
