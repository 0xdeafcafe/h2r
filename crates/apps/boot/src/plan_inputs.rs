//! What decides a boot's feature plan besides the code: the switches and
//! the host parts a boot has (a settings store, a Live HLE, a film, an
//! agent, a window). The played game writes them into a machine snapshot's
//! build key ([`PlanInputs`]'s `Display`, `snapshot_glue::build_key`), and
//! the sim rig builds its plan from the fixture's copy
//! (`registration::rig_registry`, docs/apps/boot/sim-rig.md), so both map the
//! same feature arena pages.

use std::fmt;

/// A recording session's inputs to the plan: a default recording
/// (`player_features`) or a film the player asked for, and whether a Live
/// service is configured (its telemetry hooks).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Film {
    pub player_features: bool,
    pub live_service: bool,
}

/// The boot's plan inputs. Each flag is the value `run_hosted_with_live`
/// (`lib.rs`) passes the registrations, as `registration::profiles::Case`
/// names them for the plan tests.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlanInputs {
    /// The switches after the profile's defaults (`hooks::Switches::spec`).
    pub switches: String,
    pub settings: bool,
    /// A window's native-size drawing device.
    pub drawing: bool,
    /// XAPI pads and bots.
    pub xapi: bool,
    pub vfs: bool,
    /// Live telemetry transport (not a disabled one).
    pub telemetry: bool,
    /// A level boot or `H2_PERF_FROM=level`.
    pub level: bool,
    pub agent: bool,
    /// A DirectSound device (the agent's looping-sound monitor).
    pub audio: bool,
    pub lockstep: bool,
    pub coop_probe: bool,
    pub theater: bool,
    /// A Live HLE.
    pub live: bool,
    /// A window that takes the lab's requests.
    pub takeover: bool,
    pub light: bool,
    pub replaying: bool,
    pub film: Option<Film>,
}

/// The separator between the switches and the flags in the key's text.
const PLAN: &str = "; plan ";
/// What `build_key` writes after the switches.
const FEATURES: &str = "; features ";

impl PlanInputs {
    fn flags(&self) -> [(&'static str, bool); 18] {
        let film = self.film.unwrap_or_default();
        [
            ("settings", self.settings),
            ("drawing", self.drawing),
            ("xapi", self.xapi),
            ("vfs", self.vfs),
            ("telemetry", self.telemetry),
            ("level", self.level),
            ("agent", self.agent),
            ("audio", self.audio),
            ("lockstep", self.lockstep),
            ("coop_probe", self.coop_probe),
            ("theater", self.theater),
            ("live", self.live),
            ("takeover", self.takeover),
            ("light", self.light),
            ("replaying", self.replaying),
            ("film", self.film.is_some()),
            ("film_player", film.player_features),
            ("film_live", film.live_service),
        ]
    }

    /// The inputs a snapshot's build key records (`switches` of
    /// `snapshot::BuildKey`: `switches <this>; features ...`).
    pub fn from_build_key(key: &str) -> Result<PlanInputs, String> {
        let rest = key
            .strip_prefix("switches ")
            .ok_or_else(|| format!("the build key {key:?} does not start with its switches"))?;
        let rest = rest.split_once(FEATURES).map_or(rest, |(plan, _)| plan);
        let (switches, flags) = rest.split_once(PLAN).ok_or_else(|| {
            "the fixture's build key records no plan inputs: it was saved by an older build; save it again".to_owned()
        })?;
        Self::parse(switches, flags)
    }

    fn parse(switches: &str, flags: &str) -> Result<PlanInputs, String> {
        let mut inputs = PlanInputs { switches: switches.to_owned(), ..Default::default() };
        let mut film = Film::default();
        let mut has_film = false;
        let mut seen = 0;
        for item in flags.split(',').filter(|s| !s.is_empty()) {
            let (name, on) = item.split_once('=').ok_or_else(|| format!("plan input {item:?} is not name=0|1"))?;
            let on = match on {
                "1" => true,
                "0" => false,
                other => return Err(format!("plan input {name}={other}: want 0 or 1")),
            };
            seen += 1;
            match name {
                "settings" => inputs.settings = on,
                "drawing" => inputs.drawing = on,
                "xapi" => inputs.xapi = on,
                "vfs" => inputs.vfs = on,
                "telemetry" => inputs.telemetry = on,
                "level" => inputs.level = on,
                "agent" => inputs.agent = on,
                "audio" => inputs.audio = on,
                "lockstep" => inputs.lockstep = on,
                "coop_probe" => inputs.coop_probe = on,
                "theater" => inputs.theater = on,
                "live" => inputs.live = on,
                "takeover" => inputs.takeover = on,
                "light" => inputs.light = on,
                "replaying" => inputs.replaying = on,
                "film" => has_film = on,
                "film_player" => film.player_features = on,
                "film_live" => film.live_service = on,
                other => return Err(format!("unknown plan input {other:?}")),
            }
        }
        if seen != inputs.flags().len() {
            return Err(format!("the plan inputs {flags:?} are not all {} flags", inputs.flags().len()));
        }
        inputs.film = has_film.then_some(film);
        Ok(inputs)
    }
}

impl fmt::Display for PlanInputs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{PLAN}", self.switches)?;
        for (i, (name, on)) in self.flags().iter().enumerate() {
            write!(f, "{}{name}={}", if i == 0 { "" } else { "," }, u8::from(*on))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game() -> PlanInputs {
        PlanInputs {
            switches: "a=on,impl.sim=off".into(),
            settings: true,
            drawing: true,
            xapi: true,
            vfs: true,
            level: true,
            agent: true,
            audio: true,
            theater: true,
            takeover: true,
            film: Some(Film { player_features: true, live_service: false }),
            ..Default::default()
        }
    }

    /// The text boot writes into the build key is the text the rig reads
    /// back: the same inputs, whatever follows them in the key.
    #[test]
    fn the_rig_reads_back_what_the_game_recorded() {
        for inputs in [game(), PlanInputs::default(), PlanInputs { light: true, ..game() }] {
            let key = format!("switches {inputs}; features lockstep,sim-native; host guest,kernel,features");
            assert_eq!(PlanInputs::from_build_key(&key).unwrap(), inputs, "{key}");
        }
    }

    #[test]
    fn a_key_without_plan_inputs_names_the_fix() {
        let err = PlanInputs::from_build_key("switches a=on; features x; host guest").unwrap_err();
        assert!(err.contains("save it again"), "{err}");
        assert!(PlanInputs::from_build_key("a=on").is_err());
    }

    #[test]
    fn a_missing_or_unknown_flag_is_refused() {
        assert!(PlanInputs::from_build_key("switches ; plan settings=1").is_err());
        let all = game().to_string().replace("vfs=1", "vfz=1");
        assert!(PlanInputs::from_build_key(&format!("switches {all}")).is_err());
    }
}
