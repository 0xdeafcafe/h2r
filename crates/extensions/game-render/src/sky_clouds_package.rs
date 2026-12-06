//! The `content/sky` package's `sky-clouds` items as the cloud layer of a map
//! load (docs/rewrites/native-render/post/clouds.md, "The content item").
//!
//! The map loader reads the package ([`DIR`]) from the checkout `h2 play` was
//! built from (`game_core::native_map::checkout_path`) and
//! puts in force the last `sky-clouds` item whose `maps` take the map loaded
//! ([`frame_types::sky_clouds::set`]); a map no item takes has no clouds. A
//! package that does not read leaves the map without clouds and the load logs
//! why once. Nothing in it is read by the simulation, so the item has client
//! scope and peers need not agree.
use std::path::Path;

use content::package::{Kind, MANIFEST_FILE, Manifest, MapScope, Maps};
use frame_types::sky_clouds::{self, SkyClouds};

/// The package's folder, under the working directory (the checkout's top).
pub const DIR: &str = "content/sky";

/// What one read of the package gave for one map.
#[derive(Debug, Default, PartialEq)]
pub struct Loaded {
    /// The map's layer, when an item takes the map and reads.
    pub clouds: Option<SkyClouds>,
    /// Why the package or an item did not read.
    pub problems: Vec<String>,
}

/// The map's bare name: `ascension` for `maps/Ascension.map`, or for
/// `maps\ascension` (the cache header's name is already bare).
fn bare(map: &str) -> String {
    let file = map.rsplit(['/', '\\']).next().unwrap_or(map);
    file.strip_suffix(".map").unwrap_or(file).to_ascii_lowercase()
}

/// The scope word a map name falls under: campaign levels start with their
/// number (`03a_oldmombasa`).
fn scope_of(map: &str) -> MapScope {
    match map {
        "mainmenu" => MapScope::Mainmenu,
        "shared" | "single_player_shared" => MapScope::Shared,
        m if m.starts_with(|c: char| c.is_ascii_digit()) => MapScope::Campaign,
        _ => MapScope::Multiplayer,
    }
}

/// Whether an item's `maps` take `map` (a bare name).
pub fn takes(maps: &Maps, map: &str) -> bool {
    match maps {
        Maps::Scope(MapScope::All) => true,
        Maps::Scope(s) => *s == scope_of(map),
        Maps::Names(names) => names.iter().any(|n| bare(n) == map),
    }
}

/// Reads the package in `dir` for `map`: its manifest, then the file of each
/// `sky-clouds` item that takes the map (the last one wins).
pub fn load_dir(dir: &Path, map: &str) -> Loaded {
    let map = bare(map);
    let mut out = Loaded::default();
    let manifest = std::fs::read_to_string(dir.join(MANIFEST_FILE))
        .map_err(|e| e.to_string())
        .and_then(|text| Manifest::from_toml(&text).map_err(|e| e.to_string()));
    let manifest = match manifest {
        Ok(m) => m,
        Err(e) => {
            out.problems.push(format!("{}: {e}", dir.display()));
            return out;
        }
    };
    for item in manifest.items.iter().filter(|i| i.kind == Kind::SkyClouds && takes(&i.maps, &map)) {
        let Some(source) = item.source.as_deref() else {
            out.problems.push("a sky-clouds item has no source".into());
            continue;
        };
        let path = dir.join(source);
        let read = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| SkyClouds::parse(&text));
        match read {
            Ok(clouds) => out.clouds = Some(clouds),
            Err(e) => out.problems.push(format!("{}: {e}", path.display())),
        }
    }
    out
}

/// Makes the package's layer for `map` the one in force (none: no clouds),
/// and logs once what did not read.
pub fn install(dir: &Path, map: &str) -> Loaded {
    let loaded = load_dir(dir, map);
    for problem in &loaded.problems {
        logging::gap!((), "sky clouds package: {problem}; {map} draws no clouds");
    }
    sky_clouds::set(loaded.clouds);
    loaded
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/sky")
    }

    #[test]
    fn the_repo_package_gives_open_skies_clouds_and_closed_maps_none() {
        for map in ["ascension", "maps/Coagulation.map", "03a_oldmombasa", "05a_deltaapproach"] {
            let loaded = load_dir(&repo(), map);
            assert_eq!(loaded.problems, Vec::<String>::new(), "{map}");
            assert!(loaded.clouds.is_some(), "{map} has clouds");
        }
        for map in ["lockout", "midship", "01b_spacestation", "mainmenu"] {
            let loaded = load_dir(&repo(), map);
            assert_eq!((loaded.clouds, loaded.problems), (None, Vec::new()), "{map}");
        }
    }

    #[test]
    fn scope_words_take_their_maps() {
        assert!(takes(&Maps::Scope(MapScope::Campaign), "03a_oldmombasa"));
        assert!(!takes(&Maps::Scope(MapScope::Campaign), "zanzibar"));
        assert!(takes(&Maps::Scope(MapScope::Multiplayer), "zanzibar"));
        assert!(takes(&Maps::Names(vec!["Ascension".into()]), "ascension"));
        assert!(takes(&Maps::Scope(MapScope::All), "anything"));
    }

    #[test]
    fn no_package_reads_nothing_and_names_why() {
        let loaded = load_dir(&std::env::temp_dir().join("h2-no-such-sky-package"), "ascension");
        assert_eq!(loaded.clouds, None);
        assert_eq!(loaded.problems.len(), 1);
    }
}
