//! `h2x/`: Xbox-format Halo 2 cache maps kept beside the Halo 2 disc
//! (`disc/h2x/derelict.map`). They are not on the retail disc or the Map
//! Pack. Each is an ordinary version 8 cache map that reads the disc's
//! `mainmenu` and `shared` caches, so the tag tree extracts them beside the
//! disc's maps (docs/formats/tags/tag-repo.md, "h2x maps"). Read-only;
//! nothing is copied, and map files are never committed.

use hostfs::PathExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use tag_repo_build::compile::DiscMap;
use tags::repo::store::{MapSet, is_shared_cache};

/// The environment variable naming the folder (`H2_H2X_DIR`), as
/// `H2_MAPPACK_ISO` does the Map Pack's path. `H2_H2X=0` (or `false`, `no`,
/// `off`) switches the auto-discovery of [`near`] off.
pub const ENV: &str = "H2_H2X_DIR";

/// The folder's name beside the Halo 2 disc.
pub const DIR_NAME: &str = "h2x";

/// The folder with the disc: `$H2_H2X_DIR`, else `h2x/` in the disc's
/// directory (a folder `disc` is looked in, then its parent). None when
/// `H2_H2X` is off or there is no such folder.
pub fn near(disc: &Path) -> Option<PathBuf> {
    let off = std::env::var("H2_H2X").is_ok_and(|v| {
        ["0", "false", "no", "off"].contains(&v.trim().to_ascii_lowercase().as_str())
    });
    if off {
        return None;
    }
    if let Some(p) = std::env::var_os(ENV).filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(p));
    }
    beside(disc)
}

/// `h2x/` next to `disc` (no environment).
pub fn beside(disc: &Path) -> Option<PathBuf> {
    let parent = match disc.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let dirs: Vec<&Path> = if disc.fs_is_dir() {
        vec![disc, parent]
    } else {
        vec![parent]
    };
    dirs.into_iter()
        .map(|d| d.join(DIR_NAME))
        .find(|d| d.fs_is_dir())
}

/// Whether `head` (a map file's first bytes) is a Halo 2 Xbox cache map:
/// `daeh`, version 8.
pub fn is_xbox_cache_head(head: &[u8]) -> bool {
    head.len() >= 8
        && &head[0..4] == b"daeh"
        && u32::from_le_bytes([head[4], head[5], head[6], head[7]]) == 8
}

/// The maps of the folder `dir` as extraction inputs: each `.map` whose
/// header is a version 8 cache, named in lower case, in name order. A shared
/// cache in the folder is the disc's, not an h2x map, and is left out. A
/// `.map` that is not a version 8 cache is an error naming it.
pub fn disc_maps(dir: &Path) -> Result<Vec<DiscMap>> {
    use std::io::Read;
    let rd = hostfs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))?;
    let mut out = Vec::new();
    for e in rd.flatten() {
        let path = e.path();
        if !path.fs_is_file()
            || !path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("map"))
        {
            continue;
        }
        let Some(stem) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::to_ascii_lowercase)
        else {
            continue;
        };
        if is_shared_cache(&stem) {
            continue;
        }
        let mut head = [0u8; 8];
        let mut f = hostfs::File::open(&path)?;
        if f.read_exact(&mut head).is_err() || !is_xbox_cache_head(&head) {
            bail!(
                "{} is not a Halo 2 Xbox cache map (header `daeh`, version 8)",
                path.display()
            );
        }
        out.push(DiscMap {
            stem,
            len: hostfs::metadata(&path)?.len(),
            path,
            base: 0,
            set: MapSet::H2x,
        });
    }
    if out.is_empty() {
        bail!("{} holds no Halo 2 Xbox cache maps", dir.display());
    }
    out.sort_by(|a, b| a.stem.cmp(&b.stem));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("h2-h2x-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn head(version: u8) -> Vec<u8> {
        let mut b = b"daeh".to_vec();
        b.extend([version, 0, 0, 0]);
        b.extend([0u8; 16]);
        b
    }

    #[test]
    fn head_check() {
        assert!(is_xbox_cache_head(&head(8)));
        assert!(!is_xbox_cache_head(&head(7)));
        assert!(!is_xbox_cache_head(b"head\x08\0\0\0"));
        assert!(!is_xbox_cache_head(b"daeh"));
    }

    #[test]
    fn lists_maps_lowercased_and_sorted_without_shared_caches() {
        let d = tmp("list");
        std::fs::write(d.join("HighPlains2.map"), head(8)).unwrap();
        std::fs::write(d.join("derelict.map"), head(8)).unwrap();
        std::fs::write(d.join("shared.map"), head(8)).unwrap();
        std::fs::write(d.join("notes.txt"), b"x").unwrap();
        let maps = disc_maps(&d).unwrap();
        let names: Vec<_> = maps.iter().map(|m| m.stem.as_str()).collect();
        assert_eq!(names, ["derelict", "highplains2"]);
        assert!(maps.iter().all(|m| m.set == MapSet::H2x && m.base == 0));
        assert_eq!(maps[0].len, 24);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn refuses_other_versions_and_empty_folders() {
        let d = tmp("bad");
        assert!(disc_maps(&d).is_err());
        std::fs::write(d.join("pc.map"), head(13)).unwrap();
        let e = disc_maps(&d).unwrap_err().to_string();
        assert!(e.contains("pc.map") && e.contains("version 8"), "{e}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn beside_finds_h2x_next_to_the_disc() {
        let d = tmp("beside");
        std::fs::create_dir_all(d.join("h2x")).unwrap();
        std::fs::write(d.join("halo2.iso"), b"").unwrap();
        assert_eq!(beside(&d.join("halo2.iso")), Some(d.join("h2x")));
        assert_eq!(beside(&d), Some(d.join("h2x")));
        std::fs::remove_dir_all(d.join("h2x")).unwrap();
        assert_eq!(beside(&d.join("halo2.iso")), None);
        let _ = std::fs::remove_dir_all(&d);
    }
}
