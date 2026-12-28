//! The `halo3` converter of `convert` items (docs/apps/studio/studio-redesign.md,
//! "Conversions"): the Halo 3 tag store import ([`crate::h3_store_import`])
//! as a [`workspace::Converter`], the same as `h2 import halo3` with no
//! arguments: `halo3.iso` beside the Halo 2 disc, and every playable
//! map of that disc and of the loose Halo 3 maps beside it (`h3x/`,
//! [`disc_and_loose_maps`]). Each map is one unit; the units to convert are
//! one import, stamped as it ends ([`convert_batches`]), and a run stopped
//! part way keeps the maps it finished in the store's own receipts.
//! The stamp's version is every part's ([`converter_version`],
//! `h3_import::h3_store_parts`), so any part's bump runs every unit; the
//! store then skips each map whose parts are all current and runs only
//! the changed step of a map whose HUD or strings part alone changed, so
//! a run after a finished one converts nothing.
//!
//! When Halo 2 is not extracted into the store (or the import cannot start
//! for another reason), the import says so, that map and the ones after it
//! are not done, and the game boots; the next prepare tries again. Each
//! unit reports its own failed map or unresolved tag errors. A usable level
//! remains registered even when that unit fails. Shared cast diagnostics
//! belong to the whole import.
//!
//! The start of `h2 play`, `run` and `serve` leaves stale maps whose entry
//! is in place for after boot ([`Defer`]; docs/games/h3/import.md, "After boot").
use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use anyhow::Result;
use workspace::{ConvertSpec, Converter, Input, Unit};

use super::{Request, Summary, converter_version, disc_and_loose_maps, import_with_until};

/// The Halo 3 disc's name beside the Halo 2 disc.
pub const AUTO_NAME: &str = "halo3.iso";

/// The Halo 3 disc beside `game_disc`, imported into the store under `data`.
#[derive(Default)]
pub struct Halo3 {
    pub game_disc: PathBuf,
    pub data: PathBuf,
    /// Convert every map again.
    pub force: bool,
    /// The Halo 3 disc, when the caller already found it (`h2 import` scans
    /// the disc folder and its subfolders); else `halo3.iso` beside
    /// `game_disc` ([`discover`]).
    pub iso: Option<PathBuf>,
    /// The loose Halo 3 maps (`h3x/`), when the caller already found them;
    /// else the ones in `game_disc`'s folder and its subfolders
    /// ([`Halo3::loose_maps`]). They are imported with the disc's maps and
    /// read its shared maps (docs/games/h3/import.md, "Loose maps").
    pub loose: Option<Vec<PathBuf>>,
    /// The maps this run leaves for a later one ([`Defer`]).
    pub defer: Defer,
    /// Told as each map starts.
    pub told: workspace::Told,
}

/// Which stale maps a run leaves for a later one ([`Converter::defers`];
/// docs/games/h3/import.md, "Prepare"). A deferred map keeps its stamp line,
/// so it is still stale for the next run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Defer {
    /// Convert every stale map: `h2 import`, `h2 package prepare`, and the
    /// start of `h2 play`, `run` and `serve` (unless `H2_IMPORT_LATER` is on).
    #[default]
    Nothing,
    /// The start of `h2 play`, `run` and `serve`: a stale map whose level
    /// entry is in place (multiplayer or campaign) converts later, after
    /// boot, so only a map never imported (which the menu could not list)
    /// holds up the boot.
    Stale,
    /// The later conversion of the levels named: every other stale map
    /// waits.
    AllBut(BTreeSet<String>),
}

impl Defer {
    /// Whether the run leaves the map `unit`, which is to convert, whose
    /// level entry is `output`.
    pub fn defers(&self, unit: &str, output: Option<&Path>) -> bool {
        match self {
            Defer::Nothing => false,
            Defer::Stale => output.is_some_and(Path::is_file),
            Defer::AllBut(keep) => !keep.contains(unit),
        }
    }
}

/// Whether the automatic import runs: not with `--no-halo3`, and not with
/// `H2_HALO3` set to `0`, `false`, `no` or `off`.
pub fn auto_enabled(no_flag: bool) -> bool {
    auto_enabled_with(no_flag, std::env::var("H2_HALO3").ok().as_deref())
}

fn auto_enabled_with(no_flag: bool, env: Option<&str>) -> bool {
    let off = env.is_some_and(|v| {
        ["0", "false", "no", "off"].contains(&v.trim().to_ascii_lowercase().as_str())
    });
    !no_flag && !off
}

/// `halo3.iso` (any case) in the folder of `game_disc`.
pub fn discover(game_disc: &Path) -> Option<PathBuf> {
    let dir = match game_disc.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .filter(|p| {
            p.file_name()
                .is_some_and(|f| f.eq_ignore_ascii_case(AUTO_NAME))
        })
        .collect();
    found.sort();
    found.into_iter().next()
}

/// A disc's size and modification time.
fn size_mtime(iso: &Path) -> std::io::Result<(u64, u64)> {
    let m = std::fs::metadata(iso)?;
    let mtime = m
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    Ok((m.len(), mtime))
}

use h3_import::h3_store_import::{panic_text, unit_result};

impl Converter for Halo3 {
    fn name(&self) -> &str {
        "halo3"
    }

    fn version(&self) -> String {
        converter_version()
    }

    /// The disc, and the loose maps by file name, size and time: a loose
    /// map added, removed or changed is a new input. No path is in it, so a
    /// disc folder moved or renamed keeps every map's stamp.
    fn input(&self, _: &ConvertSpec) -> Result<Input, String> {
        let loose = self.loose_maps();
        let h3 = self.iso.clone().or_else(|| discover(&self.game_disc)).ok_or_else(|| {
            let mut why = format!("no Halo 3 disc beside {} (put {AUTO_NAME} there)", self.game_disc.display());
            if !loose.is_empty() {
                why.push_str(&format!(
                    "; the loose Halo 3 maps ({}) read their shared maps from it",
                    loose.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ")
                ));
            }
            why
        })?;
        let (size, mtime) = size_mtime(&h3).map_err(|e| format!("{}: {e}", h3.display()))?;
        let mut identity = format!("size={size} mtime={mtime}");
        for p in &loose {
            let (size, mtime) = size_mtime(p).map_err(|e| format!("{}: {e}", p.display()))?;
            let name = p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned());
            identity.push_str(&format!(" {name}:size={size} mtime={mtime}"));
        }
        Ok(Input {
            label: h3.display().to_string(),
            identity,
            path: h3,
        })
    }

    /// Whether the store holds Halo 3 sources (`h2 import halo3` ran) and
    /// the global materials sheet every level reads: a store without it
    /// converts again, whatever its stamp says.
    fn kept(&self, _: &ConvertSpec) -> bool {
        let root = content::store::tags_root(&self.data);
        root.join("halo3").join("sources.txt").is_file()
            && h1_store::Store::open_game(h1_store::key::Game::Halo3, &root).is_ok_and(|mut s| {
                !s.sources().is_empty()
                    && tags::repo::TagSource::read(s.repo(), &h3_convert::materials::sheet_key())
                        .ok()
                        .flatten()
                        .is_some()
            })
    }

    /// The level entry, the store's sources and the map's texture pack: a
    /// map whose `materials/` folder was removed is imported again, which
    /// rebuilds its packs alone (`h3_store_parts::PACKS`) when its job
    /// inputs are recorded.
    fn output_exists(&self, output: &Path) -> bool {
        output.is_file()
            && content::store::tags_root(&self.data).join("halo3/sources.txt").is_file()
            && output.file_stem().is_some_and(|stem| h3_import::h3_store_import::packs_present(&self.data, &stem.to_string_lossy()))
    }

    fn units(&self, input: &Input, spec: &ConvertSpec) -> Result<Vec<Unit>, String> {
        if let Some(k) = spec.settings.keys().next() {
            return Err(format!(
                "settings: the halo3 converter has no setting {k:?}"
            ));
        }
        let levels = content::store::tags_root(&self.data).join("halo3/levels");
        let maps = disc_and_loose_maps(&input.path, &self.loose_maps()).map_err(|e| format!("{e:#}"))?;
        // A level somebody deleted comes back when it is asked for by name.
        let away = h1_store::away::stems(h1_store::key::Game::Halo3, &content::store::tags_root(&self.data));
        let asked = |m: &String| matches!(&self.defer, Defer::AllBut(levels) if levels.contains(m));
        Ok(maps
            .into_iter()
            .filter(|m| !away.contains(m) || asked(m))
            .map(|m| Unit {
                output: Some(levels.join(format!("{m}.toml"))),
                name: m,
                key: String::new(),
            })
            .collect())
    }

    fn defers(&self, unit: &Unit) -> bool {
        self.defer.defers(&unit.name, unit.output.as_deref())
    }

    /// The levels a run is for: it leaves the stamps of the rest.
    fn again(&self, unit: &str) -> bool {
        !matches!(&self.defer, Defer::AllBut(levels) if !levels.contains(unit))
    }

    fn convert(
        &self,
        input: &Input,
        _: &ConvertSpec,
        todo: &[Unit],
        say: &mut dyn FnMut(String),
        done: &mut dyn FnMut(&str, Result<(), String>),
    ) {
        if todo.is_empty() {
            return;
        }
        // One memory for the run: a map's import says only the errors the
        // maps before it did not (docs/games/h3/import.md, "Console and log").
        let console = h3_import::h3_store_console::Console::default();
        let mut one = |maps: &[String], say: &mut dyn FnMut(String)| {
            catch_unwind(AssertUnwindSafe(|| self.run_with(&input.path, maps, console.clone(), &mut *say)))
                .unwrap_or_else(|p| Err(anyhow::anyhow!("panicked: {}", panic_text(&p))))
        };
        // Every map in one import: the run's own work (the store's sweep and
        // commit, the raw prune, the image sweep, the pack upgrade, the
        // glyphs) is done once, not after each map, where it cost about 50 s
        // a map even for a cached one. A run stopped part way keeps each map
        // it finished through the store's own receipts (`begin_import`): the
        // next start finds those maps imported already and skips them.
        let batches: Vec<Vec<String>> = vec![todo.iter().map(|u| u.name.clone()).collect()];
        convert_batches(&batches, &mut one, say, done, &|| self.told.cancelled());
    }
}

/// Imports each batch of maps with `one`, and calls `done` for each map of
/// a batch as that batch's import ends, so its stamp line is written then
/// (docs/games/h3/import.md, "Prepare"): a run stopped part way keeps the
/// maps it finished. An import that could not start (no Halo 2 in the
/// store, a map the disc lacks) has no receipt; it is said, and the maps
/// it and the batches after it hold are left for the next prepare.
fn convert_batches(
    batches: &[Vec<String>],
    one: &mut dyn FnMut(&[String], &mut dyn FnMut(String)) -> Result<Summary>,
    say: &mut dyn FnMut(String),
    done: &mut dyn FnMut(&str, Result<(), String>),
    cancelled: &dyn Fn() -> bool,
) {
    for maps in batches {
        match one(maps, &mut *say) {
            Ok(sum) => {
                for m in maps {
                    if !cancelled() || sum.maps.iter().any(|report| report.stem.eq_ignore_ascii_case(m)) {
                        done(m, unit_result(&sum, m));
                    }
                }
            }
            Err(e) => {
                say(format!("halo3: not imported: {e:#}"));
                return;
            }
        }
    }
}

impl Halo3 {
    /// The loose Halo 3 maps: the caller's, else the ones in the game
    /// disc's folder and its immediate subfolders.
    pub fn loose_maps(&self) -> Vec<PathBuf> {
        self.loose.clone().unwrap_or_else(|| {
            let dir = match self.game_disc.parent() {
                Some(p) if !p.as_os_str().is_empty() => p,
                _ => Path::new("."),
            };
            h3_import::h3_store_maps::loose_maps(dir)
        })
    }

    /// Convert the selected maps without marking the whole disc as current.
    pub fn run(&self, h3: &Path, maps: &[String], say: &mut dyn FnMut(String)) -> Result<Summary> {
        self.run_with(h3, maps, Default::default(), say)
    }

    /// [`Halo3::run`] with the console memory of the run it belongs to.
    pub fn run_with(
        &self,
        h3: &Path,
        maps: &[String],
        console: h3_import::h3_store_console::Console,
        say: &mut dyn FnMut(String),
    ) -> Result<Summary> {
        crate::safe_out::protect(h3);
        crate::safe_out::protect(&self.game_disc);
        let content = crate::repo_root().join("content");
        let loose = self.loose_maps();
        import_with_until(
            &Request {
                iso: &h3_import::DiscRef::Path(h3.to_owned()),
                loose: &loose,
                data: &self.data,
                maps,
                content: &content,
                force: self.force,
                dry_run: false,
                verbose: std::env::var_os("H2_IMPORT_VERBOSE").is_some_and(|v| v != "0"),
            },
            console,
            &mut |s| say(format!("halo3: {s}")),
            &mut |done, total, map| self.told.starts(done, total, map),
            &|| self.told.cancelled(),
        )
    }
}

#[cfg(test)]
#[path = "h3_import_package_tests.rs"]
mod tests;
