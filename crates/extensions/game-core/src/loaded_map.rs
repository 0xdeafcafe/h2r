//! The loaded map's name for the host-side panel (`h2 play`'s watermark).
//!
//! Each game start (the main menu is one too) publishes the cache header's
//! name to `kernel::level`, so the panel shows the map the game has loaded
//! rather than the last `.map` file it opened. One read per map load; the
//! panel's draw only reads the published slot.

use std::sync::{Arc, Mutex, Weak};

use guest_layout::memory::GuestMemory;
use hooks::{BuildError, Builder, Feature, Manifest, SnapshotPolicy};

/// Publishes the name in the loaded cache header, if it can be read: to
/// the panel, and to the D3D pipeline cache, which records and prewarms
/// programs by map (docs/platform/gfx/graphics.md, "Pipeline compiles
/// (`compile.rs`) and the pipeline cache").
pub fn republish(m: &dyn GuestMemory) {
    publish_file(m);
    crate::pogo_camera_tag::install(m);
    if let Ok(name) = crate::health::loaded_map_name(m) {
        install_formats(m, &name);
        kernel::level::publish(&name);
        #[cfg(feature = "gpu")]
        gfx::pipeline_store::set_map(&name);
    }
}

/// The loaded map's tags in another game's format, by their paths
/// ([`carry`]).
static CARRIED: Mutex<tags::repo::FormatTable> = Mutex::new(tags::repo::FormatTable::new());

/// Notes the formats of the loaded map's `tags` (each path and datum). A
/// converted tag's key is under its game's prefix, and its game's store
/// holds every tag in that game's format (`level_store::key::Game::format`),
/// so the path tells it: a Halo 2 map that took a Halo 1 vehicle has no
/// image entry to say so. [`republish`] installs them.
pub fn carry<'a>(tags: impl IntoIterator<Item = (&'a str, u32)>) {
    let table = tags
        .into_iter()
        .filter_map(|(path, datum)| {
            let key = tags::repo::TagKey::new(map::FourCC(*b"\0\0\0\0"), &path.replace('/', "\\"));
            Some((datum, level_store::key::Game::of_key(&key)?.format()))
        })
        .collect();
    *CARRIED.lock().unwrap_or_else(|e| e.into_inner()) = table;
}

/// Installs the loaded map's format table for the native simulation
/// (`sim_tags::formats`): its image's, when it is served from a built image
/// (`crate::sandbox::loaded`), and what its other converted tags' paths say
/// ([`carry`]). Every other tag is Halo 2's.
fn install_formats(m: &dyn GuestMemory, name: &str) {
    let built = crate::sandbox::loaded(name);
    // The match's rules and the one physics that moves everything in it:
    // its sandbox's (docs/games/h1/physics.md, "One physics for the
    // match"); Halo 2's for a disc map.
    let (rules, movement) = built.as_ref().map_or_else(Default::default, |b| (b.rules.clone(), b.movement.clone()));
    let mut table = CARRIED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for (datum, format) in built.map(|b| b.formats).unwrap_or_default().iter() {
        table.insert(datum, format);
    }
    if !table.is_empty() {
        logging::info!(target: "sandbox", "{name}: {} tag(s) in Halo 1's or Halo 3's format", table.len());
    }
    sim_bridge::tag_store::install_formats(table);
    // Capture the match's table once, after format selection and before
    // building or loading the bots' navigation mesh.
    let (physics, table) = sim_bridge::tag_store::start_movement(m, &rules, &movement);
    let numbers = table.map(|row| (row.jump_velocity, row.gravity_scale));
    let profile = bots::movement::MovementProfile::of_model(physics.word(), numbers);
    if !profile.is_default() {
        logging::info!(target: "sandbox", "{name}: bots' movement profile {profile:?}");
    }
    bots::movement::set_active(profile);
}

/// Publishes the file the loaded map's slot was copied from: every native
/// reader opens that file rather than a path guessed from the name.
fn publish_file(m: &dyn GuestMemory) {
    let file = crate::map_slots::active_file(&crate::layout_glue::ReadGm(m));
    crate::sandbox::activate(file.as_deref());
    #[cfg(feature = "gpu")]
    if let Ok(name) = crate::health::loaded_map_name(m) {
        crate::native_map::set_loaded_slot(&name, file);
    }
}

type MapChange = Box<dyn Fn(Option<&vfs::HostFile>) + Send + Sync>;

/// Derived map data stays with the activated file. Publishing a DVD source
/// alone cannot change which skulls, symbols or navigation the guest uses.
pub struct EditorSources {
    mount: Weak<Mutex<vfs::Vfs>>,
    binding: vfs::MapRebind,
    last: Mutex<Option<std::path::PathBuf>>,
    /// The replacement the running start opened ([`Self::starting`]).
    started: Mutex<Option<std::path::PathBuf>>,
    observers: Mutex<Vec<MapChange>>,
}

impl EditorSources {
    pub fn new(mount: &Arc<Mutex<vfs::Vfs>>, binding: vfs::MapRebind) -> Self {
        Self {
            mount: Arc::downgrade(mount),
            binding,
            last: Mutex::default(),
            started: Mutex::default(),
            observers: Mutex::default(),
        }
    }

    pub fn on_change(&self, f: impl Fn(Option<&vfs::HostFile>) + Send + Sync + 'static) {
        self.observers.lock().unwrap_or_else(|e| e.into_inner()).push(Box::new(f));
    }

    /// The file of the map the guest has loaded, when an editor put it there.
    fn replacement(&self, path: Option<&str>) -> Option<vfs::HostFile> {
        self.mount.upgrade()?.lock().ok()?.host_file(path?)
            .filter(|file| file.generation.is_some())
    }

    /// The guest starts the map it has loaded: the native jobs of the start
    /// open that file. The start waits for them (`render_bridge::map_load`),
    /// so [`Self::activated`], which follows it, is too late to say so.
    pub fn starting(&self, guest: &dyn GuestMemory) {
        if !self.binding.has_ever_bound() {
            return;
        }
        let path = crate::map_slots::active_file(&crate::layout_glue::ReadGm(guest));
        let file = self.replacement(path.as_deref());
        #[cfg(feature = "gpu")]
        if let Ok(name) = crate::health::loaded_map_name(guest) {
            crate::native_map::set_active_source(&name, path, file.clone());
        }
        *self.started.lock().unwrap_or_else(|e| e.into_inner()) = file.map(|file| file.path);
    }

    pub fn activated(&self, guest: &dyn GuestMemory) {
        // The areas the map was saved with, before the rules runtime's
        // start reads the census (`crate::map_areas`).
        if let Some(vfs) = self.mount.upgrade() {
            let file = crate::map_slots::active_file(&crate::layout_glue::ReadGm(guest));
            crate::map_areas::activate(&vfs, file.as_deref());
            // Its play forms are read again with the record in hand.
            crate::markers_world::play_stale();
        }
        if !self.binding.has_ever_bound() {
            return;
        }
        let path = crate::map_slots::active_file(&crate::layout_glue::ReadGm(guest));
        let file = self.replacement(path.as_deref());
        #[cfg(feature = "gpu")]
        if let Ok(name) = crate::health::loaded_map_name(guest) {
            crate::native_map::set_active_source(&name, path, file.clone());
        }
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        if last.as_ref() == file.as_ref().map(|file| &file.path) {
            return;
        }
        *last = file.as_ref().map(|file| file.path.clone());
        drop(last);
        // GAME_ACTIVATE already ran. Retry native jobs that stood down while
        // the DVD had the replacement and the start did not open it.
        #[cfg(feature = "gpu")]
        if *self.started.lock().unwrap_or_else(|e| e.into_inner()) != file.as_ref().map(|file| file.path.clone()) {
            render_bridge::native_map_work::reset();
        }
        for notify in self.observers.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            notify(file.as_ref());
        }
    }
}

/// The feature's name, for features that open the map at game start.
pub const FEATURE: &str = "loaded_map";

/// Reads the loaded map's tag paths, however the VFS serves its bytes (a
/// host file, a rewrite, a store level's image), and installs them for the
/// simulation (`sim_bridge::tag_names`) and a script's tag reads. Every
/// start does it, and a snapshot load, so the paths are the loaded map's on
/// each load path.
pub fn publish_tags(vfs: &Mutex<vfs::Vfs>, m: &dyn GuestMemory) {
    let source = {
        let mut v = vfs.lock().unwrap_or_else(|e| e.into_inner());
        crate::map_override::active_map_bytes_of(&mut v, m)
    };
    #[cfg(feature = "rules")]
    {
        crate::mode_hooks::rules_map_tags(source);
        let name = crate::health::loaded_map_name(m).unwrap_or_default();
        crate::hud::bind_pogo(crate::hud::style_for_map(&name));
    }
    #[cfg(not(feature = "rules"))]
    let _ = source;
}

/// The game-start observer that publishes the loaded map's name, and its
/// tag paths when it is given the VFS, and the editor's replacement of the
/// map as the file it is read from.
pub struct LoadedMap(pub Option<Arc<Mutex<vfs::Vfs>>>, pub Option<Arc<EditorSources>>);

impl Feature for LoadedMap {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            FEATURE,
            "Publishes the loaded map's name to the host panel",
        )
        .doc("docs/apps/app/level-boot.md")
    }
    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        // The recorder samples these existing host-side publications. A game
        // without an agent tick observer still publishes its loaded level.
        mem_watch::register_game_context(|| {
            (kernel::level::last_map(), crate::capture_hooks::last_tick())
        });
        // A read-only observer on the game-start point, like `hud`'s and
        // `health`'s; ordered after `hud`'s.
        // The map's file is published before the start too: the HUD kit
        // opens the map ahead of the activation's return.
        let vfs = self.0.clone();
        let restored = self.0.clone();
        let (editor, editor_restored) = (self.1.clone(), self.1.clone());
        b.raw()
            .before(&hooks::points::GAME_ACTIVATE, "publish the loaded map's file", move |c| {
                let rt = std::sync::Arc::clone(c.ctx.runtime());
                publish_file(&*rt.memory());
                if let Some(editor) = &editor {
                    editor.starting(&*rt.memory());
                }
                // The rules runtime's start, after this class, reads the
                // tag paths.
                if let Some(vfs) = &vfs {
                    publish_tags(vfs, &*rt.memory());
                }
                Ok(hooks::Flow::Continue)
            })
            // Every reader at the start (the HUD kit, Firefight, the H1
            // swaps) may open the map, so the path is published in the
            // first class, after the class's other members (which only
            // reset state and never read the path).
            .first()
            .after_feature("data-salts")
            .after_feature("object-pool-clear")
            .after_feature("game-variants")
            .after_feature("h1-scope-zoom");
        b.game()
            .on_start("publish the loaded map", |o| republish(&*o.guest()))
            .after_feature("hud");
        // Nothing saved: a load publishes the loaded map's name again, so
        // the panel shows the snapshot's map (docs/runtime/snapshot/snapshots.md).
        b.snapshot(SnapshotPolicy::section(Vec::new, move |_, rt| {
            // As at a start: the file, its tags, then what reads them.
            publish_file(&*rt.memory());
            if let Some(editor) = &editor_restored {
                editor.starting(&*rt.memory());
            }
            if let Some(vfs) = &restored {
                publish_tags(vfs, &*rt.memory());
            }
            republish(&*rt.memory());
            Ok(())
        }));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::health::CACHE_MAP_NAME;
    use guest_layout::testing::FakeGuest;

    /// A start installs the loaded level's format table from what its
    /// image was built for, and a map served from its own file clears it.
    #[test]
    fn a_start_installs_the_loaded_levels_format_table() {
        use tags::repo::{FormatTable, TagFormat};
        // Every start installs a table: the starts of this module take turns.
        let _g = crate::sandbox::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let datum = 0xe7a3_0042;
        let table: FormatTable = [(datum, TagFormat::Halo3)].into_iter().collect();
        crate::sandbox::record(
            "fmt_riverworld",
            Some(crate::sandbox::Built {
                image: String::new(),
                sandbox: "halo3".into(),
                health: "halo2".into(),
                hud: "halo3".into(),
                rules: String::new(),
                movement: String::new(),
                game: "halo3".into(),
                formats: table,
            }),
        );
        let mut g = FakeGuest::new();
        g.map(CACHE_MAP_NAME, 0x20);
        g.put(CACHE_MAP_NAME, b"fmt_riverworld\0");
        republish(&g);
        assert_eq!(sim_bridge::tag_store::format_of(datum), TagFormat::Halo3);
        assert_eq!(sim_bridge::tag_store::format_of(datum + 1), TagFormat::Halo2);
        crate::sandbox::record("fmt_riverworld", None);
        republish(&g);
        assert_eq!(sim_bridge::tag_store::format_of(datum), TagFormat::Halo2, "its own file: no table");
    }

    /// A Halo 2 map that took a Halo 1 vehicle plays it as Halo 1's; the
    /// next map's tags say nothing of the last's.
    #[test]
    fn a_start_reads_a_taken_tags_format_from_its_path() {
        use tags::repo::TagFormat;
        let _g = crate::sandbox::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut g = FakeGuest::new();
        g.map(CACHE_MAP_NAME, 0x20);
        g.put(CACHE_MAP_NAME, b"fmt_lockout\0");
        let (cart, turret, ghost) = (0xe7a3_0051, 0xe7a3_0052, 0xe7a3_0053);
        carry([("halo1/vehicles/cart", cart), ("halo3\\objects\\turret", turret), ("objects/vehicles/ghost", ghost)]);
        republish(&g);
        assert_eq!(sim_bridge::tag_store::format_of(cart), TagFormat::Halo1);
        assert_eq!(sim_bridge::tag_store::format_of(turret), TagFormat::Halo3);
        assert_eq!(sim_bridge::tag_store::format_of(ghost), TagFormat::Halo2);
        carry([("objects/vehicles/ghost", ghost)]);
        republish(&g);
        assert_eq!(sim_bridge::tag_store::format_of(cart), TagFormat::Halo2);
    }

    #[test]
    fn a_load_publishes_the_loaded_maps_name() {
        let _g = crate::sandbox::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut g = FakeGuest::new();
        g.map(CACHE_MAP_NAME, 0x20);
        g.put(CACHE_MAP_NAME, b"03a_oldmombasa\0");
        republish(&g);
        assert_eq!(kernel::level::last_map().as_deref(), Some("03a_oldmombasa"));
        // No name to read: the last published one stays.
        republish(&FakeGuest::new());
        assert_eq!(kernel::level::last_map().as_deref(), Some("03a_oldmombasa"));
    }
}
