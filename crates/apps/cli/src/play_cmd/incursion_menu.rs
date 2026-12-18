//! Carry only the lobby's supported options into an Incursion round.
//! The menu's rules script selects the mode. The game runs the native
//! Incursion variant with its own teams, unlimited lives and no end timer.
use anyhow::{Context, Result, ensure};
use std::fmt::Write;
#[cfg(unix)]
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use variants::{GameVariant, SettingId};

const QUICK: [&str; 3] = ["respawn_time", "starting_weapon", "shields"];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Choice {
    pub(super) options: u32,
    quick: [i32; 3],
    day_night: bool,
}

impl Choice {
    fn validate(self) -> Result<Self> {
        // Objective has four choices, exit has three. Reject reserved bits
        // before any decoder can silently map them onto a default.
        ensure!(self.options < 12, "Invalid Incursion route options");
        for (name, value) in QUICK.into_iter().zip(self.quick) {
            let (_, row) = rules::settings::named(name).context("Missing Incursion setting")?;
            let (lo, hi) = row.kind.range();
            ensure!(
                (lo..=hi).contains(&value),
                "Invalid Incursion setting {name}"
            );
        }
        Ok(self)
    }

    fn setting(name: &str) -> Result<SettingId> {
        rules::settings::named(name)
            .and_then(|(_, row)| row.setting(2))
            .map(SettingId)
            .context("Missing Incursion lobby setting")
    }

    #[cfg(unix)]
    fn selected(bytes: &[u8]) -> Result<Self> {
        let variant = GameVariant::from_bytes(bytes)?;
        let ext = variant.ext();
        let ir = rules::compile(rules::builtin::INCURSION)?;
        ensure!(
            ext.script.mode == variants::ext::Mode::Rules && ext.script.prefix == ir.id().0[..8],
            "Expected the built-in Incursion mode"
        );
        // Saved copies retain their own name and the loader's header.
        // Only compare the effective extension, never unrelated header bytes.
        let baseline = variants::portable::record_for(&ir, &[])?;
        if let Some(offered) = boot::community_variants::last_offered() {
            Self::check_extra_settings(&variant, &baseline, offered.keys().copied())?;
        }
        let mut expected = baseline.ext();
        expected.script.options = ext.script.options;
        expected.day_night = ext.day_night;
        ensure!(
            ext == expected,
            "This copy changes extra settings. Use Incursion's Quick Options."
        );
        let mut quick = [0; 3];
        for (name, value) in QUICK.into_iter().zip(&mut quick) {
            *value = variant
                .get(Self::setting(name)?)
                .context("Missing Incursion quick option")?;
        }
        Self {
            options: ext.script.options,
            quick,
            day_night: ext.day_night,
        }
        .validate()
    }

    // The guest only fills the rows the editor actually offers. Compare
    // those rows using the same ownership rule as game_variants::inject.
    #[cfg(unix)]
    fn check_extra_settings(
        variant: &GameVariant,
        baseline: &GameVariant,
        offered: impl Iterator<Item = u32>,
    ) -> Result<()> {
        let [a, b, c] = QUICK.map(Self::setting);
        let quick = [a?, b?, c?];
        for id in offered.map(SettingId) {
            if !quick.contains(&id) && variants::schema::applies(id, baseline.game_type()) {
                ensure!(
                    variant.get(id) == baseline.get(id),
                    "This copy changes extra settings. Use Incursion's Quick Options."
                );
            }
        }
        Ok(())
    }

    pub(super) fn parse(text: &str) -> Result<Self> {
        let (options, quick, day_night) =
            serde_json::from_str(text).context("Invalid Incursion menu options")?;
        Self {
            options,
            quick,
            day_night,
        }
        .validate()
    }

    pub(super) fn apply(self, text: &str) -> Result<String> {
        let mut bundle = variants::portable::read(text)?;
        let checked = bundle.check()?;
        let ir = rules::compile(rules::builtin::INCURSION)?;
        ensure!(
            checked.script.map(|(blob, _)| blob) == Some(ir.encode()),
            "Expected the built-in Incursion mode"
        );
        let mut game = checked.variant;
        for (name, value) in QUICK.into_iter().zip(self.quick) {
            game.set(Self::setting(name)?, value)?;
        }
        let mut ext = game.ext();
        ext.script.options = self.options;
        ext.day_night = self.day_night;
        game.set_ext(&ext)?;
        // A v1 export would drop the script. Reattaching the script would
        // reset the lobby's day/night choice to the authored default.
        bundle.record_hex.clear();
        for byte in game.bytes() {
            write!(bundle.record_hex, "{byte:02x}")?;
        }
        bundle.check()?;
        Ok(bundle.canonical())
    }
}

#[cfg(unix)]
pub(super) fn blocked(editor: bool, lab: bool, external_map: bool) -> Option<&'static str> {
    if editor {
        Some("This is an Ick playtest. Open the game with h2 play for Incursion.")
    } else if lab {
        Some("Lab controls this session. Open the game locally with h2 play for Incursion.")
    } else if external_map {
        Some("A map override is active. Run h2 play with H2_MAP_DIR unset.")
    } else {
        None
    }
}

// Selection queues one check. Only another explicit Start can retry a
// failed check. The guest thread never waits for a process or an RPC.
#[cfg(unix)]
enum Preflight<T> {
    Idle,
    Waiting(mpsc::Receiver<Result<T, String>>),
    Failed(String),
    Ready(T),
}

#[cfg(unix)]
impl<T: Send + 'static> Preflight<T> {
    fn check(
        &mut self,
        retry: bool,
        probe: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) -> Result<bool, String> {
        match self {
            Self::Ready(_) => return Ok(true),
            Self::Failed(why) if !retry => return Err(why.clone()),
            Self::Idle | Self::Failed(_) => {}
            Self::Waiting(rx) => match rx.try_recv() {
                Ok(Ok(prepared)) => {
                    *self = Self::Ready(prepared);
                    return Ok(true);
                }
                Err(mpsc::TryRecvError::Empty) => return Ok(false),
                result => {
                    let why = match result {
                        Ok(Err(why)) => why,
                        _ => "Incursion preparation interrupted. Press Start to retry.".into(),
                    };
                    *self = Self::Failed(why.clone());
                    if !retry {
                        return Err(why);
                    }
                }
            },
        }
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("incursion-preflight".into())
            .spawn(move || {
                let _ = tx.send(probe());
            })
            .map_err(|e| format!("Cannot check Ick: {e}"))?;
        *self = Self::Waiting(rx);
        Ok(false)
    }
}

#[cfg(unix)]
use super::incursion::Companion;

#[cfg(unix)]
enum Round {
    Preparing(Preflight<Box<boot::level_boot::Request>>),
    Armed(u32),
    Playing(Companion),
    Draining(Companion),
}

#[cfg(unix)]
impl Round {
    fn idle() -> Self {
        Self::Preparing(Preflight::Idle)
    }

    fn arm(&mut self, choice: Choice) -> Result<boot::level_boot::Request> {
        let Self::Preparing(Preflight::Ready(base)) = self else {
            anyhow::bail!("Incursion is not ready to start.");
        };
        let mut request = base.as_ref().clone();
        request.set_variant(&choice.apply(&crate::starter_serve::incursion_variant()?)?)?;
        *self = Self::Armed(choice.options);
        Ok(request)
    }

    fn end(&mut self) {
        match std::mem::replace(self, Self::idle()) {
            Self::Playing(child) | Self::Draining(child) => {
                child.stop_round();
                *self = Self::Draining(child);
            }
            Self::Preparing(_) | Self::Armed(_) => {}
        }
    }
}

#[cfg(unix)]
#[derive(Clone)]
pub(super) struct Menu {
    round: Arc<Mutex<Round>>,
    pub(super) network: Arc<OnceLock<boot::game_code::Restart>>,
}

#[cfg(unix)]
impl Menu {
    fn lock(&self) -> std::sync::MutexGuard<'_, Round> {
        self.round.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn game_returned(&self, outcome: &str) {
        if let Round::Playing(child) = &*self.lock() {
            child.on_game_return()(outcome);
        }
    }

    // The guest has stopped serving RPCs. Join outside its tick loop.
    pub(super) fn finish(&self) -> Result<()> {
        let round = std::mem::replace(&mut *self.lock(), Round::idle());
        match round {
            Round::Playing(child) | Round::Draining(child) => child.finish(),
            _ => Ok(()),
        }
    }
}

#[cfg(unix)]
#[derive(Default)]
pub(super) struct Replay(Vec<std::ffi::OsString>);

#[cfg(unix)]
impl Replay {
    /// Called once per option with exactly the arguments consumed by play.
    /// Live arguments are handled separately and never enter this list.
    pub(super) fn keep(&mut self, parsed: &[String]) {
        if matches!(
            parsed[0].as_str(),
            "--level"
                | "--difficulty"
                | "--game-variant"
                | "--variant"
                | "--time-limit"
                | "--endless"
                | "--film"
                | "--input-timeline"
                | "--incursion-lobby"
                | "--seed"
                | "--incursion-force"
                | "--lab-companion"
        ) {
            return;
        }
        self.0.extend(parsed.iter().map(std::ffi::OsString::from));
    }

    fn args(&self, choice: Choice) -> Vec<std::ffi::OsString> {
        let mut args = vec!["play".into()];
        args.extend_from_slice(&self.0);
        args.extend(
            ["--offline", "--level", "incursion", "--incursion-lobby"]
                .map(std::ffi::OsString::from),
        );
        args.push(
            serde_json::json!([choice.options, choice.quick, choice.day_night])
                .to_string()
                .into(),
        );
        args
    }

    pub(super) fn install(
        self,
        closer: app::Closer,
        banner: app::Banner,
        disc: std::path::PathBuf,
        data: std::path::PathBuf,
    ) -> Menu {
        let menu = Menu {
            round: Arc::new(Mutex::new(Round::idle())),
            network: Arc::new(OnceLock::new()),
        };
        let state = menu.clone();
        let round_data = data.clone();
        boot::incursion_menu::install_preflight(move |retry| {
            let (disc, data) = (disc.clone(), data.clone());
            let mut round = state.lock();
            if let Round::Draining(child) = &*round {
                if !child.finished() {
                    return Ok(false);
                }
                // The worker has already reported any cleanup error.
                *round = Round::idle();
            }
            let Round::Preparing(check) = &mut *round else {
                return Ok(false);
            };
            check.check(retry, move || {
                Companion::preflight(&data).map_err(|error| {
                    eprintln!("play: Incursion preflight: {error:#}");
                    "Check that h2 and Ick are installed together and match. Press Start to retry.".to_owned()
                })?;
                // Keep the original window and lobby while the disc is read.
                let request = crate::starter_serve::ensure(crate::starter_serve::INCURSION, &disc, &data)
                    .and_then(|served| {
                        crate::starter_serve::native::prepare(&data, &data)?;
                        boot::level_boot::resolve(&disc, &served.level, Default::default())
                    })
                    .map_err(|error| {
                        eprintln!("play: Incursion map preparation: {error:#}");
                        "Cannot prepare Incursion. Check the disc and installed tags. Press Start to retry.".to_owned()
                    })?;
                boot::incursion_menu::prepare_map()?;
                Ok(Box::new(request))
            })
        });
        let state = menu.clone();
        boot::incursion_menu::install_launch(move |record| {
            let choice = Choice::selected(&record).map_err(|error| error.to_string())?;
            state.lock().arm(choice).map_err(|error| error.to_string())
        });
        let state = menu.clone();
        boot::incursion_menu::install_started(move || {
            let mut round = state.lock();
            let Round::Armed(options) = *round else {
                return Err("Incursion launch was cancelled.".into());
            };
            let child = Companion::attach(&round_data, banner.clone(), options)
                .map_err(|error| error.to_string())?;
            *round = Round::Playing(child);
            Ok(())
        });
        let state = menu.clone();
        boot::incursion_menu::install_finish(move || state.lock().end());
        // A network lobby cannot run a local Director under remote authority.
        let target = menu.network.clone();
        boot::incursion_menu::install_network_launch(move |record| {
            let choice = Choice::selected(&record).map_err(|error| error.to_string())?;
            let restart = super::restart_in_place_with(self.args(choice), true)
                .ok_or("Cannot find h2 for the Incursion restart.")?;
            target
                .set(restart)
                .map_err(|_| "Incursion is already starting.".to_owned())?;
            closer.close();
            Ok(())
        });
        menu
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn desktop_play_can_launch_unless_an_external_owner_controls_it() {
        assert_eq!(blocked(false, false, false), None);
        assert!(blocked(true, false, false).unwrap().contains("Ick"));
        assert!(blocked(false, true, false).unwrap().contains("Lab"));
        assert!(blocked(false, false, true).unwrap().contains("H2_MAP_DIR"));
    }

    fn menu_record() -> GameVariant {
        let ir = rules::compile(rules::builtin::INCURSION).unwrap();
        variants::portable::record_for(&ir, &[]).unwrap()
    }

    fn base_request() -> boot::level_boot::Request {
        boot::level_boot::Request {
            name: "coagulation".into(),
            scenario: r"scenarios\multi\halo\coagulation\coagulation".into(),
            campaign: u32::MAX,
            map: 0,
            difficulty: Default::default(),
            kind: boot::level_boot::Kind::Multiplayer,
            variant: None,
            options: None,
        }
    }

    #[test]
    fn a_local_round_consumes_its_preparation_and_cannot_reuse_old_options() {
        let mut round = Round::idle();
        let mut choice = Choice::selected(menu_record().bytes()).unwrap();
        for (bits, seconds) in [(3, 5), (10, 9)] {
            choice.options = bits;
            choice.quick[0] = seconds;
            assert!(round.arm(choice).is_err());
            round = Round::Preparing(Preflight::Ready(Box::new(base_request())));
            let request = round.arm(choice).unwrap();
            assert_eq!(request.game(), "Incursion");
            let boot = request.variant.unwrap();
            let played = GameVariant::from_bytes(boot.record_bytes()).unwrap();
            assert_eq!(
                played.get(Choice::setting("respawn_time").unwrap()),
                Some(seconds)
            );
            assert_eq!(played.ext().script.options, bits);
            assert!(matches!(round, Round::Armed(value) if value == bits));
            assert!(round.arm(choice).is_err());
            round.end();
            assert!(matches!(round, Round::Preparing(Preflight::Idle)));
        }
    }

    #[test]
    fn replay_keeps_display_and_paths_without_reusing_a_previous_round() {
        let mut replay = Replay::default();
        for parsed in [
            &["/game disc/halo2.iso"][..],
            &["--data", "my saves"],
            &["--out", "my image"],
            &["--title", "--level"],
            &["--level", "coagulation"],
            &["--set", "video.test=true"],
            &["--no-import"],
            &["--variant", "slayer"],
            &["--film", "previous.h2film"],
            &["--endless"],
            &["--input-timeline", "old.toml"],
        ] {
            replay.keep(&parsed.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        }
        let choice = Choice::selected(menu_record().bytes()).unwrap();
        let args = replay.args(choice);
        let expected = [
            "play",
            "/game disc/halo2.iso",
            "--data",
            "my saves",
            "--out",
            "my image",
            "--title",
            "--level",
            "--set",
            "video.test=true",
            "--no-import",
            "--offline",
            "--level",
            "incursion",
            "--incursion-lobby",
        ];
        assert_eq!(&args[..args.len() - 1], expected.map(OsStr::new));
        assert_eq!(
            Choice::parse(args.last().unwrap().to_str().unwrap()).unwrap(),
            choice
        );
    }

    #[test]
    fn all_route_choices_and_quick_settings_reach_the_private_game() {
        let mut menu = menu_record();
        let base = crate::starter_serve::incursion_variant().unwrap();
        let ir = rules::compile(rules::builtin::INCURSION).unwrap();
        for bits in 0..12 {
            let mut ext = menu.ext();
            ext.script.options = bits;
            ext.day_night = bits % 2 == 1;
            menu.set_ext(&ext).unwrap();
            let quick = [9, 3, 1];
            for (name, value) in QUICK.into_iter().zip(quick) {
                menu.set(Choice::setting(name).unwrap(), value).unwrap();
            }
            let chosen = Choice::selected(menu.bytes()).unwrap();
            let args = Replay::default().args(chosen);
            let restored = Choice::parse(args.last().unwrap().to_str().unwrap()).unwrap();
            assert_eq!(restored.options, bits);
            let text = restored.apply(&base).unwrap();
            let mut request = base_request();
            request.set_variant(&text).unwrap();
            assert_eq!(request.game(), "Incursion");
            let boot = request.variant.unwrap();
            assert_eq!(boot.script, Some(ir.encode()));
            let played = GameVariant::from_bytes(boot.record_bytes()).unwrap();
            assert!(played.team_play());
            assert_eq!(played.ext().day_night, ext.day_night);
            assert_eq!(played.ext().script, ext.script);
            for (id, value) in [(17, 9), (89, 3), (19, 1), (24, 0), (16, 0), (2, 0), (10, 0)] {
                assert_eq!(played.get(SettingId(id)), Some(value), "{id}");
            }
        }
    }

    #[test]
    fn preflight_never_restarts_a_pending_or_successful_check() {
        let (tx, rx) = mpsc::channel();
        let mut state = Preflight::<()>::Waiting(rx);
        assert!(!state.check(false, || panic!("still pending")).unwrap());
        tx.send(Ok(())).unwrap();
        assert!(state.check(false, || panic!("already verified")).unwrap());
        assert!(state.check(true, || panic!("cached success")).unwrap());
    }

    #[test]
    fn a_failed_check_can_retry_when_start_is_pressed() {
        let (tx, rx) = mpsc::channel();
        tx.send(Err("first attempt failed".into())).unwrap();
        let mut state = Preflight::<()>::Waiting(rx);
        let (done, ran) = mpsc::channel();
        for _ in 0..2 {
            assert_eq!(
                state
                    .check(false, || panic!("automatic retry"))
                    .unwrap_err(),
                "first attempt failed"
            );
        }
        let ready = state
            .check(true, move || {
                done.send(()).unwrap();
                Ok(())
            })
            .unwrap();
        assert!(!ready);
        ran.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
    }

    #[test]
    fn a_saved_name_is_allowed_but_extra_gravity_is_not_silently_removed() {
        let mut saved = menu_record();
        saved.set_name("My expedition").unwrap();
        saved.set_builtin_flag(false);
        Choice::selected(saved.bytes()).unwrap();
        let mut ext = saved.ext();
        ext.gravity = 50;
        saved.set_ext(&ext).unwrap();
        assert!(Choice::selected(saved.bytes()).is_err());
    }

    #[test]
    fn only_extra_edits_to_offered_settings_are_rejected() {
        let base = menu_record();
        let mut saved = base.clone();
        saved.set_name("Field trip").unwrap();
        saved.set(SettingId(17), 9).unwrap();
        saved.set(SettingId(16), 5).unwrap();
        Choice::check_extra_settings(&saved, &base, [17, 19, 89].into_iter()).unwrap();
        assert!(Choice::check_extra_settings(&saved, &base, [16, 17, 19, 89].into_iter()).is_err());
    }

    #[test]
    fn invalid_options_and_unrelated_rules_cannot_start_incursion() {
        let choice = Choice::selected(menu_record().bytes()).unwrap();
        let stock = variants::portable::export(&crate::starter_serve::variant().unwrap());
        assert!(choice.apply(&stock).is_err());
        for text in [
            "[12,[1,2,1],false]",
            "[16,[1,2,1],false]",
            "[3,[0,0,9],false]",
            "[0,[1],false]",
        ] {
            assert!(Choice::parse(text).is_err(), "{text}");
        }
        let mut v = menu_record();
        let mut ext = v.ext();
        ext.script.prefix[0] ^= 1;
        v.set_ext(&ext).unwrap();
        assert!(Choice::selected(v.bytes()).is_err());
    }
}
