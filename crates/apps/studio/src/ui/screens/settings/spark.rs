//! Settings, Guilty Spark: where his answers come from, when he speaks, how often,
//! whether he points, and the hints there are (docs/apps/studio/spark.md).

use dear_imgui_rs::Ui;
use spark_guide::lines::{self, HINTS, SPEAKS};
use spark_guide::meet::Source;
use spark_guide::pace::{Often, Speaks};

use super::sections::{Part, Sections};
use super::{switch, switch_off};
use crate::app::App;
use crate::app::spark::Choices;
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Shown;
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::disabled;
use crate::ui::kit::{bar, prose, tabs, tokens as t};
use crate::ui::spark::kept;

const OFTEN: [(Often, &str); 3] = [(Often::Rarely, "Rarely"), (Often::Sometimes, "Sometimes"), (Often::Often, "Often")];

#[derive(Default)]
pub(super) struct SparkForm {
    open: bool,
    all: bool,
}

fn choose(app: &mut App, change: impl FnOnce(&mut Choices)) {
    kept(app, |spark| spark.choose(change));
}

impl SparkForm {
    pub(super) fn draw(&mut self, ui: &Ui, app: &mut App, sections: &mut Sections) {
        self.open |= sections.mark(ui, Part::Spark);
        let mut open = self.open;
        form::section(ui, "settings-spark", lines::NAME, "Hints from the monitor", &mut open, || self.rows(ui, app));
        self.open = open;
    }

    fn rows(&mut self, ui: &Ui, app: &mut App) {
        let now = app.spark.choices().clone();
        if let Some(why) = app.spark.model.why() {
            let said = format!("He is a plain ball here: {why}. Add your Halo 1 or Halo 2 in Games and he is himself.");
            feedback::explain(ui, Level::Info, &said, ui.content_region_avail()[0]);
        }
        self.answers(ui, app, now.answers);
        let tip = Tip::new("He speaks", "When he says something without being asked");
        Property { id: "spark-speaks", tip, ..Property::default() }.form(ui, |width, _| {
            let at = SPEAKS.iter().position(|(s, ..)| *s == now.speaks).unwrap_or(0);
            if let Some(n) = tabs::choice(ui, "He speaks", &SPEAKS.map(|s| s.1), &SPEAKS.map(|s| s.2), "spark-speaks", at, width) {
                kept(app, |spark| spark.speaks(SPEAKS[n].0));
            }
        });
        let tip = Tip::new("How often", "The least time between two hints");
        let off = match now.speaks {
            Speaks::On => None,
            Speaks::Faults => Some("No hints come while he speaks only when something is wrong"),
            Speaks::Off => Some("No hints come while He speaks is Off"),
        };
        let note = if off.is_some() { "" } else { now.often.note() };
        Property { id: "spark-often", tip, note, off, ..Property::default() }.form(ui, |width, _| {
            let at = OFTEN.iter().position(|(o, _)| *o == now.often).unwrap_or(0);
            let _off = disabled::off(ui, off);
            if let Some(n) = tabs::choice(ui, "How often", &OFTEN.map(|o| o.1), &OFTEN.map(|o| o.0.note()), "spark-often", at, width) {
                choose(app, |c| c.often = OFTEN[n].0);
            }
        });
        let tip = Tip::new("Pointing", "He flies to the control he means and hovers beside it, and a blue light comes and goes round it");
        if let Some(on) = switch(ui, "spark-points", tip, "Go to what he means", now.points) {
            choose(app, |c| c.points = on);
        }
        let tip = Tip::new("His sound", "The sound he flies with in Halo, softly, when you go to him, press him or he moves. Never while he only hangs there");
        let off = app.spark.model.why_silent().map(str::to_owned);
        if let Some(on) = switch_off(ui, "spark-sounds", tip, "A soft sound when you talk to him", now.sounds, off.as_deref()) {
            choose(app, |c| c.sounds = on);
        }
        let tip = Tip::new("His conversations", "What an AI is asked for him is kept as a conversation. Go to chat in his box opens it, listed or not");
        if let Some(on) = switch(ui, "spark-chats", tip, "List them in the Assistant with the others", now.chats) {
            choose(app, |c| c.chats = on);
        }
        let tip = Tip::new("Always quiet", "No setting changes this");
        Property { id: "spark-quiet", tip, fixed: true, ..Property::default() }.form(ui, |width, _| {
            Shown::new("spark-quiet-while", tip, "While you type, drag, play or make a video, and over a dialog", width).show(ui);
        });
        let tip = Tip::new("Hints", "Each comes once");
        let seen = now.seen.len();
        let words = match seen {
            0 => "None given yet".to_owned(),
            n if n >= HINTS.len() => String::new(),
            n => format!("{n} of {} given", HINTS.len()),
        };
        Property { id: "spark-seen", tip, note: &words, ..Property::default() }.form(ui, |width, _| {
            bar::action_group(ui, |row| {
                let words = if self.all { "Hide the hints".to_owned() } else { format!("All {} hints", HINTS.len()) };
                if row.show(Button::new("spark-all", &words, "Every hint, what page it is about and whether he has given it")) {
                    self.all = !self.all;
                }
                let none = (seen == 0).then_some("He has given none yet");
                if row.show(Button::new("spark-again", "Start again", "Every hint may come once more").off(none)) {
                    choose(app, |c| c.seen.clear());
                }
            });
            if seen >= HINTS.len() {
                prose::say(ui, t::DIM, lines::SEEN_ALL, width);
            }
        });
        if self.all {
            self.hints(ui, app, &now);
        }
    }

    /// Where his answers come from, and who that is.
    fn answers(&self, ui: &Ui, app: &mut App, now: Source) {
        let known = app.spark_knows_minds();
        let who = match (now, app.spark_answers_by()) {
            (Source::Guide, _) => "No AI is asked anything".to_owned(),
            (Source::Ai, Some(who)) => format!("{who} answers. It gets the names of what is on the page, never a picture or a sound"),
            (Source::Ai, None) if !known => "Looking for the one that answers".to_owned(),
            (Source::Ai, None) => "None can answer now, so the guide does. See Connections".to_owned(),
        };
        let tip = Tip::new("Answers from", "Where the answers to your questions come from");
        Property { id: "spark-answers", tip, note: &who, ..Property::default() }.form(ui, |width, _| {
            let does = ["He searches the guide and shows you how", "An AI you have connected chats, and can do things for you"];
            let at = usize::from(now == Source::Ai);
            match tabs::choice(ui, "Answers from", &[lines::THE_GUIDE[0], lines::AN_AI], &does, "spark-answers", at, width) {
                Some(0) => app.spark_answers_from(Source::Guide),
                Some(_) => app.spark_wants_ai(),
                None => {}
            }
        });
    }

    fn hints(&mut self, ui: &Ui, app: &mut App, now: &Choices) {
        ui.dummy([0.0, space::GROUP]);
        for hint in &HINTS {
            let had = now.seen.iter().any(|s| s.id == hint.id);
            let key = format!("spark-hint-{}", hint.id);
            let does = format!("{} Comes when {}. A press shows it now", spark_guide::plain(hint.words), hint.when);
            let (icon, note) = if had { (Icon::Done, "Given") } else { (Icon::Light, "") };
            if Row::new(&key, hint.page).icon(icon).note(note).does(&does).show(ui).clicked {
                app.spark_hint(hint);
            }
        }
    }
}
