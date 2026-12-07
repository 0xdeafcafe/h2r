//! The `halo1` converter of `convert` items (docs/apps/studio/studio-redesign.md,
//! "Conversions"): the tag store import ([`crate::h1_store_import`]) as a
//! [`workspace::Converter`], the same as `h2 import halo1` with no
//! arguments: the Halo 1 disc beside the Halo 2 disc, and the Custom
//! Edition folders beside it (`h1_cmd::default_ce_dirs`). It is one unit,
//! [`UNIT`]; the store skips each source it recorded under the current
//! converters, so a run after a finished one converts nothing.
//!
//! When Halo 2 is not extracted into the store, the import says so, no
//! unit is done, and the game boots; the next prepare tries again.
use workspace::{ConvertSpec, Converter, Input, Unit};

use super::*;
use crate::h1_cmd;

/// The converter's one unit.
pub const UNIT: &str = "store";

/// The Halo 1 disc beside `game_disc`, imported into the store under `data`.
pub struct Halo1 {
    pub game_disc: PathBuf,
    pub data: PathBuf,
    /// Convert every source again.
    pub force: bool,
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
        let h1 = discover(&self.game_disc).ok_or_else(|| {
            format!(
                "no Halo 1 disc beside {} (put {AUTO_NAME} there)",
                self.game_disc.display()
            )
        })?;
        // The bases come from the Halo 2 disc image; a bare default.xbe has
        // none.
        let is_iso = File::open(&self.game_disc)
            .ok()
            .is_some_and(|f| Xiso::open(BufReader::new(f)).is_ok());
        if !is_iso {
            return Err(format!(
                "{} is not a disc image, and the conversion needs the Halo 2 disc's maps",
                self.game_disc.display()
            ));
        }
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
        Ok(vec![Unit {
            name: UNIT.to_owned(),
            key: String::new(),
            output: Some(
                content::store::tags_root(&self.data)
                    .join("halo1")
                    .join("sources.txt"),
            ),
        }])
    }

    fn convert(
        &self,
        input: &Input,
        _: &ConvertSpec,
        todo: &[Unit],
        say: &mut dyn FnMut(String),
        done: &mut dyn FnMut(&str, Result<(), String>),
    ) {
        if !todo.iter().any(|u| u.name == UNIT) {
            return;
        }
        let r = catch_unwind(AssertUnwindSafe(|| self.run(&input.path, &mut *say)))
            .unwrap_or_else(|p| Err(anyhow!("panicked: {}", panic_text(&p))));
        // An import that could not start (no Halo 2 in the store) is not
        // done: it runs at the next prepare.
        match r {
            Ok(sum) if sum.refused() == 0 => done(UNIT, Ok(())),
            Ok(sum) => done(
                UNIT,
                Err(format!(
                    "{} level(s) not listed; `h2 h1 store errors` names why",
                    sum.refused()
                )),
            ),
            Err(e) => say(format!("halo1: not imported: {e:#}")),
        }
    }
}

impl Halo1 {
    fn run(&self, h1: &Path, say: &mut dyn FnMut(String)) -> Result<crate::h1_store_import::Summary> {
        crate::safe_out::protect(h1);
        crate::safe_out::protect(&self.game_disc);
        let ce = h1_cmd::default_ce_dirs(&self.game_disc);
        crate::h1_store_import::import(
            &crate::h1_store_import::Request {
                iso: Some(h1),
                ce: &ce,
                data: &self.data,
                h2_disc: &self.game_disc,
                force: self.force,
                only: &[],
                need_halo2: true,
                dry_run: false,
                verify_memo: false,
            },
            &mut |s| say(format!("halo1: {s}")),
        )
    }
}
