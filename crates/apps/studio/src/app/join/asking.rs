//! The part of the Join tool's hand that asks an assistant: who, why not
//! yet, and what came. What is sent, and only on a person's press, is
//! `join/four.rs`.

use std::sync::Arc;
use std::time::Duration;

use join_pieces::Made;

use super::{Asked, Looked, Run, Turn, picture_off};
use crate::app::App;
use crate::assistant::conversation::Choice;

impl App {
    /// Who makes them: the one picked in the pane, else the one new
    /// conversations are with.
    pub(crate) fn join_choice(&mut self) -> Choice {
        self.assistant_open();
        self.join.choice.unwrap_or_else(|| self.assistant.settings().choice)
    }

    pub(crate) fn join_choose(&mut self, choice: Choice) {
        self.join.choice = Some(choice);
    }

    /// Whether anyone can be asked at all. None while that is looked up.
    pub(crate) fn join_has_anyone(&mut self) -> Option<bool> {
        let all = Choice::ALL.map(|choice| self.assistant_standing(choice));
        if all.iter().any(|s| s.ready()) {
            return Some(true);
        }
        let looking = all.contains(&crate::assistant::connect::Standing::Looking);
        (!looking).then_some(false)
    }

    /// Why Make is off, if it is: the first thing that is missing.
    pub(crate) fn join_make_off(&mut self) -> Option<String> {
        if let Some(why) = self.join_sides_off() {
            return Some(why);
        }
        if self.join.work.words.trim().is_empty() {
            return Some("Say what goes between them first".into());
        }
        if self.join_is_working() {
            return Some("Four are being made. Stop them first".into());
        }
        let choice = self.join_choice();
        let standing = self.assistant_standing(choice);
        (!standing.ready()).then(|| format!("{}: {}", choice.label(), standing.words().to_lowercase()))
    }

    /// What Make sends, with `picture` of the view when that row is ticked.
    pub(crate) fn join_asked(&mut self, picture: Option<Vec<u8>>) -> Option<Asked> {
        let choice = self.join_choice();
        let work = &self.join.work;
        let words = work.words.trim().to_owned();
        Some(Asked { sides: work.both()?, words, ticked: work.ticked, picture, choice: Some(choice) })
    }

    /// Four are being made: the pane and the picture show them.
    pub(crate) fn join_made_begun(&mut self) {
        self.join.work.options_begin();
    }

    pub(crate) fn join_turns(&self) -> &[Turn] {
        self.join_run().map_or(&[], |run| run.turns.as_slice())
    }

    pub(super) fn join_of_turns(&self) -> Option<&Arc<Looked>> {
        self.join_run().map(|run| &run.looked)
    }

    pub(super) fn join_put_turn(&mut self, n: usize, made: Box<Made>) {
        if let Some(turn) = self.join.run.as_mut().and_then(|run| run.turns.get_mut(n)) {
            *turn = Turn::In(made);
        }
    }

    pub(super) fn join_maker(&mut self) -> Option<String> {
        self.join_run().map(|run| run.choice.label().to_owned())
    }

    pub(crate) fn join_is_working(&self) -> bool {
        self.join_run().is_some_and(Run::is_working)
    }

    /// How long the last four took, or have taken so far.
    pub(crate) fn join_took(&self) -> Option<Duration> {
        self.join_run().map(|run| run.took.unwrap_or_else(|| run.began.elapsed()))
    }

    pub(super) fn join_forget(&mut self) {
        self.join.run = None;
    }

    /// Why the picture of the view is not one of the rows, if it is not.
    pub(crate) fn join_picture_off(&mut self) -> Option<&'static str> {
        picture_off(self.join_choice())
    }

    /// Four that nobody was asked for, between the sides that are read, for
    /// a picture of the pane (`tour.stand_in`).
    pub(crate) fn join_pose(&mut self, turns: [Turn; super::four::TURNS], took: Duration) -> Result<(), String> {
        let looked = self.join.work.looked().cloned().ok_or("The two sides are not read yet")?;
        let (choice, ticked) = (self.join_choice(), self.join.work.ticked);
        self.join.runs += 1;
        self.join.run = Some(Run::posed(self.join.runs, looked, choice, ticked, turns, took));
        self.join.work.options_begin();
        self.join_show_first();
        Ok(())
    }

    /// Whether options that were made between the sides as they are now are
    /// there to go back to.
    pub(crate) fn join_has_options(&self) -> bool {
        let Some((run, looked)) = self.join_run().zip(self.join.work.looked()) else { return false };
        Arc::ptr_eq(&run.looked, looked) && run.turns.iter().any(|t| matches!(t, Turn::In(_)))
    }

    /// Reads the two sides that are picked, and waits for it: for a test and
    /// a stand-in, never the window.
    pub(crate) fn join_read(&mut self) -> Result<(), String> {
        let sides = self.join.work.both().ok_or("Both sides are not picked")?;
        self.join_looked(&sides).map_err(|why| why.to_string())?;
        self.follow_join();
        Ok(())
    }

    /// Goes back to them. Nobody is asked.
    pub(crate) fn join_options(&mut self) {
        if self.join_has_options() {
            self.join.work.options_begin();
            self.join_show_first();
        }
    }
}
