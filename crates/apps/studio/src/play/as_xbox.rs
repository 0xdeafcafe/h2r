//! Play with the World's switch on the original Xbox
//! (docs/apps/studio/xbox-export.md, "Play it as the original has it"): the
//! game runs the file an export writes, with what is ours switched off
//! ([`launch::Launch::original`]). It is no live view of the document: no
//! edit, light, sky or water of the open level is sent to it.
use variants::GameType;
use variants::portable;

use super::launch::PackageMap;
use super::pair::Request;
use super::warm::Event as WarmEvent;
use super::{LinkView, Play, camera, setup};
use crate::App;
use crate::app::world::Source;

/// What the level is played as: a game type the original has.
#[derive(Debug, Default, PartialEq, Eq)]
struct Rules {
    /// A person's own variant of one, as a portable file.
    record: Option<String>,
    /// One as it is on the disc (`h2 play --variant`).
    stock: Option<&'static str>,
    /// What the pick beside Play has that the original does not.
    said: Option<String>,
}

/// The name `h2 play --variant` has for a game type of the disc.
fn stock(ty: GameType) -> Option<&'static str> {
    Some(match ty {
        GameType::Slayer => "slayer",
        GameType::Oddball => "oddball",
        GameType::Juggernaut => "juggernaut",
        GameType::King => "king",
        GameType::Ctf => "ctf",
        GameType::Assault => "assault",
        GameType::Territories => "territories",
        GameType::Script | GameType::Other(_) => return None,
    })
}

/// The original's own part of a variant text, picked as `label`: the type a
/// built-in script of ours plays, or the variant with our options off.
fn rules_of(text: &str, label: &str) -> Result<Rules, String> {
    let (mut record, _) = portable::import(text).map_err(|e| e.to_string())?;
    let ty = record.game_type();
    let built_in = |ty: GameType| u8::try_from(ty.engine()).ok().and_then(portable::builtin_prefix);
    if stock(ty).is_some() {
        let mut ours = record.ext();
        if built_in(ty) == Some(ours.script.prefix) {
            // Our script of the type itself: the original's is its own.
            ours.script = Default::default();
        }
        record.set_ext(&Default::default()).map_err(|e| e.to_string())?;
        let said = (ours != Default::default())
            .then(|| format!("Original Xbox: {label} plays without the options that are ick's: {}", ours.summary()));
        return Ok(Rules { record: Some(portable::export(&record)), stock: None, said });
    }
    let prefix = record.ext().script.prefix;
    let stands_for = GameType::ALL.into_iter().find(|ty| built_in(*ty) == Some(prefix));
    Ok(match stands_for.and_then(stock) {
        Some(name) => Rules { stock: Some(name), ..Rules::default() },
        None => Rules {
            stock: Some("slayer"),
            said: Some(format!("The original Xbox has no {label}: the level plays as Slayer")),
            ..Rules::default()
        },
    })
}

impl Rules {
    /// What is picked beside Play. A mission has none.
    fn chosen(app: &App) -> Result<Self, String> {
        if !setup::multiplayer(app) {
            return Ok(Self::default());
        }
        let Some(document) = app.session.map_name() else { return Ok(Self::default()) };
        let mode = app.pairing.modes.launch_mode(document);
        match mode.variant_text()? {
            Some(text) => rules_of(&text, &mode.label()),
            None => Ok(Self::default()),
        }
    }
}

impl Play {
    /// The request, unless it plays the level and the switch is on the
    /// original: then the file is made and played, or the game that plays it
    /// comes to the front.
    pub(super) fn play_as_xbox(&mut self, app: &mut App, r: Request, link: &LinkView) -> Option<Request> {
        if link.game_never || app.plays_as() != crate::app::xbox::PlayAs::Xbox {
            return Some(r);
        }
        let again = matches!(r, Request::StartOwn | Request::Launch(_));
        let plays = matches!(
            r,
            Request::Play | Request::PlayAnswer(..) | Request::WalkHere(_) | Request::Simulate | Request::Mode { play: true, .. }
        );
        if !again && !plays {
            return Some(r);
        }
        if plays && self.original.is_some() && app.xbox_plays_this() {
            app.pairing.view.choose(camera::Mode::Player, None);
            app.frame.world.asked = Source::Game;
            app.game_window.raise();
            if self.paused || self.sim_paused {
                self.resume_request(app);
            }
            return None;
        }
        if let Err(why) = app.play_xbox() {
            app.error(format!("Original Xbox: {why}"));
        }
        None
    }

    /// Starts the game on the made file.
    pub(super) fn start_original(&mut self, app: &mut App, map: PackageMap) -> Result<(), String> {
        app.pairing.hold_next = false;
        app.pairing.start_failure = None;
        let rules = Rules::chosen(app)?;
        let mut launch = self.prepare_launch(app, rules.record.as_deref(), Some(&map))?;
        launch.original = true;
        launch.stock_variant = rules.stock;
        launch.hold = false;
        launch.bots = None;
        if app.xbox_screen() {
            launch.size = Some(crate::app::xbox::SCREEN);
        }
        app.pairing.view.choose(camera::Mode::Player, None);
        app.frame.world.asked = Source::Game;
        self.run_preview(app, launch, Some(map))?;
        self.original = app.session.map_name().map(str::to_owned);
        app.xbox_started();
        if let Some(said) = rules.said {
            app.info(said);
        }
        Ok(())
    }

    /// The preview is over: its game ends, and the World is the level's
    /// again, not stopped.
    pub(super) fn leave_original(&mut self, app: &mut App) {
        self.let_go(app, WarmEvent::Release);
        app.pairing.exited = None;
        app.pairing.start_failure = None;
        app.pairing.restarts = 0;
        Self::back_to_map(app);
    }

    /// Once a frame: the game goes with the level its file is of.
    pub(super) fn follow_original(&mut self, app: &mut App) {
        if self.original.as_deref().is_some_and(|of| app.session.map_name() != Some(of)) {
            app.log_debug("the Xbox preview's engine ended: the open level changed");
            self.let_go(app, WarmEvent::MapSwitch);
        }
    }
}

#[cfg(test)]
mod tests {
    use variants::{GameVariant, ext};

    use super::*;

    #[test]
    fn a_persons_variant_of_a_type_of_the_disc_plays_without_our_options() {
        let mut v = GameVariant::blank(GameType::Ctf);
        v.set_name("Flags").unwrap();
        let plain = rules_of(&portable::export(&v), "Flags").unwrap();
        assert_eq!(plain, Rules { record: Some(portable::export(&v)), stock: None, said: None });
        let mut ours = v.clone();
        ours.set_ext(&ext::Ext { gravity: 50, ..Default::default() }).unwrap();
        let got = rules_of(&portable::export(&ours), "Flags").unwrap();
        assert_eq!(got.record, plain.record);
        assert!(got.said.unwrap().contains("Gravity 50%"));
    }

    #[test]
    fn a_script_of_ours_plays_as_the_type_it_stands_for_or_as_slayer() {
        let script = |prefix| {
            let mut v = GameVariant::blank(GameType::Script);
            let script = ext::Script { mode: ext::Mode::Rules, prefix, options: 0 };
            v.set_ext(&ext::Ext { script, ..Default::default() }).unwrap();
            portable::export(&v)
        };
        let ctf = portable::builtin_prefix(GameType::Ctf.engine() as u8).unwrap();
        assert_eq!(rules_of(&script(ctf), "CTF").unwrap(), Rules { stock: Some("ctf"), ..Rules::default() });
        let other = rules_of(&script([7; 8]), "Superbounce").unwrap();
        assert_eq!(other.stock, Some("slayer"));
        assert!(other.said.unwrap().contains("no Superbounce"));
    }

    /// Play with the switch on the original makes its file, and starts
    /// nothing of this game's.
    #[test]
    fn play_makes_the_file_when_the_switch_is_on_the_original() {
        use crate::app::xbox::PlayAs;
        let t = crate::play::testing::Temp::new("play-as-xbox");
        let mut app = crate::play::testing::editor(&t);
        let mut play = Play::default();
        app.set_plays_as(PlayAs::Xbox).unwrap();
        app.wait_xbox();
        // The invented map's index is not laid out as retail's: no file.
        app.poll_xbox();
        app.pairing.requests = vec![Request::Play];
        play.take_requests(&mut app, std::time::Instant::now());
        assert!(app.xbox.exporting() && play.child.is_none());
        app.wait_xbox();
        app.poll_xbox();
        assert!(app.pairing.requests.is_empty(), "{:?}", app.pairing.requests);
        assert!(!app.xbox_plays());
        // Never starting the game holds for this one too.
        app.pairing.set_game_start(crate::play::pair::GameStart::Never);
        app.pairing.requests = vec![Request::Play];
        play.take_requests(&mut app, std::time::Instant::now());
        assert!(!app.xbox.exporting());
    }

    #[test]
    fn the_game_starts_with_what_is_ours_off() {
        let mut l = crate::play::mode::tests::launch_with(None);
        let ours = l.command();
        l.original = true;
        l.stock_variant = Some("ctf");
        l.size = Some(crate::app::xbox::SCREEN);
        let (_, args, env) = l.command();
        let has = |args: &[String], pair: [&str; 2]| args.windows(2).any(|w| w == pair);
        for set in super::super::launch::ORIGINAL_SETS {
            assert!(has(&args, ["--set", set]), "{set}: {args:?}");
        }
        assert!(has(&args, ["--variant", "ctf"]) && has(&args, ["--editor-size", "640x480"]), "{args:?}");
        assert!(!has(&ours.1, ["--set", "graphics.lighting=retail"]));
        let off = env.iter().find(|(k, _)| k == "H2_FEATURES").expect("the features are off");
        assert!(off.1.ends_with(super::super::launch::ORIGINAL_OFF));
        assert!(!ours.2.iter().any(|(k, _)| k == "H2_FEATURES"));
    }

    #[test]
    fn every_type_of_the_disc_has_its_name() {
        assert!(GameType::ALL.into_iter().all(|ty| stock(ty).is_some()));
    }
}
