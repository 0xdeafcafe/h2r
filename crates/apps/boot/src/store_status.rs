//! `store.status` on the agent: the tag store at `<data>/tags`, the maps it
//! can serve and whether this boot serves them (`store-maps`;
//! docs/tools/workspace/asset-store.md, docs/extensions/agent/agent-api.md "The tag store").
#[cfg(feature = "test-maps")]
mod kits;

use std::path::Path;

use agent::{Access, Agent};
use agent_proto::method;
use serde_json::{Value, json};

/// The tag store of a data root: Studio's default `tags_root`.
pub use content::store::tags_root as root;

/// The maps the game opens before any level: the shared caches and the
/// main menu (the cache slots 0 to 2, docs/runtime/cache-slots.md).
pub const FIRST_MAPS: [&str; 3] = ["shared", "single_player_shared", "mainmenu"];

/// Halo 2 campaign scenarios use the same built-image slots as imports.
/// The validator compares the internal name, which can differ from the
/// manifest's filename. A broken manifest does not register a larger slot.
pub(crate) fn campaign_headers(store: &Path) -> Vec<String> {
    let inventory = tags::repo::TagRepo::open(store)
        .and_then(|repo| repo.maps().map(|maps| (repo, maps)));
    let (repo, maps) = match inventory {
        Ok(v) => v,
        Err(e) => {
            logging::warn!(target: "sandbox", "cannot list campaign headers: {e}");
            return Vec::new();
        }
    };
    maps.into_iter().filter_map(|stem| {
        match repo.scenario_identity(&stem) {
            Ok(Some((map::CacheType::Campaign, name))) => Some(name),
            Ok(_) => None,
            Err(e) => {
                logging::warn!(target: "sandbox", "cannot read scenario identity for {stem}: {e}");
                None
            }
        }
    }).collect()
}

/// The store's levels as the VFS's level backend serves them
/// (docs/games/h1/asset-store.md, "Build on load"): built for the sandbox
/// in force under the set's sandboxes (`packages`' `sandbox` items), with
/// each served image's entry recorded for the health model and the HUD
/// (`game::sandbox::record`). `None` when the data root has no store
/// or its sandboxes do not resolve, which the log names.
///
/// The picker receives installed sources and each mode's player availability
/// through `game::sandbox::set_offered`. An empty store offers only Native.
pub fn level_serve(
    data_root: &Path,
    packages: &crate::packages::BootSet,
) -> Option<vfs::level_map::LevelServe> {
    let mut offered = Vec::new();
    let serve = serve_levels(data_root, packages, &mut offered);
    game::sandbox::set_offered(offered);
    serve
}

fn serve_levels(
    data_root: &Path,
    packages: &crate::packages::BootSet,
    offered: &mut Vec<vfs::level_map::SandboxOffer>,
) -> Option<vfs::level_map::LevelServe> {
    let store = root(data_root);
    if !store.is_dir() {
        return None;
    }
    let images = workspace::level::images_dir(data_root);
    use workspace::level_sandbox::SandboxLevels;
    let result = match crate::finish_stamp::read_levels_index(data_root) {
        Some(index) => {
            let keys = workspace::sandbox::keys_from_lines(&index);
            SandboxLevels::for_set_keys(store.clone(), images, packages.loaded.clone(), &keys)
        }
        None => SandboxLevels::for_set(store.clone(), images, packages.loaded.clone()),
    };
    let (levels, lines) = match result {
        Ok(v) => v,
        Err(e) => {
            logging::warn!(target: "sandbox", "store levels not served: {e}");
            return None;
        }
    };
    for l in lines {
        logging::warn!(target: "sandbox", "{l}");
    }
    *offered = levels.offered();
    let levels = levels.package_reports(packages.strict.clone(), packages.served.clone());
    let levels = levels.on_served(std::sync::Arc::new(|name, entry| {
        let built = entry.map(|e| game::sandbox::Built {
            sandbox: e.sandbox.clone(),
            halo1_health: e.health == "halo1",
            halo1_hud: e.hud == "halo1",
            halo3_hud: e.hud == "halo3",
            movement: e.movement.clone(),
            game: game::sandbox::store_game_of(name),
            formats: e.format_table().unwrap_or_else(|why| {
                // Never quietly Halo 2's: a tag the table cannot name
                // keeps its format out of the native simulation, said here.
                logging::warn!(target: "sandbox", "level {}: format table: {why}", e.level);
                Default::default()
            }),
        });
        if let Some(e) = entry {
            game::sandbox::record(&e.level, built.clone());
        }
        game::sandbox::record(name, built);
    }));
    #[cfg(feature = "test-maps")]
    let builds = kits::shared(levels, store.clone());
    // A level that converts after boot is not served until it is
    // converted (game::level_imports, docs/games/h3/import.md "After boot").
    #[cfg(not(feature = "test-maps"))]
    let builds = after_imports(levels, game::level_imports::imports());
    // A co-op host and guest compare the store's build identity of an
    // imported level (`game::coop_live`): never waiting on a build.
    let ids = builds.clone();
    game::sandbox::set_fingerprints(std::sync::Arc::new(move |map: &str| {
        let mut b = ids.0.try_lock().ok()?;
        b.id(map, vfs::level_map::NATIVE).ok().flatten()
    }));
    Some(vfs::level_map::LevelServe {
        root: store,
        builds,
        active: game::sandbox::active(),
        paths: game::sandbox::level_paths(),
        preview: None,
    })
}

/// The games whose levels may convert after boot (`game::level_imports`).
const LATER_GAMES: [&str; 1] = ["halo3"];

/// `inner`'s levels, except that a level that converts after boot
/// (`imports`) is served only once it is converted: opening it waits for
/// its conversion, which goes first in the queue, with a line every
/// `level_imports::TICK`; a level whose conversion failed is refused with
/// why. Never the level as it stood before the converter changed.
pub fn after_imports<L: vfs::level_map::LevelBuilds + 'static>(
    inner: L,
    imports: &'static game::level_imports::Imports,
) -> vfs::level_map::SharedBuilds {
    vfs::level_map::SharedBuilds(std::sync::Arc::new(std::sync::Mutex::new(AfterImports { inner, imports })))
}

struct AfterImports<L> {
    inner: L,
    imports: &'static game::level_imports::Imports,
}

/// Wait until `level` is converted when it converts after boot.
fn wait_for_import(imports: &game::level_imports::Imports, level: &str) -> Result<(), String> {
    for game in LATER_GAMES {
        let Some(l) = imports.not_done(game, level) else { continue };
        eprintln!(
            "level maps: {game} level {} is still converting for the new converter; loading waits for it",
            l.level
        );
        let waited = imports.wait_for(game, level, &mut |time, l| {
            eprintln!(
                "level maps: waiting {}s for {game} level {}: {}",
                time.as_secs(),
                l.level,
                l.line.as_deref().unwrap_or("queued")
            );
        });
        match &waited {
            Ok(()) => eprintln!("level maps: {game} level {} converted; loading it", l.level),
            Err(why) => eprintln!("level maps: {why}; it is not loaded"),
        }
        return waited;
    }
    Ok(())
}

impl<L: vfs::level_map::LevelBuilds> vfs::level_map::LevelBuilds for AfterImports<L> {
    fn id(&mut self, level: &str, sandbox: &str) -> Result<Option<String>, String> {
        self.inner.id(level, sandbox)
    }

    fn image(&mut self, level: &str, sandbox: &str) -> Result<Option<vfs::store_map::LevelImage>, String> {
        wait_for_import(self.imports, level)?;
        self.inner.image(level, sandbox)
    }

    fn build_job(&mut self, level: &str, sandbox: &str) -> Result<Option<vfs::level_map::BuildJob>, String> {
        let job = self.inner.build_job(level, sandbox)?;
        if LATER_GAMES.iter().all(|g| self.imports.not_done(g, level).is_none()) {
            return Ok(job);
        }
        let (imports, level) = (self.imports, level.to_owned());
        Ok(job.map(|job| -> vfs::level_map::BuildJob {
            Box::new(move || {
                wait_for_import(imports, &level)?;
                job()
            })
        }))
    }

    /// The inner image job, after the level's import (as [`Self::image`]),
    /// all of it off the backend's lock.
    fn image_job(&mut self, level: &str, sandbox: &str) -> Result<Option<vfs::level_map::ImageJob>, String> {
        let job = self.inner.image_job(level, sandbox)?;
        let (imports, level) = (self.imports, level.to_owned());
        Ok(job.map(|job| -> vfs::level_map::ImageJob {
            Box::new(move || {
                wait_for_import(imports, &level)?;
                job()
            })
        }))
    }
}

/// Open an imported level for the foreground nav worker using the sim's
/// package selection, saved sandbox and level index. The worker retains
/// the image through the loader's ordinary VFS source.
pub fn nav_source(data: &Path, map: &str) -> anyhow::Result<Box<dyn bots::autonav::Source>> {
    use anyhow::Context;
    use std::sync::{Arc, Mutex};

    let switches = hooks::Switches::from_env().map_err(anyhow::Error::msg)?;
    let set = crate::packages::read_set(data, &|feature| switches.feature(feature, true));
    let levels = level_serve(data, &set)
        .with_context(|| format!("cannot serve {map} from the tag store in {}", data.display()))?;
    let active = vfs::level_map::ActiveSandbox::default();
    active.set(&crate::sandbox::boot_id_of(&crate::setting_defs::load(data, &[]).0));
    // Mount only level images. There is deliberately no disc file behind
    // this path that could supply collision if the store build fails.
    let backend = vfs::level_map::LevelMapBackend::new(
        vfs::MemoryBackend::new("levels", 0, 0),
        levels.root,
        levels.builds,
        active,
    );
    let mut vfs = vfs::Vfs::new();
    vfs.mount(vfs::CDROM_DEVICE, backend)?;
    let path = format!("{}\\maps\\{map}.map", vfs::CDROM_DEVICE);
    // The header names the level by its stem, so the source is keyed by
    // the qualified map name (`halo1_beavercreek`): the worker files the
    // mesh under that nav key (`bots::cache::nav_key`), as the game
    // looks it up, never beside another game's level of the same stem.
    crate::bots_nav_auto::vfs_source(&Arc::new(Mutex::new(vfs)), map, &path)
        .with_context(|| format!("opening rebuilt level {map} for bot navigation"))
}

/// Open a native sandbox level for Studio through the same seekable
/// store file as the game. The skeleton and extent table are shared by
/// all readers. Raw files are opened only as their ranges are requested.
pub fn level_store_file(
    data_root: &Path,
    packages: &[workspace::Loaded],
    level: &str,
) -> Result<tags::repo::StoreFile, String> {
    use vfs::level_map::LevelBuilds as _;
    let store = root(data_root);
    if !store.is_dir() {
        return Err(format!("there is no tag store at {}; import the game first", store.display()));
    }
    // The key index `h2 import` stored; a store without one is scanned.
    let keys = match crate::finish_stamp::read_levels_index(data_root) {
        Some(index) => workspace::sandbox::keys_from_lines(&index),
        None => workspace::sandbox::keys_from_lines(&workspace::sandbox::key_lines(&store)?.join("\n")),
    };
    let images = workspace::level::images_dir(data_root);
    let (mut levels, _) =
        workspace::level_sandbox::SandboxLevels::for_set_keys(store.clone(), images, packages.to_vec(), &keys)?;
    let image = levels
        .image(level, vfs::level_map::NATIVE)?
        .ok_or_else(|| format!("{level} is the disc's own map, not an imported level"))?;
    vfs::store_map::open_image(level, &image, store.join("raw"))
}

/// The levels step of `h2 import`'s "Finishing": scans the store once and
/// stores the key index [`level_serve`] reads. The number of keys.
pub fn build_levels_index(data_root: &Path) -> Result<usize, String> {
    let lines = workspace::sandbox::key_lines(&root(data_root))?;
    crate::finish_stamp::write_levels_index(data_root, &lines.join("\n"))
        .map_err(|e| format!("store levels index: {e}"))?;
    Ok(lines.len())
}

/// Whether the disc at `disc` has map files of its own. An image is taken
/// to (its entries are read when it is mounted); a directory has them when
/// `maps/` holds a `.map` file. The copy of the disc's other files that an
/// extraction makes, `<data>/disc/` (docs/tools/workspace/asset-store.md, "The rest
/// of the disc"), has none.
pub fn disc_has_maps(disc: &Path) -> bool {
    if !disc.is_dir() {
        return true;
    }
    std::fs::read_dir(disc.join("maps"))
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| {
            e.path().is_file()
                && e.path()
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("map"))
        })
}

/// Whether this boot serves `maps\*.map` from the store: when `store-maps`
/// is on, or when the disc has no maps and the store holds every one of
/// [`FIRST_MAPS`] (`stored`: the maps the store can serve). A disc with no
/// maps and a store without them is an error that names what is missing:
/// booted, the game finds no `shared.map`, fails the copy into its cache
/// slots and shows its disc error screen.
pub fn serve_from_store(
    feature: bool,
    disc_has_maps: bool,
    stored: &[&str],
    disc: &Path,
    root: &Path,
) -> anyhow::Result<bool> {
    if feature || disc_has_maps {
        return Ok(feature);
    }
    let missing: Vec<&str> = FIRST_MAPS
        .iter()
        .copied()
        .filter(|m| !stored.contains(m))
        .collect();
    anyhow::ensure!(
        missing.is_empty(),
        "the disc at {} has no maps\\*.map and the store at {} lacks {}: boot from the disc image",
        disc.display(),
        root.display(),
        missing.join(", ")
    );
    Ok(true)
}

/// Register `store.status` and `store.imports` (read, no params).
pub fn install(agent: &Agent, data_root: &Path, served: bool) {
    let root = root(data_root);
    let images = workspace::level::images_dir(data_root);
    agent.add_method(method::STORE_STATUS, Access::Read, move |_| {
        Ok(report(&root, &images, served))
    });
    agent.add_method(method::STORE_IMPORTS, Access::Read, |_| {
        Ok(imports_report(&game::level_imports::imports().levels()))
    });
}

/// `store.imports`' reply: each level that converts after boot, in queue
/// order, with its state (`waiting`, `converting`, `done`, `failed` and
/// `why`), whether a load waits for it and its conversion's last line, and
/// how many are not converted yet.
pub fn imports_report(levels: &[game::level_imports::Level]) -> Value {
    json!({
        "levels": levels,
        "pending": levels.iter().filter(|l| l.state.pending()).count(),
    })
}

/// The reply: the store's root, whether it is a tag repository, whether
/// this boot serves the disc's maps from it, every map it can serve, the
/// recorded maps it cannot (no skeleton), the maps whose files do not
/// read, and the level images under `images` (`<data>/store/images`).
pub fn report(root: &Path, images: &Path, served: bool) -> Value {
    let st = vfs::store_map::status(root);
    let imgs = workspace::level::images(images);
    json!({
        "root": root.display().to_string(),
        "exists": st.exists,
        "served": served,
        "maps": st.maps.iter().map(|m| json!({
            "map": m.map,
            "length": m.len,
            "sha256": m.file,
            "skeleton_bytes": m.skeleton_file,
            "extents": m.extents.0,
            "extent_bytes": m.extents.1,
        })).collect::<Vec<_>>(),
        "stale": st.stale,
        "broken": st.broken.iter().map(|(m, why)| json!({"map": m, "why": why})).collect::<Vec<_>>(),
        "images": imgs.iter().map(|i| json!({
            "level_id": i.id.to_string(),
            "length": i.len,
            "sha256": i.file,
            "disk_bytes": i.disk,
            "extents": i.extents.0,
            "extent_bytes": i.extents.1,
        })).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("boot-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("maps/fonts")).unwrap();
        d
    }

    #[test]
    fn campaign_slots_use_only_campaign_scenario_header_names() {
        use tags::repo::{TagKey, TagRepo, store::Manifest};
        let d = scratch("campaign-headers");
        let repo = TagRepo::create(&d).unwrap();
        for (stem, name, kind, scenario) in [
            ("01b_spacestation", "01b_spacestation", 0, true),
            ("mission", "internal_name", 0, true),
            ("lockout", "lockout", 1, true),
            ("mainmenu", "mainmenu", 2, true),
            ("no_scenario", "no_scenario", 0, false),
        ] {
            repo.write_manifest(&Manifest {
                map: stem.into(),
                name: name.into(),
                cache_type: kind,
                scenario: scenario.then(|| TagKey::new(map::FourCC(*b"scnr"), stem)),
                ..Default::default()
            })
            .unwrap();
        }
        std::fs::write(
            d.join("maps/no-type.txt"),
            "map\tno-type\nname\tno-type\nscenario\tscnr\tmission\n",
        )
        .unwrap();
        assert_eq!(campaign_headers(&d), ["01b_spacestation", "internal_name"]);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_disc_directory_has_maps_only_with_map_files() {
        let d = scratch("disc-maps");
        std::fs::write(d.join("default.xbe"), b"x").unwrap();
        std::fs::write(d.join("maps/fonts/conduit-12"), b"x").unwrap();
        assert!(
            !disc_has_maps(&d),
            "the store's copy of the disc's other files"
        );
        std::fs::write(d.join("maps/shared.MAP"), b"x").unwrap();
        assert!(disc_has_maps(&d));
        let iso = d.join("halo2.iso");
        std::fs::write(&iso, b"x").unwrap();
        assert!(disc_has_maps(&iso));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_disc_with_no_maps_boots_from_the_store_or_is_refused() {
        let (disc, root) = (Path::new("/d/disc"), Path::new("/d/tags"));
        let all = ["mainmenu", "shared", "single_player_shared", "zanzibar"];
        // The switch and a disc with maps decide as before.
        assert!(serve_from_store(true, true, &[], disc, root).unwrap());
        assert!(!serve_from_store(false, true, &all, disc, root).unwrap());
        // No maps on the disc: the store serves them when it has the first ones.
        assert!(serve_from_store(false, false, &all, disc, root).unwrap());
        let e = serve_from_store(false, false, &["shared", "zanzibar"], disc, root)
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("single_player_shared, mainmenu") && e.contains("/d/disc"),
            "{e}"
        );
    }

    #[test]
    fn a_data_root_with_no_store_reports_none() {
        let d = std::env::temp_dir().join(format!("boot-store-status-{}", std::process::id()));
        let v = report(&root(&d), &workspace::level::images_dir(&d), false);
        assert_eq!(v["exists"], false);
        assert_eq!(v["served"], false);
        assert_eq!(v["maps"], json!([]));
        assert_eq!(v["images"], json!([]));
    }

    /// The builds the game's VFS holds: counts the images asked for.
    struct Counting(std::sync::Arc<std::sync::atomic::AtomicUsize>);

    impl vfs::level_map::LevelBuilds for Counting {
        fn id(&mut self, _: &str, _: &str) -> Result<Option<String>, String> {
            Ok(None)
        }
        fn image(&mut self, _: &str, _: &str) -> Result<Option<vfs::store_map::LevelImage>, String> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(None)
        }
    }

    /// A level that converts after boot is never built as it stood: a
    /// failed one is refused with why, a done one and any other map build.
    #[test]
    fn a_level_left_for_after_boot_is_served_only_once_converted() {
        use game::level_imports::{Imports, State};
        let q: &'static Imports = Box::leak(Box::new(Imports::new()));
        q.start("halo3", &["010_jungle".to_owned(), "020_base".to_owned()]);
        let built = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let builds = after_imports(Counting(built.clone()), q);
        let image = |name: &str| builds.0.lock().unwrap().image(name, "native");
        assert_eq!(image("halo3_guardian"), Ok(None), "not queued: built at once");
        assert_eq!(built.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(q.next().unwrap().1, "010_jungle");
        q.finished("halo3", "010_jungle", Ok(()));
        assert_eq!(image("halo3_010_jungle"), Ok(None));
        assert_eq!(built.load(std::sync::atomic::Ordering::SeqCst), 2);
        q.abandon("no Halo 3 disc");
        let e = image("halo3_020_base").unwrap_err();
        assert!(e.contains("020_base") && e.contains("no Halo 3 disc"), "{e}");
        assert_eq!(built.load(std::sync::atomic::Ordering::SeqCst), 2, "never built as it stood");
        let v = imports_report(&q.levels());
        assert_eq!(v["pending"], 0);
        assert_eq!(v["levels"][0]["state"], "done");
        assert_eq!(v["levels"][1]["state"], "failed");
        assert!(matches!(q.levels()[1].state, State::Failed(_)));
    }
}
