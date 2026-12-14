//! The converted Halo 1 levels, listed and loaded as the native game finds
//! them (docs/apps/web-runtime/web-content.md, "Halo 1"): the map list
//! install over the page's Halo 2 disc (`game::new_maps::install_on`, which
//! `h2 play` runs at boot as `install_at_boot`) and the store's level
//! backend on the data partition (`vfs::level_map`, what boot's
//! `store_status::level_serve` builds), both before the VFS is made, as at
//! boot. Nothing here runs without levels in the store.

use anyhow::{Context, Result, bail};
use game::new_maps::{Disc, install_on, mainmenu_slots};
use h1_import::disc::DiscRef;
use std::path::{Path, PathBuf};
use tag_repo_build::drive::{DiscEntry, disc_entries};

/// Whether the store under `data` lists a level the game could serve:
/// a multiplayer or campaign level in a game folder of the store.
pub fn has_levels(data: &Path) -> bool {
    !game::sandbox::store_levels(data).is_empty()
}

/// Halo 2's disc as the map list install reads it: the map names from the
/// disc's directory and `mainmenu.map`'s level list from its bytes.
///
/// The disc has no path here, so [`Disc::map_file`] is `None`: a package that
/// builds on a disc map (not a store level) is skipped with the install's
/// named reason. The pictures of the disc's own slots are not read
/// ([`Disc::preview`] names that); the install tolerates it as it does a
/// picture that fails natively.
pub struct ReaderDisc {
    disc: DiscRef,
    maps: Vec<DiscEntry>,
}

impl ReaderDisc {
    pub fn open(disc: DiscRef) -> Result<Self> {
        let mut iso = disc.open().context("opening Halo 2's disc")?;
        let maps = disc_entries(&mut iso).context("listing Halo 2's maps")?;
        Ok(Self { disc, maps })
    }

    fn entry(&self, name: &str) -> Option<&DiscEntry> {
        self.maps.iter().find(|e| e.stem.eq_ignore_ascii_case(name))
    }
}

impl Disc for ReaderDisc {
    fn has_map(&mut self, name: &str) -> Result<bool> {
        Ok(self.entry(name).is_some())
    }

    fn map_file(&mut self, _name: &str) -> Result<Option<vfs::HostFile>> {
        Ok(None)
    }

    fn slots(&mut self) -> Result<Vec<Vec<u8>>> {
        let e = self.entry("mainmenu").context("the disc has no mainmenu.map")?;
        let stream = self.disc.stream().context("reading Halo 2's disc")?;
        let mut m = map::Map::from_region(stream, e.base, e.len).context("parsing mainmenu.map")?;
        mainmenu_slots(&mut m)
    }

    fn preview(&mut self, _slot: &[u8]) -> Result<Vec<u8>> {
        bail!("the browser reads no pictures from the disc's own map list entries")
    }
}

static SERVING: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// Note that the game serves the store's levels from `data` ([`root`]).
pub fn serving(data: &Path) {
    *SERVING.lock().unwrap_or_else(|e| e.into_inner()) = Some(data.to_owned());
}

/// The data root the game reads its store from: the page's when levels are
/// served from it ([`serving`]), `None` otherwise (the feature plan then gets
/// no data root, as it did before there were levels).
pub fn root() -> Option<PathBuf> {
    SERVING.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The map list install and the level backend's inputs, `None` when the
/// store has no level to serve. The install's own notices and refusals go
/// to the log; a level the install refuses is the install's named line.
pub fn prepare(data: &Path, halo2: DiscRef) -> Result<Option<vfs::level_map::LevelServe>> {
    if !has_levels(data) {
        return Ok(None);
    }
    let mut disc = ReaderDisc::open(halo2)?;
    install_on(data, &mut disc);
    Ok(serve(data))
}

/// The content packages the map list install wrote under the data root
/// (`<data>/disk/Partition1/TDATA/<title>/$c`) put on the machine's
/// Partition1 at the same path, where the main menu lists them: the
/// native game's Partition1 is that folder. The levels' maps are not
/// copied; the level backend serves them at their registered paths. The
/// count of files put.
pub fn mirror_content(data: &Path, store: &crate::storage::Storage) -> Result<usize, String> {
    use hostfs::PathExt;
    let title = mappack_layout::HALO2_TITLE;
    let root = vfs::Config::new(data, title).title_data_dir().join(vfs::CONTENT_DIR);
    if !root.fs_is_dir() {
        return Ok(0);
    }
    let base = format!("TDATA\\{title:08X}\\{}", vfs::CONTENT_DIR);
    let io = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    store.volume(1, |v| {
        crate::map_pack::make_dirs(v, &base)?;
        let mut put = 0;
        for dir in hostfs::read_dir(&root).map_err(|e| io(&root, e))?.flatten() {
            let path = dir.path();
            if !path.fs_is_dir() {
                continue;
            }
            let name = dir.file_name().to_string_lossy().into_owned();
            let to = format!("{base}\\{name}");
            crate::map_pack::make_dirs(v, &to)?;
            for file in hostfs::read_dir(&path).map_err(|e| io(&path, e))?.flatten() {
                let from = file.path();
                if !from.fs_is_file() {
                    continue;
                }
                let bytes = hostfs::read(&from).map_err(|e| io(&from, e))?;
                let leaf = file.file_name().to_string_lossy().into_owned();
                crate::map_pack::put(v, &format!("{to}\\{leaf}"), &bytes)?;
                put += 1;
            }
        }
        Ok(put)
    })
}

/// The store's levels as the VFS's level backend serves them: boot's
/// `store_status::level_serve` with no packages (the page has no package
/// set but the baked one, which names no sandbox). Native sandbox in force
/// ([`vfs::level_map::ActiveSandbox`]'s default) until the settings say.
pub fn serve(data: &Path) -> Option<vfs::level_map::LevelServe> {
    let store: PathBuf = content::store::tags_root(data);
    let images = workspace::level::images_dir(data);
    let (levels, lines) = match workspace::level_sandbox::SandboxLevels::for_set(store.clone(), images, Vec::<workspace::Loaded>::new()) {
        Ok(v) => v,
        Err(e) => {
            log(&format!("store levels not served: {e}"));
            return None;
        }
    };
    for l in lines {
        log(&l);
    }
    game::sandbox::set_offered(levels.offered());
    let levels = levels.on_served(std::sync::Arc::new(|name, entry| {
        let built = entry.map(|e| game::sandbox::Built {
            sandbox: e.sandbox.clone(),
            halo1_health: e.health == "halo1",
            halo1_hud: e.hud == "halo1",
            halo3_hud: e.hud == "halo3",
            movement: e.movement.clone(),
            formats: e.format_table().unwrap_or_else(|why| {
                log(&format!("level {}: format table: {why}", e.level));
                Default::default()
            }),
        });
        if let Some(e) = entry {
            game::sandbox::record(&e.level, built.clone());
        }
        game::sandbox::record(name, built);
    }));
    Some(vfs::level_map::LevelServe {
        root: store,
        builds: levels.shared(),
        active: game::sandbox::active(),
        paths: game::sandbox::level_paths(),
        preview: None,
    })
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn log(line: &str) {
    crate::host::log_line(line);
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn log(line: &str) {
    eprintln!("{line}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use hostfs::PathExt;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("h2-levels-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn the_installs_content_folders_land_on_partition_1() {
        let data = temp("mirror");
        let title = mappack_layout::HALO2_TITLE;
        let offer = vfs::Config::new(&data, title).title_data_dir().join(vfs::CONTENT_DIR).join("00000001");
        std::fs::create_dir_all(&offer).unwrap();
        std::fs::write(offer.join("ContentMeta.xbx"), b"meta").unwrap();
        std::fs::write(offer.join("ContentImage.xbx"), b"image").unwrap();
        let store = crate::storage::Storage::new(title).unwrap();
        assert_eq!(mirror_content(&data, &store), Ok(2));
        let path = format!("TDATA\\{title:08X}\\{}\\00000001\\ContentMeta.xbx", vfs::CONTENT_DIR);
        let bytes = store.volume(1, |v| crate::storage::read_file(v, &path));
        assert_eq!(bytes.as_deref(), Ok(&b"meta"[..]));
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn no_content_folder_puts_nothing() {
        let data = temp("none");
        assert!(!data.fs_exists());
        let store = crate::storage::Storage::new(mappack_layout::HALO2_TITLE).unwrap();
        assert_eq!(mirror_content(&data, &store), Ok(0));
        assert!(!has_levels(&data));
    }

    #[test]
    fn a_disc_with_no_map_list_is_a_named_error_not_an_empty_list() {
        let disc = crate::halo1::halo2_disc(std::sync::Arc::new(crate::storage::SharedDisc::new(crate::disc::BytesDisc(vec![0; 16]))));
        let e = ReaderDisc::open(disc).err().expect("not a disc").to_string();
        assert!(e.contains("Halo 2's disc"), "{e}");
    }
}
