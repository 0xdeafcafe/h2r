//! Weather in one pick (docs/apps/studio/sky-weather.md). A card, or a few
//! plain words, sets the clouds, the sun, the light, the fog, the wind, what
//! falls, the lightning, the sound and the hour of the level's own sky, all in
//! one step of Undo. A card that is pointed at is in the picture for as long
//! as it is, by the same way as a ready-made look (`app::looks`).
//!
//! The sky a level was built with is kept: it is opened as a document of the
//! pieces it is made of, and the weather goes over it.

use std::sync::Arc;

use sky_edit::{Clock, Day, Sky};
use sky_weather::{Amount, Change, Now, Pick, Row, Weather};

use super::environment::clock;
use super::{App, clouds, light_sets};

/// What the step is called.
const STEP: &str = "the weather";

/// What the Weather tab has that is no part of the level.
#[derive(Debug, Default)]
pub struct Desk {
    /// The rows the next pick leaves alone, and the level they are of.
    locked: Vec<Row>,
    of: Option<String>,
    /// The step a drag of "How much" is.
    run: Option<u64>,
    /// The sky a level was built with, as a document, and what of it did not
    /// come across. Cutting it reads the disc, and a card asks each frame.
    built_with: Option<(Option<String>, Arc<(Sky, Vec<String>)>)>,
}

/// Why there is no sky from before to show.
const NOT_CHANGED: &str = "Nothing of the sky was changed";
const BUILT_WITH: &str = "Before its last change the level had the sky it was built with. Undo shows that";

/// What a pick did, in words.
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    /// The weather the level has now, and its hour.
    pub is: String,
    /// What changed.
    pub rows: Vec<Row>,
    /// What did not go, and the words that mean nothing.
    pub notes: Vec<String>,
}

impl App {
    /// Why the level can be given no weather.
    pub fn weather_off(&self) -> Option<String> {
        self.look_off()
    }

    /// The weather the level's own sky has. None for a level with none: its
    /// sky is the one it was built with, and nothing says what weather that is.
    pub fn weather_now(&self) -> Option<Now> {
        Some(sky_weather::now(self.level_sky()?, self.sky_hour()))
    }

    /// The weather and the hour, as the level's list has them: "Rain, 18:50".
    pub fn weather_said(&self) -> Option<String> {
        let now = self.weather_now()?;
        Some(format!("{}, {}", now.weather.name(), clock(self.sky_hour())))
    }

    /// The rows a pick leaves alone.
    pub fn weather_locked(&self) -> &[Row] {
        if self.weather.of == light_sets::map_of(self) { &self.weather.locked } else { &[] }
    }

    pub fn weather_lock(&mut self, row: Row, on: bool) {
        let mut locked = self.weather_locked().to_vec();
        locked.retain(|had| *had != row);
        if on {
            locked.push(row);
        }
        self.weather.of = light_sets::map_of(self);
        self.weather.locked = locked;
    }

    /// The sky a weather or a mood is put over, and what is to be said of it.
    /// A level with no document of its own has its own sky all the same: it is
    /// opened as one, the pieces it is made of, and never replaced. Only a map
    /// with no sky at all starts from a plain day.
    pub(super) fn sky_to_change(&mut self) -> Result<(Sky, Vec<String>), String> {
        if let Some(sky) = self.level_sky() {
            return Ok((sky.clone(), Vec::new()));
        }
        let hour = self.sky_hour();
        let at = |sky: Sky| Sky { day: Day { clock: Clock::Still { hour }, ..sky.day }, ..sky };
        if self.pairing.environment.own.sky_tags().is_empty() {
            return Ok((at(Sky::default()), Vec::new()));
        }
        let map = light_sets::map_of(self);
        let built = match &self.weather.built_with {
            Some((of, built)) if *of == map => Arc::clone(built),
            _ => {
                let opened = self.sky_open(None, None).map_err(|why| format!("The level's own sky could not be opened, so nothing was changed: {why}"))?;
                let mut sky = opened.sky;
                sky.fog.extend(opened.fog);
                let built = Arc::new((sky, opened.notes));
                self.weather.built_with = Some((map, Arc::clone(&built)));
                built
            }
        };
        Ok((at(built.0.clone()), built.1.clone()))
    }

    fn weather_of(&mut self, pick: &Pick, locked: &[Row]) -> Result<Change, String> {
        let (sky, mut notes) = self.sky_to_change()?;
        let mut change = sky_weather::change(&sky, pick, self.sky_hour(), locked).map_err(|e| e.to_string())?;
        notes.append(&mut change.notes);
        Ok(Change { notes, ..change })
    }

    /// Shows the level under a weather. Asked for each frame, and gone soon
    /// after the last.
    pub fn weather_show(&mut self, weather: Weather) {
        let pick = Pick { weather: Some(weather), ..Pick::default() };
        if let Ok(change) = self.weather_of(&pick, &self.weather_locked().to_vec()) {
            self.sky_show(change.sky);
        }
    }

    /// The weather and the hour of the sky before its last change, or why that
    /// cannot be shown.
    pub fn sky_before(&self) -> Result<String, &'static str> {
        let sky = self.sky_step().ok_or(NOT_CHANGED)?.sky().ok_or(BUILT_WITH)?;
        let hour = sky.day.hour(0.0);
        Ok(format!("{}, {}", sky_weather::now(sky, hour).weather.name(), clock(hour)))
    }

    /// Shows the level under the sky it had before the last change of it. Asked
    /// for each frame, as a weather is.
    pub fn sky_before_show(&mut self) {
        if let Some(sky) = self.sky_step().and_then(|step| step.sky()).cloned() {
            self.sky_show(sky);
        }
    }

    /// Gives the level what `pick` asks for, in one step of Undo or none of it.
    pub fn weather_set(&mut self, pick: &Pick) -> Result<Done, String> {
        self.weather.run = None;
        self.weather_put(pick, self.environment_run())
    }

    /// The weather there is, so much of it. A drag that began is one step.
    pub fn weather_much(&mut self, amount: f32, begin: bool) -> Result<Done, String> {
        let now = self.weather_now().ok_or("Pick a weather first")?;
        let run = match self.weather.run.filter(|_| !begin) {
            Some(run) => run,
            None => self.environment_run(),
        };
        self.weather.run = Some(run);
        self.weather_put(&Pick::of(now.weather, amount), run)
    }

    /// Gives the level what `words` ask for: "raining at dusk".
    pub fn weather_words(&mut self, words: &str) -> Result<Done, String> {
        let said = sky_weather::read(words);
        if said.pick.is_empty() {
            return Err(said.problem().unwrap_or_else(|| "Say a weather, a time, or both: \u{201c}raining at dusk\u{201d}".into()));
        }
        let mut done = self.weather_set(&said.pick)?;
        done.notes.extend(said.problem());
        Ok(done)
    }

    pub(super) fn weather_put(&mut self, pick: &Pick, run: u64) -> Result<Done, String> {
        if let Some(why) = self.weather_off() {
            return Err(why);
        }
        let new = self.level_sky().is_none();
        // A level's first sky has all of it: there is nothing of its own to
        // leave alone.
        let locked = if new { Vec::new() } else { self.weather_locked().to_vec() };
        let Change { sky, sets, rows, mut notes, .. } = self.weather_of(pick, &locked)?;
        let layer = sets.contains(&Row::Clouds).then(|| clouds::of_look(self, &sky)).flatten();
        let fog = self.fog_of_weather(&sky, new || sets.contains(&Row::Fog), new || sets.contains(&Row::Wind))?;
        if sky.light.keeps_level {
            notes.push("This level keeps the light it was made with, so the sun and the sky do not light it".into());
        }
        if new {
            notes.push("The level has a sky of its own from here on".into());
        }
        self.fog_let_go();
        self.level_look_change(run, STEP, sky, fog, layer)?;
        self.show_nothing();
        Ok(Done { is: self.weather_said().unwrap_or_default(), rows, notes })
    }
}

#[cfg(test)]
impl App {
    /// The open level as one built with `sky`.
    pub(super) fn weather_built_with(&mut self, sky: Sky) {
        self.pairing.environment.own.has_a_sky_tag();
        self.weather.built_with = Some((light_sets::map_of(self), Arc::new((sky, Vec::new()))));
    }
}

/// A pick by its parts: the agent API's.
pub fn pick_of(weather: Option<Weather>, amount: Option<f32>, hour: Option<f32>) -> Pick {
    let amount = amount.map_or(Amount::Kept, Amount::Of);
    Pick { weather, amount, hour: hour.map(sky_weather::When::At), ..Pick::default() }
}

#[cfg(test)]
#[path = "weather_tests.rs"]
mod tests;
