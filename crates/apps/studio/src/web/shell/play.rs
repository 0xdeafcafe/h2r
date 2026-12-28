//! Play in the browser (docs/apps/studio-web/web-play.md): the Play bar, its
//! keys and its menu, and the asks of `page_play::Game` on their way to the
//! page's host.

use dear_imgui_rs::Ui;

use super::{GameSays, Request, WebStudio};
use crate::app::shortcuts;
use crate::play::game::{Ask, Bots, GameType, Level, Phase, Picture, Place, Said, Skill, Spawn, Start, View, Way, hour_of, place_of, start_place};
use crate::play::{page_sync, try_it};
use crate::ui::interact;
use crate::ui::kit::button::{self, Split, Stands, Tool};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::{bar, tokens::size};

/// The rows of the shortcuts table, by their words there.
const PLAY: &str = "Play";
const STOP: &str = "Stop the game";
const PAUSE: &str = "Pause or resume the game";
const PAUSE_HERE: &str = "Resume the game with your character at the camera";

/// Why the level's own rows rest while a tag is tried.
const TRIED: &str = "A tag is tried in the range. End it, and play the level";

const ALONE: &str = "Bots play a round. A mission has none";

/// What a press of the Play button does as things stand.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Press {
    Start,
    /// It is on its way.
    Wait,
    GoOn,
    Focus,
    Walk,
}

fn way_icon(way: Way) -> Icon {
    match way {
        Way::Walk => Icon::Walk,
        Way::Round => Icon::Players,
        Way::Free => Icon::Camera,
    }
}

impl WebStudio {
    pub fn game_shows(&mut self) -> bool {
        self.editor.game().shows()
    }

    pub fn show_game(&mut self, picture: Option<Picture>) {
        self.editor.app().pairing.game_picture = picture;
    }

    /// The level that is open, as a game starts it. `None` for a map with
    /// nothing to stand in: the shared files and the menu.
    fn level(&self) -> Option<Level> {
        let start = self.editor.start();
        let file = start.file.as_deref()?;
        let on_disc = start.disc.iter().flat_map(|disc| &disc.maps).find(|map| map.file() == file);
        // One made here is no map of the disc, and is always a multiplayer one.
        let kind = on_disc.map_or("multiplayer", |map| map.kind.as_str());
        let mission = kind == "campaign";
        if !mission && kind != "multiplayer" {
            return None;
        }
        let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
        let stem = stem.to_owned();
        Some(Level { stem, mission, forge: self.editor.forging() })
    }

    fn on_a_mission(&self) -> bool {
        self.level().is_some_and(|level| level.mission)
    }

    fn play_off(&mut self) -> Option<String> {
        let level = self.level();
        if level.is_none() && self.editor.start().file.is_some() {
            return Some("This map is no level: there is nothing in it to stand on".to_owned());
        }
        self.editor.game().play_off(level.as_ref())
    }

    fn press(&mut self) -> Press {
        let game = self.editor.game();
        match game.phase() {
            Phase::Off => Press::Start,
            Phase::Starting { .. } => Press::Wait,
            Phase::Running if game.paused() => Press::GoOn,
            Phase::Running if game.view() == View::Free => Press::Walk,
            Phase::Running => Press::Focus,
        }
    }

    fn do_press(&mut self, ui: &Ui) {
        if let Some(why) = self.play_off() {
            return self.say(super::Tone::Info, why);
        }
        match self.press() {
            Press::Start => self.start_game(ui),
            Press::Wait => {
                let step = self.editor.game().step().map(|(words, _)| words.to_owned());
                self.say(super::Tone::Info, step.unwrap_or_else(|| "The game is starting".to_owned()));
            }
            Press::GoOn => self.editor.game().pause(false),
            Press::Walk => self.walk_here(ui),
            Press::Focus => self.take_controls(ui),
        }
    }

    /// The page the game's picture is in: the Forge variant's while it is
    /// what plays, else the level's.
    fn show_played(&mut self) {
        if self.editor.app().forge_mode_on() {
            self.editor.app().dispatch(crate::app::Action::OpenForge);
        } else {
            self.show_level();
        }
    }

    fn start_game(&mut self, ui: &Ui) {
        let Some(level) = self.level() else { return };
        let Some(place) = self.place_to_start(false) else { return };
        self.show_played();
        self.editor.game().play(level, place, ui.time());
    }

    /// Where the game starts you, or why it cannot, said.
    fn place_to_start(&mut self, again: bool) -> Option<Place> {
        let spawn = self.editor.game().starts_at(again);
        match start_place(self.editor.app(), spawn) {
            Ok(place) => Some(place),
            Err(why) => {
                self.say(super::Tone::Info, why);
                None
            }
        }
    }

    fn restart_game(&mut self, ui: &Ui) {
        let Some(level) = self.level() else { return };
        let Some(place) = self.place_to_start(true) else { return };
        self.editor.game().restart(level, place, ui.time());
    }

    fn walk_here(&mut self, ui: &Ui) {
        if self.editor.game().trial().is_some() {
            return self.say(super::Tone::Info, TRIED);
        }
        let place = place_of(self.editor.app());
        self.show_played();
        let game = self.editor.game();
        game.walk_here(place, ui.time());
        game.focus(true);
    }

    fn take_controls(&mut self, ui: &Ui) {
        // The room is in the pane of the tag that is tried, not in the World.
        if self.editor.game().trial().is_some() {
            return self.editor.game().focus(true);
        }
        // Nobody is in a level that runs by itself: he is put in it.
        if self.editor.game().nobody() {
            return self.walk_here(ui);
        }
        self.show_played();
        let game = self.editor.game();
        game.see(View::Spartan);
        game.focus(true);
    }

    /// What a way to play is called and does, on a Forge map or on a level.
    fn way_says(&self, way: Way, mission: bool) -> (&'static str, &'static str) {
        if self.editor.forging() { (way.forge_words(), way.forge_does()) } else { (way.words(mission), way.does(mission)) }
    }

    /// Play and what goes with it, then Pause, Stop and Restart, as the
    /// desktop's toolbar has them.
    pub(super) fn play_tools(&mut self, ui: &Ui) {
        let mission = self.on_a_mission();
        let press = self.press();
        let off = self.play_off();
        let game = self.editor.game();
        let way = game.way;
        let step = game.step().map(|(words, share)| match share {
            Some(share) => format!("{words}, {:.0}%", share * 100.0),
            None => words.to_owned(),
        });
        let (way_words, way_does) = self.way_says(way, mission);
        let (words, does) = match press {
            Press::Start => (way_words, way_does.to_owned()),
            Press::Wait => (way_words, step.unwrap_or_default()),
            Press::GoOn => ("Go on", "Goes on with the game that is paused".to_owned()),
            Press::Walk => ("Walk here", "Puts your Spartan where the camera is".to_owned()),
            Press::Focus => ("Take controls", "Gives the game the mouse and keys. Escape gives them back".to_owned()),
        };
        let stands = match press {
            Press::Start => Stands::Rests,
            Press::Wait => Stands::Coming,
            Press::GoOn | Press::Walk | Press::Focus => Stands::Runs,
        };
        let tip = Tip::new(words, &does).key(Bound::Panel(PLAY));
        let hit = button::split(ui, "web-play", Icon::Play, &tip, stands, off.as_deref());
        if hit == Some(Split::Main) {
            self.do_press(ui);
        }
        button::fly_out(ui, "web-play-ways", hit == Some(Split::Menu), || self.play_rows(ui));
        if way.takes_type(mission) {
            bar::next(ui);
            self.type_box(ui);
        }
        bar::next(ui);
        let game = self.editor.game();
        let (paused, running, stop) = (game.paused(), game.running_off(), game.stop_off());
        let (icon, name, does) = if paused {
            (Icon::Play, "Resume", "Goes on with the game that is paused")
        } else {
            (Icon::Pause, "Pause", "Holds the game where it is")
        };
        if Tool::new("web-pause", icon, name, does).key(Bound::Panel(PAUSE)).off(running).show(ui) {
            self.editor.game().pause(!paused);
        }
        bar::next(ui);
        if Tool::new("web-stop", Icon::Stop, "Stop", "Stops the game and returns to the editor").key(Bound::Panel(STOP)).off(stop).show(ui) {
            self.editor.game().stop();
        }
        bar::next(ui);
        if Tool::new("web-restart", Icon::Refresh, "Restart the game", "Stops the game and starts it again on this level, with the edits it has").off(stop).show(ui) {
            self.restart_game(ui);
        }
    }

    fn type_box(&mut self, ui: &Ui) {
        let now = self.editor.game().game_type;
        let tip = Tip::new("Game type", "What a round is played as, from the next start");
        Combo::new("web-play-type", tip, now.words(), size::WINDOW_SETUP[1]).bar().list(ui, || self.type_rows(ui));
    }

    fn type_rows(&mut self, ui: &Ui) {
        let game = self.editor.game();
        for kind in GameType::ALL {
            if MenuRow::new(kind.name(), kind.words()).radio(kind == game.game_type).show(ui) {
                game.game_type = kind;
            }
        }
    }

    fn spawn_rows(&mut self, ui: &Ui) {
        let nothing = start_place(self.editor.app(), Spawn::Selection).err();
        let game = self.editor.game();
        for spawn in Spawn::ALL {
            let does = match spawn {
                Spawn::Level => "Where the level puts you",
                Spawn::Camera => "Where ick's camera is when it starts",
                Spawn::Selection => "At what is picked in the level when it starts",
            };
            let off = nothing.filter(|_| spawn == Spawn::Selection && spawn != game.spawn);
            if MenuRow::new(spawn.id(), spawn.words()).does(does).radio(spawn == game.spawn).off(off).show(ui) {
                game.spawn = spawn;
            }
        }
    }

    fn bot_rows(&mut self, ui: &Ui) {
        let game = self.editor.game();
        for n in 0..=Bots::MOST {
            let words = if n == 0 { "None".to_owned() } else { n.to_string() };
            if MenuRow::new(&format!("web-bots-{n}"), &words).does("Bots in a round, in this page alone").radio(n == game.bots.count).show(ui) {
                game.bots.count = n;
            }
        }
    }

    fn skill_rows(&mut self, ui: &Ui) {
        let game = self.editor.game();
        for skill in Skill::ALL {
            let row = MenuRow::new(skill.name(), skill.words()).does("Mixed is Normal, Heroic and Easy in turn");
            if row.radio(skill == game.bots.skill).show(ui) {
                game.bots.skill = skill;
            }
        }
    }

    /// The ways to play, what can be done in the game that runs, and its end.
    /// They are the Game menu's too.
    pub(super) fn play_rows(&mut self, ui: &Ui) {
        let mission = self.on_a_mission();
        let off = self.play_off();
        let now = self.editor.game().way;
        for way in Way::ALL {
            let key = if way == now { Bound::Panel(PLAY) } else { Bound::None };
            let (words, does) = self.way_says(way, mission);
            let row = MenuRow::new(way.id(), words).does(does).icon(way_icon(way)).key(key);
            // A way that is picked becomes the button's, and starts.
            if row.radio(way == now).off(off.as_deref()).show(ui) {
                self.editor.game().way = way;
                self.start_game(ui);
            }
        }
        let own_type = mission.then_some("A mission plays as itself");
        menu::sub_with_icon(ui, "web-play-types", "Game type", "What a round is played as, from the next start", own_type, Some(Icon::Flag), || {
            self.type_rows(ui);
        });
        menu::sub_with_icon(ui, "web-play-spawn", "Spawn", "Where a round or a mission starts you, from the next start", None, Some(Icon::Walk), || self.spawn_rows(ui));
        let alone = mission.then_some(ALONE);
        menu::sub_with_icon(ui, "web-play-bots", "Bots", "How many play a round with you, from its next start", alone, Some(Icon::Bot), || self.bot_rows(ui));
        let none = alone.or((self.editor.game().bots.count == 0).then_some("Add a bot first"));
        menu::sub(ui, "web-play-skill", "Skill of the bots", "How well they play, from the next start", none, || self.skill_rows(ui));
        menu::rule(ui);
        let game = self.editor.game();
        let (running, stop) = (game.running_off(), game.stop_off());
        let (free, paused) = (game.running() && game.view() == View::Free, game.paused());
        let level = running.or(game.trial().is_some().then_some(TRIED));
        let here = MenuRow::new("web-put-here", "Put my Spartan here").does("Puts your Spartan where the camera is, in the game that runs");
        if here.icon(Icon::Walk).key(Bound::Panel(PAUSE_HERE)).off(level).show(ui) {
            self.walk_here(ui);
            self.editor.game().pause(false);
        }
        let camera = MenuRow::new("web-free", "Free camera").does("The game goes on, seen from ick's own camera");
        if camera.icon(Icon::Camera).check(free).off(level).show(ui) {
            if free {
                self.take_controls(ui);
            } else {
                self.editor.game().see(View::Free);
            }
        }
        let take = MenuRow::new("web-take", "Take controls").does("Gives the game the mouse and keys. Escape gives them back");
        if take.icon(Icon::Controller).off(running).show(ui) {
            self.take_controls(ui);
        }
        menu::rule(ui);
        let (icon, words) = if paused { (Icon::Play, "Resume") } else { (Icon::Pause, "Pause") };
        if MenuRow::new("web-row-pause", words).icon(icon).key(Bound::Panel(PAUSE)).off(running).show(ui) {
            self.editor.game().pause(!paused);
        }
        if MenuRow::new("web-row-stop", "Stop").icon(Icon::Stop).key(Bound::Panel(STOP)).off(stop).show(ui) {
            self.editor.game().stop();
        }
        if MenuRow::new("web-row-restart", "Restart").icon(Icon::Refresh).off(stop).show(ui) {
            self.restart_game(ui);
        }
    }

    /// F5 plays, Shift+F5 stops, F6 pauses or goes on, and Shift+F6 goes on
    /// with the Spartan at the camera, as the shortcuts table has them.
    pub(super) fn play_keys(&mut self, ui: &Ui) {
        if interact::text_active(ui) {
            return;
        }
        for chord in interact::pressed(ui) {
            let rows = [PLAY, STOP, PAUSE, PAUSE_HERE];
            let named = |label: &&str| shortcuts::panel_row(label).is_some_and(|row| row.chord == chord);
            if let Some(row) = rows.into_iter().find(named) {
                self.play_key(ui, row);
            }
        }
    }

    fn play_key(&mut self, ui: &Ui, row: &str) {
        match row {
            PLAY => self.do_press(ui),
            STOP => self.editor.game().stop(),
            PAUSE => {
                let game = self.editor.game();
                let paused = game.paused();
                game.pause(!paused);
            }
            _ => {
                if self.editor.game().running() {
                    self.walk_here(ui);
                    self.editor.game().pause(false);
                }
            }
        }
    }

    /// What the page says of the game. The clock is the frame's own, so what
    /// needs it waits for [`Self::play_asks`].
    pub(super) fn game_says(&mut self, says: GameSays) {
        self.heard.push(says);
    }

    fn take_heard(&mut self, ui: &Ui) {
        let now = ui.time();
        for says in std::mem::take(&mut self.heard) {
            let in_view = self.editor.app().pairing.game_in_view;
            let game = self.editor.game();
            match says {
                GameSays::Ready { state, words, share } => game.heard_ready(&state, words, share),
                GameSays::Step { words, share } => game.heard_step(words, share),
                GameSays::Note(text) => game.heard_note(text),
                GameSays::Started => game.heard_started(in_view, now),
                GameSays::Ended(why) => game.heard_ended(why),
                GameSays::Focus(on) => game.heard_focus(on),
                GameSays::Key { key, shift } => {
                    let row = match (key.as_str(), shift) {
                        ("F5", true) => STOP,
                        ("F6", false) => PAUSE,
                        ("F6", true) => PAUSE_HERE,
                        // It plays already, and has the keys.
                        _ => continue,
                    };
                    self.play_key(ui, row);
                }
                GameSays::Answer { id, got } => {
                    let got = got.and_then(|json| serde_json::from_str(&json).map_err(|e| e.to_string()));
                    game.heard_answer(id, got, now);
                }
            }
        }
    }

    /// Once a frame, after the pages: what came of the game, what follows the
    /// editor's camera and its hour, and the asks on their way to the host.
    pub(super) fn play_asks(&mut self, ui: &Ui) {
        self.take_heard(ui);
        let now = ui.time();
        if std::mem::take(&mut self.editor.app().pairing.restart_due) {
            self.restart_game(ui);
        }
        self.start_trial(now);
        let app = self.editor.app();
        app.pairing.game_in_view = false;
        app.follow_play();
        page_sync::follow(app, now);
        let hour = hour_of(app);
        let game = &mut app.pairing.game;
        game.hour(hour);
        game.tick(now);
        let (asks, said) = (game.take_asks(), game.take_said());
        try_it::follow(app);
        for said in said {
            match said {
                Said::Info(text) => self.say(super::Tone::Info, text),
                Said::Bad(text) => self.say(super::Tone::Bad, text),
            }
        }
        for ask in asks {
            match ask {
                Ask::Start(start) => self.ask_start(start),
                Ask::Stop => self.requests.push(Request::Game("playStop", String::new())),
                Ask::Focus(on) => self.requests.push(Request::Game("playFocus", on.to_string())),
                Ask::Size(size) => self.requests.push(Request::Game("playSize", serde_json::json!(size).to_string())),
                Ask::Call { id, method, params } => {
                    let call = serde_json::json!({ "id": id, "method": method, "params": params });
                    self.requests.push(Request::Game("playCall", call.to_string()));
                }
            }
        }
    }

    /// A tag the Preview pane asked to try: the room is made over the open level.
    fn start_trial(&mut self, now: f64) {
        let level = self.level();
        let pairing = &mut self.editor.app().pairing;
        let Some(trying) = pairing.trial_due.take() else { return };
        if let Some(level) = level {
            return pairing.game.try_it(level, trying, now);
        }
        pairing.trying = try_it::View::default();
        self.say(super::Tone::Info, "Open a level first: the range is made out of what it has");
    }

    /// Start the open map with the edits it has, saved or not.
    fn ask_start(&mut self, start: Start) {
        // What is painted goes in beside bytes that may be on their way.
        if self.editor.save_waits() {
            return self.editor.game().not_yet(start);
        }
        // In Forge mode the variant plays, on the level as the disc has it. A
        // tag that is tried has its own room.
        if start.range.is_none() && let Some(variant) = self.editor.app().forge_played(start.in_forge()) {
            return match variant {
                Ok(variant) => {
                    // The game has the variant and none of the level's own edits.
                    self.editor.app().pairing.sync = page_sync::PageSync::default();
                    let ask = serde_json::json!({ "setup": start.setup(), "changed": true, "variant": variant, "size": start.size });
                    self.requests.push(Request::Play { ask: ask.to_string(), patches: Vec::new() });
                }
                Err(why) => {
                    self.editor.game().stop();
                    self.say(super::Tone::Bad, format!("The Forge variant was not started: {why}"));
                }
            };
        }
        match self.editor.play_copy(&start.level.stem) {
            Ok(changes) => {
                if start.range.is_none() {
                    page_sync::started(self.editor.app());
                }
                let ask = serde_json::json!({ "setup": start.setup(), "changed": changes.is_some(), "size": start.size, "range": start.range });
                self.requests.push(Request::Play { ask: ask.to_string(), patches: changes.unwrap_or_default() });
            }
            Err(why) => {
                self.editor.game().stop();
                self.say(super::Tone::Bad, format!("The level was not started: {why}"));
            }
        }
    }
}
