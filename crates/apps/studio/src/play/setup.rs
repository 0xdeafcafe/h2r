//! Session-only choices shared by Play and Playtest for each open map.
//! The editor never writes them to the player's settings or the source variant.
pub mod loadout;
pub(super) mod preview;

use super::pair::Request;
use crate::App;
use loadout::Loadout;
use serde_json::{Value, json};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Sandbox {
    #[default]
    Native,
    Halo1,
    Halo2,
    Halo3,
}

impl Sandbox {
    pub const ALL: [Self; 4] = [Self::Native, Self::Halo1, Self::Halo2, Self::Halo3];

    pub fn label(self) -> &'static str {
        match self {
            Self::Native => "Map native",
            Self::Halo1 => "Halo 1",
            Self::Halo2 => "Halo 2",
            Self::Halo3 => "Halo 3",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Halo1 => "halo1",
            Self::Halo2 => "halo2",
            Self::Halo3 => "halo3",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Setup {
    pub sandbox: Sandbox,
    pub loadout: Loadout,
}

pub fn current(app: &App) -> Setup {
    app.session
        .map_name()
        .and_then(|m| app.pairing.modes.setups.get(m))
        .cloned()
        .unwrap_or_default()
}

pub(super) fn configured(app: &App) -> bool {
    app.session
        .map_name()
        .is_some_and(|m| app.pairing.modes.setups.contains_key(m))
}

pub fn multiplayer(app: &App) -> bool {
    app.session
        .source()
        .and_then(|s| s.open().ok())
        .is_some_and(|m| m.header().cache_type == map::CacheType::Multiplayer)
}

impl Setup {
    /// Resolve a partial game.settings edit before changing the stored choice.
    pub fn patch(mut self, params: &Value) -> Result<Self, String> {
        if let Some(value) = params.get("sandbox") {
            self.sandbox = Sandbox::ALL
                .into_iter()
                .find(|s| Some(s.id()) == value.as_str())
                .ok_or("sandbox must be native, halo1, halo2 or halo3")?;
        }
        if let Some(value) = params.get("loadout") {
            if value.is_null() {
                self.loadout = Loadout::default();
            } else {
                for (field, value) in value.as_object().ok_or("loadout must be an object or null")? {
                    let slot = match field.as_str() {
                        "primary" => &mut self.loadout.primary,
                        "secondary" => &mut self.loadout.secondary,
                        "grenades" => &mut self.loadout.grenades,
                        _ => return Err(format!("Unknown loadout field {field}")),
                    };
                    *slot = if value.is_null() {
                        None
                    } else {
                        let id = value.as_str().ok_or("Loadout choices are string ids or null")?;
                        if !loadout::choices(field).iter().any(|(key, _)| key == id) {
                            return Err(format!("Unknown {field} choice {id}"));
                        }
                        Some(id.into())
                    };
                }
            }
        }
        Ok(self)
    }

    pub fn json(&self) -> Value {
        json!({"primary":self.loadout.primary,"secondary":self.loadout.secondary,"grenades":self.loadout.grenades})
    }
}

pub(super) fn check_store_edits(app: &App) -> Result<(), String> {
    match preview::omitted_edits(app) {
        Some(what) => Err(format!("This sandbox build omits {what}. Choose Map native to play your edits.")),
        None => Ok(()),
    }
}

pub fn set(app: &mut App, setup: Setup) -> Result<(), String> {
    let document = app.session.map_name().ok_or("Open a level to choose its game setup")?;
    if current(app) == setup {
        return Ok(());
    }
    if setup.loadout != Loadout::default() {
        if !multiplayer(app) {
            return Err("Starting loadouts require a multiplayer map".into());
        }
        loadout::apply(&setup.loadout, None)?;
    }
    if setup.sandbox != Sandbox::Native {
        // Refuse a missing or incompatible store before retiring the current game.
        let maps = app.session.maps_dir();
        let data = maps.parent().ok_or("No data root")?;
        let disc = app.source().and_then(super::launch::source_disc)
            .or_else(|| editor_core::default_disc(None))
            .ok_or("Open the game disc to choose another sandbox")?;
        let (level, _) = super::launch::document_level(&app.session, &disc, data)?
            .map_err(|why| format!("{document} needs Map native. {why}"))?;
        if preview::from_store(&app.session, &disc, data, &level.name, setup.sandbox.id())? {
            check_store_edits(app)?;
        }
    }
    let document = document.to_owned();
    if setup == Setup::default() {
        app.pairing.modes.setups.remove(&document);
    } else {
        app.pairing.modes.setups.insert(document.clone(), setup);
    }
    app.pairing.prompt = None;
    app.pairing.requests.push(Request::SetupChanged(document));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patch_keeps_untouched_slots_and_can_restore_the_mode() {
        let base = Setup::default()
            .patch(&json!({"sandbox":"halo3", "loadout":{"grenades":"off"}}))
            .unwrap();
        let changed = base.clone().patch(&json!({"sandbox":"native"})).unwrap();
        assert_eq!(changed.loadout, base.loadout);
        assert_eq!(changed.sandbox, Sandbox::Native);
        assert_eq!(
            changed.patch(&json!({"sandbox":"native","loadout":null})).unwrap(),
            Setup::default()
        );
        assert_eq!(
            base.patch(&json!({"loadout":{"grenades":null}})).unwrap().loadout,
            Loadout::default()
        );
    }

    #[test]
    fn invalid_choices_fail_before_an_edit() {
        for bad in [
            json!({"sandbox":"custom"}),
            json!({"loadout":{"extra":"off"}}),
            json!({"loadout":{"primary":"unknown"}}),
            json!({"loadout":{"grenades":true}}),
        ] {
            assert!(Setup::default().patch(&bad).is_err());
        }
    }
}

impl super::Play {
    /// A store image has a different checksum and placement index. Use its
    /// own spawn without queuing a player move against the editor's image.
    pub(super) fn play_store(&mut self, app: &mut App) -> Result<(), String> {
        if self.map_match(app) != super::MapMatch::Same {
            return Err("Wait for this level to load in the sandbox".into());
        }
        check_store_edits(app)?;
        let held = std::mem::take(&mut app.pairing.held);
        if self.sim_paused() {
            // Pause unmounts the simulation without pausing the host. The
            // host resume in finish_playtest cannot release that pause.
            self.resume_request(app);
        } else if held {
            app.pairing.figure = None;
            if !self.paused {
                self.resume();
            }
        }
        app.pairing.view.choose(super::camera::Mode::Player, None);
        app.frame.world.asked = crate::app::world::Source::Game;
        self.finish_playtest(app);
        Ok(())
    }

    /// The held game has already consumed its map and variant. Stop only
    /// our child for this document. drive_rest will warm the new setup if
    /// the user has live World enabled. A pending Play can launch it first.
    pub(super) fn setup_changed(&mut self, app: &mut App, document: &str) {
        if app.session.map_name() != Some(document) {
            return;
        }
        if self.own_document.as_deref() == Some(document) {
            self.waiting = super::Waiting::Idle;
            self.pending_spawn = None;
            self.spawn_deadline = None;
            self.warm_placed = false;
            app.pairing.input.request_release();
            self.release_game(app, super::WarmEvent::Release);
            Self::back_to_map(app);
        }
        self.rest_tried = None;
        self.rest_due = None;
        app.pairing.start_failure = None;
    }
}
