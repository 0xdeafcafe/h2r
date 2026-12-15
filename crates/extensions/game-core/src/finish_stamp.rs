//! The stamp of `h2 import`'s "Finishing" step (docs/apps/cli/import.md,
//! "Finishing"): `<data>/finish-stamp.toml`, one inputs hash per step the
//! import does so the launch does not. The launch reads the stamp, loads
//! what the steps stored and computes nothing; a step whose hash differs
//! from the current inputs is named by [`finish_pending`], which the
//! pre-boot import line prints.
//!
//! | Step | Stored result | Inputs |
//! |---|---|---|
//! | [`Step::Levels`] | `<data>/finish/store-keys.txt`, the tag store's key index | the store's `extract.toml` |
//! | [`Step::Nav`] | `<data>/bots/*.bots`, the bots' nav meshes | the store's `extract.toml`, the mesh generator |
//! | [`Step::Variants`] | the variant store's ported saves | the save files (names, sizes, times), [`PORT_VERSION`] |

use std::path::{Path, PathBuf};

use content_hash::Sha256;

/// The file under the data root.
pub const FILE: &str = "finish-stamp.toml";

/// Bumped when the variant port's output changes for the same saves.
pub const PORT_VERSION: u32 = 1;

/// The steps `h2 import` finishes with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Levels,
    Nav,
    Variants,
}

impl Step {
    pub const ALL: [Step; 3] = [Step::Levels, Step::Nav, Step::Variants];

    /// The key in the stamp.
    pub fn key(self) -> &'static str {
        match self {
            Step::Levels => "levels",
            Step::Nav => "nav",
            Step::Variants => "variants",
        }
    }

    /// What the pre-boot line names when the step is pending.
    pub fn label(self) -> &'static str {
        match self {
            Step::Levels => "store levels",
            Step::Nav => "bot nav meshes",
            Step::Variants => "variant port",
        }
    }
}

/// The inputs hash each step was last built from; `None`: never built.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stamp {
    pub levels: Option<String>,
    pub nav: Option<String>,
    pub variants: Option<String>,
}

/// The inputs hash each step would be built from now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inputs {
    pub levels: String,
    pub nav: String,
    pub variants: String,
}

impl Stamp {
    pub fn get(&self, s: Step) -> Option<&str> {
        match s {
            Step::Levels => self.levels.as_deref(),
            Step::Nav => self.nav.as_deref(),
            Step::Variants => self.variants.as_deref(),
        }
    }

    pub fn set(&mut self, s: Step, hash: String) {
        let slot = match s {
            Step::Levels => &mut self.levels,
            Step::Nav => &mut self.nav,
            Step::Variants => &mut self.variants,
        };
        *slot = Some(hash);
    }

    /// Reads the stamp text; anything unreadable is "never built".
    pub fn parse(text: &str) -> Stamp {
        let t: toml::Table = text.parse().unwrap_or_default();
        let get = |k: &str| t.get(k).and_then(|v| v.as_str()).map(str::to_owned);
        Stamp {
            levels: get(Step::Levels.key()),
            nav: get(Step::Nav.key()),
            variants: get(Step::Variants.key()),
        }
    }

    pub fn to_text(&self) -> String {
        let mut t = toml::Table::new();
        for s in Step::ALL {
            if let Some(h) = self.get(s) {
                t.insert(s.key().into(), toml::Value::String(h.to_owned()));
            }
        }
        t.to_string()
    }
}

impl Inputs {
    pub fn get(&self, s: Step) -> &str {
        match s {
            Step::Levels => &self.levels,
            Step::Nav => &self.nav,
            Step::Variants => &self.variants,
        }
    }

    /// The inputs now. Reads one small file and the save folder's names.
    pub fn current(data: &Path) -> Inputs {
        let revision = store_revision(data);
        Inputs {
            levels: levels_input(&format!("{revision} levels {}", level_manifests(data))),
            nav: nav_input(&revision, bots::cache::GENERATOR),
            variants: variants_input(&save_listing(data)),
        }
    }
}

/// The steps whose stamped hash is not the current one, in order: what the
/// launch would find out of date and does not run.
pub fn pending_steps(stamp: &Stamp, now: &Inputs) -> Vec<Step> {
    Step::ALL.into_iter().filter(|&s| stamp.get(s) != Some(now.get(s))).collect()
}

/// The stamp's path.
pub fn path(data: &Path) -> PathBuf {
    data.join(FILE)
}

pub fn read(data: &Path) -> Stamp {
    std::fs::read_to_string(path(data)).map(|t| Stamp::parse(&t)).unwrap_or_default()
}

pub fn write(data: &Path, stamp: &Stamp) -> std::io::Result<()> {
    bots::autonav::write_atomic(&path(data), stamp.to_text().as_bytes())
}

/// What the pre-boot import line names as not finished: the labels of the
/// steps whose results are out of date. Nothing is computed beyond the
/// inputs' hashes, and nothing runs.
pub fn finish_pending(data: &Path) -> Vec<&'static str> {
    pending_steps(&read(data), &Inputs::current(data)).into_iter().map(Step::label).collect()
}

/// The store's revision: the hash of its `extract.toml`, `none` without one.
pub fn store_revision(data: &Path) -> String {
    let file = content::store::tags_root(data).join(tags::repo::store::EXTRACT_FILE);
    match std::fs::read(file) {
        Ok(b) => Sha256::of(&b).to_string()[..16].to_owned(),
        Err(_) => "none".to_owned(),
    }
}

/// The store's level manifests (`<store>/<game>/levels/*.toml`, written
/// by the guest import commands): names, sizes and modified seconds as one
/// hash, so an import that adds or rewrites a level makes the levels step
/// pending even though the Halo 2 extraction (`extract.toml`) is unchanged.
pub fn level_manifests(data: &Path) -> String {
    let store = content::store::tags_root(data);
    let mut rows = Vec::new();
    for game in std::fs::read_dir(&store).into_iter().flatten().flatten() {
        for e in std::fs::read_dir(game.path().join("levels")).into_iter().flatten().flatten() {
            let Ok(m) = e.metadata() else { continue };
            let secs = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            rows.push(format!("{} {} {secs}", e.path().strip_prefix(&store).unwrap_or(&e.path()).display(), m.len()));
        }
    }
    rows.sort();
    Sha256::of(rows.join("\n").as_bytes()).to_string()[..16].to_owned()
}

pub fn levels_input(revision: &str) -> String {
    format!("store {revision}")
}

pub fn nav_input(revision: &str, generator: u32) -> String {
    format!("store {revision} nav {generator}")
}

/// The saves' names, sizes and modified seconds, sorted, as one hash.
pub fn variants_input(listing: &[(String, u64, u64)]) -> String {
    let mut text = format!("port {PORT_VERSION}\n");
    for (name, len, secs) in listing {
        text += &format!("{name} {len} {secs}\n");
    }
    Sha256::of(text.as_bytes()).to_string()[..16].to_owned()
}

fn save_listing(data: &Path) -> Vec<(String, u64, u64)> {
    let root = variants::save::SaveStore::root_under(data);
    let mut out = Vec::new();
    let mut dirs = vec![root.clone()];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() {
                dirs.push(e.path());
            } else {
                let secs = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs());
                let path = e.path();
                let name = path.strip_prefix(&root).unwrap_or(&path).display().to_string();
                out.push((name, m.len(), secs));
            }
        }
    }
    out.sort();
    out
}

/// Where the levels step stores the tag store's key index.
pub fn levels_index_path(data: &Path) -> PathBuf {
    data.join("finish").join("store-keys.txt")
}

/// The launch's read path for the store levels: the index as stored, or
/// `None` when `h2 import` has not written it. Never scans.
/// A missing index with a store present is a warning: every store level
/// then falls back to the main menu when requested.
pub fn read_levels_index(data: &Path) -> Option<String> {
    match std::fs::read_to_string(levels_index_path(data)) {
        Ok(t) => Some(t),
        Err(_) => {
            logging::warn!(
                target: "import",
                "no store levels index at {}: no store level is served; run `h2 import`",
                levels_index_path(data).display()
            );
            None
        }
    }
}

/// The levels step run outside the import (by `h2 import halo1|halo3|evolved` after it writes
/// levels): stores the index `build` returns and stamps the step with the
/// current inputs. `build` is `boot::store_status::build_levels_index`'s
/// scan, passed in so this crate stays below `boot`.
pub fn refresh_levels(data: &Path, build: impl FnOnce(&Path) -> Result<usize, String>) -> Result<usize, String> {
    let n = build(data)?;
    let mut stamp = read(data);
    stamp.set(Step::Levels, Inputs::current(data).levels);
    write(data, &stamp).map_err(|e| format!("{}: {e}", path(data).display()))?;
    Ok(n)
}

/// Stores the levels step's index text.
pub fn write_levels_index(data: &Path, text: &str) -> std::io::Result<()> {
    let path = levels_index_path(data);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    bots::autonav::write_atomic(&path, text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> Inputs {
        Inputs {
            levels: levels_input("a"),
            nav: nav_input("a", 7),
            variants: variants_input(&[("x.bin".into(), 10, 5)]),
        }
    }

    fn stamped(i: &Inputs) -> Stamp {
        let mut s = Stamp::default();
        for step in Step::ALL {
            s.set(step, i.get(step).to_owned());
        }
        s
    }

    #[test]
    fn a_matching_stamp_has_nothing_pending() {
        let i = now();
        assert!(pending_steps(&stamped(&i), &i).is_empty());
    }

    #[test]
    fn no_stamp_has_every_step_pending() {
        assert_eq!(pending_steps(&Stamp::default(), &now()), Step::ALL.to_vec());
    }

    #[test]
    fn a_changed_input_names_only_the_steps_built_from_it() {
        let i = now();
        let s = stamped(&i);
        // The store changed: the index and the meshes, not the variants.
        let store = Inputs { levels: levels_input("b"), nav: nav_input("b", 7), ..i.clone() };
        assert_eq!(pending_steps(&s, &store), vec![Step::Levels, Step::Nav]);
        // A new mesh generator: the meshes only.
        let generator = Inputs { nav: nav_input("a", 8), ..i.clone() };
        assert_eq!(pending_steps(&s, &generator), vec![Step::Nav]);
        // A save edited: the port only.
        let save = Inputs { variants: variants_input(&[("x.bin".into(), 11, 5)]), ..i };
        assert_eq!(pending_steps(&s, &save), vec![Step::Variants]);
    }

    #[test]
    fn the_stamp_text_round_trips_and_garbage_is_never_built() {
        let s = stamped(&now());
        assert_eq!(Stamp::parse(&s.to_text()), s);
        assert_eq!(Stamp::parse("not = [toml"), Stamp::default());
        assert_eq!(Stamp::parse("levels = 3"), Stamp::default());
    }

    #[test]
    fn the_variant_port_input_follows_the_saves() {
        let a = variants_input(&[("a".into(), 1, 2)]);
        assert_eq!(a, variants_input(&[("a".into(), 1, 2)]));
        assert_ne!(a, variants_input(&[("a".into(), 1, 3)]));
        assert_ne!(a, variants_input(&[]));
    }

    #[test]
    fn the_launch_reads_never_write() {
        let d = std::env::temp_dir().join(format!("finish-stamp-launch-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert!(read_levels_index(&d).is_none());
        let _ = finish_pending(&d);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn an_imported_level_makes_the_levels_step_pending_until_refreshed() {
        let d = std::env::temp_dir().join(format!("finish-stamp-import-{}", std::process::id()));
        let levels = content::store::tags_root(&d).join("halo1").join("levels");
        std::fs::create_dir_all(&levels).unwrap();
        let before = Inputs::current(&d).levels;
        std::fs::write(levels.join("b30.toml"), "scenario = 'x'").unwrap();
        assert_ne!(Inputs::current(&d).levels, before, "a new level manifest moves the levels input");
        assert!(finish_pending(&d).contains(&Step::Levels.label()));
        let n = refresh_levels(&d, |data| {
            write_levels_index(data, "k").map_err(|e| e.to_string())?;
            Ok(1)
        })
        .unwrap();
        assert_eq!(n, 1);
        assert_eq!(read_levels_index(&d).as_deref(), Some("k"));
        assert!(!finish_pending(&d).contains(&Step::Levels.label()));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
