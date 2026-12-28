//! Moods (docs/apps/studio/level-mood.md): one pick for the whole look of a
//! level, all in one step of Undo. The level's own sky is kept and only
//! changed: a level of the disc is opened as a document of the pieces it is
//! made of first. A mood that is pointed at is in the picture for as long as it
//! is, by the same way as a ready-made look (`app::looks`).

use std::path::Path;

use ::content::fog_doc::LevelFog;
use hostfs as fs;
use level_mood::{Ask, Level, Row, Said, Which, change, changed};
use serde::{Deserialize, Serialize};
use sky_edit::{Wash, day};
use sky_light::exposure::{ExposureDoc, STOPS_MAX, TARGET_MAX, TARGET_MIN};
use sky_light::grade::{self, Grade};
use water_edit::{Op as WaterOp, Waters};

use super::environment::{self as env, clock, level_docs};
use super::kept::Kept;
use super::{App, clouds, water_look};
use crate::play::engine::Lighting;

mod lamps;
mod own;

/// The document, beside the level's sky in `sources/<map>/` of its package.
pub(super) const FILE: &str = "mood.json";
/// What the step is called.
const STEP: &str = "the mood";
const LOCKS: &str = "what the mood leaves alone";
pub(crate) const PICK_FIRST: &str = "Pick a mood first";
/// Why a row does nothing under Retail lighting.
const RETAIL: &str = "Retail lighting draws the level without it. Choose Evolve lighting to see it";
const NO_WATER: &str = "A mood leaves the water a level came with as it is. Give the level water of its own, and that goes with the mood";
/// Said when a mood is picked on a level that came with water.
const CAME_WITH: &str = "The water this level came with stays as it is. Only water you made goes with the mood";
const DRAWN_SKY: &str = "This sky is drawn, so its colours are the mood's own";

/// What the Mood tab has that is no part of the level.
pub struct Desk {
    /// The step a drag is.
    run: Option<u64>,
    /// The moods of the person's own.
    own: Kept<own::Shelf>,
    /// One that waits for the level that is opened next.
    gift: Option<own::Gift>,
}

impl Default for Desk {
    fn default() -> Desk {
        Desk { run: None, own: Kept::named(own::FILE), gift: None }
    }
}

/// What a level keeps of its mood, so that it is there when the level opens
/// again: which it is and what was locked, and both sides of the change, by
/// which it can still be made weaker or taken off and what was changed by hand
/// is known.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Held {
    #[serde(skip_serializing_if = "Option::is_none")]
    worn: Option<Worn>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    locked: Vec<Row>,
    /// How its water was given its looks.
    #[serde(skip_serializing_if = "water_look::Held::is_empty")]
    pub(super) water: water_look::Held,
}

impl Held {
    /// There is nothing in it to keep.
    pub(super) fn is_empty(&self) -> bool {
        *self == Held::default()
    }

    /// How the mood has the picture drawn.
    pub(super) fn picture(&self) -> Option<(Grade, ExposureDoc)> {
        self.worn.as_ref().map(|worn| (graded(&worn.last.picture), worn.exposure))
    }
}

/// What `sources` keep of a mood.
pub(super) fn read(sources: &Path) -> Result<Option<Held>, String> {
    let at = sources.join(FILE);
    let bytes = match fs::read(&at) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", at.display())),
    };
    serde_json::from_slice(&bytes).map(Some).map_err(|e| format!("{}: {e}", at.display()))
}

/// The mood a level has, and what it was given over.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Worn {
    ask: Ask,
    before: Level,
    fog_before: LevelFog,
    exposure_before: ExposureDoc,
    #[serde(default)]
    water_before: water_look::Held,
    /// What the mood made, so that what was changed by hand since is known.
    last: Level,
    fog: LevelFog,
    exposure: ExposureDoc,
    /// What the level's own sky is multiplied by now.
    wash: Wash,
    /// The hue its lamps were given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lamps: Option<[f32; 3]>,
}

/// What Undo puts back that is in no document of the level's own.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Before {
    held: Option<Held>,
    grade: Grade,
    exposure: ExposureDoc,
}

impl Before {
    pub(super) fn now(app: &App) -> Before {
        let draft = &app.pairing.environment.draft;
        Before { held: level_docs::mood(app).cloned(), grade: draft.grade, exposure: draft.exposure }
    }

    pub(super) fn put_back(self, app: &mut App) -> Result<(), String> {
        level_docs::keep_mood(app, self.held.unwrap_or_default())?;
        app.mood.run = None;
        put_picture(app, self.grade, self.exposure);
        Ok(())
    }
}

fn put_picture(app: &mut App, grade: Grade, exposure: ExposureDoc) {
    let draft = &mut app.pairing.environment.draft;
    (draft.grade, draft.exposure) = (grade, exposure);
    env::grade::renew(app);
}

/// What a pick did, in words.
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    pub is: String,
    /// What did not go, and the words that mean nothing.
    pub notes: Vec<String>,
}

/// One thing a mood sets, as the level has it.
#[derive(Clone, Debug, PartialEq)]
pub struct RowNow {
    pub row: Row,
    pub says: String,
    pub locked: bool,
    /// It was changed by hand since the mood was picked.
    pub changed: bool,
    /// Why it does nothing here.
    pub off: Option<&'static str>,
}

/// The eye steered `stops` brighter, with as much room to adapt.
fn brighter(had: ExposureDoc, stops: f32) -> ExposureDoc {
    let bound = |v: f32| (v + stops).clamp(-STOPS_MAX, STOPS_MAX);
    ExposureDoc {
        target: (had.target + stops).clamp(TARGET_MIN, TARGET_MAX),
        day_min: bound(had.day_min),
        day_max: bound(had.day_max),
        night_min: bound(had.night_min),
        night_max: bound(had.night_max),
        ..had
    }
}

/// The edits that make `next` of the looks of `now`.
fn water_ops(now: &Waters, next: &Waters) -> Vec<WaterOp> {
    let gone = now.looks.iter().filter(|look| !next.looks.iter().any(|l| l.name == look.name));
    let moved = next.looks.iter().filter(|look| !now.looks.contains(look));
    let put = moved.map(|look| WaterOp::PutLook { look: look.clone(), at: None });
    put.chain(gone.map(|look| WaterOp::RemoveLook { name: look.name.clone() })).collect()
}

/// `ice melt` is Ice melt.
pub(crate) fn capital(name: &str) -> String {
    let mut letters = name.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// The contrast and the colour of `picture`, as far as the renderer goes.
fn graded(picture: &level_mood::Picture) -> Grade {
    let within = |v: f32, [least, most]: [f32; 2]| v.clamp(least, most);
    Grade { contrast: within(picture.contrast, grade::CONTRAST), colour: within(picture.colour, grade::COLOUR) }
}

fn percent(share: f32) -> String {
    format!("{:.0}%", share * 100.0)
}

impl App {
    /// Why the level can be given no mood.
    pub fn mood_off(&self) -> Option<String> {
        self.look_off().or_else(|| level_docs::mood_unread(self))
    }

    fn mood_worn(&self) -> Option<&Worn> {
        level_docs::mood(self)?.worn.as_ref()
    }

    /// The mood the level has, how strong it is and what is mixed in.
    pub fn mood_now(&self) -> Option<Ask> {
        self.mood_worn().map(|worn| worn.ask.clone())
    }

    /// `mood` as strong as a press of its card gives it: as the one of the
    /// twelve before it was. One a person kept is all of itself.
    pub fn mood_ask(&self, mood: Which) -> Ask {
        let had = self.mood_worn().map(|worn| &worn.ask).filter(|had| matches!((&had.mood, &mood), (Which::Of(_), Which::Of(_))));
        let strong = had.map_or(mood.usual(), |had| had.strong);
        Ask { strong, ..Ask::of(mood) }
    }

    /// It in words, as the level's list has it: "Golden hour".
    pub fn mood_said(&self) -> Option<String> {
        let ask = &self.mood_worn()?.ask;
        let mix = ask.mix.as_ref().map(|(other, share)| format!(" with {} of {}", percent(*share), self.mood_name(other)));
        Some(format!("{}{}", self.mood_name(&ask.mood), mix.unwrap_or_default()))
    }

    /// The rows a mood that is picked leaves alone.
    pub fn mood_locked(&self) -> &[Row] {
        level_docs::mood(self).map_or(&[], |held| &held.locked)
    }

    /// Leaves one more row alone, or one less. One step of Undo.
    pub fn mood_lock(&mut self, row: Row, on: bool) -> Result<(), String> {
        let mut locked = self.mood_locked().to_vec();
        locked.retain(|had| *had != row);
        if on {
            locked.push(row);
        }
        self.mood_lock_only(locked)
    }

    /// Leaves these rows alone and no other. One step of Undo.
    pub fn mood_lock_only(&mut self, rows: Vec<Row>) -> Result<(), String> {
        self.mood_lock_in(rows, self.environment_run(), LOCKS)
    }

    fn mood_lock_in(&mut self, mut locked: Vec<Row>, run: u64, what: &'static str) -> Result<(), String> {
        locked.sort_unstable();
        locked.dedup();
        if locked == self.mood_locked() {
            return Ok(());
        }
        let before = Before::now(self);
        self.mood_keep(|held| held.locked = locked)?;
        self.level_mood_noted(run, what, before);
        Ok(())
    }

    /// Changes what the level keeps of its mood.
    pub(super) fn mood_keep(&mut self, change: impl FnOnce(&mut Held)) -> Result<(), String> {
        let had = level_docs::mood(self).cloned().unwrap_or_default();
        let mut held = had.clone();
        change(&mut held);
        if held == had {
            return Ok(());
        }
        level_docs::keep_mood(self, held)
    }

    /// The level's water as its mood left it. None under a mood that leaves
    /// water as it is.
    pub(super) fn mood_waters(&self) -> Option<&Waters> {
        let worn = self.mood_worn()?;
        worn.last.water.as_ref().filter(|_| worn.ask.water().is_some())
    }

    /// Whether a mood that is picked gives the level's own water its look.
    pub fn water_goes_with_mood(&self) -> bool {
        !self.mood_locked().contains(&Row::Water)
    }

    /// Has the level's own water go with its mood, from now on, or leaves it as
    /// it is. One step of Undo.
    pub fn water_go_with_mood(&mut self, on: bool) -> Result<(), String> {
        if on == self.water_goes_with_mood() {
            return Ok(());
        }
        let mut locked = self.mood_locked().to_vec();
        locked.retain(|row| *row != Row::Water);
        if !on {
            locked.push(Row::Water);
        }
        self.mood.run = None;
        let run = self.environment_run();
        self.mood_lock_in(locked, run, LOCKS)?;
        let Some(ask) = self.mood_now().filter(|_| on && self.water_to_change().is_some()) else { return Ok(()) };
        let done = self.mood_put(ask, Some(Row::Water), run);
        if done.is_err() {
            self.level_colours_take_back(run)?;
        }
        done.map(drop)
    }

    /// The level as it is, and what is to be said of the sky it was opened as.
    fn mood_level(&mut self) -> Result<(Level, Vec<String>), String> {
        let (sky, notes) = self.sky_to_change()?;
        let worn = self.mood_worn();
        let picture = level_mood::Picture {
            stops: worn.map_or(0.0, |worn| worn.last.picture.stops),
            contrast: self.pairing.environment.draft.grade.contrast,
            colour: self.pairing.environment.draft.grade.colour,
        };
        let wash = worn.map_or_else(Wash::default, |worn| worn.wash);
        Ok((Level { sky, wash, water: self.water_to_change(), lamps: lamps::of_level(self), picture }, notes))
    }

    /// What was changed by hand since the mood was picked.
    fn mood_changed(&self, worn: &Worn, now: &Level) -> Vec<Row> {
        let mut rows = changed(&worn.last, now);
        let mut also = |row: Row, is: bool| {
            if is && !rows.contains(&row) {
                rows.push(row);
            }
        };
        also(Row::Fog, self.session.fog().is_some_and(|fog| fog.air != worn.fog.air));
        also(Row::Picture, self.pairing.environment.draft.exposure != worn.exposure);
        rows
    }

    /// What `ask` makes of the level, over what it was before any mood, and the
    /// rows it leaves alone. The same mood at another strength leaves alone what
    /// was changed by hand as well.
    ///
    /// `back` is a row that gets the mood's own again. The last rows of the
    /// answer are those that were changed by hand and still are.
    fn mood_of(&mut self, ask: &Ask, back: Option<Row>) -> Result<(Worn, level_mood::Change, Vec<Row>, Vec<Row>), String> {
        let (now, mut notes) = self.mood_level()?;
        let mut keep = self.mood_locked().to_vec();
        let exposure = self.pairing.environment.draft.exposure;
        let same = self.mood_worn().is_some_and(|worn| worn.ask.mood.is(&ask.mood));
        let mut hand = Vec::new();
        let mut worn = match self.mood_worn() {
            Some(worn) => {
                if same {
                    hand = self.mood_changed(worn, &now);
                    keep.extend(&hand);
                }
                worn.clone()
            }
            None => {
                let fog = self.session.fog().cloned().ok_or("Open a level first")?;
                let (before, last, wash) = (now.clone(), now.clone(), now.wash);
                let water_before = level_docs::mood(self).map(|held| held.water.clone()).unwrap_or_default();
                Worn { ask: ask.clone(), before, last, wash, exposure_before: exposure, exposure, water_before, lamps: None, fog_before: fog.clone(), fog }
            }
        };
        keep.retain(|row| Some(*row) != back);
        hand.retain(|row| Some(*row) != back);
        let mut change = change(&worn.before, &worn.last, &now, ask, &keep);
        worn.last = if same { level_mood::left(&worn.last, &now, &change.level, &hand) } else { change.level.clone() };
        worn.before.water = change.water.take();
        worn.before.lamps = std::mem::take(&mut change.lamps);
        notes.append(&mut change.notes);
        change.notes = notes;
        Ok((worn, change, keep, hand))
    }

    /// Shows the level under a mood. Asked for each frame, and gone soon after
    /// the last.
    pub fn mood_show(&mut self, mood: &Which) {
        let ask = self.mood_ask(mood.clone());
        if let Ok((_, change, ..)) = self.mood_of(&ask, None) {
            self.sky_show(change.level.sky);
        }
    }

    /// Gives the level a mood, in one step of Undo or none of it.
    pub fn mood_set(&mut self, ask: Ask) -> Result<Done, String> {
        self.mood.run = None;
        self.mood_put(ask, None, self.environment_run())
    }

    /// Gives the level a mood that leaves these rows alone and no other, in one
    /// step of Undo or none of it. At no strength it takes the mood off.
    pub fn mood_set_but(&mut self, ask: Ask, locked: Vec<Row>) -> Result<Done, String> {
        self.mood.run = None;
        let run = self.environment_run();
        self.mood_lock_in(locked, run, STEP)?;
        let done = self.mood_put(ask, None, run);
        if done.is_err() {
            self.level_colours_take_back(run)?;
        }
        done
    }

    /// The mood there is, so strong. A drag that began is one step.
    pub fn mood_strong(&mut self, strong: f32, begin: bool) -> Result<Done, String> {
        let ask = self.mood_now().ok_or(PICK_FIRST)?;
        let run = self.mood_run(begin);
        self.mood_put(Ask { strong: strong.clamp(0.01, 1.0), ..ask }, None, run)
    }

    /// The mood there is with a share of another in it, or of none.
    pub fn mood_mix(&mut self, mix: Option<(Which, f32)>, begin: bool) -> Result<Done, String> {
        let ask = self.mood_now().ok_or(PICK_FIRST)?;
        let run = self.mood_run(begin);
        self.mood_put(Ask { mix, ..ask }, None, run)
    }

    /// The mood's own again for a row that was changed by hand.
    pub fn mood_back(&mut self, row: Row) -> Result<Done, String> {
        let ask = self.mood_now().ok_or(PICK_FIRST)?;
        self.mood.run = None;
        self.mood_put(ask, Some(row), self.environment_run())
    }

    pub(super) fn mood_run(&mut self, begin: bool) -> u64 {
        let run = self.mood.run.filter(|_| !begin).unwrap_or_else(|| self.environment_run());
        self.mood.run = Some(run);
        run
    }

    /// Takes the mood off: the level is as it was before any, but for what was
    /// changed by hand and what is locked. One step of Undo.
    pub fn mood_clear(&mut self) -> Result<Done, String> {
        let ask = self.mood_now().ok_or("The level has no mood")?;
        self.mood.run = None;
        self.mood_put(Ask { strong: 0.0, ..ask }, None, self.environment_run())
    }

    /// Gives the level what `words` ask for: "moody at dusk with a rough sea".
    /// The name of one the person kept is that one.
    pub fn mood_words(&mut self, words: &str) -> Result<Done, String> {
        if let Some(mood @ Which::Own(_)) = self.mood_called(words) {
            return self.mood_set(self.mood_ask(mood));
        }
        let said = level_mood::read(words);
        if said.is_empty() {
            let say = "Say a mood, and an hour or a water with it: \u{201c}moody at dusk with a rough sea\u{201d}";
            return Err(said.problem().unwrap_or_else(|| say.into()));
        }
        let unknown = said.problem();
        let Said { mood, strong, water, beside, .. } = said;
        self.mood.run = None;
        let run = self.environment_run();
        let mut notes = Vec::new();
        if let Some(mood) = mood {
            let ask = Ask { strong: strong.unwrap_or(level_mood::USUAL), ..Ask::of(mood) };
            notes.extend(self.mood_put(ask, None, run)?.notes);
        }
        if !beside.is_empty() {
            notes.extend(self.weather_put(&beside, run)?.notes);
        }
        if let Some(look) = water {
            match self.water_to_change() {
                Some(now) => {
                    let ops = water_ops(&now, &level_mood::watered(&now, look));
                    self.level_waters_change(run, &ops, None)?;
                }
                None => notes.push(NO_WATER.into()),
            }
        }
        notes.extend(unknown);
        notes.dedup();
        Ok(Done { is: self.mood_said().or_else(|| self.weather_said()).unwrap_or_default(), notes })
    }

    /// What the level's own sky is multiplied by, moved by hand. A drag that
    /// began is one step.
    pub fn mood_wash(&mut self, wash: Wash, begin: bool) -> Result<(), String> {
        let worn = self.mood_worn().ok_or(PICK_FIRST)?.clone();
        let run = self.mood_run(begin);
        let (now, _) = self.mood_level()?;
        let fog = self.session.fog().cloned().ok_or("Open a level first")?;
        let before = Before::now(self);
        self.level_look_change(run, STEP, now.wear(wash).sky, fog, None)?;
        self.mood_keep(|held| held.worn = Some(Worn { wash, ..worn }))?;
        self.level_mood_noted(run, STEP, before);
        Ok(())
    }

    /// The level's own contrast and strength of colour, moved by hand. A drag
    /// that began is one step.
    pub fn mood_grade(&mut self, grade: Grade, begin: bool) -> Result<(), String> {
        grade.check()?;
        let run = self.mood_run(begin);
        let before = Before::now(self);
        put_picture(self, grade, self.pairing.environment.draft.exposure);
        self.level_mood_noted(run, STEP, before);
        Ok(())
    }

    pub fn mood_wash_now(&self) -> Wash {
        self.mood_worn().map_or_else(Wash::default, |worn| worn.wash)
    }

    fn mood_put(&mut self, ask: Ask, back: Option<Row>, run: u64) -> Result<Done, String> {
        if let Some(why) = self.mood_off() {
            return Err(why);
        }
        let new = self.level_sky().is_none();
        let (worn, level_mood::Change { level, mut notes, .. }, keep, hand) = self.mood_of(&ask, back)?;
        let none = ask.strong <= 0.0;
        let free = |row: Row| !keep.contains(&row);
        let layer = free(Row::Clouds).then(|| clouds::of_look(self, &level.sky)).flatten();
        let mut fog = self.fog_of_weather(&level.sky, free(Row::Fog), free(Row::Wind))?;
        if none && free(Row::Fog) {
            fog.air = worn.fog_before.air.clone();
        }
        let watered = level.water.is_some() && free(Row::Water);
        let water = match (self.water_to_change(), &level.water) {
            (Some(now), Some(next)) => water_ops(&now, next),
            _ => Vec::new(),
        };
        let exposure = if free(Row::Picture) {
            brighter(worn.exposure_before, level.picture.stops)
        } else {
            self.pairing.environment.draft.exposure
        };
        let grade = graded(&level.picture);
        // It says nothing of water, which is as it was before any mood.
        let leaves = ask.water().is_none();
        let before = Before::now(self);
        self.fog_let_go();
        self.level_look_change(run, STEP, level.sky.clone(), fog, layer)?;
        // From here on the step is there: what follows joins it, and if it is
        // refused the step is taken back.
        let mut done = if water.is_empty() { Ok(()) } else { self.level_waters_change(run, &water, None) };
        let lamps = lamps::writes(self, &level.lamps);
        if done.is_ok() && !lamps.is_empty() {
            done = self.level_colours_change(run, &[], &[], lamps);
        }
        if let Err(why) = done {
            self.level_colours_take_back(run)?;
            return Err(why);
        }
        put_picture(self, grade, exposure);
        // What was changed by hand is told by what the mood left, not by what
        // is there now.
        let fog = self.session.fog().filter(|_| !hand.contains(&Row::Fog)).cloned().unwrap_or(worn.fog);
        let exposure = if hand.contains(&Row::Picture) { worn.exposure } else { exposure };
        let lamps = if free(Row::Lamps) { ask.lamps().filter(|_| !level.lamps.is_empty()) } else { worn.lamps };
        let worn = Worn { ask, wash: level.wash, fog, exposure, lamps, ..worn };
        let looks = if none || leaves { worn.water_before.clone() } else { Default::default() };
        self.mood_keep(|held| {
            held.worn = Some(worn).filter(|_| !none);
            if watered {
                held.water.picked_as(looks);
            }
        })?;
        if before != Before::now(self) {
            self.level_mood_noted(run, STEP, before);
        }
        self.show_nothing();
        if !none && !leaves && free(Row::Water) && !self.water.built_in.is_empty() {
            notes.push(CAME_WITH.into());
        }
        if new && !none {
            notes.push("The level's own sky is kept, and changed from here on".into());
        }
        Ok(Done { is: self.mood_said().unwrap_or_else(|| "No mood".into()), notes })
    }

    /// Whether the level is drawn by Retail lighting.
    fn mood_retail(&self) -> bool {
        self.pairing.engine.lighting == Some(Lighting::Retail)
    }

    fn mood_row_off(&self, row: Row, level: &Level) -> Option<&'static str> {
        let ours = matches!(row, Row::Clouds | Row::Fog | Row::Falls | Row::Wind);
        if self.mood_retail() && (ours || row.only_evolve()) {
            return Some(RETAIL);
        }
        match row {
            Row::Water if level.water.is_none() => Some(NO_WATER),
            Row::Lamps if level.lamps.is_empty() => Some(lamps::NO_LAMPS),
            Row::Tint | Row::Temperature | Row::Brightness if !has_own(&level.sky) => Some(DRAWN_SKY),
            _ => None,
        }
    }

    /// What the mood set, a row each, as the level has it now.
    pub fn mood_rows(&mut self) -> Vec<RowNow> {
        let Some(worn) = self.mood_worn().cloned() else { return Vec::new() };
        let Ok((now, _)) = self.mood_level() else { return Vec::new() };
        let changed = self.mood_changed(&worn, &now);
        let goes = now.water.is_some() && self.water_goes_with_mood() && !changed.contains(&Row::Water);
        let water = worn.ask.water().filter(|_| goes);
        let row = |row: Row| RowNow {
            row,
            says: match row {
                Row::Water if water.is_some() => water.map(capital).unwrap_or_default(),
                _ => says(row, &now, &worn),
            },
            locked: self.mood_locked().contains(&row),
            changed: changed.contains(&row),
            off: self.mood_row_off(row, &now),
        };
        Row::ALL.map(row).to_vec()
    }
}

/// There is something in the sky that is not drawn from numbers.
fn has_own(sky: &sky_edit::Sky) -> bool {
    use sky_edit::Kind;
    let own = |kind: &Kind| matches!(kind, Kind::Piece(_) | Kind::Ring(_) | Kind::Planet(_) | Kind::Far(_));
    matches!(sky.backdrop, sky_edit::Backdrop::Picture(_)) || sky.layers.iter().any(|layer| own(&layer.kind))
}

/// What the level has of a row, in a few words.
fn says(row: Row, level: &Level, worn: &Worn) -> String {
    let sky = &level.sky;
    let hour = sky.day.hour(0.0);
    let at = |n: &sky_edit::Number| day::at(n, hour);
    let around = sky.fog.iter().find(|fog| matches!(fog.area, sky_edit::Area::Everywhere));
    match row {
        Row::Hour => format!("{}, sun {:.0}\u{b0} up", clock(hour), sky_edit::angles(sky.day.sun(hour))[1]),
        Row::Tint => {
            let [r, g, b] = level.wash.tint.map(|v| v * 100.0);
            format!("Red {r:.0}%, green {g:.0}%, blue {b:.0}%")
        }
        Row::Temperature if level.wash.warmth.abs() < 0.5 => "As it was".into(),
        Row::Temperature if level.wash.warmth > 0.0 => format!("{:.0} warmer", level.wash.warmth),
        Row::Temperature => format!("{:.0} colder", -level.wash.warmth),
        Row::Brightness => percent(level.wash.bright),
        Row::Clouds => {
            let cover = sky.layers.iter().rev().find_map(|layer| match &layer.kind {
                sky_edit::Kind::Clouds(clouds) if !layer.hidden => Some(at(&clouds.cover)),
                _ => None,
            });
            cover.map_or_else(|| "None".into(), |cover| format!("{} of the sky", percent(cover)))
        }
        Row::Sun if at(&sky.sun.strength) < 0.02 && at(&sky.light.moon) > 0.1 => {
            format!("Moonlight, {} of the sun's", percent(at(&sky.light.moon)))
        }
        Row::Sun => percent(at(&sky.sun.strength)),
        Row::Light => match &sky.light.above {
            Some(above) => {
                let [r, g, b] = day::at(above, hour);
                percent((0.2126 * r + 0.7152 * g + 0.0722 * b) * at(&sky.light.strength))
            }
            None => "The sky's own".into(),
        },
        Row::Fog => around.map_or_else(
            || "None".into(),
            |fog| format!("{:.0} to {:.0} units, {} thick", at(&fog.starts), at(&fog.full), percent(at(&fog.thickest))),
        ),
        Row::Falls => {
            let of = [("rain", &sky.weather.rain), ("snow", &sky.weather.snow), ("ash", &sky.weather.ash)];
            let mut falls: Vec<String> = of
                .into_iter()
                .filter(|(_, fall)| at(&fall.amount) > 0.005)
                .map(|(name, fall)| format!("{} {name}", percent(at(&fall.amount))))
                .collect();
            let often = at(&sky.weather.lightning.often);
            if often > 0.05 {
                falls.push(format!("{often:.0} strikes a minute"));
            }
            if falls.is_empty() { "None".into() } else { falls.join(", ") }
        }
        Row::Wind => format!("{:.1} units a second", at(&sky.wind.speed)),
        Row::Water => level.water.as_ref().map_or_else(|| "As it came".into(), |water| {
            let mut looks: Vec<String> = water.bodies.iter().map(|body| capital(&body.look)).collect();
            looks.sort_unstable();
            looks.dedup();
            if looks.is_empty() { capital(&water.level.look) } else { looks.join(", ") }
        }),
        Row::Lamps => {
            let has = level_mood::lamp::hue(&level.lamps);
            has.map(|has| worn.lamps.unwrap_or(has)).map_or("None", lamps::called).into()
        }
        Row::Sound => match sky.weather.sound.as_deref() {
            Some(sound) => sound.rsplit('\\').next().unwrap_or(sound).replace('_', " "),
            None => "None".into(),
        },
        Row::Picture => format!("{:+.1} stops", worn.last.picture.stops),
        Row::Contrast => percent(level.picture.contrast),
        Row::Colour => percent(level.picture.colour),
    }
}

#[cfg(test)]
#[path = "mood_tests.rs"]
mod tests;
