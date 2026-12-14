//! Which maps an app bundle carries (`maps=demo|all|external`, docs/apps/cli/building.md),
//! and the data seed for the Multiplayer Map Pack and imported levels.
//!
//! * `demo` is [`crate::layout::DISC_FILES`]: the menu, the shared maps, The
//!   Heretic and Zanzibar, about 1 GB.
//! * `all` is the whole disc, every campaign and multiplayer map, plus the
//!   map pack when a `mappack.iso` is given.
//! * `external` leaves the disc out of an Apple app. The device reads its
//!   ISO from Games/halo2.iso and any Map Pack offers from Games/h2data.
//!
//! The map pack is not on the game disc. On the Mac, `h2 play` installs it
//! into the data root's hard disk as nine 1.0 content packages
//! (`h2 import-mappack`, docs/formats/content/map-pack.md section 8):
//! `<data>/disk/Partition1/TDATA/4D530064/$c/<offer id>/`. A device's data
//! root is writable but empty at install, so `build.sh` runs the same import
//! into `bootcache/`[`SEED_DIR`] in the bundle, and the app copies that tree
//! into its data root at launch ([`seed`], from `Layout::install_content`). The seed
//! rides in `bootcache/` because that folder is already in both Xcode
//! projects; `Layout::prepare` copies only the top level's files into the
//! boot cache, so the seed directory never lands there.

use std::collections::BTreeSet;
use std::io::{self, Read, Seek};
use std::path::{Path, PathBuf};

/// The data-root seed's directory inside the bundled boot cache.
pub const SEED_DIR: &str = "h2data";

/// What `pack --maps` copies from the disc.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Maps {
    /// [`crate::layout::DISC_FILES`] only.
    #[default]
    Demo,
    /// Every file on the disc.
    All,
    /// Apple only. No disc or Map Pack in the signed bundle.
    External,
}

impl Maps {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "demo" => Some(Maps::Demo),
            "all" => Some(Maps::All),
            "external" => Some(Maps::External),
            _ => None,
        }
    }

    /// Whether the disc entry at `path` (as `xiso` names it, from the root)
    /// goes in the bundle.
    pub fn wants(self, path: &str, is_dir: bool) -> bool {
        match self {
            Maps::Demo => xiso::subset_matches(path, is_dir, crate::layout::DISC_FILES),
            Maps::All => true,
            Maps::External => false,
        }
    }

    pub fn validate(self, platform: crate::layout::Platform) -> anyhow::Result<()> {
        anyhow::ensure!(
            self != Maps::External || platform.uses_framework(),
            "--maps external requires --platform ios or tvos"
        );
        Ok(())
    }
}

/// Keep the folder reference for Xcode, removing extracted disc files
/// and the previous build's bundled Map Pack, including any nested data.
pub fn prepare_external(out: &Path) -> io::Result<()> {
    let disc = out.join("disc");
    let cache = out.join("bootcache");
    if disc.is_symlink() || cache.is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "linked app output directory",
        ));
    }
    std::fs::create_dir_all(&disc)?;
    prune(&disc, &BTreeSet::new())?;
    let seed = cache.join(SEED_DIR);
    match std::fs::symlink_metadata(&seed) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(seed),
        Ok(_) => std::fs::remove_file(seed),
    }
}

/// Pack one bounded XISO file. A different disc revision can have a map
/// with exactly the same length. Compare in chunks before deciding to keep
/// an existing file, so incremental packs leave unchanged resources alone.
pub fn pack_file(mut source: impl Read + Seek, size: u64, dest: &Path) -> io::Result<bool> {
    // Rewinding a FileSlice returns to the start of this file inside the
    // XISO, not the start of the image or the caller's last read position.
    source.rewind()?;
    if std::fs::symlink_metadata(dest).is_ok_and(|m| m.is_file() && m.len() == size) {
        let mut current = std::fs::File::open(dest)?;
        let mut image = vec![0u8; 256 * 1024];
        let mut packed = vec![0u8; image.len()];
        let mut left = size;
        while left > 0 {
            let n = left.min(image.len() as u64) as usize;
            source.read_exact(&mut image[..n])?;
            current.read_exact(&mut packed[..n])?;
            if image[..n] != packed[..n] {
                break;
            }
            left -= n as u64;
        }
        if left == 0 {
            return Ok(false);
        }
        source.rewind()?;
    }
    let tmp = dest.with_added_extension("partial");
    remove_interrupted_copy(&tmp)?;
    let mut output = std::fs::File::create_new(&tmp)?;
    let mut reader = io::BufReader::with_capacity(256 * 1024, source.take(size));
    let result = io::copy(&mut reader, &mut output);
    drop(output);
    if !matches!(&result, Ok(actual) if *actual == size) {
        let _ = std::fs::remove_file(&tmp);
        result?;
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "short XISO file",
        ));
    }
    std::fs::rename(tmp, dest)?;
    Ok(true)
}

fn remove_interrupted_copy(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// Publishes a complete file even if a launch is interrupted during a copy.
/// The source timestamp lets the next launch recognise same-size changes
/// without reading gigabytes of maps every time.
pub fn copy_atomic(
    from: &Path,
    to: &Path,
    modified: Option<std::time::SystemTime>,
) -> io::Result<()> {
    let tmp = to.with_added_extension("seeding");
    remove_interrupted_copy(&tmp)?;
    let source = std::fs::metadata(from)?;
    if std::fs::copy(from, &tmp)? != source.len() {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "short bundle copy",
        ));
    }
    if let Some(time) = modified
        && std::fs::metadata(&tmp)?.modified()? != time
    {
        // Bundled resources can have read-only permissions. On Unix the
        // owner can set the timestamp without opening for writes.
        #[cfg(unix)]
        let file = std::fs::File::open(&tmp)?;
        #[cfg(not(unix))]
        let file = std::fs::File::options().write(true).open(&tmp)?;
        file.set_modified(time)?;
    }
    std::fs::rename(tmp, to)
}

/// Copies every file under `from` that is missing from `to`, or there with
/// another size or modification time. Returns how many were copied. A missing
/// `from` is no seed (zero). Symlinks in `from` are skipped, never
/// followed. Files already in `to` and not in `from` are left alone: they
/// are the game's own writes.
///
/// On APFS (the app bundle and its data container share a volume),
/// `std::fs::copy` clones, so a seeded map pack takes no extra space until
/// one side changes.
pub fn seed(from: &Path, to: &Path) -> io::Result<usize> {
    transfer(from, to, false, |_, _| Ok(true))
}

/// Publish newly transferred Files offers on the same volume by rename.
pub fn move_offers(from: &Path, to: &Path) -> io::Result<usize> {
    transfer(from, to, true, |_, _| Ok(true))
}

/// Copy or move the selected files of a seed into the data root.
pub fn transfer(
    from: &Path,
    to: &Path,
    by_rename: bool,
    include: impl Fn(&Path, bool) -> io::Result<bool>,
) -> io::Result<usize> {
    match std::fs::symlink_metadata(from) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        Ok(m) if m.is_symlink() => return Ok(0),
        Err(e) => return Err(e),
        _ => {}
    }
    let mut copied = 0;
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        let dir = to.join(&rel);
        if std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_symlink()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("package directory is a symlink: {}", dir.display()),
            ));
        }
        std::fs::create_dir_all(dir)?;
        for e in std::fs::read_dir(from.join(&rel))? {
            let e = e?;
            let kind = e.file_type()?;
            let rel = rel.join(e.file_name());
            if !(kind.is_dir() || kind.is_file()) || !include(&rel, kind.is_dir())? {
                continue;
            }
            if kind.is_dir() {
                stack.push(rel);
            } else if kind.is_file() {
                let dest = to.join(&rel);
                if by_rename {
                    std::fs::rename(e.path(), &dest)?;
                    copied += 1;
                    continue;
                }
                let source = e.metadata()?;
                if let Ok(m) = std::fs::symlink_metadata(&dest)
                    && m.is_file()
                    && m.len() == source.len()
                    && m.modified()? == source.modified()?
                {
                    continue;
                }
                copy_atomic(&e.path(), &dest, Some(source.modified()?))?;
                copied += 1;
            }
        }
    }
    Ok(copied)
}

/// Removes the files under `root` whose path relative to it is not in
/// `keep`, then the directories left empty (never `root` itself). This is
/// how a `maps=demo` pack drops what an earlier `maps=all` pack copied.
/// Returns the files removed and their bytes. Symlinks are removed, not
/// followed.
pub fn prune(root: &Path, keep: &BTreeSet<PathBuf>) -> io::Result<(usize, u64)> {
    fn walk(
        root: &Path,
        rel: &Path,
        keep: &BTreeSet<PathBuf>,
        gone: &mut (usize, u64),
    ) -> io::Result<bool> {
        let mut empty = true;
        for e in std::fs::read_dir(root.join(rel))? {
            let e = e?;
            let kind = e.file_type()?;
            let rel = rel.join(e.file_name());
            if kind.is_dir() {
                if walk(root, &rel, keep, gone)? && !keep.contains(&rel) {
                    std::fs::remove_dir(root.join(&rel))?;
                } else {
                    empty = false;
                }
            } else if keep.contains(&rel) {
                empty = false;
            } else {
                gone.0 += 1;
                gone.1 += e.metadata()?.len();
                std::fs::remove_file(root.join(&rel))?;
            }
        }
        Ok(empty)
    }
    let mut gone = (0, 0);
    if root.is_dir() {
        walk(root, Path::new(""), keep, &mut gone)?;
    }
    Ok(gone)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let base = std::env::var_os("TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let p = base.join(format!("h2-host-maps-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn write(p: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    #[test]
    fn demo_is_the_bundled_subset_and_all_is_every_file() {
        assert_eq!(Maps::parse("demo"), Some(Maps::Demo));
        assert_eq!(Maps::parse("all"), Some(Maps::All));
        assert_eq!(Maps::parse("ALL"), None);
        assert_eq!(Maps::parse(""), None);
        assert_eq!(Maps::default(), Maps::Demo);
        for (p, dir) in [
            ("/default.xbe", false),
            ("/maps/zanzibar.map", false),
            ("/maps/fonts/font_table.txt", false),
            ("/maps", true),
        ] {
            assert!(Maps::Demo.wants(p, dir) && Maps::All.wants(p, dir), "{p}");
        }
        for (p, dir) in [
            ("/maps/ascension.map", false),
            ("/maps/01a_tutorial.map", false),
            ("/bink/credits_60.bik", false),
            ("/extras", true),
        ] {
            assert!(!Maps::Demo.wants(p, dir), "{p}");
            assert!(Maps::All.wants(p, dir), "{p}");
        }
    }

    #[test]
    fn external_packing_is_apple_only_and_leaves_no_previous_disc_or_seed() {
        use crate::layout::Platform;
        let mode = Maps::parse("external").unwrap();
        assert!(!mode.wants("/default.xbe", false));
        for platform in [Platform::Ios, Platform::Tvos] {
            mode.validate(platform).unwrap();
        }
        for platform in [Platform::Quest, Platform::Xbox] {
            assert!(mode.validate(platform).is_err());
        }
        let t = temp("external");
        write(&t.join("disc/default.xbe"), b"game");
        write(&t.join("disc/maps/mainmenu.map"), b"menu");
        write(&t.join("bootcache/h2data/disk/offer"), b"package");
        write(&t.join("bootcache/analysis.h2a"), b"analysis");
        prepare_external(&t).unwrap();
        prepare_external(&t).unwrap();
        assert_eq!(std::fs::read_dir(t.join("disc")).unwrap().count(), 0);
        assert!(!t.join("bootcache/h2data").exists());
        assert!(t.join("bootcache/analysis.h2a").is_file());
        std::fs::remove_dir_all(t).unwrap();
    }

    #[test]
    fn pack_reuses_identical_maps_and_refuses_a_truncated_replacement() {
        let t = temp("disc-revision");
        let file = t.join("mainmenu.map");
        let pack = |b: &[u8]| pack_file(io::Cursor::new(b), 4, &file);
        assert!(pack(b"menu").unwrap());
        assert!(!pack(b"menu").unwrap());
        assert!(pack(b"MENU").unwrap());
        assert_eq!(std::fs::read(&file).unwrap(), b"MENU");
        assert_eq!(
            pack(b"bad").unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        assert_eq!(std::fs::read(&file).unwrap(), b"MENU");
        assert!(pack(b"menu").unwrap());
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn pack_recovers_after_interruption_and_rewinds_to_the_xiso_file() {
        let t = temp("partial");
        let file = t.join("shared.map");
        let tmp = file.with_added_extension("partial");
        write(&file, b"old!");
        write(&tmp, b"abandoned");
        let mut image = xiso::FileSlice::new(io::Cursor::new(b"prefixmap!suffix"), 6, 4);
        image.seek(io::SeekFrom::Start(2)).unwrap();
        assert!(pack_file(&mut image, 4, &file).unwrap());
        assert!(!tmp.exists());
        assert_eq!(std::fs::read(&file).unwrap(), b"map!");
        assert!(!pack_file(image, 4, &file).unwrap());
        let _ = std::fs::remove_dir_all(&t);
    }

    /// The seed is the import's layout; it lands under the data root as is.
    const PACKAGE: &str = "disk/Partition1/TDATA/4D530064/$c/4d53006400000101";

    #[test]
    fn seed_copies_the_package_tree_into_the_data_root() {
        let t = temp("seed");
        let (from, to) = (
            t.join("bundle/bootcache").join(SEED_DIR),
            t.join("caches/h2data"),
        );
        write(&from.join(PACKAGE).join("ContentMeta.xbx"), b"meta");
        write(&from.join(PACKAGE).join("patch.lvl"), b"lvl");
        write(&from.join(PACKAGE).join("example.map"), b"a map");
        assert_eq!(seed(&from, &to).unwrap(), 3);
        assert_eq!(
            std::fs::read(to.join(PACKAGE).join("example.map")).unwrap(),
            b"a map"
        );
        assert_eq!(
            std::fs::read(to.join(PACKAGE).join("patch.lvl")).unwrap(),
            b"lvl"
        );
        assert!(!to.join(PACKAGE).join("example.map.seeding").exists());
        assert_eq!(
            seed(&from, &to).unwrap(),
            0,
            "a second launch copies nothing"
        );
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn seed_restores_purged_files_and_keeps_the_games_writes() {
        let t = temp("purge");
        let (from, to) = (t.join("seed"), t.join("data"));
        write(&from.join(PACKAGE).join("example.map"), b"a map");
        write(&from.join(PACKAGE).join("patch.lvl"), b"lvl");
        write(&to.join("disk/Partition1/UDATA/save.bin"), b"a save");
        assert_eq!(seed(&from, &to).unwrap(), 2);
        // tvOS purged one file, and another came out short.
        std::fs::remove_file(to.join(PACKAGE).join("example.map")).unwrap();
        std::fs::write(to.join(PACKAGE).join("patch.lvl"), b"l").unwrap();
        assert_eq!(seed(&from, &to).unwrap(), 2);
        assert_eq!(
            std::fs::read(to.join(PACKAGE).join("example.map")).unwrap(),
            b"a map"
        );
        assert_eq!(
            std::fs::read(to.join(PACKAGE).join("patch.lvl")).unwrap(),
            b"lvl"
        );
        assert_eq!(
            std::fs::read(to.join("disk/Partition1/UDATA/save.bin")).unwrap(),
            b"a save"
        );
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn seed_publishes_a_same_size_update_after_interruption() {
        let t = temp("replace");
        let (from, to) = (t.join("seed"), t.join("data"));
        let name = Path::new(PACKAGE).join("patch.lvl");
        write(&from.join(&name), b"old");
        std::fs::File::options()
            .write(true)
            .open(from.join(&name))
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000))
            .unwrap();
        assert_eq!(seed(&from, &to).unwrap(), 1);
        write(&from.join(&name), b"new");
        let tmp = to.join(&name).with_added_extension("seeding");
        write(&tmp, b"interrupted copy");
        assert_eq!(seed(&from, &to).unwrap(), 1);
        assert_eq!(std::fs::read(to.join(name)).unwrap(), b"new");
        assert!(!tmp.exists());
        assert_eq!(seed(&from, &to).unwrap(), 0);
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn no_seed_is_nothing_to_do() {
        let t = temp("none");
        assert_eq!(seed(&t.join("missing"), &t.join("data")).unwrap(), 0);
        assert!(!t.join("data").exists());
        let _ = std::fs::remove_dir_all(&t);
    }

    #[cfg(unix)]
    #[test]
    fn seed_never_follows_a_symlink() {
        let t = temp("link");
        let (from, to) = (t.join("seed"), t.join("data"));
        write(&t.join("outside/secret"), b"secret");
        std::fs::create_dir_all(&from).unwrap();
        std::os::unix::fs::symlink(t.join("outside"), from.join("dir")).unwrap();
        std::os::unix::fs::symlink(t.join("outside/secret"), from.join("file")).unwrap();
        assert_eq!(seed(&from, &to).unwrap(), 0);
        assert!(!to.join("dir").exists() && !to.join("file").exists());
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn prune_drops_what_an_all_pack_left_and_keeps_the_demo_set() {
        let t = temp("prune");
        let disc = t.join("disc");
        for p in [
            "default.xbe",
            "maps/zanzibar.map",
            "maps/fonts/font_table.txt",
            "maps/ascension.map",
            "bink/credits_60.bik",
        ] {
            write(&disc.join(p), b"12345");
        }
        let keep: BTreeSet<PathBuf> = [
            "default.xbe",
            "maps",
            "maps/zanzibar.map",
            "maps/fonts",
            "maps/fonts/font_table.txt",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect();
        assert_eq!(prune(&disc, &keep).unwrap(), (2, 10));
        assert!(!disc.join("maps/ascension.map").exists());
        assert!(!disc.join("bink").exists(), "an emptied directory goes too");
        assert!(
            disc.join("maps/zanzibar.map").is_file()
                && disc.join("maps/fonts/font_table.txt").is_file()
        );
        assert!(disc.is_dir());
        assert_eq!(prune(&disc, &keep).unwrap(), (0, 0));
        assert_eq!(prune(&t.join("missing"), &keep).unwrap(), (0, 0));
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn prune_keeps_an_empty_directory_the_disc_has() {
        let t = temp("emptydir");
        let disc = t.join("disc");
        std::fs::create_dir_all(disc.join("media/empty")).unwrap();
        write(&disc.join("stale.bin"), b"x");
        let keep: BTreeSet<PathBuf> = ["media", "media/empty"]
            .into_iter()
            .map(PathBuf::from)
            .collect();
        assert_eq!(prune(&disc, &keep).unwrap(), (1, 1));
        assert!(disc.join("media/empty").is_dir());
        let _ = std::fs::remove_dir_all(&t);
    }
}
