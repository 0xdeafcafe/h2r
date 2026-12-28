//! The converted Halo 1 and Halo 3 levels, listed and loaded as the native game finds
//! them (docs/apps/web-runtime/web-content.md, "Halo 1"): the map list
//! install over the page's Halo 2 disc (`game::new_maps::install_on`, which
//! `h2 play` runs at boot as `install_at_boot`) and the store's level
//! backend on the DVD and data partition (`vfs::level_map`, what boot's
//! `store_status::level_serve` builds), both before the VFS is made, as at
//! boot. The list has the maps Forge built here too, each as its package
//! (docs/apps/web-runtime/web-forge.md), and is made again when one is built
//! ([`publish`]).

use anyhow::{Context, Result};
use game::new_maps::{Disc, install_on, mainmenu_slots, read_picture, region_of, slot_picture};
use h1_import::disc::DiscRef;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tag_repo_build::drive::{DiscEntry, disc_entries};

/// Where the packages' maps read Halo 2's disc: the image the page holds,
/// read-only over the data root's file system ([`mount_disc`]).
const DISC: &str = "/disc/halo2.iso";

/// Halo 2's disc as the map list install reads it: the map names from the
/// disc's directory and `mainmenu.map`'s level list from its bytes.
///
/// The disc is at [`DISC`] for a package that builds on one of its maps, and
/// for the picture of the slot such a package is listed with.
pub struct ReaderDisc {
    maps: Vec<DiscEntry>,
    slots: Vec<Vec<u8>>,
    campaigns: Vec<u32>,
    campaign_maps: Vec<u32>,
    /// The slots' pictures read so far, by their bitmap: the list is made
    /// again with each map built.
    previews: HashMap<u32, Vec<u8>>,
}

impl ReaderDisc {
    pub fn open(disc: DiscRef) -> Result<Self> {
        let mut iso = disc.open().context("opening Halo 2's disc")?;
        let maps = disc_entries(&mut iso).context("listing Halo 2's maps")?;
        let e = maps.iter().find(|e| e.stem.eq_ignore_ascii_case("mainmenu"))
            .context("the disc has no mainmenu.map")?;
        let stream = disc.stream().context("reading Halo 2's disc")?;
        let mut menu = map::Map::from_region(stream, e.base, e.len).context("parsing mainmenu.map")?;
        let slots = mainmenu_slots(&mut menu)?;
        let (campaigns, campaign_maps) = game::campaigns::mainmenu_ids(&mut menu)?;
        Ok(Self { maps, slots, campaigns, campaign_maps, previews: HashMap::new() })
    }

    fn entry(&self, name: &str) -> Option<&DiscEntry> {
        self.maps.iter().find(|e| e.stem.eq_ignore_ascii_case(name))
    }
}

impl Disc for ReaderDisc {
    fn has_map(&mut self, name: &str) -> Result<bool> {
        Ok(self.entry(name).is_some())
    }

    fn map_file(&mut self, name: &str) -> Result<Option<vfs::HostFile>> {
        Ok(self.entry(name).map(|e| vfs::HostFile { generation: None, path: DISC.into(), offset: e.base, len: e.len }))
    }

    fn slots(&mut self) -> Result<Vec<Vec<u8>>> {
        Ok(self.slots.clone())
    }

    fn preview(&mut self, slot: &[u8]) -> Result<Vec<u8>> {
        let id = slot_picture(slot)?;
        if let Some(px) = self.previews.get(&id) {
            return Ok(px.clone());
        }
        let mut region = |name: &str| -> Result<_> {
            Ok(region_of(self.map_file(name)?.with_context(|| format!("the disc has no {name}.map"))?))
        };
        let px = read_picture(id, region("mainmenu")?, region("shared")?)?;
        self.previews.insert(id, px.clone());
        Ok(px)
    }
}

/// The menu and the file routes derive from the same installed levels.
/// Keep them with the machine being started, including on a second boot
/// with a different disc.
pub struct Installed {
    pub files: (vfs::level_map::LevelServe, vfs::level_map::LevelPaths),
    pub menu: Menu,
}

pub struct Menu {
    pub data: PathBuf,
    pub campaigns: Arc<game::campaigns::State>,
}

impl Menu {
    /// Use the same header validation and cache slot sizes as native boot.
    pub fn configure_cache(&self, features: &mut hooks::Registry, rt: &runtime::Runtime) -> Result<u32, String> {
        use game::level_boot::Kind;
        let levels = game::sandbox::store_levels(&self.data);
        let campaign: Vec<_> = levels.iter().filter(|l| l.kind == Kind::Campaign).map(|l| l.stem.clone()).collect();
        // Forge's kit makes a map larger than the disc's own.
        let multiplayer = game::forge_glue::enabled(features.switches())
            || levels.iter().any(|l| l.kind == Kind::Multiplayer);
        let mut cfg = vfs::Config::new(&self.data, mappack_layout::HALO2_TITLE);
        // The page's VFS is grown, not built from `cfg`, so it answers no
        // raised slot rows: the campaign row stays at what the slot files
        // hold, and a store campaign builds up to that.
        workspace::level_sandbox::set_slot_views(false);
        game::campaign_cache::configure(features, rt, &mut cfg, &campaign, multiplayer, None, false)
            .map_err(|e| format!("map cache: {e:#}"))?;
        Ok(cfg.extra_cache_bytes)
    }

    pub fn cards(&self) -> Option<workspace::kits::Cards> {
        let levels: Vec<_> = self.campaigns.built.iter()
            .flat_map(|b| b.levels.iter().map(|l| (b.key.clone(), l.map.clone())))
            .collect();
        let cards = game::campaign_cards::read_cards(&self.data, &levels);
        workspace::kits::Cards::new(cards, self.campaigns.cards.clone(), game::campaign_cards::register_large)
    }

    /// Use the same campaign and map ids as the picker. Multiplayer
    /// starts use the qualified DVD path, independent of offer ordering.
    pub fn request(&self, name: &str) -> Result<game::level_boot::Request, String> {
        use game::level_boot::{Difficulty, Kind, campaign_request, store_request};
        let level = game::sandbox::store_levels(&self.data)
            .into_iter()
            .find(|l| l.qualified().eq_ignore_ascii_case(name))
            .ok_or_else(|| format!("level {name:?} is not installed"))?;
        let difficulty = Difficulty::default();
        let request = match level.kind {
            Kind::Campaign => campaign_request(&self.campaigns.built, level.map(), difficulty),
            Kind::Multiplayer => store_request(&self.data, level.map(), difficulty),
        };
        request.filter(|r| r.scenario == level.open_scenario())
            .ok_or_else(|| format!("level {name:?} has no matching start record"))
    }
}

/// Only qualified store maps are intercepted on the DVD. Bare names
/// including Halo 2's shared caches go straight to the visitor's disc.
fn dvd_paths(data: &Path) -> vfs::level_map::LevelPaths {
    let paths = vfs::level_map::LevelPaths::default();
    for level in game::sandbox::store_levels(data) {
        paths.register(&format!("maps\\{}.map", level.map()), level.map());
    }
    paths
}

/// Build the installed campaigns against the same mainmenu.map the player
/// sees. Allocate imported ids outside all the retail maps and campaigns.
fn campaigns(data: &Path, disc: &ReaderDisc) -> Result<game::campaigns::State> {
    let (manifests, lines) = game::campaigns::installed(data, &|name| disc.entry(name).is_some());
    for line in lines {
        log(&line);
    }
    let built = game::campaigns::build_installed(data, &manifests, &disc.campaigns, &disc.campaign_maps)
        .map_err(|e| anyhow::anyhow!("campaign list: {e}"))?;
    let mut campaigns = game::campaigns::state_for(data, built);
    campaigns.progress.on_saved(sync_data);
    Ok(campaigns)
}

/// Commit small changes before the worker can terminate, even when
/// their size falls below the pack's automatic sync threshold.
/// Writes the data root's index, so what was put in it is there at the next
/// visit; the pack does it by itself only every [`hostfs::AUTO_SYNC`] bytes.
pub(crate) fn sync_data() {
    if let Err(error) = crate::data_root::sync() {
        log(&error);
    }
}

/// Prepare both menu catalogues and the level backend before the VFS mounts.
pub fn prepare(
    data: &Path,
    halo2: DiscRef,
    set: &crate::content::Packages,
    store: &crate::storage::Storage,
) -> Result<Option<Installed>> {
    if let DiscRef::Reader { reader, .. } = &halo2 {
        mount_disc(reader).context("Halo 2's disc in the data root's file system")?;
    }
    crate::forge::install(data);
    let mut disc = ReaderDisc::open(halo2)?;
    let campaigns = Arc::new(campaigns(data, &disc)?);
    let serve = serve(data, set)?;
    let overflow = install_on(data, &mut disc)?;
    let slots = disc.slots.clone();
    let files = mirror_content(data, store).map_err(anyhow::Error::msg)?;
    log(&format!("Map list: {files} files put on the data partition"));
    LISTED.with(|l| *l.borrow_mut() = Some(Listed { disc, store: store.clone() }));
    let mut sources = game::map_select::Sources::new(data, move || Ok(slots.clone()));
    // Map Pack maps stream from the second disc. Their metadata lives in
    // Partition1, outside the imported levels' hostfs directory.
    sources.mounted = store.volume(1, |volume| {
        volume.entries().into_iter().filter_map(|(path, bytes)| {
            let mut parts = path.rsplit('\\');
            if !parts.next()?.eq_ignore_ascii_case(mappack_layout::PATCH_V2) {
                return None;
            }
            let offer = parts.next()?;
            if !parts.next()?.eq_ignore_ascii_case(vfs::CONTENT_DIR) {
                return None;
            }
            let map = game::map_select::map_of_offer(offer, bytes?)?;
            game::map_select::is_map_pack(&map.path).then_some(map)
        }).collect()
    });
    let selection = game::map_select::prepare_sources(sources, overflow);
    let catalogue = selection.catalogue();
    let categories = catalogue.categories().into_iter()
        .map(|category| format!("{} {}", category.label(), catalogue.maps(category).len()))
        .collect::<Vec<_>>();
    log(&format!("Multiplayer maps: {}", categories.join(", ")));
    for campaign in &campaigns.built {
        log(&format!("Campaign {}: {} levels", campaign.key, campaign.levels.len()));
    }
    Ok(Some(Installed {
        files: (serve, dvd_paths(data)),
        menu: Menu { data: data.to_owned(), campaigns },
    }))
}

/// What [`publish`] makes the list from again.
struct Listed {
    disc: ReaderDisc,
    store: crate::storage::Storage,
}

thread_local! {
    static LISTED: std::cell::RefCell<Option<Listed>> = const { std::cell::RefCell::new(None) };
}

/// A package came under the maps folder while the game runs: the map list and
/// the data partition have it from here on (`game::map_select::publish_with`).
/// Nothing before the boot has made the list, which then reads the folder.
pub fn publish() {
    LISTED.with(|l| {
        let mut l = l.borrow_mut();
        let Some(Listed { disc, store }) = l.as_mut() else { return };
        game::map_select::publish_with(|data| {
            let overflow = install_on(data, disc).unwrap_or_else(|e| {
                log(&format!("Map list: not made again: {e:#}"));
                0
            });
            if let Err(e) = mirror_content(data, store) {
                log(&format!("Map list: {e}"));
            }
            overflow
        });
    });
}

/// The disc as a file of the data root's file system.
struct DiscFile(Arc<dyn vfs::ReadAt + Send + Sync>);

impl hostfs::ReadOnly for DiscFile {
    fn size(&self) -> u64 {
        self.0.size()
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read_at(offset, buf)
    }
}

/// `disc` at [`DISC`]. The native host's file system is the machine's own, and
/// takes no other file.
fn mount_disc(disc: &Arc<dyn vfs::ReadAt + Send + Sync>) -> std::io::Result<()> {
    let mut over = hostfs::Overlay::new(hostfs::installed());
    over.add(Path::new(DISC), Arc::new(DiscFile(Arc::clone(disc))))?;
    #[cfg(target_arch = "wasm32")]
    hostfs::install(Arc::new(over));
    Ok(())
}

/// The generated offers on the data partition that `kept` has not, removed:
/// a package that is gone.
fn retire(volume: &mut vfs::MemoryBackend, base: &str, kept: &std::collections::BTreeSet<String>) -> Result<(), String> {
    use vfs::Backend;
    let gone = |name: &str| {
        u64::from_str_radix(name, 16).is_ok_and(|id| id >> 32 == u64::from(mappack_layout::HALO2_TITLE) && content::map_list::is_new_map_offer(id as u32))
            && !kept.contains(&name.to_ascii_lowercase())
    };
    let paths: Vec<String> = volume.entries().into_iter().map(|(path, _)| path.to_owned()).collect();
    // The files of a folder before the folder.
    for path in paths.into_iter().rev() {
        let offer = path.get(..base.len()).filter(|at| at.eq_ignore_ascii_case(base))
            .and_then(|_| path[base.len()..].strip_prefix('\\'))
            .and_then(|rest| rest.split('\\').next());
        if offer.is_some_and(gone) {
            volume.remove(&path).map_err(|e| format!("{path}: {e:?}"))?;
        }
    }
    Ok(())
}

/// The content packages the map list install wrote under the data root
/// (`<data>/disk/Partition1/TDATA/<title>/$c`) put on the machine's
/// Partition1 at the same path, where the main menu lists them: the
/// native game's Partition1 is that folder. The levels' maps are not
/// copied; the level backend serves them at their registered paths. The
/// count of files put. An offer of ours the folder no longer has goes.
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
        let kept = hostfs::read_dir(&root).map_err(|e| io(&root, e))?.flatten()
            .map(|dir| dir.file_name().to_string_lossy().to_ascii_lowercase())
            .collect();
        retire(v, &base, &kept)?;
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

/// Resolve the same sandbox items that the main menu's content set
/// supplies. The browser only includes package definitions and original
/// code. The available roles come from the visitor's extracted tags.
pub fn serve(data: &Path, set: &crate::content::Packages) -> Result<vfs::level_map::LevelServe> {
    let store = content::store::tags_root(data);
    let images = workspace::level::images_dir(data);
    let (levels, lines) = workspace::level_sandbox::SandboxLevels::for_set(store.clone(), images, Arc::clone(&set.loaded))
        .map_err(|e| anyhow::anyhow!("store levels not served: {e}"))?;
    for l in lines {
        log(&l);
    }
    let offered = levels.offered();
    log(&format!("Store sandboxes: {offered:?}"));
    game::sandbox::set_offered(offered);
    let levels = levels.package_reports(set.strict.clone(), Default::default());
    let levels = levels.on_served(std::sync::Arc::new(|name, entry| {
        let built = entry.map(|e| game::sandbox::Built {
            sandbox: e.sandbox.clone(),
            health: e.health.clone(),
            hud: e.hud.clone(),
            rules: e.rules.clone(),
            movement: e.movement.clone(),
            game: game::sandbox::store_game_of(name),
            formats: e.format_table().unwrap_or_else(|why| {
                log(&format!("level {}: format table: {why}", e.level));
                Default::default()
            }),
        });
        if let Some(e) = entry {
            log(&format!("Store level {} served under {}", e.level, e.sandbox));
            sync_data();
            game::sandbox::record(&e.level, built.clone());
        }
        game::sandbox::record(name, built);
    }));
    Ok(vfs::level_map::LevelServe {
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
    }

    #[test]
    fn a_package_that_is_gone_leaves_the_partition_and_other_offers_stay() {
        let data = temp("retire");
        let title = mappack_layout::HALO2_TITLE;
        let content = vfs::Config::new(&data, title).title_data_dir().join(vfs::CONTENT_DIR);
        let ours = content::map_list::offer_content(content::map_list::LIST_ID_FIRST);
        let name = |low: u32| format!("{:016x}", u64::from(title) << 32 | u64::from(low));
        let (ours, theirs) = (name(ours), name(1));
        for offer in [&ours, &theirs] {
            std::fs::create_dir_all(content.join(offer)).unwrap();
            std::fs::write(content.join(offer).join("ContentMeta.xbx"), b"meta").unwrap();
        }
        let store = crate::storage::Storage::new(title).unwrap();
        assert_eq!(mirror_content(&data, &store), Ok(2));
        for offer in [&ours, &theirs] {
            std::fs::remove_dir_all(content.join(offer)).unwrap();
        }
        assert_eq!(mirror_content(&data, &store), Ok(0));
        let at = |offer: &str| format!("TDATA\\{title:08X}\\{}\\{offer}", vfs::CONTENT_DIR);
        store.volume(1, |v| {
            use vfs::Backend;
            assert!(v.stat(&at(&ours)).is_err());
            assert!(v.stat(&at(&theirs)).is_ok());
        });
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn campaign_and_multiplayer_start_from_the_same_qualified_dvd_routes_as_the_picker() {
        let data = temp("starts");
        for (game, stem, kind) in [
            ("halo1", "a10", "campaign"),
            ("halo1", "beavercreek", "multiplayer"),
            ("halo3", "010_jungle", "campaign"),
            ("halo3", "guardian", "multiplayer"),
        ] {
            let root = content::store::tags_root(&data).join(game).join("levels");
            std::fs::create_dir_all(&root).unwrap();
            let text = format!(
                "stem = '{stem}'\nkind = '{kind}'\nsource = 'disc'\nsandbox = '{game}'\nscenario = 'scnr:{game}\\levels\\{stem}\\{stem}'\n"
            );
            std::fs::write(root.join(format!("{stem}.toml")), text).unwrap();
        }
        let disc = ReaderDisc {
            maps: Vec::new(),
            slots: Vec::new(),
            campaigns: vec![1],
            campaign_maps: vec![101],
            previews: HashMap::new(),
        };
        let state = campaigns(&data, &disc).unwrap();
        let menu = Menu { data: data.clone(), campaigns: Arc::new(state) };
        let req = menu.request("halo1/a10").unwrap();
        let ce = menu.campaigns.built.iter().find(|c| c.campaign_id == req.campaign).unwrap();
        assert_eq!(req.name, "halo1_a10");
        assert_eq!((req.campaign, req.map), (ce.campaign_id, ce.levels[0].map_id));
        assert_ne!(req.campaign, 1);
        assert_ne!(req.map, 101);
        assert_eq!(req.scenario, ce.levels[0].scenario);
        let mp = menu.request("halo1/beavercreek").unwrap();
        assert_eq!(mp.kind, game::level_boot::Kind::Multiplayer);
        assert_eq!(mp.name, "halo1_beavercreek");
        assert!(menu.request("halo2/beavercreek").is_err());
        assert!(menu.request("halo1/a30").is_err());
        let mission = menu.request("halo3/010_jungle").unwrap();
        assert_eq!(mission.name, "halo3_010_jungle");
        assert_ne!(mission.campaign, req.campaign);
        assert_ne!(mission.campaign, 1);
        assert_eq!(menu.request("halo3/guardian").unwrap().name, "halo3_guardian");
        assert!(menu.request("halo1/guardian").is_err());
        let paths = dvd_paths(&data);
        for name in ["halo1_a10", "halo1_beavercreek", "halo3_010_jungle", "halo3_guardian"] {
            assert_eq!(paths.level(&format!("MAPS\\{name}.MAP")).as_deref(), Some(name));
        }
        for name in ["beavercreek", "a10", "mainmenu", "shared", "single_player_shared"] {
            assert_eq!(paths.level(&format!("maps\\{name}.map")), None);
        }
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn a_disc_with_no_map_list_is_a_named_error_not_an_empty_list() {
        let disc = crate::halo1::halo2_disc(std::sync::Arc::new(crate::storage::SharedDisc::new(crate::disc::BytesDisc(vec![0; 16]))));
        let e = ReaderDisc::open(disc).err().expect("not a disc").to_string();
        assert!(e.contains("Halo 2's disc"), "{e}");
    }
}
