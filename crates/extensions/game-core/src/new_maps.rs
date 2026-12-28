//! Registers installed maps as multiplayer content offers. The game applies
//! each offer's `patch.lvl` to a free slot (docs/formats/content/map-pack.md §8).
//! The VFS resolves the map at that offer's path on demand.
use std::{
    collections::{BTreeSet, HashMap},
    io::BufReader,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

use anyhow::{Context, Result, anyhow, bail};
use content::{
    Library, MapId, Package,
    manifest::LANGUAGES,
    map_list::{self, BaseEntry, Entry},
};
use hostfs::{File, PathExt};
use vfs::Backend;

pub use content::names::{HALO2_TITLE, NEW_MAP_MARKER as MARKER};
const META: &str = "ContentMeta.xbx";
const LVL: &str = "patch.lvl";
/// FATX allows 42 bytes a name, so `<map>.map` leaves 38 for the map.
const MAX_MAP_NAME: usize = 42 - 4;
/// The Map Pack import's offers (docs/formats/content/map-pack.md §5): `…0101` to `…03ff`.
const MAP_PACK_OFFERS: std::ops::RangeInclusive<u32> = 0x0101..=0x03ff;

/// What the install did.
#[derive(Debug, Default)]
pub struct Report {
    /// `(map name, offer ID, list map id)` of each package in place.
    pub installed: Vec<(String, u64, u32)>,
    /// Installed packages left out because no multiplayer slot was free.
    pub overflow: usize,
    /// The partition-relative paths to resolve at load time.
    pub mounts: Vec<(String, vfs::ContentMap)>,
    /// Package directories removed: their source is gone or moved.
    pub removed: Vec<PathBuf>,
    /// Packages left out, with why.
    pub skipped: Vec<String>,
    pub notices: Vec<String>,
    /// The store's multiplayer levels in the list: the path 1.0 opens on
    /// the data partition and the level's stem (`turf` for an installed
    /// Map Pack offer, `halo3/zanzibar` for an import). The level backend
    /// builds each for the sandbox in force when opened.
    pub levels: Vec<(String, String)>,
    /// The map variants the packages carry
    /// (`crate::map_variant::map_packages`): no maps of the list.
    pub variants: crate::map_variant::map_packages::Scan,
    /// The length mainmenu's multiplayer list must grow to for the offers
    /// (`map_list::grown_len`), 0 when retail's 50 hold them.
    pub list_slots: usize,
}

impl Report {
    /// The ids of the maps [`Self::line`] counts, or none when there are none.
    pub fn names(&self) -> Option<String> {
        if self.installed.is_empty() {
            return None;
        }
        let names: Vec<&str> = self.installed.iter().map(|(n, ..)| n.as_str()).collect();
        Some(format!("new maps: {}", names.join(", ")))
    }

    /// One line for the console, or none when there was nothing to do.
    pub fn line(&self) -> Option<String> {
        if self.installed.is_empty()
            && self.removed.is_empty()
            && self.skipped.is_empty()
            && self.overflow == 0
            && self.variants.is_empty()
        {
            return None;
        }
        let mut s = format!("new maps: {} in the map list", self.installed.len());
        if self.overflow != 0 {
            s += &format!(", {} mods not shown, list full", self.overflow);
        }
        if !self.removed.is_empty() {
            s += &format!(", {} removed", self.removed.len());
        }
        if self.variants.len() != 0 {
            s += &format!(", {} map variants", self.variants.len());
        }
        for k in &self.skipped {
            s += &format!("\nnew maps: skipped {k}");
        }
        Some(s)
    }
}

/// What the install needs from the game disc.
pub trait Disc {
    /// Whether the disc has `maps\<name>.map`.
    fn has_map(&mut self, name: &str) -> Result<bool>;
    /// The ISO region of the disc's own map, below any VFS overrides.
    fn map_file(&mut self, name: &str) -> Result<Option<vfs::HostFile>>;
    /// `mainmenu.map`'s multiplayer level list, one `0xc64`-byte element
    /// each.
    fn slots(&mut self) -> Result<Vec<Vec<u8>>>;
    /// The preview pixels of a level list element's bitmap, as
    /// [`map_list::PREVIEW_LEN`] bytes.
    fn preview(&mut self, slot: &[u8]) -> Result<Vec<u8>>;
    /// The list entries of offers mounted with no folder on the host, beside
    /// the ones under the data root: the browser's Map Pack, read in place
    /// from its disc.
    fn mounted(&self) -> Vec<Entry> {
        Vec::new()
    }
}

/// Shared by the installer and the data partition, including after boot.
pub fn mounted_packages() -> vfs::ContentMaps {
    static MAPS: OnceLock<vfs::ContentMaps> = OnceLock::new();
    MAPS.get_or_init(vfs::ContentMaps::default).clone()
}

/// The base map a Firefight kit plays on, when `name` (the name the game
/// opened the map under: a kit staged beside its base gets an alias) is a
/// mounted Firefight kit. The bots read their nav mesh, visibility grid
/// and spots under this name, the base map's (`h2 bots nav <base>`;
/// docs/live/bots/bots-vehicles-firefight.md).
pub fn kit_base(name: &str) -> Option<String> {
    kit_base_in(&mounted_packages(), name)
}

/// The base map whose nav files a Firefight kit opened as `name` reads,
/// when it reads another map's at all. With the nav worker running
/// (`bots::autonav::handle`) it does not: the worker builds and publishes
/// a map under the name its file's header carries, the kit's alias, and a
/// load asked for under any other name is never answered (lab job 0157:
/// asked for as `coagulation`, the mesh stayed `loading` for the whole
/// match; job 0156 loaded it under the alias). With no worker (a headless
/// host, a sim) the base map's files are the only ones there can be
/// (`h2 bots nav <base>`).
pub fn kit_nav_base(name: &str) -> Option<String> {
    if bots::autonav::handle().is_some() {
        return None;
    }
    kit_base(name)
}

fn kit_base_in(maps: &vfs::ContentMaps, name: &str) -> Option<String> {
    use content::manifest::{MODE_FIREFIGHT, MODE_FIREFIGHT_PROBE};
    let map = maps.by_name(name)?;
    let manifest = &map.package.manifest;
    matches!(manifest.package.mode.as_deref(), Some(MODE_FIREFIGHT | MODE_FIREFIGHT_PROBE))
        .then(|| manifest.base.map.clone())
}

/// The list length the last [`install_at_boot`] needs ([`Report::list_slots`]).
static LIST_SLOTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// How long mainmenu's multiplayer list must be for the offers installed at
/// boot, 0 for retail's. The boot hands it to the rewrite that grows the
/// list (`workspace::KitInputs::map_slots`) once the install has run.
pub fn list_slots() -> usize {
    LIST_SLOTS.load(std::sync::atomic::Ordering::SeqCst)
}

/// Install the offers and publish their load inputs to the VFS.
pub fn install_at_boot(data_root: &Path, disc: &Path) -> usize {
    static INSTALL: Mutex<()> = Mutex::new(());
    let _install = INSTALL.lock().unwrap_or_else(|e| e.into_inner());
    let mut d = IsoDisc::new(disc);
    install_on(data_root, &mut d).unwrap_or_else(|e| {
        logging::warn!(target: "new_maps", "not installed: {e:#}");
        0
    })
}

/// [`install_at_boot`] over any [`Disc`]: a host with no disc path (the
/// browser's, docs/apps/web-runtime/web-content.md, "Halo 1") gives its own.
pub fn install_on(data_root: &Path, disc: &mut dyn Disc) -> Result<usize> {
    let mut r = install(data_root, disc)?;
    for n in &r.notices {
        logging::info!(target: "new_maps", "{n}");
    }
    LIST_SLOTS.store(r.list_slots, std::sync::atomic::Ordering::SeqCst);
    *HOSTED.lock().unwrap_or_else(|e| e.into_inner()) = catalogue_of(&r);
    crate::sandbox::level_paths().replace(r.levels.iter().cloned());
    if let Some(l) = r.line() {
        eprintln!("{l}");
    }
    if let Some(names) = r.names() {
        logging::debug!(target: "new_maps", "{names}");
    }
    crate::map_variant::map_packages::publish(std::mem::take(&mut r.variants));
    mounted_packages().replace(r.mounts);
    Ok(r.overflow)
}

/// A package can update its own ID, or use a free slot. Reserve IDs of
/// both the disc and existing content so generated records do only the latter.
fn slot_plan(slots: &[Vec<u8>], content: &[Entry], keys: &[MapId]) -> (Vec<u32>, usize) {
    let mut taken: BTreeSet<_> = slots
        .iter()
        .filter_map(|slot| BaseEntry::from_slot(slot).map(|entry| entry.map_id))
        .collect();
    let free = slots
        .iter()
        .filter(|slot| slot.get(..4) == Some(&[0xff; 4]))
        .count();
    let used_by_content = content
        .iter()
        .filter(|entry| taken.insert(entry.map_id))
        .count();
    (
        map_list::list_ids(keys, &taken.into_iter().collect::<Vec<_>>()),
        free.saturating_sub(used_by_content),
    )
}

fn existing_content(root: &Path) -> Vec<Entry> {
    hostfs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| !generated_offer(&e.file_name().to_string_lossy()))
        .filter_map(|e| {
            let bytes = hostfs::read(e.path().join(LVL)).ok()?;
            Entry::from_v2(bytes.get(..content::patch_lvl::V2_LEN)?).ok()
        })
        .collect()
}

fn generated_offer(name: &str) -> bool {
    parse_offer(name).is_some_and(|offer| {
        offer >> 32 == u64::from(HALO2_TITLE) && map_list::is_new_map_offer(offer as u32)
    })
}

fn base_file(data_root: &Path, disc: &mut dyn Disc, map: &str) -> Result<vfs::HostFile> {
    if let Some(base) = disc.map_file(map)? {
        return Ok(base);
    }
    let (_, _, path) = crate::map_bases::map_pack_file(data_root, map)
        .with_context(|| format!("the disc and Map Pack have no {map}.map"))?;
    Ok(vfs::HostFile {
        generation: None,
        len: hostfs::metadata(&path)?.len(),
        path,
        offset: 0,
    })
}

/// The alias fits the cache header's 32-byte name and FATX. The hash
/// distinguishes packages even if the engine's 31-bit IDs collide.
fn alias(id: u32, package: MapId) -> String {
    format!("m-{id:08x}-{}", &package.to_string()[..20])
}

/// The store's multiplayer levels as packages the map list can show: one
/// a level, its map named by its game and stem (`halo3_zanzibar`,
/// [`crate::sandbox::StoreLevel::map`]; docs/games/h1/asset-store.md, "Map
/// names"). The VFS's level backend serves each from the image built for
/// the sandbox in force. Each with its level, whose game is the map
/// select's category for it and whose `community` flag lists it under
/// Custom Maps (imported from a community Custom Edition map:
/// `level_store::SourceKind::official`).
///
/// The list shows what the level's entry says of it
/// (`level_store::LevelInfo`: name, description by language), else the stem; its
/// picture is the one its map carries (`level_store::picture`, a bitmap tag the
/// build adds), else the level's first of `level_store::PREVIEW_FILES`
/// (`level_store::preview_path`): its game's own menu picture (`menu.png`),
/// then a rendered card (`preview.png`) or a Halo 3 disc's `preview.jpg`.
fn store_packages(data_root: &Path) -> Vec<(Package, crate::sandbox::StoreLevel)> {
    crate::sandbox::store_levels(data_root)
        .into_iter()
        .filter(|l| l.kind == crate::level_boot::Kind::Multiplayer)
        .map(|l| {
            let mut manifest = content::Manifest::retail(
                l.map(),
                content_hash::Sha256::of(format!("store level {}", l.qualified()).as_bytes()),
            );
            manifest.base.derived = true;
            let game_dir = content::store::tags_root(data_root).join(l.folder);
            let dir = level_store::level_dir(&game_dir, &l.stem);
            manifest.package.name = l.info.names.get("en").cloned().unwrap_or_else(|| l.stem.clone());
            manifest.package.description = l.info.descriptions.get("en").cloned();
            if !l.info.names.is_empty() || !l.info.descriptions.is_empty() {
                manifest.list = Some(content::manifest::ListInfo {
                    name: l.info.names.clone(),
                    description: l.info.descriptions.clone(),
                    ..Default::default()
                });
            }
            // The level's picture: its game's own menu picture, else its
            // rendered card (docs/games/h1/level-cards.md).
            if let Some(picture) = level_store::preview_path(&game_dir, &l.stem) {
                manifest.package.image = picture.file_name().and_then(|n| n.to_str()).map(str::to_owned);
            }
            let id = manifest.map_id();
            (Package { dir, manifest, id, list_key: id }, l)
        })
        .collect()
}

/// A large preview's pixels as the hires table's picture.
fn large_picture(rgba: Vec<u8>) -> crate::hires::Picture {
    crate::hires::Picture {
        width: map_list::LARGE_W as u32,
        height: map_list::LARGE_H as u32,
        rgba: rgba.into(),
    }
}

/// The packages the game lists from the maps folder. The browser's game
/// lists those with a Forge layer and the built-in Firefight kits beside its
/// tag store's levels: the maps its lobby had built
/// (docs/apps/web-runtime/web-forge.md). The others in
/// its `/data/maps` are Studio's, which plays them itself, and the page has
/// no `MapGate` to fetch a joined game's map.
fn listed_library(maps: &Path, browser: bool) -> Library {
    let mut library = Library::open(maps);
    if browser {
        let _ = library.take_notices();
        library.keep(|package| {
            let m = &package.manifest;
            let kit = m.package.mode.as_deref() == Some(content::manifest::MODE_FIREFIGHT)
                && package.dir_name() == format!("firefight-{}", m.base.map);
            kit || !m.forge.is_empty()
        });
    }
    library
}

pub fn install(data_root: &Path, disc: &mut dyn Disc) -> Result<Report> {
    install_for(data_root, disc, cfg!(target_arch = "wasm32"))
}

fn install_for(data_root: &Path, disc: &mut dyn Disc, browser: bool) -> Result<Report> {
    let cfg = vfs::Config::new(data_root, HALO2_TITLE);
    let content_root = cfg.title_data_dir().join(vfs::CONTENT_DIR);
    let maps = crate::map_override::packages_dir(data_root);
    let mut report = Report::default();
    // Map Pack offers already have list slots and files. Route their
    // existing paths to the exported scenarios even on an install with
    // no user packages or imported levels.
    let manifests = content::store::tags_root(data_root).join("maps");
    for (stem, _) in content::map_pack::MAPS {
        if manifests.join(format!("{stem}.txt")).fs_is_file()
            && let Some((dir, _, _)) = crate::map_bases::map_pack_file(data_root, stem)
            && let Some(offer) = parse_offer(&dir)
        {
            report.levels.push((content_path(offer, stem), stem.to_owned()));
        }
    }
    let mut keep = BTreeSet::new();
    {
        let mut library = listed_library(&maps, browser);
        if maps.fs_is_dir() {
            report.notices.extend(library.take_notices());
        }
        let stored = store_packages(data_root);
        report.variants = crate::map_variant::map_packages::read(library.packages());
        // A package of map variants alone holds its base's own map, which
        // the list has: its variants are listed under that map.
        let mut packages: Vec<_> = library
            .packages()
            .iter()
            .filter(|p| !p.manifest.only_packs())
            .map(|p| (p, None))
            .collect();
        packages.extend(stored.iter().map(|(p, l)| (p, Some(l))));
        if !packages.is_empty() {
            let mut slots = disc.slots().context("reading mainmenu.map's map list")?;
            let mut existing = existing_content(&content_root);
            existing.extend(disc.mounted());
            // Retail's list holds 50. The list is grown for the offers (one
            // slot each, `map_list::grown_len`) in mainmenu as the game is
            // handed it (`campaign_cards::map_list`, the rewrite's
            // `KitInputs::map_slots`), so the slots counted here are the
            // grown list's.
            let grown = map_list::grown_len(slots.len(), packages.len() + existing.len());
            map_list::pad_free(&mut slots, grown);
            report.list_slots = if grown > map_list::RETAIL_SLOTS { grown } else { 0 };
            let bases: Vec<_> = slots
                .iter()
                .filter_map(|s| BaseEntry::from_slot(s).map(|b| (b, s.as_slice())))
                .collect();
            let keys: Vec<_> = packages.iter().map(|(p, _)| p.list_key).collect();
            let (ids, free) = slot_plan(&slots, &existing, &keys);
            let existing_bases: Vec<_> = existing
                .iter()
                .map(|e| BaseEntry {
                    map_id: e.map_id,
                    map: e
                        .scenario
                        .rsplit('\\')
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                    name: e.names[0].clone(),
                    sort: e.sort,
                    flags: e.flags,
                    teams: e.teams,
                })
                .zip(&existing)
                .collect();
            let template = map_pack_meta(&content_root);
            let first_slot = bases.iter().min_by_key(|(b, _)| (b.sort, b.map_id));
            let mut frame: Option<Option<Vec<u8>>> = None;
            let mut frame_shared: Option<Arc<[u8]>> = None;
            let mut name_counts = HashMap::new();
            for (p, _) in &packages {
                *name_counts
                    .entry(p.manifest.base.map.to_ascii_lowercase())
                    .or_insert(0) += 1;
            }
            for ((p, stored), id) in packages.into_iter().zip(ids) {
                let base_name = &p.manifest.base.map;
                let base = if p.manifest.base.derived {
                    None
                } else {
                    match base_file(data_root, disc, base_name) {
                        Ok(base) => Some(base),
                        Err(e) => {
                            report.skipped.push(format!("{}: {e:#}", p.dir_name()));
                            continue;
                        }
                    }
                };
                let needs_alias = base.is_some()
                    || disc.has_map(base_name)?
                    || existing_bases
                        .iter()
                        .any(|(b, _)| b.map.eq_ignore_ascii_case(base_name))
                    || (stored.is_none() && name_counts[&base_name.to_ascii_lowercase()] > 1);
                if needs_alias && stored.is_some() {
                    report.skipped.push(format!("{base_name}: the map name is already in use"));
                    continue;
                }
                let alias = needs_alias.then(|| alias(id, p.id));
                let map = alias.as_deref().unwrap_or(base_name);
                if map.len() > MAX_MAP_NAME {
                    report
                        .skipped
                        .push(format!("{}: map name doesn't fit FATX", p.dir_name()));
                    continue;
                }
                if report.installed.len() == free {
                    report.overflow += 1;
                    continue;
                }
                let list_base = p.manifest.list.as_ref().and_then(|l| l.base.as_deref());
                let visual_base = list_base.unwrap_or(base_name);
                let disc_base = bases
                    .iter()
                    .find(|(b, _)| b.map.eq_ignore_ascii_case(visual_base));
                let pack_base = existing_bases
                    .iter()
                    .find(|(b, _)| b.map.eq_ignore_ascii_case(visual_base));
                if let Some(name) = list_base
                    && disc_base.is_none()
                    && pack_base.is_none()
                {
                    report.notices.push(format!(
                        "{}: [list] base {name} is absent; using defaults",
                        p.dir_name()
                    ));
                }
                // A store level's picture the built map carries
                // (`level_store::picture`) wins over the file beside its entry.
                let map_picture = stored.and_then(|l| {
                    level_store::picture::read(&content::store::tags_root(data_root), l.game, &l.stem)
                });
                let own_preview = p.manifest.package.image.is_some() || map_picture.is_some();
                if (own_preview || (disc_base.is_none() && pack_base.is_none())) && frame.is_none()
                {
                    frame = Some(first_slot.and_then(|(_, s)| disc.preview(s).ok()));
                }
                let mut fallback = || {
                    disc_base
                        .and_then(|(_, slot)| disc.preview(slot).ok())
                        .or_else(|| pack_base.map(|(_, record)| record.preview.clone()))
                };
                let preview = if own_preview {
                    let (w, h) = (level_store::picture::WIDTH, level_store::picture::HEIGHT);
                    let own = match &map_picture {
                        Some(rgba) => Ok(map_list::preview_from_rgba(w, h, rgba)),
                        None => map_list::preview_for(&p.manifest, &p.dir, None),
                    };
                    match own {
                        Ok(mut pixels) => {
                            let retail = frame.as_ref().and_then(|f| f.as_deref());
                            if let Some(frame) = retail {
                                map_list::with_frame(&mut pixels, frame);
                            }
                            // The same picture at 4x for the native menu
                            // overlay, kept for the slot's datum
                            // (`mod_slots::register_staged`). It is made
                            // when the menu looks it up, from the inputs
                            // kept here (the 4x is covered from the source,
                            // not a repeat of the preview, and is 2.8 MiB).
                            if frame_shared.is_none() {
                                frame_shared = retail.map(Arc::from);
                            }
                            let retail = frame_shared.clone();
                            let large: Option<crate::hires::Make> = match &map_picture {
                                Some(rgba) => {
                                    let rgba: Arc<[u8]> = rgba.as_slice().into();
                                    Some(Arc::new(move || {
                                        let out = map_list::preview_large_from_rgba(w, h, &rgba, retail.as_deref());
                                        Some(large_picture(out))
                                    }))
                                }
                                None => map_list::image_bytes(&p.manifest, &p.dir).map(|bytes| -> crate::hires::Make {
                                    Arc::new(move || {
                                        map_list::preview_large_from_image(&bytes, retail.as_deref())
                                            .map(large_picture)
                                    })
                                }),
                            };
                            if let Some(make) = large {
                                crate::hires::stage_lazy(map, make);
                            }
                            pixels
                        }
                        Err(e) => {
                            report
                                .notices
                                .push(format!("{}: preview: {e}", p.dir_name()));
                            fallback().unwrap_or_else(|| map_list::generated_card(&p.id))
                        }
                    }
                } else {
                    fallback().unwrap_or_else(|| {
                        let mut pixels = map_list::generated_card(&p.id);
                        if let Some(Some(frame)) = &frame {
                            map_list::with_frame(&mut pixels, frame);
                        }
                        pixels
                    })
                };
                let base_entry = disc_base
                    .map(|(b, _)| b)
                    .or_else(|| pack_base.map(|(b, _)| b))
                    .or_else(|| first_slot.map(|(b, _)| b));
                let mut entry = Entry::for_manifest(&p.manifest, id, base_entry, preview);
                entry.scenario = hosted_scenario(map);
                // A store level's own game types: the teams its converted
                // scenario has the markers and spawns for
                // (`level_store::LevelInfo::teams`), not the list's first slot's.
                if let Some(teams) = stored.and_then(|l| <[u8; 16]>::try_from(l.info.teams.as_slice()).ok()) {
                    entry.teams = teams;
                    entry.flags = map_list::DEFAULT_FLAGS;
                }
                let from_community = stored.is_some_and(|l| l.community);
                match install_one(&cfg, p, map, &entry, template.as_deref(), from_community) {
                    Ok(offer) => {
                        keep.insert(offer);
                        let path = content_path(offer, map);
                        report.installed.push((map.to_owned(), offer, id));
                        if let Some(level) = stored {
                            report.levels.push((path, level.qualified()));
                        } else {
                            // Keep the original package mounted. The level backend
                            // only replaces a generated kit for a cross-game cast.
                            #[cfg(feature = "test-maps")]
                            if let Some(key) = kit_level(p, map) {
                                report.levels.push((path.clone(), key));
                            }
                            report.mounts.push((
                                path,
                                vfs::ContentMap { package: p.clone(), base, alias },
                            ));
                        }
                    }
                    Err(e) => report.skipped.push(format!("{}: {e:#}", p.dir_name())),
                }
            }
        }
    }
    if let Ok(dir) = hostfs::read_dir(&content_root) {
        for e in dir.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if !generated_offer(&name)
                || parse_offer(&name).is_some_and(|offer| keep.contains(&offer))
            {
                continue;
            }
            let path = e.path();
            remove(&path).with_context(|| format!("removing {}", path.display()))?;
            report.removed.push(path);
        }
    }
    Ok(report)
}

/// A multiplayer map as the installed map list holds it: what a System Link
/// lobby names to host it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostedLevel {
    /// The list slot's map id (`Report::installed`'s third field): the id the
    /// lobby's squad carries for the map.
    pub map_id: u32,
    /// The offer's load path in the active game options, without the file extension.
    pub scenario: String,
}

/// The scenario path an offer's list entry names for `map`
/// (`scenarios\multi\<map>\<map>`).
pub fn hosted_scenario(map: &str) -> String {
    format!("scenarios\\multi\\{map}\\{map}")
}

/// Only the generated Firefight packages have a matching rebuild recipe.
/// A community map with the same mode keeps its own files.
#[cfg(feature = "test-maps")]
fn kit_level(p: &Package, alias: &str) -> Option<String> {
    let base = &p.manifest.base;
    let name = &base.map;
    if base.derived
        || p.manifest.package.mode.as_deref() != Some(content::manifest::MODE_FIREFIGHT)
        || p.dir_name() != format!("firefight-{name}")
        || !matches!(p.manifest.patches.as_slice(), [layer] if layer.file.starts_with(&format!("kit-{}.", layer.sha256)))
    {
        return None;
    }
    let stamp = std::fs::read_to_string(p.dir.parent()?.join(format!(".firefight-kit-{name}.stamp"))).ok()?;
    let prefix = format!("firefight kit {} layout ", firefight::KIT_VERSION);
    stamp.starts_with(&prefix).then(|| format!("firefight/{name}/{alias}/{}", p.id))
}

/// The installed offers as the hosted catalogue, by lower-case map name.
fn catalogue_of(report: &Report) -> Vec<(String, HostedLevel)> {
    report
        .installed
        .iter()
        .map(|(map, offer, id)| {
            // The installed slot keeps the basename of the patch record's
            // scenario and loads it under the offer (map_select::map_of_package).
            let scenario = format!(r"t:\$C\{offer:016x}\{map}");
            (map.to_ascii_lowercase(), HostedLevel { map_id: *id, scenario })
        })
        .collect()
}

/// What the last [`install_at_boot`] put in the map list, by map name.
static HOSTED: Mutex<Vec<(String, HostedLevel)>> = Mutex::new(Vec::new());

/// The installed multiplayer offer for `map` (a store level's map name,
/// `halo3_zanzibar`, or a Map Pack map's), as the last [`install_at_boot`]
/// left the list: `None` for a map not installed, or before any install.
pub fn hosted_level(map: &str) -> Option<HostedLevel> {
    let key = map.trim().to_ascii_lowercase();
    HOSTED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(m, _)| *m == key)
        .map(|(_, h)| h.clone())
}

/// The data partition's path of a package's map, as 1.0 opens it
/// (`T:\$c\<offer>\<map>.map`, T: being `TDATA\<title>`).
pub fn content_path(offer: u64, map: &str) -> String {
    format!(
        "TDATA\\{HALO2_TITLE:08X}\\{}\\{}\\{map}.map",
        vfs::CONTENT_DIR,
        vfs::content_dir_name(offer)
    )
}

fn parse_offer(name: &str) -> Option<u64> {
    (name.len() == 16)
        .then(|| u64::from_str_radix(name, 16).ok())
        .flatten()
}

fn remove(path: &Path) -> std::io::Result<()> {
    match hostfs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => hostfs::remove_dir_all(path),
        Ok(_) => hostfs::remove_file(path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// An installed Map Pack package's ContentMeta.xbx, if there is one.
fn map_pack_meta(content_root: &Path) -> Option<Vec<u8>> {
    let mut dirs: Vec<PathBuf> = hostfs::read_dir(content_root)
        .ok()?
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_str()
                .and_then(parse_offer)
                .is_some_and(|o| {
                    o >> 32 == u64::from(HALO2_TITLE) && MAP_PACK_OFFERS.contains(&(o as u32))
                })
        })
        .map(|e| e.path())
        .collect();
    dirs.sort();
    dirs.iter().find_map(|d| {
        hostfs::read(d.join(META))
            .ok()
            .filter(|m| m.len() >= 0x88 && m[0x14..0x18] == *b"XCSF")
    })
}

/// Writes `bytes` to `path` unless it already holds them: a temporary file
/// beside it, then a rename.
fn write_file(path: &Path, bytes: &[u8]) -> Result<bool> {
    if hostfs::read(path).is_ok_and(|have| have == bytes) {
        return Ok(false);
    }
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = path.with_file_name(format!(".{name}.tmp"));
    hostfs::write(&tmp, bytes).with_context(|| format!("writing {}", tmp.display()))?;
    hostfs::rename(&tmp, path).with_context(|| format!("renaming to {}", path.display()))?;
    Ok(true)
}

#[derive(serde::Serialize, serde::Deserialize, PartialEq)]
struct Marker {
    source: String,
    map: String,
    map_id: MapId,
    /// The package is a Studio map (`[package] tool = "studio"`): the map
    /// select lists it under Custom Maps (`map_select::Category::Custom`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    custom: bool,
    /// A store level imported from a community Custom Edition map
    /// (`crate::sandbox::StoreLevel::community`): the map select lists it
    /// under Custom Maps, not Halo: CE.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    community: bool,
}

/// Whether the offer `dir` holds a Studio map: its marker says so
/// ([`Marker::custom`], from the package's `[package] tool`).
pub fn is_custom(dir: &Path) -> bool {
    hostfs::read_to_string(dir.join(MARKER))
        .ok()
        .and_then(|text| toml::from_str::<Marker>(&text).ok())
        .is_some_and(|m| m.custom)
}

/// Whether the offer `dir` holds a store level of the community's
/// ([`Marker::community`]).
pub fn is_community(dir: &Path) -> bool {
    hostfs::read_to_string(dir.join(MARKER))
        .ok()
        .and_then(|text| toml::from_str::<Marker>(&text).ok())
        .is_some_and(|m| m.community)
}

/// The full package identity of the offer whose record names `file`.
pub fn package_id(dir: &Path, file: &str) -> Option<MapId> {
    let marker = hostfs::read_to_string(dir.join(MARKER)).ok()?;
    let marker: Marker = toml::from_str(&marker).ok()?;
    marker.map.eq_ignore_ascii_case(file).then_some(marker.map_id)
}

/// Write the data the retail content scan consumes. The .map entry is
/// a directory placeholder, with the actual bytes resolved by the VFS.
fn install_one(
    cfg: &vfs::Config,
    p: &Package,
    map: &str,
    entry: &Entry,
    template: Option<&[u8]>,
    community: bool,
) -> Result<u64> {
    let offer = vfs::offer_id(HALO2_TITLE, map_list::offer_content(entry.map_id));
    let lvl = entry.to_v2()?;
    let dir = cfg.content_dir(offer);
    hostfs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let map_name = format!("{map}.map");
    let map_file = dir.join(&map_name);
    // Retire whole maps materialised by previous versions. Only files
    // in this generated offer are affected.
    for e in hostfs::read_dir(&dir)?.flatten() {
        if e.file_name()
            .to_string_lossy()
            .to_ascii_lowercase()
            .ends_with(".map")
            && (e.file_name() != std::ffi::OsStr::new(&map_name) || e.metadata()?.len() != 0)
        {
            remove(&e.path())?;
        }
    }
    write_file(&map_file, &[])?;
    let mut meta = content_meta(&entry.names, offer, template);
    kernel::content::sign(&mut meta, HALO2_TITLE).map_err(|e| anyhow!("signing: {e}"))?;
    write_file(&dir.join(META), &meta)?;
    let marker = Marker {
        source: p.dir_name().to_owned(),
        map: map.to_owned(),
        map_id: p.id,
        custom: p.manifest.package.studio_made(),
        community,
    };
    write_file(&dir.join(MARKER), toml::to_string(&marker)?.as_bytes())?;
    write_file(&dir.join(LVL), &lvl)?;
    Ok(offer)
}

// ---------------------------------------------------------------------------
// ContentMeta.xbx (docs/formats/content/map-pack.md §7).

const META_HEADER: usize = 0x88;
/// The INI sections the Map Pack's names use, for our languages 0..8
/// (Portuguese has none there).
const META_SECTIONS: [(&str, usize); 8] = [
    ("EN", 0),
    ("JA", 1),
    ("DE", 2),
    ("FR", 3),
    ("ES", 4),
    ("IT", 5),
    ("KO", 6),
    ("TW", 7),
];

/// A ContentMeta.xbx for the package with `offer`, unsigned:
///
/// | offset | field |
/// |---|---|
/// | `0x14` | `XCSF`, header size `0x88` |
/// | `0x1c` | 1 (as in the Map Pack's; the template's word when given) |
/// | `0x20` | flags, 0 until signed |
/// | `0x24` | title ID, then the offer ID at `0x28` |
/// | `0x30` | 1 (likewise) |
/// | `0x34` | names: offset, size, SHA-1 |
/// | `0x50` | file table: offset, size, SHA-1 |
///
/// The names are UTF-16 INI text (`[Default]`, then a section a language,
/// `Name=`). The file table lists no files: 1.0 hashes none of a package's
/// files (docs/formats/content/map-pack.md 8.4); the table only has to match its digest.
/// With `template` (an installed Map Pack package's) its words at `0x1c`,
/// `0x30` and `0x6c..0x88` are kept.
pub fn content_meta(names: &[String; 9], offer: u64, template: Option<&[u8]>) -> Vec<u8> {
    let mut text = format!("\u{feff}[Default]\r\nName={}\r\n", clean(&names[0]));
    for (section, lang) in META_SECTIONS {
        text += &format!("[{section}]\r\nName={}\r\n", clean(&names[lang]));
    }
    debug_assert_eq!(LANGUAGES.len(), 9);
    let ini: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let table: Vec<u8> = [0u32, 0, 12].iter().flat_map(|w| w.to_le_bytes()).collect();
    let names_at = META_HEADER;
    let table_at = (names_at + ini.len()).next_multiple_of(32);
    let mut m = vec![0u8; table_at + table.len()];
    let put = |m: &mut Vec<u8>, at: usize, v: u32| m[at..at + 4].copy_from_slice(&v.to_le_bytes());
    m[0x14..0x18].copy_from_slice(b"XCSF");
    put(&mut m, 0x18, META_HEADER as u32);
    put(&mut m, 0x1c, 1);
    put(&mut m, 0x24, HALO2_TITLE);
    m[0x28..0x30].copy_from_slice(&offer.to_le_bytes());
    put(&mut m, 0x30, 1);
    if let Some(t) = template.filter(|t| t.len() >= META_HEADER) {
        m[0x1c..0x20].copy_from_slice(&t[0x1c..0x20]);
        m[0x30..0x34].copy_from_slice(&t[0x30..0x34]);
        m[0x6c..META_HEADER].copy_from_slice(&t[0x6c..META_HEADER]);
    }
    put(&mut m, 0x34, names_at as u32);
    put(&mut m, 0x38, ini.len() as u32);
    m[0x3c..0x50].copy_from_slice(&sha1(&ini));
    put(&mut m, 0x50, table_at as u32);
    put(&mut m, 0x54, table.len() as u32);
    m[0x58..0x6c].copy_from_slice(&sha1(&table));
    m[names_at..names_at + ini.len()].copy_from_slice(&ini);
    m[table_at..].copy_from_slice(&table);
    m
}

fn clean(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).collect()
}

fn sha1(b: &[u8]) -> [u8; 20] {
    let mut h = kernel::crypto::Sha1::new();
    h.update(b);
    h.finish()
}

// ---------------------------------------------------------------------------
// The game disc.

const MATG_LEVELS: usize = 0x178;
const LEVEL_DATA_MP: usize = 0x10;
const SLOT_BITMAP: usize = 0x8;
/// A list longer than [`map_list::MAX_SLOTS`] is not read.
const MAX_LEVELS: u32 = map_list::MAX_SLOTS as u32;

/// The game disc (image or extracted folder), opened on first use.
pub struct IsoDisc {
    path: PathBuf,
    disc: Option<vfs::AnyDisc>,
    previews: HashMap<u32, Vec<u8>>,
}

impl IsoDisc {
    pub fn new(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            disc: None,
            previews: HashMap::new(),
        }
    }

    fn disc(&mut self) -> Result<&mut vfs::AnyDisc> {
        if self.disc.is_none() {
            self.disc = Some(vfs::open_disc(&self.path).context("opening the disc")?);
        }
        Ok(self.disc.as_mut().unwrap())
    }

    fn region(&mut self, name: &str) -> Result<assets::Region> {
        let file = self
            .map_file(name)?
            .with_context(|| format!("the disc has no {name}.map"))?;
        Ok(region_of(file))
    }

    fn mainmenu(&mut self) -> Result<map::Map<BufReader<File>>> {
        open_map(&self.region("mainmenu")?).context("parsing mainmenu.map")
    }
}

/// `mainmenu.map`'s multiplayer level list, one `0xc64`-byte element each:
/// [`Disc::slots`] for any reader of the map.
pub fn mainmenu_slots<R: std::io::Read + std::io::Seek>(m: &mut map::Map<R>) -> Result<Vec<Vec<u8>>> {
    let globals = m
        .globals()
        .map(|t| t.id)
        .context("mainmenu.map has no globals tag")?;
    let matg = m.read_tag_bytes(globals)?;
    let mut read = |addr: u32, size: u32| -> Result<Vec<u8>> {
        let off = m.file_offset(addr, size)?;
        Ok(m.read_file_range(off, size.into())?)
    };
    let le = |b: &[u8], at: usize| -> Result<u32> {
        Ok(u32::from_le_bytes(
            b.get(at..at + 4)
                .context("short block")?
                .try_into()
                .unwrap(),
        ))
    };
    let (n, addr) = (le(&matg, MATG_LEVELS)?, le(&matg, MATG_LEVELS + 4)?);
    if n == 0 {
        bail!("no UI level data");
    }
    let head = read(addr, (LEVEL_DATA_MP + 8) as u32)?;
    let (count, at) = (le(&head, LEVEL_DATA_MP)?, le(&head, LEVEL_DATA_MP + 4)?);
    if count == 0 || count > MAX_LEVELS {
        bail!("a multiplayer level list of {count}");
    }
    let all = read(at, count * map_list::SLOT_LEN as u32)?;
    Ok(all
        .as_chunks::<{ map_list::SLOT_LEN }>()
        .0
        .iter()
        .map(|c| c.to_vec())
        .collect())
}

impl Disc for IsoDisc {
    fn has_map(&mut self, name: &str) -> Result<bool> {
        Ok(self.map_file(name)?.is_some())
    }

    fn map_file(&mut self, name: &str) -> Result<Option<vfs::HostFile>> {
        Ok(self.disc()?.host_file(&format!("maps\\{name}.map")))
    }

    fn slots(&mut self) -> Result<Vec<Vec<u8>>> {
        mainmenu_slots(&mut self.mainmenu()?)
    }

    fn preview(&mut self, slot: &[u8]) -> Result<Vec<u8>> {
        let id = slot_picture(slot)?;
        if let Some(px) = self.previews.get(&id) {
            return Ok(px.clone());
        }
        let px = read_picture(id, self.region("mainmenu")?, self.region("shared")?)?;
        self.previews.insert(id, px.clone());
        Ok(px)
    }
}

/// The bitmap tag of the map list slot's picture, in `mainmenu.map`.
pub fn slot_picture(slot: &[u8]) -> Result<u32> {
    let id = slot.get(SLOT_BITMAP..SLOT_BITMAP + 4).context("short slot")?;
    Ok(u32::from_le_bytes(id.try_into().unwrap()))
}

/// The map list picture that bitmap has, as [`Disc::preview`] gives it: for any
/// host whose disc has `mainmenu.map` and `shared.map` in a file.
pub fn read_picture(id: u32, menu: assets::Region, shared: assets::Region) -> Result<Vec<u8>> {
    let mut m = open_map(&menu).context("parsing mainmenu.map")?;
    let mut files = assets::ResourceFiles::new();
    files.set(map::ResourceFile::Local, menu.clone())?;
    files.set(map::ResourceFile::MainMenu, menu)?;
    files.set(map::ResourceFile::Shared, shared)?;
    let tags::TagData::Bitmap(b) = tags::DecodedTag::read(&mut m, map::TagId(id))?.data else {
        bail!("the level's picture {id:#x} is not a bitmap");
    };
    let image = b.images.first().context("a bitmap with no images")?;
    let d = assets::decode_image(image, &mut files)?;
    let l = d
        .levels
        .into_iter()
        .find(|l| l.level == 0 && l.face == 0)
        .context("no base level")?;
    Ok(map_list::preview_from_rgba(
        l.width as usize,
        l.height as usize,
        &l.rgba[..(l.width * l.height * 4) as usize],
    ))
}

fn open_map(r: &assets::Region) -> Result<map::Map<BufReader<File>>> {
    Ok(map::Map::from_region(BufReader::new(File::open(&r.path)?), r.base, r.length)?)
}

/// `file` as the decoders read it.
pub fn region_of(file: vfs::HostFile) -> assets::Region {
    assets::Region { path: file.path, base: file.offset, length: file.len }
}

#[cfg(test)]
pub mod tests;
