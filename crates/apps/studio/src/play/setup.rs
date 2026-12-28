//! Session-only choices shared by Play and Playtest for each open map.
//! The editor never writes them to the player's settings or the source variant.
pub mod loadout;
pub(super) mod preview;

use super::pair::Request;
use crate::App;
use loadout::Loadout;
use serde_json::{Value, json};
use vfs::level_map::{Mix, NATIVE, SandboxOffer};

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub enum Sandbox {
    #[default]
    Native,
    Halo1,
    Halo2,
    Halo3,
    Custom(Box<CustomSandbox>),
}

/// A canonical ID and its parsed axes. Kept together so `id()` can borrow the ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomSandbox {
    id: String,
    mix: Mix,
}

impl Sandbox {
    pub const ALL: [Self; 4] = [Self::Native, Self::Halo1, Self::Halo2, Self::Halo3];

    pub fn label(&self) -> &'static str {
        match self {
            Self::Native => "Map native",
            Self::Halo1 => "Halo 1",
            Self::Halo2 => "Halo 2",
            Self::Halo3 => "Halo 3",
            Self::Custom(sandbox) if Mix::is_mix(&sandbox.id) => "Custom mix",
            Self::Custom(sandbox) if sandbox.id == "campaign-evolved" => "Campaign Evolved tuning",
            Self::Custom(_) => "Installed sandbox",
        }
    }

    pub fn id(&self) -> &str {
        match self {
            Self::Native => "native",
            Self::Halo1 => "halo1",
            Self::Halo2 => "halo2",
            Self::Halo3 => "halo3",
            Self::Custom(sandbox) => &sandbox.id,
        }
    }

    /// The effective choices for both modes. Keep authored inheritance separately.
    pub fn mix(&self) -> Mix {
        match self {
            Self::Custom(sandbox) => sandbox.mix.clone(),
            _ => Mix::uniform(self.id()),
        }
    }

    pub fn parse(id: &str) -> Result<Self, String> {
        Self::from_mix(&Mix::parse(id)?)
    }

    pub fn from_mix(mix: &Mix) -> Result<Self, String> {
        for (axis, source) in mix.axes() {
            if source.is_empty() || matches!(source, "custom" | "sandbox")
                || !source.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
            {
                return Err(format!("Choose a sandbox source for {axis}"));
            }
            if !supports_axis(source, axis) {
                return Err("Campaign Evolved tuning is available for Weapons and Players".into());
            }
        }
        let id = mix.id();
        if let Some(preset) = Self::ALL.into_iter().find(|s| s.id() == id) {
            return Ok(preset);
        }
        // Parsing the canonical ID normalises redundant overrides for equality.
        let mix = Mix::parse(&id)?;
        Ok(Self::Custom(Box::new(CustomSandbox { id, mix })))
    }
}

/// The games a match's physics can be, as every Physics row lists them
/// (docs/games/h1/physics.md, "One physics for the match"): the source's id
/// and its words.
pub const PHYSICS: [(&str, &str); 4] =
    [("halo1", "Halo 1"), ("halo2", "Halo 2"), ("halo3", "Halo 3"), (NATIVE, "The level's own")];
/// What a Physics row says it does.
pub const PHYSICS_DOES: &str = "One game's physics moves everything in the match: players, AI, vehicles, grenades and loose objects. \
     Halo 3 is Halo 3's own movement; its vehicles drive as Halo 2's for now, apart from the Hornet and the Chopper";

impl Sandbox {
    /// The source of the match's physics.
    pub fn physics(&self) -> String {
        self.mix().physics
    }

    /// This sandbox with the whole match on the physics of `source`.
    pub fn with_physics(&self, source: &str) -> Result<Self, String> {
        if !PHYSICS.iter().any(|(id, _)| *id == source) {
            return Err("Physics is halo1, halo2, halo3 or native, the level's own".into());
        }
        let mut mix = self.mix();
        mix.physics = source.to_owned();
        Self::from_mix(&mix)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Setup {
    pub sandbox: Sandbox,
    pub loadout: Loadout,
}

pub fn current(app: &App) -> Setup {
    app.session.map_name().map_or_else(Setup::default, |map| for_document(app, map))
}

pub(super) fn for_document(app: &App, map: &str) -> Setup {
    if app.session.map_name() == Some(map) {
        return for_start(app, false).unwrap_or_default();
    }
    app.pairing.modes.setups.get(map).cloned().unwrap_or_default()
}

pub(super) fn for_start(app: &App, forge: bool) -> Result<Setup, String> {
    let Some(map) = app.session.map_name() else { return Ok(Setup::default()) };
    if let Some(selected) = app.pairing.modes.setups.get(map) {
        return Ok(selected.clone());
    }
    let package = app.level_package().map(|w| w.id.clone()).unwrap_or_else(|| app.write_target_name());
    let mode = app.pairing.modes.get(map);
    let map_variant = forge.then(|| crate::sandbox_library::map_variant_asset(app, map)).flatten();
    let game_type = (!forge).then(|| crate::sandbox_library::game_type_asset(app, &mode)).flatten();
    let id = crate::sandbox_library::selected_for(app, Some(&package), map_variant.as_deref(), game_type.as_deref())?;
    id.as_deref().map(for_id).transpose().map(Option::unwrap_or_default)
}

pub(super) fn for_id(id: &str) -> Result<Setup, String> {
    Ok(Setup { sandbox: Sandbox::parse(id)?, ..Setup::default() })
}

pub(super) fn configured(app: &App) -> bool {
    current(app) != Setup::default()
}

/// The installed sources, including partial imports. Native is always available.
pub fn sources(app: &App) -> Vec<SandboxOffer> {
    let maps = app.session.maps_dir();
    let data = maps.parent().map(std::path::Path::to_path_buf).unwrap_or_else(|| app.data_root());
    let mut offers = vec![SandboxOffer {
        id: NATIVE.to_owned(),
        campaign_player: true,
        multiplayer_player: true,
    }];
    offers.extend(preview::with_levels(app, &data, |levels| Ok(levels.offered())).unwrap_or_default());
    offers
}

pub fn supports_axis(source: &str, axis: &str) -> bool {
    source != "campaign-evolved"
        || matches!(axis, "weapons" | "bipeds" | "campaign_weapons" | "campaign_bipeds")
}

pub fn source_label(id: &str) -> &str {
    match id {
        "native" => "Map native",
        "halo1" => "Halo 1",
        "halo2" => "Halo 2",
        "halo3" => "Halo 3",
        "campaign-evolved" => "Campaign Evolved tuning",
        _ => id,
    }
}

/// Check installed source IDs for both modes. The level resolver checks the
/// selected mode's actual representation and whether it can build this level.
pub(crate) fn check_sources(app: &App, sandbox: &Sandbox) -> Result<(), String> {
    let mix = sandbox.mix();
    let mut installed = None;
    for (_, id) in mix.axes() {
        if Sandbox::ALL.iter().any(|builtin| builtin.id() == id) {
            continue;
        }
        let installed = installed.get_or_insert_with(|| sources(app));
        if !installed.iter().any(|source| source.id == id) {
            return Err(format!("Sandbox source {id} is not installed"));
        }
    }
    Ok(())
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
            self.sandbox = Sandbox::parse(value.as_str().ok_or("Choose a sandbox ID")?)?;
        }
        // After the sandbox: one call may choose both.
        if let Some(value) = params.get("physics") {
            self.sandbox = self.sandbox.with_physics(value.as_str().ok_or("Choose a game's physics")?)?;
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

fn validate(app: &App, setup: &Setup) -> Result<(), String> {
    let document = app.session.map_name().ok_or("Open a level to choose its game setup")?;
    if setup.loadout != Loadout::default() {
        if !multiplayer(app) {
            return Err("Starting loadouts require a multiplayer map".into());
        }
        loadout::apply(&setup.loadout, None)?;
    }
    if setup.sandbox != Sandbox::Native {
        check_sources(app, &setup.sandbox)?;
        // Refuse a missing or incompatible store before retiring the current game.
        let maps = app.session.maps_dir();
        let data = maps.parent().ok_or("No data root")?;
        let disc = app.play_disc()
            .ok_or("Open the game disc to choose another sandbox")?;
        let (level, _) = super::launch::document_level(&app.session, &disc, data)?
            .map_err(|why| format!("{document} needs Map native. {why}"))?;
        if preview::from_store(app, &disc, data, &level.name, &setup.sandbox)? {
            check_store_edits(app)?;
        }
    }
    Ok(())
}

pub fn set(app: &mut App, setup: Setup) -> Result<(), String> {
    let document = app.session.map_name().ok_or("Open a level to choose its game setup")?.to_owned();
    let changed = current(app) != setup;
    if changed {
        validate(app, &setup)?;
    }
    // An explicit Native must still win over a saved mix association.
    app.pairing.modes.setups.insert(document.clone(), setup);
    if changed {
        app.pairing.prompt = None;
        app.pairing.requests.push(Request::SetupChanged(document));
    }
    Ok(())
}

/// Validate and queue a fresh play of the selected mix for this document.
/// Neither the session setup nor the player's settings are edited.
pub fn try_mix(app: &mut App, id: &str) -> Result<(), String> {
    let setup = Setup { sandbox: Sandbox::parse(id)?, ..current(app) };
    validate(app, &setup)?;
    if app.pairing.game_start() == super::pair::GameStart::Never {
        return Err(super::pair::GAME_NEVER.into());
    }
    let document = app.session.map_name().ok_or("Open a level to try a sandbox")?.to_owned();
    let request = Request::TryMix { document, world: app.session.world_rev(), setup };
    if let Some(why) = app.pairing.link.as_deref().and_then(|link| request.refusal(link)) {
        return Err(why.into());
    }
    app.pairing.requests.push(request);
    Ok(())
}

impl super::Play {
    pub(super) fn sandbox_changed(&self, app: &App) -> bool {
        self.own_game()
            && self.own_document.as_deref() == app.session.map_name()
            && self.own_sandbox.as_ref().is_some_and(|sandbox| {
                for_start(app, self.own_forge).is_ok_and(|setup| setup.sandbox != *sandbox)
            })
    }

    pub(super) fn try_sandbox(&mut self, app: &mut App, setup: Setup) -> Result<(), String> {
        validate(app, &setup)?;
        let variant = Self::start_variant(app)?;
        let mission = app.pairing.mission.clone().filter(|m| app.campaign_mission_open(&m.map));
        let walkthrough = app.pairing.walkthrough;
        let mut launch = self.prepare_with_copy(app, variant.as_deref(), None, None, None, Some(setup))?;
        launch.hold = false;
        launch.walkthrough = walkthrough;
        if let Some(mission) = &mission {
            launch.mission_file = Some(super::launch::write_mission(&super::launch::scratch(), mission)?);
        }
        if walkthrough || mission.is_some() {
            launch.bots = None;
        }
        self.run_launch(app, launch)?;
        app.pairing.mission = mission;
        app.pairing.view.choose(super::camera::Mode::Player, None);
        app.frame.world.asked = crate::app::world::Source::Game;
        app.game_window.raise();
        Ok(())
    }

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
    fn the_physics_is_one_value_for_the_whole_match() {
        let setup = Setup::default().patch(&json!({"sandbox":"halo3", "physics":"halo1"})).unwrap();
        let mix = setup.sandbox.mix();
        for mode in [&mix, &mix.for_campaign(), &mix.for_multiplayer()] {
            assert_eq!((mode.physics.as_str(), mode.gameplay.as_str()), ("halo1", "halo3"));
        }
        assert_eq!(Sandbox::parse(setup.sandbox.id()).unwrap(), setup.sandbox);
        let back = setup.patch(&json!({"physics":"halo3"})).unwrap();
        assert_eq!(back.sandbox, Sandbox::Halo3, "the same as every other part");
        for bad in [json!({"physics":"campaign-evolved"}), json!({"physics":"halo4"}), json!({"physics":1})] {
            assert!(Setup::default().patch(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn all_six_axes_survive_for_each_mode() {
        let setup = Setup::default().patch(&json!({"sandbox":
            "mix:campaign=halo3,gameplay=halo2,hud=halo1,weapons=halo3,vehicles=halo2,bipeds=halo1,\
             characters=halo2,multiplayer_characters=halo3,campaign_hud=halo2,campaign_weapons=halo1,\
             campaign_vehicles=native,campaign_bipeds=halo2,campaign_gameplay=halo1"
        })).unwrap();
        let mix = setup.sandbox.mix();
        fn axes(m: &Mix) -> [&str; 6] {
            [&m.hud, &m.weapons, &m.vehicles, &m.bipeds, &m.gameplay, &m.characters]
                .map(String::as_str)
        }
        let mp = mix.for_multiplayer();
        let campaign = mix.for_campaign();
        assert_eq!(axes(&mp), ["halo1", "halo3", "halo2", "halo1", "halo2", "halo3"]);
        assert_eq!(axes(&campaign), ["halo2", "halo1", "native", "halo2", "halo1", "halo2"]);
        assert_eq!(Sandbox::parse(setup.sandbox.id()).unwrap(), setup.sandbox);
    }

    #[test]
    fn owned_sources_and_tuning_use_the_same_id_format() {
        let mut mix = Mix::uniform("native");
        mix.weapons = "my-installed-sandbox".into();
        mix.bipeds = "campaign-evolved".into();
        mix.multiplayer_characters = Some("native".into());
        mix.campaign_overrides.weapons = Some("campaign-evolved".into());
        let sandbox = Sandbox::from_mix(&mix).unwrap();
        assert_eq!(sandbox.mix(), mix);
        assert!(sandbox.id().starts_with("mix:"));
        assert_eq!(Sandbox::parse("my-installed-sandbox").unwrap().id(), "my-installed-sandbox");

        mix.hud = "campaign-evolved".into();
        assert!(Sandbox::from_mix(&mix).unwrap_err().contains("Weapons and Players"));
    }

    fn with_bound_sandbox(tag: &str, id: &str) -> (super::super::testing::Temp, App) {
        let (temp, session) = super::super::testing::session(tag);
        let mut app = App::new();
        *app.session = session;
        app.set_data_root(temp.0.clone());
        crate::app::package_doc::new(&temp.0, "arena", "Arena").unwrap();
        crate::app::package_doc::edit_target(&temp.0, Some("arena"), false).unwrap();
        app.packages_changed();
        crate::sandbox_library::save(&mut app, "Bound", id).unwrap();
        crate::sandbox_library::bind(&mut app, "package:arena", Some("Bound")).unwrap();
        (temp, app)
    }

    #[test]
    fn an_explicit_native_setup_wins_over_the_association() {
        let (_temp, mut app) = with_bound_sandbox("associated-sandbox", "halo1");
        assert_eq!(current(&app).sandbox, Sandbox::Halo1);
        set(&mut app, Setup::default()).unwrap();
        assert_eq!(current(&app).sandbox, Sandbox::Native);
        assert!(matches!(app.pairing.requests.last(), Some(Request::SetupChanged(_))));
    }

    #[test]
    fn a_package_preview_uses_its_binding_unless_it_has_explicit_setup() {
        let (_temp, app) = with_bound_sandbox("package-sandbox", "halo3");
        let preview = super::super::launch::PackageMap::new("example")
            .unwrap().with_package_id("arena");
        assert_eq!(preview.setup(&app).unwrap().unwrap().sandbox, Sandbox::Halo3);
        let explicit = preview.with_setup(Setup::default());
        assert_eq!(explicit.setup(&app).unwrap(), Some(Setup::default()));
        assert_eq!(current(&app).sandbox, Sandbox::Halo3);
    }

    #[test]
    fn a_trial_uses_its_own_setup_without_changing_the_association() {
        let (_temp, mut app) = with_bound_sandbox("trial-sandbox", "halo3");
        let before = app.pairing.requests.len();
        let native_mix = "mix:hud=native,weapons=native,vehicles=native,bipeds=native,gameplay=native,campaign=native";
        try_mix(&mut app, native_mix).unwrap();
        assert_eq!(current(&app).sandbox, Sandbox::Halo3);
        assert!(matches!(
            app.pairing.requests.last(),
            Some(Request::TryMix { document, world, setup })
                if Some(document.as_str()) == app.session.map_name()
                    && *world == app.session.world_rev() && setup.sandbox == Sandbox::Native
        ));
        assert!(try_mix(&mut app, "mix:hud=halo1").is_err());
        assert_eq!(app.pairing.requests.len(), before + 1);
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
