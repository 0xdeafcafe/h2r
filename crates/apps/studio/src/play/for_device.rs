//! The open level as a device plays it (docs/apps/device-play/device-play.md,
//! "The level that is open"): the copy Play here would start, with the edits
//! that are not saved, the game type and the bots of its Play menu, or the
//! mission it is started as, and the package in front. The copy is written
//! here; the package goes in on the run's own thread, for it takes seconds.

use std::path::Path;
use std::sync::Arc;

use content::campaign_list::LevelInfo;
use device_play::run::{Bots, Front, Left};

use super::with_package::{WITHOUT, cannot};
use super::{Play, launch, mode, setup};
use crate::app::App;
use crate::app::play_package::build_over_copy;

impl Play {
    /// Writes the open level to `dir`, which is this device's alone. A
    /// mission has no game type and no bots, as it has none here.
    pub(crate) fn front_for(app: &mut App, dir: &Path, mission: Option<&LevelInfo>) -> Result<Front, String> {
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
        let multiplayer = setup::multiplayer(app);
        if multiplayer && mission.is_some() {
            return Err(format!("{map} is a multiplayer map, and a mission needs a campaign level"));
        }
        if !multiplayer && setup.loadout != Default::default() {
            return Err("The level no longer supports multiplayer loadouts. Reset Play setup.".into());
        }
        let mode = app.pairing.modes.get(&map);
        let label = (mission.is_none() && mode != mode::Mode::Default).then(|| mode.label());
        let own = if mission.is_none() { mode.variant_text()? } else { None };
        let variant = setup::loadout::apply(&setup.loadout, own.as_deref())?;
        let bots = app.pairing.bots.filter(|_| multiplayer);
        let mission_text = mission.map(|m| m.to_text().map_err(|e| e.to_string())).transpose()?;
        let disc = app.play_disc().ok_or("Open your Halo 2 disc first, or choose its image on the Devices page")?;
        app.read_play_package();
        // The copy is no game's here: what waits for that one is not told by it.
        let had = app.fog.in_play.clone();
        let made = Self::make_copy(app, &disc, dir, variant.as_deref(), &setup.sandbox, None);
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
        let mut words = app.name_of_map(&map);
        if let Some(mission) = mission {
            let name = if mission.name.is_empty() { &words } else { &mission.name };
            words = format!("{name}, as a mission");
        }
        if let Some(label) = label {
            words = format!("{words}, {label}");
        }
        match bots.map(|b| b.count) {
            None => {}
            Some(1) => words.push_str(", 1 bot"),
            Some(n) => words = format!("{words}, {n} bots"),
        }
        Ok(Front {
            words,
            level,
            copy,
            left,
            set: Vec::new(),
            variant,
            bots: bots.map(|b| Bots { count: b.count, difficulty: b.difficulty.name().to_owned() }),
            mission: mission_text,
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
