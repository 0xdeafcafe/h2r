//! Which maps Studio's offline baker takes (docs/apps/studio/light-bake-background.md,
//! "Which maps bake"): only a level made in ick with no lightmap of its own
//! shipped, a map made with File > New. Halo 1, 2 and 3 maps, and every
//! map built from one, keep the lighting they shipped with: Studio never
//! bakes them, by hand, in a queue or in the background.
//!
//! The answer is read from the map's data, never from a list of games or
//! a file name: the package that serves the map under `<data>/maps` (the
//! same choice the bake process makes, `content::Library::choose`), its
//! manifest read again whole. Anything not known to be a Studio map is
//! refused.
//!
//! ```text
//! map ──> Library::choose ──> none: the disc's map ──────────────────> refused
//!                         └─> its manifest.toml ──> unreadable ─────> refused
//!                                               └─> custom_manifest: tool = studio, derived,
//!                                                   no copy, no variants, no mode,
//!                                                   no forge ──> bakes
//! ```
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::App;

/// The words every refusal ends on.
pub const KEPT_WORDS: &str = "Halo 1, 2 and 3 levels keep the lighting they shipped with; only a level made with File > New bakes";

/// How long a verdict is kept before the packages are read again.
const FRESH: Duration = Duration::from_secs(2);

/// A map Studio may bake: the package directory that serves it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Custom {
    pub package: String,
}

/// A map's verdict: [`Custom`], or why it is not baked.
pub type Verdict = Result<Custom, String>;

/// Why `m` is not a Studio map with lighting of its own to bake; `Ok`
/// when it is. Every field that could carry shipped lighting refuses.
pub fn custom_manifest(m: &content::Manifest) -> Result<(), &'static str> {
    if !m.package.studio_made() {
        return Err("was not made with ick's File > New");
    }
    // Modes always use a retail base. Give the more specific reason first.
    if m.package.mode.is_some() {
        return Err("is a mode of another level");
    }
    if m.package.copy_of.is_some() {
        return Err("is a copy of another level");
    }
    if !m.base.derived {
        return Err("patches a level on the disc");
    }
    if !m.variants.is_empty() {
        return Err("is a converted level");
    }
    if !m.forge.is_empty() {
        return Err("is a Forge level");
    }
    Ok(())
}

/// The verdict on `map` from the packages under `maps_dir`.
pub fn verdict(maps_dir: &Path, map: &str) -> Verdict {
    let map = level_packs::lightmap_recipe::bare_map(map);
    if map.trim().is_empty() {
        return Err("no level to bake: open a level or name one".into());
    }
    let mut lib = content::Library::open(maps_dir);
    let Some(p) = lib.choose(&map) else {
        return Err(format!("{map} is not a level made in ick: {KEPT_WORDS}"));
    };
    let (dir, name) = (p.dir.clone(), p.dir_name().to_owned());
    // The whole manifest: the library keeps only the chosen variant of a
    // converted map.
    let text = std::fs::read_to_string(dir.join(content::manifest::MANIFEST_FILE))
        .map_err(|e| format!("{map}: package {name}'s manifest does not read ({e}), so it is not baked"))?;
    let m = content::Manifest::from_toml(&text)
        .map_err(|e| format!("{map}: package {name}'s manifest does not read ({e}), so it is not baked"))?;
    custom_manifest(&m).map_err(|why| format!("{map} ({name}) {why}: {KEPT_WORDS}"))?;
    Ok(Custom { package: name })
}

/// Every map under `maps_dir` that bakes, by its bare name, sorted.
pub fn custom_maps(maps_dir: &Path) -> Vec<String> {
    let lib = content::Library::open(maps_dir);
    let mut maps: Vec<String> = lib
        .packages()
        .iter()
        .filter(|p| custom_manifest(&p.manifest).is_ok())
        .map(|p| level_packs::lightmap_recipe::bare_map(&p.manifest.base.map))
        .collect();
    maps.sort_by_key(|m| m.to_ascii_lowercase());
    maps.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    // The package that serves each must be the Studio one too.
    maps.retain(|m| verdict(maps_dir, m).is_ok());
    maps
}

/// The last verdict, kept a moment: the tool asks it every frame.
#[derive(Default)]
pub struct Gate {
    held: Mutex<Option<Held>>,
}

struct Held {
    maps_dir: PathBuf,
    map: String,
    rev: u64,
    at: Instant,
    verdict: Verdict,
}

impl Gate {
    /// `map`'s verdict, read again when the map, the folder or Studio's
    /// package writes (`rev`) changed, or it is older than [`FRESH`].
    pub fn get(&self, maps_dir: &Path, map: &str, rev: u64) -> Verdict {
        let Ok(mut held) = self.held.lock() else {
            return verdict(maps_dir, map);
        };
        if let Some(h) = held.as_ref()
            && h.maps_dir == maps_dir
            && h.map == map
            && h.rev == rev
            && h.at.elapsed() < FRESH
        {
            return h.verdict.clone();
        }
        let v = verdict(maps_dir, map);
        *held = Some(Held { maps_dir: maps_dir.to_owned(), map: map.to_owned(), rev, at: Instant::now(), verdict: v.clone() });
        v
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Whether Studio may bake `map` (the module's rule).
    pub fn light_bake_verdict(&self, map: &str) -> Verdict {
        let maps_dir = content::store::maps_dir(&self.data_root());
        self.light_bake.gate.get(&maps_dir, map, self.package_sets.rev())
    }

    /// The open level's (or the paired game's) map when Studio may bake it.
    pub fn light_bake_custom_map(&self) -> Option<String> {
        self.light_bake_map(None).filter(|m| self.light_bake_verdict(m).is_ok())
    }

    /// Every level made in ick under the data root that bakes.
    pub fn light_bake_custom_maps(&self) -> Vec<String> {
        custom_maps(&content::store::maps_dir(&self.data_root()))
    }
}

/// Writes a package for `map` under `data` as File > New writes one
/// (`[package] tool = "studio"`, `[base] derived = true`, the whole map
/// the first layer), so a test map bakes.
#[cfg(test)]
pub fn studio_map(data: &Path, map: &str) -> PathBuf {
    write_package(data, map, map, "tool = \"studio\"\n", "derived = true\n")
}

/// Writes package `dir` for `map` under `data` with the given `[package]`
/// and `[base]` extra lines.
#[cfg(test)]
pub fn write_package(data: &Path, dir: &str, map: &str, package: &str, base: &str) -> PathBuf {
    let dir = content::store::maps_dir(data).join(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bytes = format!("a whole map called {map}").into_bytes();
    std::fs::write(dir.join(format!("{map}.map")), &bytes).unwrap();
    let sha = content_hash::Sha256::of(&bytes);
    let manifest = format!(
        "[package]\nformat = 1\nname = \"{map}\"\n{package}\n[base]\nmap = \"{map}\"\n{base}\n[[patch]]\nfile = \"{map}.map\"\nsha256 = \"{sha}\"\n"
    );
    std::fs::write(dir.join(content::manifest::MANIFEST_FILE), manifest).unwrap();
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn a_map_made_with_new_map_bakes() {
        let d = data();
        studio_map(d.path(), "courtyard");
        let maps = content::store::maps_dir(d.path());
        assert_eq!(verdict(&maps, "courtyard"), Ok(Custom { package: "courtyard".into() }));
        assert_eq!(verdict(&maps, "maps\\courtyard.map"), Ok(Custom { package: "courtyard".into() }), "a path names the same map");
        assert_eq!(custom_maps(&maps), ["courtyard"]);
    }

    #[test]
    fn a_disc_map_with_no_package_is_refused() {
        let d = data();
        let maps = content::store::maps_dir(d.path());
        let why = verdict(&maps, "ascension").unwrap_err();
        assert!(why.contains("ascension is not a level made in ick") && why.contains(KEPT_WORDS), "{why}");
        assert!(custom_maps(&maps).is_empty());
    }

    #[test]
    fn a_patch_of_a_disc_map_is_refused_though_studio_saved_it() {
        let d = data();
        // A non-derived package lays its patch over the disc's map, so the
        // disc's lightmaps come with it.
        let sha = content_hash::Sha256::of(b"disc");
        write_package(d.path(), "ascension-edit", "ascension", "tool = \"studio\"\n", &format!("sha256 = \"{sha}\"\n"));
        let maps = content::store::maps_dir(d.path());
        let why = verdict(&maps, "ascension").unwrap_err();
        assert!(why.contains("patches a level on the disc"), "{why}");
        assert!(custom_maps(&maps).is_empty());
    }

    #[test]
    fn a_derived_map_studio_did_not_make_is_refused() {
        let d = data();
        // A converted or downloaded whole map: derived, but not ours.
        write_package(d.path(), "h1_bloodgulch", "h1_bloodgulch", "", "derived = true\n");
        let maps = content::store::maps_dir(d.path());
        let why = verdict(&maps, "h1_bloodgulch").unwrap_err();
        assert!(why.contains("was not made with ick's File > New"), "{why}");
    }

    #[test]
    fn an_unreadable_package_fails_closed() {
        let d = data();
        let dir = studio_map(d.path(), "courtyard");
        std::fs::write(dir.join(content::manifest::MANIFEST_FILE), "[package]\nnot a manifest").unwrap();
        let maps = content::store::maps_dir(d.path());
        assert!(verdict(&maps, "courtyard").is_err(), "a package that does not read is no level made in ick");
        assert!(custom_maps(&maps).is_empty());
    }

    #[test]
    fn every_unknown_field_shape_refuses() {
        let text = |extra: &str| {
            format!(
                "[package]\nformat = 1\nname = \"x\"\ntool = \"studio\"\n{extra}\n[base]\nmap = \"x\"\nderived = true\n\
                 [[patch]]\nfile = \"x.map\"\nsha256 = \"{}\"\n",
                content_hash::Sha256::of(b"x")
            )
        };
        let ok = content::Manifest::from_toml(&text("")).unwrap();
        assert_eq!(custom_manifest(&ok), Ok(()));
        // A mode package is a variant of a retail base map, so keep this
        // fixture non-derived and give its base the required hash.
        let moded_text = text("mode = \"firefight\"").replace(
            "[base]\nmap = \"x\"\nderived = true",
            &format!("[base]\nmap = \"x\"\nsha256 = \"{}\"", content_hash::Sha256::of(b"base")),
        );
        let moded = content::Manifest::from_toml(&moded_text).unwrap();
        assert_eq!(custom_manifest(&moded), Err("is a mode of another level"));
        let mut other = ok.clone();
        other.package.tool = Some("h1-convert".into());
        assert!(custom_manifest(&other).is_err());
    }

    #[test]
    fn the_gate_reads_again_when_the_packages_change() {
        let d = data();
        let maps = content::store::maps_dir(d.path());
        let gate = Gate::default();
        assert!(gate.get(&maps, "courtyard", 0).is_err());
        studio_map(d.path(), "courtyard");
        assert!(gate.get(&maps, "courtyard", 0).is_err(), "kept a moment");
        assert!(gate.get(&maps, "courtyard", 1).is_ok(), "a package write reads again");
    }
}
