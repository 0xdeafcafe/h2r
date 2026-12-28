//! A person's own moods (docs/apps/studio/level-mood.md, "Your own"): the look
//! of a level kept beside the twelve, on every level, until it is taken away;
//! and a mood that waits for the level that is opened next.

use level_mood::{Ask, Mood, Own, Which};
use serde::{Deserialize, Serialize};

use super::{Done, PICK_FIRST};
use crate::app::App;
use crate::app::art_reads::is_reading;
use crate::app::light_sets;

/// The file, in Studio's data folder.
pub(super) const FILE: &str = "my-moods.json";
/// The longest name: it stands under a card and in the level's list.
const NAME: usize = 40;

/// The moods a person kept.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Shelf {
    /// How many there ever were, so that no key is given twice.
    made: u32,
    moods: Vec<Own>,
}

/// A mood that is given to the level that opens next.
#[derive(Debug)]
pub(super) struct Gift {
    ask: Ask,
    /// The level it is from.
    from: Option<String>,
}

fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

impl App {
    /// The moods a person kept, in the order they were kept.
    pub fn moods_own(&self) -> &[Own] {
        &self.mood.own.now().moods
    }

    /// The mood `name` names, by its name or its key, in any case.
    pub fn mood_called(&self, name: &str) -> Option<Which> {
        let own = || self.moods_own().iter().find(|own| same(&own.key, name) || same(&own.name, name));
        Mood::named(name).map(Which::Of).or_else(|| own().cloned().map(Which::from))
    }

    /// What a mood is called now. A level keeps the name one of a person's own
    /// had when it was given.
    pub fn mood_name<'a>(&'a self, mood: &'a Which) -> &'a str {
        let Which::Own(had) = mood else { return mood.name() };
        self.moods_own().iter().find(|own| own.is(had)).map_or(mood.name(), |own| own.name.as_str())
    }

    /// `name` as a mood can be called, or why none can.
    fn mood_name_free(&self, name: &str, but: Option<&str>) -> Result<String, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Give the mood a name".into());
        }
        if name.chars().count() > NAME {
            return Err(format!("A mood's name has up to {NAME} letters"));
        }
        let taken = self.moods_own().iter().any(|own| Some(own.key.as_str()) != but && (same(&own.name, name) || same(&own.key, name)));
        if taken || Mood::named(name).is_some() {
            return Err(format!("There is a mood called {name} already"));
        }
        Ok(name.to_owned())
    }

    /// Keeps the look of the open level as a mood of the person's own, called
    /// `name`, or the next free "My mood". The level is not changed.
    pub fn mood_keep_own(&mut self, name: Option<&str>) -> Result<Own, String> {
        if let Some(why) = self.mood_off() {
            return Err(why);
        }
        let name = match name {
            Some(name) => self.mood_name_free(name, None)?,
            None => {
                let mut names = std::iter::once("My mood".to_owned()).chain((2..).map(|n| format!("My mood {n}")));
                names.find(|name| self.mood_name_free(name, None).is_ok()).ok_or("Give the mood a name")?
            }
        };
        let (level, _) = self.mood_level()?;
        let kept = self.mood.own.change(|shelf| {
            shelf.made += 1;
            let own = Own::of(format!("my-{}", shelf.made), name, &level);
            shelf.moods.push(own.clone());
            own
        });
        kept.map_err(|why| format!("The mood was not kept: {why}"))
    }

    /// Calls the person's mood `key` by another name, on every level.
    pub fn mood_rename(&mut self, key: &str, name: &str) -> Result<(), String> {
        let name = self.mood_name_free(name, Some(key))?;
        let done = self.mood.own.change(|shelf| {
            let own = shelf.moods.iter_mut().find(|own| own.key == key)?;
            own.name = name;
            Some(())
        });
        done.map_err(|why| format!("The mood was not renamed: {why}"))?.ok_or_else(|| none_called(key))
    }

    /// Takes the person's mood `key` away. A level that has it keeps it.
    pub fn mood_remove(&mut self, key: &str) -> Result<(), String> {
        let done = self.mood.own.change(|shelf| {
            let had = shelf.moods.len();
            shelf.moods.retain(|own| own.key != key);
            shelf.moods.len() < had
        });
        let gone = done.map_err(|why| format!("The mood was not removed: {why}"))?;
        if !gone {
            return Err(none_called(key));
        }
        Ok(())
    }

    /// Has the mood of the open level wait for the level that is opened next,
    /// as strong and with the same mix.
    pub fn mood_give(&mut self) -> Result<(), String> {
        let ask = self.mood_now().ok_or(PICK_FIRST)?;
        self.mood.gift = Some(Gift { ask, from: light_sets::map_of(self) });
        Ok(())
    }

    /// The mood that waits for a level, by its name.
    pub fn mood_giving(&self) -> Option<&str> {
        self.mood.gift.as_ref().map(|gift| self.mood_name(&gift.ask.mood))
    }

    /// Gives it to none after all.
    pub fn mood_give_not(&mut self) {
        self.mood.gift = None;
    }

    /// Each frame: another level than the one it is from has opened, and gets
    /// it in one step of Undo.
    pub(in crate::app) fn mood_give_tick(&mut self) {
        let Some(gift) = self.mood.gift.take() else { return };
        let map = light_sets::map_of(self).filter(|_| self.session.is_open());
        let Some(map) = map.filter(|map| Some(map) != gift.from.as_ref()) else {
            self.mood.gift = Some(gift);
            return;
        };
        let name = self.mood_name(&gift.ask.mood).to_owned();
        match self.mood_set(gift.ask.clone()) {
            Err(why) if is_reading(&why) => {
                self.mood.gift = Some(gift);
                crate::perf::keep_drawing("a mood for the level");
            }
            Err(why) => self.error(format!("{name} was not given to {map}: {why}")),
            Ok(Done { notes, .. }) => {
                self.notice(format!("{map} has {name} now. One Undo takes it back"));
                for note in notes {
                    self.info(note);
                }
            }
        }
    }
}

fn none_called(key: &str) -> String {
    format!("You have no mood {key}")
}

#[cfg(test)]
mod tests {
    use super::super::tests::with_a_sky;
    use super::*;

    #[test]
    fn a_look_that_is_kept_is_a_mood_with_a_name() {
        let (_t, mut app) = with_a_sky("mood-own-kept");
        app.mood_set(Ask::of(Mood::GoldenHour)).unwrap();
        let was = app.level_sky().cloned();
        let one = app.mood_keep_own(None).unwrap();
        let two = app.mood_keep_own(None).unwrap();
        assert_eq!((one.name.as_str(), two.name.as_str()), ("My mood", "My mood 2"));
        assert_eq!(app.level_sky().cloned(), was, "the level stays as it is");
        assert!(app.mood_keep_own(Some("golden hour")).is_err(), "one of the twelve has that name");
        assert!(app.mood_rename(&two.key, " my MOOD ").is_err(), "so has another of one's own");

        app.mood_words("my mood").unwrap();
        assert_eq!(app.mood_now().unwrap().strong, 1.0, "it is all of how the level looked");
        app.mood_rename(&one.key, "Red dawn").unwrap();
        assert_eq!(app.mood_said().as_deref(), Some("Red dawn"), "a level that has it says the new name");
        app.mood_remove(&one.key).unwrap();
        assert!(app.mood_remove(&one.key).is_err());
        assert_eq!(app.mood_said().as_deref(), Some("My mood"), "and keeps it when it is taken off the cards");
        app.mood_strong(0.5, true).unwrap();
        assert_ne!(app.mood_keep_own(None).unwrap().key, one.key, "a key is given once");
    }

    #[test]
    fn a_mood_that_waits_goes_to_the_next_level_in_one_step() {
        let (_t, mut app) = with_a_sky("mood-give");
        assert!(app.mood_give().is_err(), "there is none to give");
        app.mood_set(Ask { strong: 0.7, ..Ask::of(Mood::Dust) }).unwrap();
        app.mood_give().unwrap();
        app.mood_clear().unwrap();
        app.mood_give_tick();
        assert_eq!((app.mood_giving(), app.mood_now()), (Some("Dust"), None), "it is not for the level it is from");
        // Another level than the one it is from is open.
        app.mood.gift.as_mut().unwrap().from = Some("another".into());
        app.mood_give_tick();
        assert_eq!((app.mood_giving(), app.mood_now().map(|ask| ask.strong)), (None, Some(0.7)));
        assert!(app.environment_undo_redo(true));
        assert_eq!(app.mood_now(), None);
    }
}
