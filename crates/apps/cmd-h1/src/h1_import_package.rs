//! The `halo1` converter of `convert` items (docs/apps/studio/studio-redesign.md,
//! "Conversions"): the tag store import ([`crate::h1_store_import`]) as a
//! [`workspace::Converter`], the same as `h2 import halo1` with no
//! arguments: the Halo 1 disc beside the Halo 2 disc, and the Custom
//! Edition folders beside it (`h1_cmd::default_ce_dirs`), as one unit,
//! [`UNIT`]. Each folder of maps the caller found elsewhere
//! ([`Halo1::more`]) is a unit of its own, since a run that does not know
//! of it must neither convert nor forget it. The store skips each source it
//! recorded under the current converters, so a run after a finished one
//! converts nothing.
//!
//! A run may be for a few levels ([`Halo1::only`]): each is then a unit
//! that is never up to date, and the units above keep their stamps.
//!
//! When Halo 2 is not extracted into the store, the import says so, no
//! unit is done, and the game boots; the next prepare tries again.
use workspace::{ConvertSpec, Converter, Input, Unit};

use super::*;
use crate::h1_cmd;
use crate::h1_store_import::LevelResult;

/// The unit of the disc and the folders beside the game disc.
pub const UNIT: &str = "store";

/// What starts the name of a unit that is a folder found elsewhere; its
/// path is the rest.
const FOLDER: &str = "folder ";

/// The Halo 1 disc beside `game_disc`, imported into the store under `data`.
#[derive(Default)]
pub struct Halo1 {
    pub game_disc: PathBuf,
    pub data: PathBuf,
    /// Convert every source again.
    pub force: bool,
    /// The Halo 1 disc, when the caller already found it; else the one
    /// beside `game_disc` ([`discover`]).
    pub iso: Option<PathBuf>,
    /// The folders of maps the caller found, those beside `game_disc` too.
    pub more: Vec<PathBuf>,
    /// Only these levels, by map name in lower case. None is all.
    pub only: Vec<String>,
    /// Told as each level starts.
    pub told: workspace::Told,
}

/// The Custom Edition maps of `dirs` as `name=size` words: part of the
/// input's identity, so a map added to a folder imports at the next prepare.
fn ce_identity(dirs: &[PathBuf]) -> String {
    let mut words = Vec::new();
    for d in dirs {
        let Ok(entries) = std::fs::read_dir(crate::h1_store_import::ce_dir(d)) else {
            continue;
        };
        let mut maps: Vec<(String, u64)> = entries
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("map")))
            .map(|e| {
                let size = e.metadata().map_or(0, |m| m.len());
                (e.file_name().to_string_lossy().into_owned(), size)
            })
            .collect();
        maps.sort();
        words.extend(maps.into_iter().map(|(n, s)| format!("{n}={s}")));
    }
    words.join(" ")
}

impl Converter for Halo1 {
    fn name(&self) -> &str {
        "halo1"
    }

    fn version(&self) -> String {
        crate::h1_store_import::converter_version()
    }

    fn input(&self, _: &ConvertSpec) -> Result<Input, String> {
        let Some(h1) = self.disc() else {
            // Maps for Windows convert without the disc.
            let folder = self.elsewhere().into_iter().next().ok_or_else(|| {
                format!(
                    "no Halo 1 disc beside {} (put {AUTO_NAME} there)",
                    self.game_disc.display()
                )
            })?;
            return Ok(Input {
                label: folder.display().to_string(),
                identity: "no disc".into(),
                path: folder,
            });
        };
        // Multiplayer resolves its dependencies in the tag store. Campaign
        // reads the game disc when converting each mission that needs it.
        let (size, mtime) = size_mtime(&h1).map_err(|e| format!("{e:#}"))?;
        let ce = ce_identity(&h1_cmd::default_ce_dirs(&self.game_disc));
        Ok(Input {
            label: h1.display().to_string(),
            identity: format!("size={size} mtime={mtime} ce=[{ce}]"),
            path: h1,
        })
    }

    /// Whether the store holds Halo 1 sources (`h2 import halo1` ran).
    fn kept(&self, _: &ConvertSpec) -> bool {
        let root = content::store::tags_root(&self.data);
        root.join("halo1").join("sources.txt").is_file()
            && h1_store::Store::open(&root).is_ok_and(|s| !s.sources().is_empty())
    }

    fn units(&self, _: &Input, spec: &ConvertSpec) -> Result<Vec<Unit>, String> {
        if let Some(k) = spec.settings.keys().next() {
            return Err(format!("settings: the halo1 converter has no setting {k:?}"));
        }
        let output = Some(content::store::tags_root(&self.data).join("halo1").join("sources.txt"));
        let mut units = Vec::new();
        if self.disc().is_some() {
            units.push(Unit {
                name: UNIT.to_owned(),
                // Revisit the menu once for stores predating disc previews.
                // Existing map conversion receipts stay valid.
                key: "campaign-previews-v1".into(),
                output: output.clone(),
            });
        }
        units.extend(self.elsewhere().into_iter().map(|folder| Unit {
            name: format!("{FOLDER}{}", folder.display()),
            key: ce_identity(std::slice::from_ref(&folder)),
            output: output.clone(),
        }));
        units.extend(self.only.iter().map(|level| Unit {
            name: level.clone(),
            key: String::new(),
            output: None,
        }));
        Ok(units)
    }

    fn defers(&self, unit: &Unit) -> bool {
        !self.again(&unit.name)
    }

    fn again(&self, unit: &str) -> bool {
        self.only.is_empty() || self.only.iter().any(|l| l == unit)
    }

    /// The disc's levels while it is not here, and a folder this run was
    /// not told of.
    fn keeps(&self, unit: &str) -> bool {
        unit == UNIT || unit.starts_with(FOLDER)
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
        let disc = self.disc();
        let r = catch_unwind(AssertUnwindSafe(|| self.run(disc.as_deref(), &mut *say)))
            .unwrap_or_else(|p| Err(anyhow!("panicked: {}", panic_text(&p))));
        // An import that could not start (no Halo 2 in the store) is not
        // done: it runs at the next prepare.
        let sum = match r {
            Ok(sum) => sum,
            Err(e) => return say(format!("halo1: not imported from {}: {e:#}", input.label)),
        };
        let results: Vec<(&str, &LevelResult)> = sum.sources.iter().map(|s| (s.stem.as_str(), &s.result)).collect();
        let folders: Vec<(String, Vec<String>)> =
            self.elsewhere().iter().map(|d| (format!("{FOLDER}{}", d.display()), stems_in(d))).collect();
        for u in todo {
            if self.told.cancelled()
                && (!self.only.contains(&u.name) || !results.iter().any(|(stem, _)| stem.eq_ignore_ascii_case(&u.name)))
            {
                continue;
            }
            done(&u.name, unit_result(&u.name, &self.only, &folders, &results));
        }
    }
}

/// The levels a folder of maps holds, by the names the store gives them.
fn stems_in(dir: &Path) -> Vec<String> {
    h1_store::sources::ce_sources(&crate::h1_store_import::ce_dir(dir))
        .map(|all| all.into_iter().map(|s| s.stem).collect())
        .unwrap_or_default()
}

/// How the unit `name` came out: a level by itself, a folder by the levels
/// in it, and [`UNIT`] by all that no folder of `folders` holds.
fn unit_result(name: &str, only: &[String], folders: &[(String, Vec<String>)], results: &[(&str, &LevelResult)]) -> Result<(), String> {
    if only.iter().any(|l| l == name) {
        return match results.iter().find(|(stem, _)| stem.eq_ignore_ascii_case(name)) {
            Some((_, LevelResult::Refused(why))) => Err(why.first().cloned().unwrap_or_else(|| "not listed".into())),
            Some(_) => Ok(()),
            None => Err("no disc or folder of Halo 1 holds it".into()),
        };
    }
    let held = |of: &[String], stem: &str| of.iter().any(|s| s == stem);
    let mine = |stem: &str| match folders.iter().find(|(folder, _)| folder == name) {
        Some((_, own)) => held(own, stem),
        None => !folders.iter().any(|(_, own)| held(own, stem)),
    };
    let refused = results.iter().filter(|(stem, r)| matches!(r, LevelResult::Refused(_)) && mine(stem)).count();
    if refused == 0 {
        return Ok(());
    }
    Err(format!("{refused} level(s) not listed; `h2 h1 store errors` names why"))
}

impl Halo1 {
    /// The disc the caller found, else the one beside the game disc.
    fn disc(&self) -> Option<PathBuf> {
        self.iso.clone().filter(|p| p.is_file()).or_else(|| discover(&self.game_disc))
    }

    /// The folders of maps that are not beside the game disc under the
    /// names every run looks for. With no disc all of them are here: the
    /// unit that covers the ones beside it is the disc's.
    fn elsewhere(&self) -> Vec<PathBuf> {
        let same = |p: &Path| {
            let maps = crate::h1_store_import::ce_dir(p);
            maps.canonicalize().unwrap_or(maps)
        };
        let beside = h1_cmd::default_ce_dirs(&self.game_disc);
        let (mut seen, first): (Vec<PathBuf>, Vec<PathBuf>) =
            if self.disc().is_some() { (beside.iter().map(|d| same(d)).collect(), Vec::new()) } else { (Vec::new(), beside) };
        let mut out = Vec::new();
        for dir in first.into_iter().chain(self.more.iter().cloned()) {
            let at = same(&dir);
            if !seen.contains(&at) {
                seen.push(at);
                out.push(dir);
            }
        }
        out
    }

    fn run(&self, h1: Option<&Path>, say: &mut dyn FnMut(String)) -> Result<crate::h1_store_import::Summary> {
        if let Some(h1) = h1 {
            crate::safe_out::protect(h1);
        }
        crate::safe_out::protect(&self.game_disc);
        let mut ce = if h1.is_some() { h1_cmd::default_ce_dirs(&self.game_disc) } else { Vec::new() };
        ce.extend(self.elsewhere());
        crate::h1_store_import::import_told(
            &crate::h1_store_import::Request {
                iso: h1,
                ce: &ce,
                data: &self.data,
                h2_disc: &self.game_disc,
                force: self.force,
                only: &self.only,
                need_halo2: true,
                dry_run: false,
                verify_memo: false,
            },
            &mut |s| say(format!("halo1: {s}")),
            &self.told,
        )
    }
}
