//! What every host does with the game's set as it boots, before its VFS
//! mounts (docs/apps/studio/studio-redesign.md, "How the game consumes
//! packages"): the set's list entries and map variants handed to the game,
//! and the one rewrite the game's maps and fonts go through, with the set's
//! kits ([`crate::kits`]) on the host's inputs and the observers the game
//! reads what it was served with.
//!
//! The native boot (`boot::packages::at_boot`) and the browser
//! (`web_runtime::content`, docs/runtime/web-runtime/web-runtime.md, "Content") both
//! call these. Only the host part differs: where the set is read from (the
//! baked packages and `<data>/packages/`, or the baked packages alone,
//! [`GameSet::baked_only`]), the kits' inputs, and whether the rewrite keeps
//! its built maps under `<data>/packages/cache/`.
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use crate::{GameSet, KitInputs, Loaded, Origin, PackageRewrite};

/// The ids of the set's baked packages, which are ours: a refusal of one
/// for a map stops the map's build, where an installed package refused is
/// off for that map with its reason ([`PackageRewrite::strict`]).
pub fn strict(set: &GameSet) -> BTreeSet<String> {
    set.on
        .iter()
        .filter(|e| e.origin == Origin::Baked)
        .map(|e| e.loaded.package.name().to_owned())
        .collect()
}

/// The `map-variant` items of `loaded` as the map variant store holds
/// them. One that does not read is left out; `h2 package check` names it.
pub fn packaged_variants(loaded: &[Loaded]) -> Vec<forge::files::variants::Packaged> {
    crate::map_variants(loaded)
        .iter()
        .filter_map(|v| forge::files::variants::Packaged::read(&v.package, &v.stem, &v.bytes))
        .collect()
}

/// Hand the game the set's list entries and map variants, before either
/// list is first read. The built-in list entries are the `variant` items
/// of the packages that are on, so a package off takes its entries out of
/// the game's list (`game::community_variants::install`). The `map-variant`
/// items join the map variant store: the lobby, Change Map, Forge and a
/// game variant's suggestions list and load them with the ones saved on
/// the machine (`forge::files::variants`).
pub fn install_entries(loaded: &[Loaded]) {
    ::game::community_variants::install_registry(crate::script_registry(loaded));
    forge::files::variants::install_packaged(packaged_variants(loaded));
}

/// Studio owns this directory for one preview. The marker names the final
/// map override, after the editor resolves its disc slot.
const PREVIEW_MAP: &str = "studio-package-map";

pub fn mark_preview_map(dir: &Path, stem: &str) -> std::io::Result<()> {
    if !valid_preview_stem(stem) || !dir.join(format!("{stem}.map")).is_file() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "expected a built preview map"));
    }
    std::fs::write(dir.join(PREVIEW_MAP), stem)
}

fn valid_preview_stem(stem: &str) -> bool {
    !stem.is_empty() && stem.len() < 256 && !matches!(stem, "." | "..")
        && !stem.contains(['/', '\\', ':']) && !stem.chars().any(char::is_control)
}

pub(crate) fn preview_map(dir: &Path) -> Option<String> {
    let path = dir.join(PREVIEW_MAP);
    if std::fs::metadata(&path).ok()?.len() >= 256 {
        return None;
    }
    let stem = std::fs::read_to_string(path).ok()?;
    (valid_preview_stem(&stem) && dir.join(format!("{stem}.map")).is_file())
        .then(|| stem.to_ascii_lowercase())
}

/// The rewrite of `loaded` (on, in load order) that the game's files go
/// through: the set's per-map items, its kits run on `kits`, and the
/// observers that read the pogo stick's weapons from each map and the
/// superbounce HUD font from the fonts as the game receives them. `strict`
/// is [`strict`]. The host adds its cache (`with_cache`) or the tag store's
/// levels (`levels_from_store`).
pub fn rewrite(loaded: Arc<[Loaded]>, strict: BTreeSet<String>, kits: KitInputs) -> PackageRewrite {
    PackageRewrite::new(loaded)
        .strict(strict)
        .with_preview_map(::game::map_override::dir().as_deref().and_then(preview_map))
        .with_kits(kits)
        .observing_fonts(::game::superbounce_font::Capture::keep)
        .observed(|stem, map| {
            content_kit::served::publish(stem, std::io::BufReader::new(content::patch::Reader::new(map)))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALPHA: &[(&str, &[u8])] =
        &[("package.toml", b"[package]\nformat = 1\nid = \"alpha\"\nname = \"Alpha\"\n")];
    const BETA: &[(&str, &[u8])] = &[(
        "package.toml",
        b"[package]\nformat = 1\nid = \"beta\"\nname = \"Beta\"\nfeatures = [\"beta\"]\n",
    )];

    fn baked() -> Vec<Loaded> {
        let (loaded, problems) = crate::baked(&[("alpha", ALPHA), ("beta", BETA)]);
        assert!(problems.is_empty(), "{problems:?}");
        loaded
    }

    fn on(set: &GameSet) -> Vec<&str> {
        set.on.iter().map(|e| e.loaded.package.name()).collect()
    }

    /// A host with no data root has the baked packages alone, each on and
    /// ours, as a native boot over an empty data root has them.
    #[test]
    fn a_host_with_no_data_root_has_the_baked_set() {
        let set = GameSet::baked_only(baked(), &|_| true);
        assert!(set.problems.is_empty(), "{:?}", set.problems);
        assert_eq!(on(&set), ["alpha", "beta"]);
        assert!(set.on.iter().all(|e| e.origin == Origin::Baked));
        assert_eq!(strict(&set), BTreeSet::from(["alpha".to_owned(), "beta".to_owned()]));
        assert!(set.content_hash.is_some());
    }

    /// A package whose game feature is off is left out whole, and listed
    /// off with the feature named.
    #[test]
    fn a_feature_off_leaves_its_baked_package_out() {
        let set = GameSet::baked_only(baked(), &|f| f != "beta");
        assert_eq!(on(&set), ["alpha"]);
        let beta = set.listed.iter().find(|l| l.id == "beta").expect("beta is listed");
        assert!(!beta.on);
        assert_eq!(beta.why.as_deref(), Some("feature \"beta\" is off"));
        assert_eq!(strict(&set), BTreeSet::from(["alpha".to_owned()]));
    }

    /// A set with no kit and no per-map item rewrites nothing.
    #[test]
    fn a_set_with_nothing_for_the_files_rewrites_nothing() {
        let set = GameSet::baked_only(baked(), &|_| true);
        let rewrite = rewrite(set.loaded().into(), strict(&set), KitInputs::default());
        assert!(rewrite.is_empty());
        assert!(!vfs::Rewrite::wants(&rewrite, "maps\\lockout.map"));
    }
}
