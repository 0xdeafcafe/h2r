//! The `halo3` converter of `convert` items (docs/apps/studio/studio-redesign.md,
//! "Conversions"): the Halo 3 tag store import ([`crate::h3_store_import`])
//! as a [`workspace::Converter`], the same as `h2 import halo3` with no
//! arguments: `halo3.iso` beside the Halo 2 disc, and every multiplayer
//! map of that disc ([`disc_maps`]). Each map is one unit; the store skips each map it
//! recorded under the current converter, so a run after a finished one
//! converts nothing.
//!
//! When Halo 2 is not extracted into the store (or the import cannot start
//! for another reason), the import says so, no unit is done, and the game
//! boots; the next prepare tries again. Each unit reports its own failed map
//! or unresolved tag errors. A usable level remains registered even when
//! that unit fails. Shared cast diagnostics belong to the whole import.
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use anyhow::Result;
use workspace::{ConvertSpec, Converter, Input, Unit};

use super::{Request, Summary, converter_version, disc_maps, import};

/// The Halo 3 disc's name beside the Halo 2 disc.
pub const AUTO_NAME: &str = "halo3.iso";

/// The Halo 3 disc beside `game_disc`, imported into the store under `data`.
pub struct Halo3 {
    pub game_disc: PathBuf,
    pub data: PathBuf,
    /// Convert every map again.
    pub force: bool,
    /// The Halo 3 disc, when the caller already found it (`h2 import` scans
    /// the disc folder and its subfolders); else `halo3.iso` beside
    /// `game_disc` ([`discover`]).
    pub iso: Option<PathBuf>,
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

pub(crate) fn panic_text(p: &Box<dyn std::any::Any + Send>) -> String {
    p.downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| p.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "(no message)".into())
}

/// Only the requested map owns this stamp. Shared diagnostics are already
/// reported once by the import, and do not belong to each individual map.
pub(super) fn unit_result(sum: &Summary, name: &str) -> Result<(), String> {
    let map = sum.maps.iter().find(|m| m.stem == name)
        .ok_or_else(|| format!("no conversion report for {name}"))?;
    if let Some(why) = &map.failed {
        return Err(why.clone());
    }
    let count = map.rejection_count();
    if count != 0 {
        return Err(format!("{count} unresolved conversion error(s), see tags/halo3/errors.txt"));
    }
    Ok(())
}

impl Converter for Halo3 {
    fn name(&self) -> &str {
        "halo3"
    }

    fn version(&self) -> String {
        converter_version()
    }

    fn input(&self, _: &ConvertSpec) -> Result<Input, String> {
        let h3 = self.iso.clone().or_else(|| discover(&self.game_disc)).ok_or_else(|| {
            format!(
                "no Halo 3 disc beside {} (put {AUTO_NAME} there)",
                self.game_disc.display()
            )
        })?;
        let (size, mtime) = size_mtime(&h3).map_err(|e| format!("{}: {e}", h3.display()))?;
        Ok(Input {
            label: h3.display().to_string(),
            identity: format!("size={size} mtime={mtime}"),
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

    fn output_exists(&self, output: &Path) -> bool {
        output.is_file() && content::store::tags_root(&self.data).join("halo3/sources.txt").is_file()
    }

    fn units(&self, input: &Input, spec: &ConvertSpec) -> Result<Vec<Unit>, String> {
        if let Some(k) = spec.settings.keys().next() {
            return Err(format!(
                "settings: the halo3 converter has no setting {k:?}"
            ));
        }
        let levels = content::store::tags_root(&self.data).join("halo3/levels");
        let maps = disc_maps(&input.path).map_err(|e| format!("{e:#}"))?;
        Ok(maps
            .into_iter()
            .map(|m| Unit {
                output: Some(levels.join(format!("{m}.toml"))),
                name: m,
                key: String::new(),
            })
            .collect())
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
        let maps: Vec<String> = todo.iter().map(|u| u.name.clone()).collect();
        let r = catch_unwind(AssertUnwindSafe(|| self.run(&input.path, &maps, &mut *say)))
            .unwrap_or_else(|p| Err(anyhow::anyhow!("panicked: {}", panic_text(&p))));
        // An import that could not start (no Halo 2 in the store, a map the
        // disc lacks) has no receipt. The next prepare can try it again.
        match r {
            Ok(sum) => {
                for u in todo {
                    done(&u.name, unit_result(&sum, &u.name));
                }
            }
            Err(e) => say(format!("halo3: not imported: {e:#}")),
        }
    }
}

impl Halo3 {
    fn run(&self, h3: &Path, maps: &[String], say: &mut dyn FnMut(String)) -> Result<Summary> {
        crate::safe_out::protect(h3);
        crate::safe_out::protect(&self.game_disc);
        let content = crate::repo_root().join("content");
        import(
            &Request {
                iso: h3,
                data: &self.data,
                maps,
                content: &content,
                force: self.force,
                dry_run: false,
                verbose: std::env::var_os("H2_IMPORT_VERBOSE").is_some_and(|v| v != "0"),
            },
            &mut |s| say(format!("halo3: {s}")),
        )
    }
}

#[cfg(test)]
#[path = "h3_import_package_tests.rs"]
mod tests;
