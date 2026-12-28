//! A screen opened in the game that runs, so a link of the map is tried at
//! once (docs/apps/studio/design/menu-flow.md, "In the game"): the game's
//! `ui.open`, after the screen's file as it is edited here. What is asked is
//! left for the game's link, which takes it once a frame
//! (`play::menu_open`); a browser has no game beside it.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::{Kind, Screen};
use crate::App;
use crate::app::screen_kit::ui_kit::data::game_links;

/// A screen the game is to open.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub screen: String,
    /// The files the game shows in place of its own, by the screen they are
    /// of: the one that opens, and every one with edits not saved.
    pub files: BTreeMap<String, String>,
}

/// How far the last one is.
#[derive(Clone, Debug, PartialEq)]
pub enum Got {
    Asked,
    Open,
    Refused(String),
}

/// What was asked of the game last, and what it said.
#[derive(Debug, Default)]
pub struct InGame {
    ask: Option<Ask>,
    last: Option<(String, Got)>,
}

impl InGame {
    /// What the game has not been asked yet.
    pub fn take(&mut self) -> Option<Ask> {
        self.ask.take()
    }

    /// As `flow.open` answers.
    pub fn json(&self) -> Value {
        let (state, why) = match self.last.as_ref().map(|(_, got)| got) {
            None => ("none", None),
            Some(Got::Asked) => ("asked", None),
            Some(Got::Open) => ("open", None),
            Some(Got::Refused(why)) => ("refused", Some(why)),
        };
        json!({ "screen": self.last.as_ref().map(|(screen, _)| screen), "state": state, "why": why })
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Why `screen` can't be opened in a game now.
    pub fn flow_open_off(&self, screen: &Screen) -> Option<String> {
        if screen.kind == Kind::Place {
            return Some("It is a place in the game, and no screen".to_owned());
        }
        if let Err(why) = game_links::opens_alone(&screen.id) {
            return Some(why);
        }
        let game = self.pairing.published.as_ref().filter(|p| p["state"] == "connected");
        let why = match game.map(|p| p["phase"].as_str()) {
            None => "No game is there to open it in",
            Some(Some("gameplay" | "cinematic")) => "The game is in a level, and a screen opens on its main menu",
            Some(Some("loading")) => "The game is loading",
            Some(_) => return None,
        };
        Some(why.to_owned())
    }

    /// Has the game open the screen `id`, as its file is here.
    pub fn flow_open(&mut self, id: &str) -> Result<(), String> {
        let graph = self.ui_flow();
        let n = graph.at(id).ok_or_else(|| format!("no screen {id:?}"))?;
        if let Some(why) = self.flow_open_off(&graph.screens[n]) {
            return Err(why);
        }
        self.ui_commit_text()?;
        let screen = graph.screens[n].id.clone();
        let files = self.ui_screens.edit.ours.for_the_game(&screen);
        self.ui_screens.in_game = InGame { ask: Some(Ask { screen: screen.clone(), files }), last: Some((screen, Got::Asked)) };
        Ok(())
    }

    /// What the game said to it.
    pub fn flow_opened(&mut self, said: Result<(), String>) {
        let Some((screen, _)) = self.ui_screens.in_game.last.take() else { return };
        let got = match said {
            Ok(()) => {
                self.info(format!("{screen} is open in the game"));
                Got::Open
            }
            Err(why) => {
                self.error(format!("The game did not open {screen}: {why}"));
                Got::Refused(why)
            }
        };
        self.ui_screens.in_game.last = Some((screen, got));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(phase: &str) -> App {
        let mut app = App::new();
        app.pairing.published = Some(json!({"state": "connected", "phase": phase}));
        app
    }

    fn off(app: &mut App, id: &str) -> Option<String> {
        let graph = app.ui_flow();
        app.flow_open_off(&graph.screens[graph.at(id).unwrap()])
    }

    /// A screen defined in YAML comes with its file. Rust screens and the
    /// game's own screens ask to open without one.
    #[test]
    fn a_screen_is_asked_for_with_its_file() {
        let mut app = at("menu");
        app.flow_open("firefight").unwrap();
        assert_eq!(app.ui_screens.in_game.json()["state"], "asked");
        let ask = app.ui_screens.in_game.take().unwrap();
        assert_eq!(ask.screen, "firefight");
        assert!(ask.files["firefight"].starts_with("screen: firefight\n"), "{:?}", ask.files);
        assert_eq!(app.ui_screens.in_game.take(), None, "once");
        app.flow_opened(Ok(()));
        assert_eq!(app.ui_screens.in_game.json(), json!({"screen": "firefight", "state": "open", "why": null}));

        for screen in ["video", "game:19"] {
            app.flow_open(screen).unwrap();
            let ask = app.ui_screens.in_game.take().unwrap();
            assert_eq!(ask.screen, screen);
            assert!(ask.files.is_empty(), "{screen}: {:?}", ask.files);
        }
        app.flow_opened(Err("a game is running".to_owned()));
        assert_eq!(app.ui_screens.in_game.json()["why"], "a game is running");
    }

    #[test]
    fn one_that_can_not_open_says_why() {
        let mut app = App::new();
        assert!(off(&mut app, "video").unwrap().contains("No game"));
        let mut app = at("gameplay");
        assert!(off(&mut app, "video").unwrap().contains("in a level"));
        let mut app = at("menu");
        assert_eq!(off(&mut app, "video"), None);
        assert_eq!(off(&mut app, "game:193"), None);
        assert!(off(&mut app, "game:30").unwrap().contains("the press that opens it"));
        assert!(off(&mut app, "campaigns").unwrap().contains("the saved games"));
        assert!(off(&mut app, "forge.tools").unwrap().contains("main menu"));
        assert!(off(&mut app, super::super::START).unwrap().contains("no screen"));
        assert!(app.flow_open("game:30").is_err());
        assert_eq!(app.ui_screens.in_game.take(), None);
    }
}
