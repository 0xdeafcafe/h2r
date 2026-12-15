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
//! lighting or pack did not write) removes nothing.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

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
    gone.sort();
    Ok(gone)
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
}
