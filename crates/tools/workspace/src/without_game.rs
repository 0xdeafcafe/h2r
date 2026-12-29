//! What stands in for the game's UI code in a program built without the
//! feature `game` (the importers' tests, docs/tools/import-check/import-check.md):
//! the builders of the items only that code can read refuse them by name,
//! and a map build with one of them for the map stops ([`stop`]) rather than
//! settling without its package.
use content::package::{Item, Kind};

use crate::build::{Cx, Failure, Loaded, Target};
use crate::builders::Job;

/// Whether the builder of `item` is the game's code or reads the Live
/// hopper's own format.
fn needs_game(item: &Item) -> bool {
    match item.kind {
        Kind::Screens | Kind::ScreenEdits | Kind::Settings | Kind::Skin | Kind::Links => true,
        Kind::Playlist => item.source.as_deref().is_some_and(|name| name.ends_with(".dat")),
        _ => false,
    }
}

fn why(item: &Item) -> String {
    let kind = crate::builders::builder(item.kind).map_or("package", |b| b.name);
    format!(
        "this program was built without the game's own code, so it cannot build a `{kind}` item: \
         build it with the feature `game` of the crate `workspace`"
    )
}

/// Refuses a build of `target` when a package has an item for it that needs
/// the game, whether or not the package is one the build may leave off.
pub(crate) fn stop(packages: &[Loaded], target: &Target<'_>) -> Result<(), String> {
    for loaded in packages {
        for item in &loaded.package.manifest.items {
            if needs_game(item) && target.takes(&item.maps) {
                let source = item.source.as_deref().unwrap_or("an item with no file");
                return Err(format!("{}: {source}: {}", loaded.package.name(), why(item)));
            }
        }
    }
    Ok(())
}

/// The builder of a kind that needs the game.
pub(crate) fn check(job: &Job<'_>) -> Result<(), Failure> {
    Err(why(job.item).into())
}

pub(crate) fn apply(_cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    check(job)
}

/// The names [`crate::builders`] knows `screens.rs` by.
pub(crate) mod screens {
    pub(crate) use super::{
        apply, apply as apply_edits, apply as apply_settings, check, check as check_edits,
        check as check_settings,
    };
}
