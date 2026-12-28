//! What a press of Play does (docs/apps/studio/frame.md, "The Play button"):
//! the way that was picked for the level, and how it stands where Play goes.
//! The toolbar, the status bar, F5 and `shell.menus` read the one [`Bar`],
//! so none of them says another thing than the button.

use std::cell::Cell;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::App;
use super::device_hub::told;
use super::kept::Kept;
use super::xbox::PlayAs;
use crate::devices::{Device, Kind, Play, Reach, Run};
use crate::play::pair::Request;
use crate::play::setup;

/// A way to play the level that is open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Way {
    /// In the level, where the camera is.
    #[default]
    Walk,
    /// A game of the type beside it; a mission from its start.
    Round,
    /// The same, seen from the camera, while the bots play.
    Watch,
    Forge,
}

impl Way {
    pub(crate) const ALL: [Self; 4] = [Self::Walk, Self::Round, Self::Watch, Self::Forge];

    /// Its name in the agent API and in its row's id.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Walk => "walk",
            Self::Round => "round",
            Self::Watch => "watch",
            Self::Forge => "forge",
        }
    }

    pub(crate) fn of_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|way| way.id() == id)
    }

    /// `mission`: the level is one of the campaign.
    pub(crate) fn words(self, mission: bool) -> &'static str {
        match self {
            Self::Walk => "Walk here",
            Self::Round if mission => "Play the mission",
            Self::Round => "Play a round",
            Self::Watch => "Watch the bots",
            Self::Forge => "Forge",
        }
    }

    pub(crate) fn does(self, mission: bool) -> &'static str {
        match self {
            Self::Walk => "Puts you in the level where the camera is",
            Self::Round if mission => "Starts the mission from its beginning",
            Self::Round => "Starts a round of the game type beside it",
            Self::Watch => "Starts a round the bots play, and leaves you the free camera",
            Self::Forge => "Starts the level in Forge, with the map variant that is open",
        }
    }

    /// It is played as a game type, which has a box beside Play.
    pub(crate) fn takes_type(self, mission: bool) -> bool {
        !mission && matches!(self, Self::Round | Self::Watch)
    }

    /// Why it can't be played on a device.
    pub(crate) fn here_only(self) -> Option<&'static str> {
        match self {
            Self::Walk | Self::Round => None,
            Self::Watch => Some("The bots are watched on this computer only. Pick it beside Play"),
            Self::Forge => Some("Forge starts on this computer only. Pick it beside Play"),
        }
    }
}

/// A menu of the Play bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Menu {
    Ways,
    Places,
}

impl Menu {
    /// The item `shell.menu` opens it by.
    pub(crate) fn of_id(id: &str) -> Option<Self> {
        match id {
            "play-ways" => Some(Self::Ways),
            "play-where" => Some(Self::Places),
            _ => None,
        }
    }
}

pub struct PlayBar {
    /// By the level's name.
    ways: Kept<BTreeMap<String, Way>>,
    /// The menu an agent asked for, for the next frame.
    pub(crate) opens: Option<Menu>,
    /// The game is paused where Play goes, so a press lets it go on. The
    /// toolbar sets it with each frame.
    pub(crate) resumes: bool,
    /// Whether the open level is a mission, and the level that was read for.
    mission: Cell<Option<(u64, bool)>>,
}

impl Default for PlayBar {
    fn default() -> Self {
        Self { ways: Kept::named("play-ways.json"), opens: None, resumes: false, mission: Cell::new(None) }
    }
}

impl PlayBar {
    /// Whether `menu` was asked for, once.
    pub(crate) fn asked(&mut self, menu: Menu) -> bool {
        self.opens.take_if(|asked| *asked == menu).is_some()
    }
}

/// What a press asked for, while it is on its way.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Coming {
    /// How much of it is done, where that is known.
    pub(crate) share: Option<f32>,
    /// Seconds left, where every part was timed before.
    pub(crate) left_s: Option<f32>,
    /// The status bar's words.
    pub(crate) line: String,
}

impl Coming {
    pub(crate) fn percent(&self) -> Option<u32> {
        self.share.map(percent)
    }
}

/// The Play bar in words.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Bar {
    /// The button's.
    pub(crate) words: &'static str,
    /// Where Play goes.
    pub(crate) place: String,
    pub(crate) coming: Option<Coming>,
    /// The game type has its box.
    pub(crate) takes_type: bool,
}

impl Bar {
    /// The place's box: `Living room, 43%`.
    pub(crate) fn field(&self) -> String {
        match self.coming.as_ref().and_then(Coming::percent) {
            Some(percent) => format!("{}, {percent}%", self.place),
            None => self.place.clone(),
        }
    }
}

/// A share as a whole percentage.
fn percent(share: f32) -> u32 {
    (share.clamp(0.0, 1.0) * 100.0).round() as u32
}

/// What is sent to a device, and what comes of it.
fn sent(name: &str, run: &Run, walks: bool) -> Coming {
    let share = told::share(run);
    let left_s = run.left_s();
    if run.stopping {
        return Coming { share: Some(share), left_s: None, line: format!("Stopping what was on its way to {name}.") };
    }
    let left = left_s.map(|s| format!(" {}.", told::left(s))).unwrap_or_default();
    let then = if walks { "You walk here" } else { "The game starts" };
    let line = format!("Getting {name} ready, {}%.{left} {then} as soon as it is done. Shift F5 cancels.", percent(share));
    Coming { share: Some(share), left_s, line }
}

/// How a device stands, in its row.
pub(crate) fn state(app: &App, device: &Device) -> String {
    let hub = &app.devices;
    if let Some(run) = hub.under_way(&device.id) {
        return format!("{}%", percent(told::share(run)));
    }
    if hub.board.live(&device.id).is_some() {
        return "Running".to_owned();
    }
    match device.reach {
        Reach::Untrusted => "Not set up".to_owned(),
        Reach::Away(_) => "Not here".to_owned(),
        _ if hub.unlinked(&device.id) => "Not linked".to_owned(),
        Reach::Usb | Reach::Network => "Ready".to_owned(),
        Reach::Asleep | Reach::Locked => told::reach(device.reach),
    }
}

pub(crate) fn setup_words(mode: &str, bots: u8) -> String {
    match bots {
        0 => mode.to_owned(),
        1 => format!("{mode}, 1 bot"),
        n => format!("{mode}, {n} bots"),
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The way Play plays the level that is open.
    pub(crate) fn play_way(&self) -> Way {
        let Some(level) = self.session.map_name() else { return Way::default() };
        self.play_bar.ways.now().get(&level.to_lowercase()).copied().unwrap_or_default()
    }

    /// Play plays this level this way from now on.
    pub(crate) fn set_play_way(&mut self, way: Way) -> Result<(), String> {
        let level = self.session.map_name().ok_or("Open a level first")?.to_lowercase();
        self.play_bar.ways.change(|ways| ways.insert(level, way)).map(drop).map_err(|e| format!("It is not kept: {e}"))
    }

    /// The level that is open is a mission of the campaign.
    pub(crate) fn on_a_mission(&self) -> bool {
        let level = self.session.world_rev();
        if let Some((seen, mission)) = self.play_bar.mission.get()
            && seen == level
        {
            return mission;
        }
        let mission = self.session.map_name().is_some() && !setup::multiplayer(self);
        self.play_bar.mission.set(Some((level, mission)));
        mission
    }

    /// The words of the button: what a press of it does.
    fn play_words(&self) -> &'static str {
        if self.play_bar.resumes {
            return "Resume";
        }
        let words = self.play_way().words(self.on_a_mission());
        let Some(device) = self.devices.goes().device.as_deref() else { return words };
        match self.what_plays(device) {
            Play::Front => words,
            Play::Game => "Start the game",
            Play::Tag(_) => "Show it there",
        }
    }

    /// Where Play goes, in a few words.
    pub(crate) fn play_place(&self) -> String {
        match self.devices.target_name() {
            Some(name) => name.to_owned(),
            None if self.plays_as() == PlayAs::Xbox => self.plays_as().label().to_owned(),
            None => told::here(),
        }
    }

    /// What a press of Play asked for and is not there yet.
    fn play_coming(&self) -> Option<Coming> {
        if let Some(id) = self.devices.goes().device.as_deref() {
            let run = self.devices.under_way(id)?;
            let walks = self.devices.walk.as_ref().is_some_and(|walk| walk.device == id);
            return Some(sent(&self.play_place(), run, walks));
        }
        let plain = |line| Some(Coming { share: None, left_s: None, line });
        if let Some(build) = self.pairing.package_build.as_ref().filter(|build| build.asked) {
            return plain(format!("{}. The game starts as soon as it is done. Shift F5 cancels.", build.line()));
        }
        let (_, due) = self.pairing.play_due.as_ref()?;
        match due {
            Request::WalkHere(_) => plain("Getting the level ready. You walk here as soon as it is done. Shift F5 cancels.".to_owned()),
            Request::Play => plain("Getting the level ready. The game starts as soon as it is done. Shift F5 cancels.".to_owned()),
            _ => None,
        }
    }

    pub(crate) fn play_bar(&self) -> Bar {
        let mission = self.on_a_mission();
        Bar {
            words: self.play_words(),
            place: self.play_place(),
            coming: self.play_coming(),
            takes_type: self.session.map_name().is_some() && self.play_way().takes_type(mission),
        }
    }

    /// The Play bar for an agent, as `shell.menus` answers it.
    pub(crate) fn play_bar_json(&self) -> Value {
        let (bar, now, mission) = (self.play_bar(), self.play_way(), self.on_a_mission());
        let goes = self.devices.goes().device.as_deref();
        let ways = Way::ALL.map(|way| json!({"id": way.id(), "words": way.words(mission), "chosen": way == now}));
        let mut places = vec![json!({"id": "here", "name": told::here(), "state": null, "chosen": goes.is_none()})];
        places.extend(self.devices.board.devices.iter().map(|device| {
            json!({"id": device.id, "name": device.name, "state": state(self, device), "chosen": goes == Some(device.id.as_str())})
        }));
        let game_type = self.session.map_name().filter(|_| bar.takes_type).map(|level| {
            setup_words(&self.pairing.modes.launch_mode(level).label(), self.pairing.bots.map_or(0, |bots| bots.count))
        });
        json!({
            "words": bar.words,
            "place": bar.field(),
            "game_type": game_type,
            "coming": bar.coming.as_ref().map(|coming| json!({"percent": coming.percent(), "left_s": coming.left_s, "line": coming.line})),
            "ways": ways,
            "places": places,
        })
    }

    /// Whether a device takes the open level at all: an Xbox takes the game
    /// as a whole.
    pub(crate) fn takes_levels(&self) -> bool {
        self.devices.target().is_none_or(|device| device.kind != Kind::Xbox)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::device_hub::stand_in;
    use crate::devices::{Board, Stands};
    use crate::play::testing::Temp;

    fn with(board: Board) -> App {
        let mut app = App::new();
        stand_in::give(&mut app, board);
        app
    }

    fn on_a_level(name: &str) -> (Temp, App) {
        let t = Temp::new(name);
        let app = crate::play::testing::editor(&t);
        (t, app)
    }

    #[test]
    fn the_buttons_words_follow_the_way_that_is_picked() {
        let (_t, mut app) = on_a_level("play-way-words");
        assert_eq!(app.play_bar().words, "Walk here", "nothing was picked yet");
        for way in Way::ALL {
            app.set_play_way(way).unwrap();
            let bar = app.play_bar();
            assert_eq!(bar.words, way.words(app.on_a_mission()));
            assert_eq!(bar.takes_type, way.takes_type(app.on_a_mission()));
            assert_eq!(bar.coming, None);
        }
        assert_eq!(Way::Round.words(true), "Play the mission");
        assert!(!Way::Round.takes_type(true) && Way::Round.takes_type(false) && !Way::Walk.takes_type(false));
    }

    #[test]
    fn the_way_is_remembered_for_each_level() {
        let (_t, mut app) = on_a_level("play-way-kept");
        app.set_play_way(Way::Forge).unwrap();
        app.play_bar.ways.change(|ways| ways.insert("elsewhere".into(), Way::Watch)).unwrap();
        assert_eq!(app.play_way(), Way::Forge);
        let kept = serde_json::to_string(app.play_bar.ways.now()).unwrap();
        assert!(kept.contains(r#""elsewhere":"watch""#), "{kept}");
        assert_eq!(serde_json::from_str::<BTreeMap<String, Way>>(&kept).unwrap(), *app.play_bar.ways.now());
        assert!(App::new().set_play_way(Way::Forge).is_err(), "with no level there is nothing to keep it for");
    }

    /// What is on its way has its percentage in the box; the time left is
    /// said only where every part was timed before.
    #[test]
    fn a_device_being_got_ready_says_how_far_it_is() {
        let mut app = with(Board { runs: vec![stand_in::run("tv")], ..stand_in::board() });
        app.play_on(Some("tv")).unwrap();
        let bar = app.play_bar();
        assert_eq!(bar.field(), "Living Room, 55%");
        let coming = bar.coming.unwrap();
        assert_eq!(coming.line, "Getting Living Room ready, 55%. About 1 min left. The game starts as soon as it is done. Shift F5 cancels.");

        app.devices.board.runs[0].steps[4].last_s = None;
        let coming = app.play_bar().coming.unwrap();
        assert_eq!(coming.left_s, None);
        assert!(!coming.line.contains("left"), "{}", coming.line);

        app.devices.board.runs[0].steps[3].stands = Stands::Waits;
        assert_eq!(app.play_bar().field(), "Living Room, 50%");
        app.devices.board.runs[0].stopping = true;
        assert!(app.play_bar().coming.unwrap().line.starts_with("Stopping"));
        app.devices.board.runs.clear();
        assert_eq!((app.play_bar().field().as_str(), app.play_bar().coming), ("Living Room", None));
    }

    #[test]
    fn a_devices_row_says_how_it_stands() {
        let app = with(Board { unlinked: vec!["phone".into()], live: vec![stand_in::live("quest", stand_in::LIVE)], runs: vec![stand_in::run("pad")], ..stand_in::board() });
        let says: Vec<_> = app.devices.board.devices.iter().map(|device| (device.id.as_str(), state(&app, device))).collect();
        let says: Vec<_> = says.iter().map(|(id, words)| (*id, words.as_str())).collect();
        assert_eq!(says, [("tv", "Ready"), ("phone", "Not linked"), ("pad", "55%"), ("quest", "Running"), ("quest-2", "Asleep"), ("xbox", "Not here")]);
    }

    #[test]
    fn an_agent_reads_the_bar_as_it_is() {
        let mut app = with(stand_in::board());
        app.play_on(Some("quest")).unwrap();
        let bar = app.play_bar_json();
        assert_eq!((bar["words"].as_str(), bar["place"].as_str()), (Some("Start the game"), Some("Quest 3")), "no level is open");
        assert_eq!(bar["ways"].as_array().unwrap().len(), 4);
        let chosen: Vec<_> = bar["places"].as_array().unwrap().iter().filter(|p| p["chosen"] == true).map(|p| p["id"].clone()).collect();
        assert_eq!(chosen, ["quest"]);
        assert!(bar["coming"].is_null() && bar["game_type"].is_null());
    }
}
