//! How the level's own water looks (docs/apps/studio/water-and-sky.md, "The
//! Water tool"): one of the looks every map has by a share, with a second one
//! mixed in, the parts of it that are locked, and whether it goes with the
//! level's mood. A look is the map's: all the water that has it changes with
//! it.
//!
//! Water is named by its id: a body's, [`LEVEL`] for all low ground, or none
//! for the water that is made next.

use serde::{Deserialize, Serialize};
use water_edit::{Body, LEVEL, Level, Look, Op, Part, Waters, Wear, dress};

use super::environment::level_docs;
use super::mood::Before;
use super::water_of::own_material;
use super::App;

/// What the step is called.
const STEP: &str = "how the water looks";
/// Why the look of water that is not there has no strength.
pub(crate) const DRAW_FIRST: &str = "Draw water or pick some first";
const NO_CARD: &str = "This look is the level's own. Press a card to say how much of it there is";
const ALL_BY_HAND: &str = "All of it was changed by hand. Press its card to begin with it again";

/// What a level keeps of how its water was given its looks, with its mood
/// (`app::mood`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Held {
    /// How each look was picked. One that is not here is all of itself.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    wears: Vec<Wear>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    locked: Vec<Part>,
}

impl Held {
    pub(super) fn is_empty(&self) -> bool {
        self.wears.is_empty() && self.locked.is_empty()
    }

    /// A mood gave the water its looks, or took them back: they were picked as
    /// in `from`.
    pub(super) fn picked_as(&mut self, from: Held) {
        self.wears = from.wears;
    }

    fn put(&mut self, wear: Wear) {
        self.wears.retain(|had| had.look != wear.look);
        self.wears.push(wear);
    }
}

/// A look of the map as the pane has it.
#[derive(Clone, Debug, PartialEq)]
pub struct LookNow {
    pub look: Look,
    pub wear: Wear,
    /// The mood gave it, by its name.
    pub mood: Option<String>,
    /// What it was left as by the pick or the mood; none for a look of the
    /// level's own.
    pub left: Option<Look>,
    /// What was changed by hand since.
    pub changed: Vec<Part>,
    /// Why there can be no more and no less of it.
    pub off: Option<String>,
}

/// The ops that make `look` a look of `waters`: none when it is one.
fn put_ops(waters: &Waters, look: Look) -> Vec<Op> {
    if waters.look(&look.name).as_ref() == Some(&look) {
        return Vec::new();
    }
    // As every map has it, it is no look of this one's own.
    if Look::preset(&look.name).as_ref() == Some(&look) {
        return vec![Op::RemoveLook { name: look.name }];
    }
    vec![Op::PutLook { look, at: None }]
}

impl App {
    /// The water of the level's own that looks can be given to: what was
    /// poured, and ground that is under water to a height.
    pub(super) fn water_to_change(&self) -> Option<Waters> {
        let waters = self.level_water().cloned().unwrap_or_default();
        (self.water_everywhere() || !waters.bodies.is_empty()).then_some(waters)
    }

    /// The name of the look the water `on` has.
    pub fn water_look_of(&self, on: Option<&str>) -> Result<String, String> {
        match on {
            None => Ok(self.water.pools.next_look()),
            Some(LEVEL) => Ok(self.level_water().map_or_else(Level::default, |w| w.level.clone()).look),
            Some(id) => {
                let body = self.level_water().and_then(|w| w.body(id));
                body.map(|body| body.look.clone()).ok_or_else(|| format!("The level has no water {id}"))
            }
        }
    }

    /// The parts a look that is picked leaves as they are.
    pub fn water_look_locked(&self) -> &[Part] {
        level_docs::mood(self).map_or(&[], |held| &held.water.locked)
    }

    /// Leaves these parts alone and no other. One step of Undo.
    pub fn water_look_lock_only(&mut self, mut parts: Vec<Part>) -> Result<(), String> {
        parts.sort_unstable();
        parts.dedup();
        self.water_look_put(self.environment_run(), &[], |held| held.locked = parts)
    }

    /// Leaves one more part alone, or one less.
    pub fn water_look_lock(&mut self, part: Part, on: bool) -> Result<(), String> {
        let mut parts = self.water_look_locked().to_vec();
        parts.retain(|had| *had != part);
        if on {
            parts.push(part);
        }
        self.water_look_lock_only(parts)
    }

    /// The look `name` of the map: how it was picked, and what of it was
    /// changed by hand.
    pub fn water_look_now(&self, name: &str) -> Option<LookNow> {
        let look = self.level_water().map_or_else(|| Look::preset(name), |waters| waters.look(name))?;
        let picked = level_docs::mood(self).and_then(|held| held.water.wears.iter().find(|wear| wear.look == name));
        let by_mood = self.mood_waters().filter(|_| picked.is_none() && self.water_goes_with_mood());
        let mood = by_mood.and_then(|_| self.mood_now()).map(|ask| self.mood_name(&ask.mood).to_owned());
        let wear = picked.cloned().unwrap_or_else(|| Wear::whole(name));
        let left = by_mood.map_or_else(|| wear.made(), |waters| waters.look(name));
        let changed = left.as_ref().map(|left| dress::changed(left, &look)).unwrap_or_default();
        let locked = self.water_look_locked();
        let by_hand = !changed.is_empty() && Part::ALL.iter().all(|part| changed.contains(part) || locked.contains(part));
        let off = if let Some(why) = own_material(&look) {
            Some(why.to_owned())
        } else if let Some(mood) = &mood {
            Some(format!("{mood} says how it looks. Take the tick off Goes with the mood to say it here"))
        } else if left.is_none() {
            Some(NO_CARD.to_owned())
        } else {
            by_hand.then(|| ALL_BY_HAND.to_owned())
        };
        Some(LookNow { look, wear, mood, left, changed, off })
    }

    /// Gives the water `on` the look `name`, but for what is locked, and with
    /// `whole` all water of the level's own. The one it has already is as it
    /// came again. One step of Undo.
    pub fn water_look_pick(&mut self, on: Option<&str>, name: &str, whole: bool) -> Result<(), String> {
        self.water_look_pick_in(self.environment_run(), on, name, whole)
    }

    fn water_look_pick_in(&mut self, run: u64, on: Option<&str>, name: &str, whole: bool) -> Result<(), String> {
        let had = self.water_look_of(on)?;
        let is = self.water_look_now(name).ok_or_else(|| format!("There is no look of water called {name}"))?;
        let waters = self.level_water().cloned().unwrap_or_default();
        let here = on.is_some() || whole;
        // What a mood made of it is not what the card says.
        let again = here && (had == name || is.mood.is_some());
        let own = Wear::whole(name).made().filter(|_| again);
        let anew = own.is_some();
        let mut look = own.map_or(is.look.clone(), |made| Look { shore: is.look.shore, ..made });
        if let Some(was) = waters.look(&had).filter(|_| here) {
            for part in self.water_look_locked() {
                part.take(&mut look, &was);
            }
        }
        let mut ops = if here { put_ops(&waters, look) } else { Vec::new() };
        ops.extend(self.water_given(&waters, on, name, whole));
        self.water_look_put(run, &ops, |held| {
            if anew {
                held.put(Wear::whole(name));
            }
        })?;
        if on.is_none() {
            self.water.pools.look = Some(name.to_owned());
        }
        Ok(())
    }

    /// The ops that give the water `on`, or `whole` all of `waters`, the look
    /// `name`.
    fn water_given(&self, waters: &Waters, on: Option<&str>, name: &str, whole: bool) -> Vec<Op> {
        let look = || name.to_owned();
        let low = on == Some(LEVEL) || (whole && self.water_everywhere());
        let low = (low && waters.level.look != name).then(|| Op::Level { level: Level { look: look(), ..waters.level.clone() } });
        let bodies = waters.bodies.iter().filter(|body| (whole || on == Some(body.id.as_str())) && body.look != name);
        low.into_iter().chain(bodies.map(|body| Op::Put { body: Body { look: look(), ..body.clone() }, at: None })).collect()
    }

    /// Makes another look called `name` of the numbers of the one the water
    /// `on` has, and gives it that. One step of Undo.
    pub fn water_look_new(&mut self, on: Option<&str>, name: &str) -> Result<(), String> {
        let from = self.water_look_of(on)?;
        let is = self.water_look_now(&from).ok_or(NO_CARD)?;
        let waters = self.level_water().cloned().unwrap_or_default();
        let mut ops = vec![Op::PutLook { look: Look { name: name.to_owned(), ..is.look }, at: None }];
        ops.extend(self.water_given(&waters, on, name, false));
        self.water_look_put(self.environment_run(), &ops, |held| held.put(Wear { look: name.to_owned(), ..is.wear }))?;
        if on.is_none() {
            self.water.pools.look = Some(name.to_owned());
        }
        Ok(())
    }

    /// So much of the look the water `on` has. A drag that began is one step.
    pub fn water_look_strong(&mut self, on: Option<&str>, strong: f32, begin: bool) -> Result<(), String> {
        let run = self.mood_run(begin);
        self.water_look_wear(run, on, |wear| wear.strong = strong.clamp(0.0, 1.0))
    }

    /// A look, how strong it is and what is mixed in, all in one step of Undo
    /// or none of it. What is not given stays.
    pub fn water_look_ask(&mut self, on: Option<&str>, look: Option<&str>, strong: Option<f32>, mix: Option<Option<(String, f32)>>, whole: bool) -> Result<(), String> {
        let how = strong.is_some() || mix.is_some();
        if how && on.is_none() {
            return Err(DRAW_FIRST.to_owned());
        }
        let run = self.environment_run();
        if let Some(look) = look {
            self.water_look_pick_in(run, on, look, whole)?;
        }
        if !how {
            return Ok(());
        }
        let done = self.water_look_wear(run, on, |wear| {
            wear.strong = strong.unwrap_or(wear.strong).clamp(0.0, 1.0);
            if let Some(mix) = mix {
                wear.mix = mix;
            }
        });
        if done.is_err() {
            self.level_colours_take_back(run)?;
        }
        done
    }

    /// A share of a second look in it, or of none.
    pub fn water_look_mix(&mut self, on: Option<&str>, mix: Option<(String, f32)>, begin: bool) -> Result<(), String> {
        let run = self.mood_run(begin);
        self.water_look_wear(run, on, |wear| wear.mix = mix)
    }

    fn water_look_wear(&mut self, run: u64, on: Option<&str>, change: impl FnOnce(&mut Wear)) -> Result<(), String> {
        if on.is_none() {
            return Err(DRAW_FIRST.to_owned());
        }
        let name = self.water_look_of(on)?;
        let now = self.water_look_now(&name).ok_or(NO_CARD)?;
        if let Some(why) = now.off {
            return Err(why);
        }
        let mut wear = now.wear;
        change(&mut wear);
        if let Some((other, _)) = &wear.mix
            && Look::preset(other).is_none()
        {
            return Err(format!("No map has a look of water called {other} to mix in"));
        }
        let made = wear.made().ok_or(NO_CARD)?;
        let locked = self.water_look_locked();
        let mut look = now.look;
        for part in Part::ALL.into_iter().filter(|part| !now.changed.contains(part) && !locked.contains(part)) {
            part.take(&mut look, &made);
        }
        let ops = put_ops(&self.level_water().cloned().unwrap_or_default(), look);
        self.water_look_put(run, &ops, |held| held.put(wear))
    }

    /// The pick's own again for a part that was changed by hand.
    pub fn water_look_back(&mut self, on: Option<&str>, part: Part) -> Result<(), String> {
        let now = self.water_look_now(&self.water_look_of(on)?).ok_or(NO_CARD)?;
        let left = now.left.ok_or(NO_CARD)?;
        let mut look = now.look;
        part.take(&mut look, &left);
        let ops = put_ops(&self.level_water().cloned().unwrap_or_default(), look);
        self.water_look_put(self.environment_run(), &ops, |_| {})
    }

    /// Gives the water `on` what `words` ask for: "rough and dark". Answers
    /// what of them means nothing. One step of Undo.
    pub fn water_look_words(&mut self, on: Option<&str>, words: &str, whole: bool) -> Result<Vec<String>, String> {
        let said = dress::read(words);
        if said.is_empty() {
            return Err(said.problem().unwrap_or_else(|| "Say a water, or how it is: \u{201c}rough and dark\u{201d}".into()));
        }
        let had = Look::preset("lake").unwrap_or_else(|| Look::presets().remove(0));
        if on.is_none() && said.of(&had) != had {
            return Err(DRAW_FIRST.to_owned());
        }
        let run = self.environment_run();
        if let Some(look) = said.look {
            self.water_look_pick_in(run, on, look, whole)?;
        }
        if on.is_some() {
            let name = self.water_look_of(on)?;
            let is = self.water_look_now(&name).ok_or(NO_CARD)?.look;
            let mut look = said.of(&is);
            for part in self.water_look_locked() {
                part.take(&mut look, &is);
            }
            let ops = put_ops(&self.level_water().cloned().unwrap_or_default(), look);
            self.water_look_put(run, &ops, |_| {})?;
        }
        Ok(said.problem().into_iter().collect())
    }

    /// Does `ops` and changes what the level keeps of its looks, as the step
    /// `run`, or neither.
    fn water_look_put(&mut self, run: u64, ops: &[Op], change: impl FnOnce(&mut Held)) -> Result<(), String> {
        if let Some(why) = level_docs::mood_unread(self) {
            return Err(why);
        }
        self.level_waters_change(run, ops, None)?;
        let before = Before::now(self);
        self.mood_keep(|held| change(&mut held.water))?;
        if before != Before::now(self) {
            self.level_mood_noted(run, STEP, before);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "water_look_tests.rs"]
mod tests;
