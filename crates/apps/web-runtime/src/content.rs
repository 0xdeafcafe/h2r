//! The game's content packages in the browser (docs/apps/web-runtime/web-runtime.md,
//! "Content"): the Files service's part of what boot's `packages::at_boot`
//! does, from the same functions (`workspace::serve`).
//!
//! The set is our baked packages (`build.rs`, the table boot bakes from
//! `content/`), assembled as a native boot assembles them over an empty
//! data root ([`workspace::GameSet::baked_only`]), with the plan's switches
//! saying which game features are on. Before the VFS mounts, the set's list
//! entries and map variants go to the game through
//! [`game::community_variants::install_registry`] and [`game::map_variant::install_packaged`].
//! The disc is mounted through
//! its one rewrite ([`workspace::serve::rewrite`]): the UI's screens, the
//! pogo stick and every other per-map item, and the set's kits on the
//! page's inputs:
//!
//! | Kit | Its input here | So |
//! |---|---|---|
//! | `glyphs` (`content/core`) | the page's button icons | every font file has the icon sets, then the bot mark's gear, the Mods list's marks, the HUD's arrows and rings and the superbounce medals |
//! | `campaign-cards` (`content/halo1`) | none: the cards are found under a data root | mainmenu is served without level pictures, as a native boot with no campaign serves it |
//!
//! The rewrite keeps no cache (natively `<data>/packages/cache/`): a map is
//! built in memory on its first read in a visit.
use std::collections::BTreeSet;
use std::sync::Arc;

mod baked {
    include!(concat!(env!("OUT_DIR"), "/packages_baked.rs"));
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

/// The rewrite of `set` with the page's kit inputs: `icons` for the
/// `glyphs` kit, no level pictures for `campaign-cards`.
pub fn rewrite(set: &workspace::GameSet, icons: Option<Arc<game::icons::Icons>>) -> workspace::PackageRewrite {
    rewrite_loaded(set.loaded(), workspace::serve::strict(set), icons)
}

fn rewrite_loaded(
    loaded: Vec<workspace::Loaded>,
    strict: BTreeSet<String>,
    icons: Option<Arc<game::icons::Icons>>,
) -> workspace::PackageRewrite {
    workspace::serve::rewrite(
        loaded.into(),
        strict,
        workspace::KitInputs {
            icons,
            ..Default::default()
        },
    )
}

/// `disc` as the game reads it: the set read with `feature_on`, its list
/// entries and map variants handed to the game, and the disc served
/// through its rewrite. Called once, before the kernel's VFS mounts.
pub fn mount<B: vfs::Backend + 'static>(
    disc: B,
    feature_on: &dyn Fn(&str) -> bool,
    icons: Arc<game::icons::Icons>,
) -> vfs::RewriteBackend<B, workspace::PackageRewrite> {
    let set = set(feature_on);
    for p in &set.problems {
        eprintln!("packages: {p}");
    }
    // Hand the same selected files to both lists and the rewrite without
    // cloning the browser's baked package bytes for each consumer.
    let strict = workspace::serve::strict(&set);
    let loaded: Vec<_> = set.on.into_iter().map(|entry| entry.loaded).collect();
    game::community_variants::install_registry(workspace::script_registry(&loaded));
    game::map_variant::install_packaged(&workspace::map_variants(&loaded));
    vfs::RewriteBackend::new(disc, rewrite_loaded(loaded, strict, Some(icons)))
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
        let set = set(&|_| true);
        assert!(set.problems.is_empty(), "{:?}", set.problems);
        let on = ids(&set);
        for id in ["core", "forge", "halo1", "modes", "pogo", "superbounce", "ui"] {
            assert!(on.iter().any(|p| p == id), "{id} not on: {on:?}");
        }
        assert!(set.on.iter().all(|e| e.origin == workspace::Origin::Baked));
        assert_eq!(workspace::serve::strict(&set).len(), on.len());
        assert!(set.network_refusal().is_none());
    }

    /// A package whose game feature is off is left out whole, as natively;
    /// `core` and `ui` are always on.
    #[test]
    fn a_feature_off_leaves_its_package_out() {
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
