//! The game's content packages in the browser (docs/apps/web-runtime/web-runtime.md,
//! "Content"): the Files service's part of what boot's `packages::at_boot`
//! does, from the same functions (`workspace::serve`).
//!
//! The set is our baked packages (`build.rs`, the table boot bakes from
//! `content/`), assembled as a native boot assembles them over an empty
//! data root ([`workspace::GameSet::baked_only`]), with the plan's switches
//! saying which game features are on. Before the VFS mounts, the set's list
//! entries, map variants and levels' fog and sky documents go to the game through
//! [`game::community_variants::install_registry`], [`game::map_variant::install_packaged`],
//! `game::level_mist::install_packaged` and `game::level_air::install_packaged`.
//! The disc is mounted through
//! its one rewrite ([`workspace::serve::rewrite`]): the UI's screens, the
//! pogo stick and every other per-map item, and the set's kits on the
//! page's inputs:
//!
//! | Kit | Its input here | So |
//! |---|---|---|
//! | `glyphs` (`content/core`) | the page's button icons | every font file has the icon sets, then the bot mark's gear, the Mods list's marks, the HUD's arrows and rings and the superbounce medals |
//! | `campaign-cards` (`content/halo1`) | installed level pictures and the multiplayer list length | the picker and map select share the catalogue the VFS serves |
//!
//! The rewrite keeps no cache (natively `<data>/packages/cache/`): a map is
//! built in memory on its first read in a visit.
use std::collections::BTreeSet;
use std::sync::Arc;

pub(crate) mod baked {
    include!(concat!(env!("OUT_DIR"), "/packages_baked.rs"));
}

/// The games the browser hosts, as boot registers them
/// (docs/dev/game-capabilities.md): their capability answers and models,
/// the words a sandbox file names them by (`workspace::sandbox::Game`), and
/// their store places, handed to the level store
/// (`game::sandbox::register_stores`). Before any sandbox parses;
/// idempotent.
pub fn register_games() {
    h2_game::register();
    h1_game::register();
    h3_game::register();
    campaign_evolved_game::register();
    game::sandbox::register_stores();
}

/// The baked packages, with a line for each that did not read.
pub fn baked() -> (Vec<workspace::Loaded>, Vec<String>) {
    workspace::baked(baked::BAKED)
}

/// The browser's set: the baked packages, those whose game feature
/// `feature_on` turns off left out, with every problem reading them in
/// `problems`.
pub fn set(feature_on: &dyn Fn(&str) -> bool) -> workspace::GameSet {
    let (baked, mut problems) = baked();
    // The UI's docs are the baked `ui` package's, before the game parses a screen.
    let ui = baked.iter().find(|p| p.package.name() == "ui").expect("the baked ui package");
    game::ui_kit::data::docs::UiDocs::from_files(&ui.files)
        .and_then(game::ui_kit::data::docs::install)
        .unwrap_or_else(|e| panic!("the ui package's docs: {e}"));
    let mut set = workspace::GameSet::baked_only(baked, feature_on);
    problems.append(&mut set.problems);
    set.problems = problems;
    set
}

/// Share the package bytes between the DVD rewrite and installed level
/// assembly. Keeping a separate copy of all assets wastes wasm memory.
pub struct Packages {
    pub loaded: Arc<[workspace::Loaded]>,
    pub(crate) strict: BTreeSet<String>,
}

impl Packages {
    pub fn from_set(set: workspace::GameSet) -> Self {
        for p in &set.problems {
            eprintln!("packages: {p}");
        }
        let strict = workspace::serve::strict(&set);
        let loaded = set.on.into_iter().map(|entry| entry.loaded).collect();
        Self { loaded, strict }
    }
}

/// A rewrite for a set without an installed level catalogue.
pub fn rewrite(set: &workspace::GameSet, icons: Option<Arc<game::icons::Icons>>) -> workspace::PackageRewrite {
    workspace::serve::rewrite(
        set.loaded().into(),
        workspace::serve::strict(set),
        workspace::KitInputs { icons, ..Default::default() },
    )
}

/// The visitor's disc under the package rewrite, with the level pictures
/// and slot count that the installed catalogue needs.
pub fn mount<B: vfs::Backend + 'static>(
    disc: B,
    packages: Packages,
    icons: Arc<game::icons::Icons>,
    menu: Option<&crate::levels::Menu>,
) -> vfs::RewriteBackend<B, workspace::PackageRewrite> {
    let Packages { loaded, strict } = packages;
    game::community_variants::install_registry(workspace::script_registry(&loaded));
    game::map_variant::install_packaged(&workspace::map_variants(&loaded));
    #[cfg(feature = "draw")]
    game::level_mist::install_packaged(loaded.iter().flat_map(|l| {
        let fogs = l.package.manifest.items.iter().filter(|i| i.kind == content::package::Kind::Fog);
        fogs.filter_map(move |i| l.files.get(i.source.as_deref()?))
    }));
    #[cfg(feature = "draw")]
    game::level_air::install_packaged(loaded.iter().flat_map(|l| {
        use content::package::{Kind, Maps};
        let skies = l.package.manifest.items.iter().filter(|i| i.kind == Kind::Skybox);
        skies.filter_map(move |i| match &i.maps {
            Maps::Names(names) => Some((names.first()?.clone(), l.files.get(i.source.as_deref()?)?)),
            Maps::Scope(_) => None,
        })
    }));
    let kits = workspace::KitInputs {
        icons: Some(icons),
        cards: menu.and_then(crate::levels::Menu::cards),
        map_slots: menu.map_or(0, |_| game::new_maps::list_slots()),
        ..Default::default()
    };
    vfs::RewriteBackend::new(disc, workspace::serve::rewrite(loaded, strict, kits))
}

#[cfg(test)]
mod tests {
    use super::*;
    use vfs::Rewrite as _;

    fn ids(set: &workspace::GameSet) -> Vec<String> {
        set.on.iter().map(|e| e.loaded.package.name().to_owned()).collect()
    }

    /// Every package under `content/` is baked into the browser's build and
    /// reads, and with every feature on all of them are on, ours.
    #[test]
    fn the_baked_set_is_every_content_package_on() {
        register_games();
        let set = set(&|_| true);
        assert!(set.problems.is_empty(), "{:?}", set.problems);
        let on = ids(&set);
        for id in ["core", "forge", "halo1", "modes", "pogo", "superbounce", "ui"] {
            assert!(on.iter().any(|p| p == id), "{id} not on: {on:?}");
        }
        assert!(set.on.iter().all(|e| e.origin == workspace::Origin::Baked));
        assert_eq!(workspace::serve::strict(&set).len(), on.len());
        assert!(set.network_refusal().is_none());
        let packages = Packages::from_set(set);
        let (sandboxes, lines) = workspace::sandbox::of_set(&packages.loaded);
        assert!(lines.is_empty(), "{lines:?}");
        for id in ["halo1", "halo2"] {
            assert!(sandboxes.iter().any(|s| s.id == id), "missing baked sandbox {id}");
        }
    }

    /// A package whose game feature is off is left out whole, as natively;
    /// `core` and `ui` are always on.
    #[test]
    fn a_feature_off_leaves_its_package_out() {
        register_games();
        let set = set(&|f| f != "pogo");
        let on = ids(&set);
        assert!(!on.iter().any(|p| p == "pogo"), "{on:?}");
        assert!(on.iter().any(|p| p == "core") && on.iter().any(|p| p == "ui"), "{on:?}");
        let loaded: Vec<_> = set.on.into_iter().map(|entry| entry.loaded).collect();
        let registry = workspace::script_registry(&loaded);
        assert!(registry.problems.is_empty(), "{:?}", registry.problems);
        assert!(registry.listed().any(|script| script.key == "zombies"));
    }

    /// The set carries both kits, and its rewrite is for the files they
    /// change, the font files (`glyphs`), and for the maps the set's items
    /// name. Nothing else on the disc goes through it.
    #[test]
    fn the_rewrite_runs_the_kits_on_the_files_they_are_for() {
        register_games();
        let set = set(&|_| true);
        let rewrite = rewrite(&set, None);
        assert!(!rewrite.is_empty());
        assert!(rewrite.has_kit(workspace::kits::Kit::Glyphs));
        assert!(rewrite.has_kit(workspace::kits::Kit::CampaignCards));
        assert!(rewrite.wants("maps\\fonts\\conduit18"));
        assert!(!rewrite.wants("default.xbe"));
        // The UI's screens are items on mainmenu, the pogo stick's on every
        // multiplayer map.
        assert!(rewrite.wants("maps\\mainmenu.map"));
        assert!(rewrite.wants("maps\\lockout.map"));
    }
}
