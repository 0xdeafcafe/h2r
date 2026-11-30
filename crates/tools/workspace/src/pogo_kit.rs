//! The Pogo Stick as a step of a project build (docs/tools/workspace/tag-workspace.md,
//! "Kits are build steps"): `kits = ["stage", "pogo"]` puts the three looks
//! in the built map.
//!
//! The kit is the `pogo` package (`content/pogo/package.toml`, its
//! `tags/*.weap.yaml` and the models they name) applied by
//! [`crate::build_map`], the build the game's rewrite runs on a served map,
//! so a project's map holds the same tags a served one does. The package's
//! files are [`Files`]: built in, or read from a checkout's folder.
//!
//! The kit installs into the map as the earlier steps left it: the tag set
//! (laid out first) or the bytes a kit laid out (the stage's), so it may
//! follow the stage ([`Kit::takes_laid_out`]). It leaves the map laid out.
//! A map that holds the three weapons already is left alone, with a note.
use std::io::Cursor;

use content::package::MapScope;
use content_kit::Style;
use content_kit::source::Files;
use map::FourCC;

use crate::build::{Loaded, Target};
use crate::edits::key_text;
use crate::onto::scope_of_bytes;
use crate::project_build::{Installed, Kit, KitStep};

const WEAP: FourCC = FourCC(*b"weap");

/// `pogo`: the `pogo` package's tags, from `files`.
pub struct PogoKit {
    pub files: Files,
}

impl PogoKit {
    /// The kit over the built-in files, as [`crate::stage::project_kit::KITS`]
    /// lists it.
    pub const BAKED: PogoKit = PogoKit {
        files: Files::Baked,
    };

    /// The `pogo` package, read from [`Self::files`].
    pub fn package(&self) -> Result<Loaded, String> {
        let files = self
            .files
            .read()
            .map_err(|e| format!("the pogo package's files ({}): {e:#}", self.files.describe()))?;
        Loaded::from_files(content_kit::source::DIR, &files).map_err(|e| e.to_string())
    }
}

/// Whether `bytes`, a laid-out map, holds the three looks' weapons.
fn holds_laid_out(bytes: &[u8]) -> bool {
    content_kit::served::placed_in(Cursor::new(bytes)).is_some()
}

impl Kit for PogoKit {
    fn name(&self) -> &str {
        "pogo"
    }

    fn fingerprint(&self) -> String {
        let version = content_kit::source::manifest().kit_version();
        match self.package() {
            Ok(p) => format!("pogo kit v{version} package {}", p.package.id),
            Err(why) => format!("pogo kit v{version} unread: {why}"),
        }
    }

    fn takes_laid_out(&self) -> bool {
        true
    }

    fn run(&self, step: &mut KitStep<'_>) -> Result<Installed, String> {
        let name = step.project.served();
        let holds = match (&step.bytes, &step.set) {
            (Some(bytes), _) => holds_laid_out(bytes),
            (None, Some(set)) => Style::ALL
                .iter()
                .all(|s| set.find(WEAP, &s.tag_path()).is_some()),
            (None, None) => {
                return Err(
                    "the Pogo installs into a map and nothing has made one: put the kit that makes it (the stage) first"
                        .to_owned(),
                );
            }
        };
        if holds {
            return Ok(Installed {
                added: Vec::new(),
                notes: vec![format!("{name} holds the Pogo already: left alone")],
            });
        }
        let package = self.package()?;
        let bytes = match (step.bytes.take(), step.set.take()) {
            (Some(bytes), _) => bytes,
            (None, Some(set)) => {
                set.build()
                    .map_err(|e| format!("laying out the map before the Pogo: {e}"))?
                    .0
            }
            (None, None) => unreachable!("checked above"),
        };
        let scope = scope_of_bytes(&bytes).ok_or("the map's header does not read")?;
        if scope != MapScope::Multiplayer {
            return Err(format!(
                "the Pogo's items are for multiplayer maps, and {name} is a {} map",
                scope.word()
            ));
        }
        let target = Target {
            name: &name,
            scope,
        };
        let (bytes, report) = crate::build_map(&bytes, &[package], &target)?;
        if !holds_laid_out(&bytes) {
            return Err(format!(
                "the pogo package built and {name} does not hold the three weapons"
            ));
        }
        step.bytes = Some(bytes);
        Ok(Installed {
            added: report.added.iter().map(key_text).collect(),
            notes: vec![format!(
                "{} tags from the pogo package ({})",
                report.added.len(),
                self.files.describe()
            )],
        })
    }
}
