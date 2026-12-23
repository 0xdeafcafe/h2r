//! The Pogo Stick as a step of a project build (docs/tools/workspace/tag-workspace.md,
//! "Kits are build steps"): `kits = ["stage", "pogo"]` puts the three looks
//! and their shared chase camera in the built map.
//!
//! The kit is the `pogo` package (`content/pogo/package.toml`, its
//! `tags/*.weap.yaml`, their models and `tags/camera.pgcm.yaml`) applied by
//! [`crate::build_map`], the build the game's rewrite runs on a served map,
//! so a project's map holds the same tags a served one does. The package's
//! files are [`Files`]: built in, or read from a checkout's folder.
//!
//! The kit installs into the map as the earlier steps left it: the tag set
//! (laid out first) or the bytes a kit laid out (the stage's), so it may
//! follow the stage ([`Kit::takes_laid_out`]). It leaves the map laid out.
//! A map with the three weapons can take just the camera. A map's own
//! camera wins under any tag path.
use std::io::Cursor;

use content::package::{Item, Kind, MapScope};
use content_kit::Style;
use content_kit::kit::CAMERA;
use content_kit::source::Files;
use map::{FourCC, Map, build::TagSet};

use crate::build::{Loaded, Target};
use crate::edits::key_text;
use crate::onto::scope_of_bytes;
use crate::project_build::{Installed, Kit, KitStep};

const WEAP: FourCC = FourCC(*b"weap");
const NAME: &str = "pogo";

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

/// The kit's two independently installable parts. Keep the three looks
/// together since they share physics and HUD tags.
#[derive(Default)]
pub(crate) struct Held {
    looks: bool,
    camera: bool,
}

impl Held {
    fn from_set(set: &TagSet) -> Self {
        Self {
            looks: Style::ALL.iter().all(|style| {
                let path = style.tag_path();
                set.slots.iter().any(|slot| {
                    slot.tag.as_ref().is_some_and(|t| t.group == WEAP)
                        && slot.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(&path))
                })
            }),
            camera: set.slots.iter().any(|slot| slot.tag.as_ref().is_some_and(|t| t.group == CAMERA)),
        }
    }

    pub(crate) fn for_package(set: &TagSet, package: &Loaded) -> Self {
        if package.package.name() == NAME && package.package.manifest.items.iter().any(camera_item) {
            Self::from_set(set)
        } else {
            Self::default()
        }
    }

    pub(crate) fn skip(&self, item: &Item) -> bool {
        if self.camera && camera_item(item) {
            return true;
        }
        self.looks && matches!(item.kind, Kind::Model | Kind::Tag)
            && crate::load::added_tag(item).is_some_and(|key| {
                (key.group == WEAP || key.group == FourCC(*b"hlmt"))
                    && Style::ALL.iter().any(|s| key.path.eq_ignore_ascii_case(&s.tag_path()))
            })
    }
}

fn camera_item(item: &Item) -> bool {
    item.kind == Kind::Tag && crate::load::added_tag(item).is_some_and(|key| key.group == CAMERA)
}

/// A Pogo camera anywhere in the map satisfies the kit's default camera item.
pub(crate) fn held_by_group(package: &Loaded, group: FourCC) -> bool {
    group == CAMERA && package.package.name() == NAME
}

/// Whether a laid-out map already holds the three weapons and a chase camera.
pub fn installed(bytes: &[u8]) -> bool {
    let Ok(map) = Map::from_reader(Cursor::new(bytes)) else { return false };
    map.tags().iter().any(|t| t.group == CAMERA)
        && content_kit::served::placed_in_map(&map).is_some()
}

impl Kit for PogoKit {
    fn name(&self) -> &str {
        NAME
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
            (Some(bytes), _) => installed(bytes),
            (None, Some(set)) => {
                let held = Held::from_set(set);
                held.looks && held.camera
            }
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
        if !installed(&bytes) {
            return Err(format!(
                "the pogo package built and {name} does not hold the three weapons and camera"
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
