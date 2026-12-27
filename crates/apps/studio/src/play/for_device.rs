//! The open level as a device plays it (docs/apps/device-play/device-play.md,
//! "The level that is open"): the copy Play here would start, with the edits
//! that are not saved, the game type of its Play menu and the package in
//! front. The copy is written here; the package goes in on the run's own
//! thread, for it takes seconds.

use std::path::Path;
use std::sync::Arc;

use device_play::run::{Front, Left};

use super::with_package::{WITHOUT, cannot};
use super::{Play, launch, mode, setup};
use crate::app::App;
use crate::app::play_package::build_over_copy;

impl Play {
    /// Writes the open level to `dir`, which is this device's alone.
    pub(crate) fn front_for(app: &mut App, dir: &Path) -> Result<Front, String> {
        let map = app.session.map_name().ok_or("Open a level first")?.to_owned();
        let setup = setup::current(app);
        if setup.sandbox != setup::Sandbox::Native {
            // That level is built by the game, from a store the device lacks.
            return Err(format!(
                "On a device a level is played with its own sandbox, and this one is set to {}. Choose {} in Play's setup",
                setup.sandbox.label(),
                setup::Sandbox::Native.label()
            ));
        }
        let mode = app.pairing.modes.get(&map);
        let label = (mode != mode::Mode::Default).then(|| mode.label());
        let variant = setup::loadout::apply(&setup.loadout, mode.variant_text()?.as_deref())?;
        let disc = app.play_disc().ok_or("Open your Halo 2 disc first, or choose its image on the Devices page")?;
        app.read_play_package();
        // The copy is no game's here: what waits for that one is not told by it.
        let had = app.fog.in_play.clone();
        let made = Self::make_copy(app, &disc, dir, variant.as_deref(), setup.sandbox, None);
        app.fog.in_play = had;
        let (level, from_store) = made?;
        let copy = (!from_store).then(|| launch::launch_copy(dir, &level));
        if let Some(copy) = &copy {
            leave_only(dir, copy);
        }
        let left = copy.as_ref().and_then(|file| {
            let with = Arc::clone(app.play_with()?);
            let (file, tree, level) = (file.clone(), app.tags_root(), level.clone());
            Some(Left {
                words: format!("Putting {} into the level", with.name),
                does: Arc::new(move || build_over_copy(&file, &with, &tree).map_err(|why| cannot(&with, &level, &why))),
                or: WITHOUT.to_owned(),
            })
        });
        let name = app.name_of_map(&map);
        Ok(Front {
            words: label.map_or_else(|| name.clone(), |label| format!("{name}, {label}")),
            level,
            copy,
            left,
            set: Vec::new(),
            variant,
        })
    }
}

/// The copies of the levels that were played there before go: each is a few
/// hundred megabytes.
fn leave_only(dir: &Path, copy: &Path) {
    for file in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path()) {
        if file != copy && file.extension().is_some_and(|e| e == "map") {
            let _ = std::fs::remove_file(file);
        }
    }
}
