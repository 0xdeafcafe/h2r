//! What the Fog tool does with mist that stands in one place
//! (docs/apps/studio/design/fog.md, "Mist in one place"): a box, a round, an
//! outline, a hollow filled to its brim, or what a brush painted.
//!
//! ```text
//!  a press or a drag ─► `viewport::mist_tool` ─┐
//!  the pane's list and its numbers ────────────┼─► here ─► the fog document
//!  `fog.place`, `fog.fill`, `fog.brush` ───────┘           (`app::level_fog`)
//! ```
//!
//! One is picked at a time. With none picked the pane is of the mist over the
//! whole level.

use std::sync::Arc;

use ::content::fog_doc::place::MAX_PLACES;
use ::content::fog_doc::{Clip, Dab, Floors, LevelFog, LevelMist, Number, Place, Shape, lowest};
use key_curves::{Keyed, Value};
use scenario_edit::geometry::{Ray, Vec3};
use sky_edit::day;

use super::App;
use super::day_rows::Of;
use super::level_fog::FogView;
use super::pools::words;
use super::rays::ground_hit;
use super::shortcuts::Command;
use super::world_tool::WorldTool;
use crate::viewport::stage::Mists;

/// How high new mist stands over the ground, in world units.
const HIGH: f32 = 1.0;
/// How much one dab of the brush adds in its middle, of all the mist.
const DAB: f32 = 0.2;
/// The brush's radius, in world units.
pub const SIZES: [f32; 2] = [0.25, 50.0];
/// How far a copy with nowhere to go lands from what it is of.
const BESIDE: f32 = 1.0;
/// Ground this far over or under a mist is still in it to a press.
const NEAR: f32 = 0.3;

const NO_PICK: &str = "Pick a mist first";
const NO_CHANGE: &str = "Nothing that can have a key was changed: change its colour, heights, sight or amount first";
const NO_HOLLOW: &str = "The ground runs off here, so there is nothing to fill. Press in a low place with higher ground all round it";
const NO_MIST: &str = "There is no mist here to thin";
const HAS_ONE: &str = "The level has a mist over all of it already";
pub(super) const RUNS: &str = "The day runs: let it stand still to change what has keys";

/// What a press on the ground makes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    /// Nothing: the level's air, by its ring and its arrow.
    #[default]
    Air,
    Box,
    Round,
    Draw,
    Hollow,
}

impl Way {
    /// In the order of their keys, 1 to 5.
    pub const ALL: [Way; 5] = [Way::Air, Way::Box, Way::Round, Way::Draw, Way::Hollow];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brush {
    Thicken,
    Thin,
}

/// What of a mist the pointer holds.
#[derive(Clone, Debug, PartialEq)]
pub enum Grip {
    /// A press that may become a box or a round: from there to here on the
    /// ground.
    Press { from: Option<Vec3>, to: Option<Vec3> },
    Corner(usize),
    Side(usize),
    /// The dashed line of its soft edge, taken so far inside of it.
    Edge { grab: f32 },
    /// Its arrow, which stood at `at` over ground at `base`, taken at `grab`
    /// along it.
    Height { at: Vec3, base: f32, grab: f32, floor: bool },
    /// Its knob, taken at so many degrees past how it was turned.
    Turn { from: f32 },
    Move { from: Vec3 },
    /// The brush: all its dabs, on ground near `z`.
    Paint { dabs: Vec<[f32; 2]>, z: f32, thin: bool },
}

/// Something held, by the button that went down at `pixel`.
#[derive(Clone, Debug, PartialEq)]
pub struct Hold {
    pub grip: Grip,
    pub pixel: [f32; 2],
    /// It went further than a press does by itself.
    pub moved: bool,
    /// The mist as it was when it was taken: each frame is made from that.
    pub was: Option<Box<Place>>,
}

/// What the tool holds.
#[derive(Clone, Debug)]
pub struct Placing {
    pub way: Way,
    pub brush: Option<Brush>,
    /// The brush's radius, in world units.
    pub size: f32,
    /// The id of the picked mist. With none it is the whole level's.
    pub picked: Option<String>,
    /// The picked corner of it, for Delete.
    pub corner: Option<usize>,
    pub hold: Option<Hold>,
    /// The corners of the outline being drawn.
    pub outline: Vec<Vec3>,
    /// Where the pointer is on the ground, and the mist it is on.
    pub cursor: Option<Vec3>,
    /// Where it last was there, for a ring round it while it is in the pane.
    pub last: Option<Vec3>,
    pub over: Option<String>,
    /// The picked keys of the day's rows, for Delete.
    pub keys: Vec<(Of, f32)>,
    /// The frame in which the day's pane last had the keyboard.
    pub day_at: Option<usize>,
    /// The picked mist, or the level's own, before the changes since it was
    /// picked or last had a key.
    pub(super) since: Option<Since>,
    /// The level's ground, kept while something is held.
    floors: Option<Arc<Floors>>,
}

impl Default for Placing {
    fn default() -> Self {
        Self {
            way: Way::Air,
            brush: None,
            size: 1.5,
            picked: None,
            corner: None,
            hold: None,
            outline: Vec::new(),
            cursor: None,
            last: None,
            over: None,
            keys: Vec::new(),
            day_at: None,
            since: None,
            floors: None,
        }
    }
}

impl Placing {
    /// Takes a way to make mist in hand. What was picked and the brush go.
    pub fn take(&mut self, way: Way) {
        *self = Self { way, size: self.size, last: self.last, ..Self::default() };
    }

    pub fn pick(&mut self, id: Option<String>) {
        if self.picked != id {
            self.since = None;
        }
        (self.picked, self.corner) = (id, None);
        self.keys.clear();
    }

    /// The day's pane has the keyboard, by the window's count of frames.
    pub fn day_has_keys(&self, frame: usize) -> bool {
        self.day_at.is_some_and(|at| (at..=at + 1).contains(&frame))
    }

    /// Takes the brush in hand, or puts it down when it is there.
    pub fn flip(&mut self, brush: Brush) {
        self.brush = (self.brush != Some(brush)).then_some(brush);
        self.outline.clear();
    }

    /// A step larger or smaller.
    pub fn resize(&mut self, up: bool) {
        let to = if up { self.size * 1.25 } else { self.size / 1.25 };
        self.size = ((to * 20.0).round() / 20.0).clamp(SIZES[0], SIZES[1]);
    }
}

/// What the keys and a row's menu do to the picked mist.
#[derive(Clone, Debug, PartialEq)]
pub enum FogAction {
    Copy,
    Cut,
    Paste(String),
    Duplicate,
    Remove,
}

/// A name no mist of `all` has, like `like`: `mist-1` goes on to `mist-2`, and
/// `Over the pit` to `Over the pit 2`.
fn free(all: &[Place], like: &str) -> String {
    let taken = |id: &str| all.iter().any(|p| p.id == id);
    if !taken(like) {
        return like.to_owned();
    }
    let stem = like.trim_end_matches(|c: char| c.is_ascii_digit());
    let stem = if stem.is_empty() { "mist-" } else { stem };
    let gap = if stem.ends_with(['-', ' ', '_']) { "" } else { " " };
    (2..).map(|n: u32| format!("{stem}{gap}{n}")).find(|id| !taken(id)).unwrap_or_default()
}

/// A height that goes up by so much all day.
fn raised(number: &Number, by: f32) -> Number {
    let mut next = number.clone();
    match &mut next {
        Keyed::Fixed(v) => *v += by,
        Keyed::Curve(curve) => {
            for n in 0..curve.keys().len() {
                // A height that is a number stays one.
                let _ = curve.set_value(n, curve.keys()[n].value + by);
            }
        }
    }
    next
}

/// `number` with a key at an hour, as it is then.
/// A mist as it was: the one that stood somewhere by that id, or the whole
/// level's.
#[derive(Clone, Debug)]
pub(super) enum Since {
    Place(Box<Place>),
    Mist(Box<LevelMist>),
}

/// `number` has a key at `hour` when it is not as it was. Whether it is not.
fn key_changed<V: Value + PartialEq>(number: &mut Keyed<V>, was: &Keyed<V>, hour: f32) -> bool {
    let changed = *number != *was;
    if changed {
        key_there(number, hour);
    }
    changed
}

pub(super) fn key_there<V: Value>(number: &mut Keyed<V>, hour: f32) {
    if day::key_at(number, hour).is_none()
        && let Some(next) = day::flipped(number, hour)
    {
        *number = next;
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Why mist cannot be put in one place, or changed there.
    pub fn mist_off(&self) -> Option<String> {
        self.fog_refusal().or_else(|| self.volumes_off().map(str::to_owned))
    }

    /// The mists that stand somewhere, in the list's order.
    pub fn placed_mists(&self) -> &[Place] {
        self.session.fog().map_or(&[], |fog| &fog.places)
    }

    /// The picked one, while the level still has it.
    pub fn placed_mist(&self) -> Option<&Place> {
        let id = self.fog.placing.picked.as_ref()?;
        self.placed_mists().iter().find(|p| p.id == *id)
    }

    /// Why a value with keys cannot be changed now: another would get one each
    /// frame.
    fn keyed_runs<V: Value>(&self, value: &Keyed<V>) -> Option<String> {
        (value.is_keyed() && self.pairing.environment.playing()).then(|| RUNS.to_owned())
    }

    /// The ground's triangles by where they are.
    fn mist_floors(&self) -> Arc<Floors> {
        let kept = self.fog.placing.floors.clone();
        kept.unwrap_or_else(|| Arc::new(Floors::of(self.session.world().0.iter().map(|t| t.p))))
    }

    /// The ground's height at a place of the map, nearest to `near`: the
    /// height sheet of a map made here, or the level's own surface.
    fn ground_by<'a>(&'a self, floors: &'a Floors, near: f32) -> impl Fn([f32; 2]) -> Option<f32> + 'a {
        move |p| self.terrain.on_ground(p).map(|g| g[2]).or_else(|| floors.at(p, near))
    }

    /// `place` on the ground it is over now, when it goes up and down with it.
    fn mist_laid(&self, place: Place, near: Option<f32>) -> Place {
        let Some(under) = &place.ground else { return place };
        let near = near.unwrap_or_else(|| under.at([0.5; 2]));
        let floors = self.mist_floors();
        place.laid(self.ground_by(&floors, near))
    }

    /// Changes a mist, or puts a new one in.
    pub fn mist_put(&mut self, place: Place) -> Result<(), String> {
        let was = self.placed_mists().iter().find(|p| p.id == place.id);
        if was.is_none() && self.placed_mists().len() >= MAX_PLACES {
            return Err(format!("A level holds {MAX_PLACES} mists that stand somewhere, and this one has them"));
        }
        // On other ground it has other heights under it.
        let same = was.is_some_and(|w| w.shape.frame() == place.shape.frame() && w.ground == place.ground);
        let place = if same { place } else { self.mist_laid(place, None) };
        let what = format!("the mist {}", words(&place.id));
        self.fog_edit(&what, |fog| match fog.places.iter_mut().find(|p| p.id == place.id) {
            Some(was) => *was = place,
            None => fog.places.push(place),
        })
    }

    /// `place` as one step of Undo of its own.
    fn mist_put_alone(&mut self, place: Place) -> Result<(), String> {
        self.fog_let_go();
        let done = self.mist_put(place);
        self.fog_let_go();
        done
    }

    /// New mist with the look of the mist the level has.
    fn mist_like(&self, place: Place) -> Place {
        let hour = self.mist_hour();
        let Some(mist) = self.level_mist() else { return place };
        Place { colour: day::at(&mist.colour, hour).into(), sight: day::at(&mist.sight, hour).into(), body: mist.body, ..place }
    }

    /// Mist of a shape from the lowest ground in it up, which is not in the
    /// level yet. `near` is a height the ground is by.
    pub fn mist_made(&self, id: impl Into<String>, shape: Shape, near: f32) -> Place {
        let floors = self.mist_floors();
        let floor = lowest(&shape, self.ground_by(&floors, near)).unwrap_or(near);
        self.mist_like(Place::new(id, shape, floor, floor + HIGH))
    }

    /// Lays [`App::mist_made`] over the level, and picks it. Answers its id.
    pub fn mist_new(&mut self, shape: Shape, near: f32) -> Result<String, String> {
        let id = free(self.placed_mists(), "mist-1");
        let place = self.mist_made(id.clone(), shape, near);
        self.mist_put_alone(place)?;
        self.fog.placing.pick(Some(id.clone()));
        Ok(id)
    }

    /// Fills the low place `at` is in up to its brim, and picks it.
    pub fn mist_fill(&mut self, at: Vec3) -> Result<String, String> {
        let floors = self.mist_floors();
        let id = free(self.placed_mists(), "mist-1");
        let filled = Place::filling(id.clone(), [at[0], at[1]], self.ground_by(&floors, at[2])).ok_or(NO_HOLLOW)?;
        let place = self.mist_like(filled);
        self.mist_put_alone(place)?;
        self.fog.placing.pick(Some(id.clone()));
        Ok(id)
    }

    /// Goes over the picked mist with the brush at `places`, on ground near
    /// `z`. With none picked it paints a new one on the ground: mist, or where
    /// there is to be none. The dabs until [`App::fog_let_go`] are one step.
    pub fn mist_dab(&mut self, places: &[[f32; 2]], radius: f32, z: f32, thin: bool) -> Result<(), String> {
        let Some(first) = places.first() else { return Ok(()) };
        if !(SIZES[0]..=SIZES[1]).contains(&radius) {
            return Err(format!("A brush is {} to {} units", SIZES[0], SIZES[1]));
        }
        // A stroke is made again from what was there before it, so the paint
        // is carried to a larger box once.
        let was = match &self.fog.placing.hold {
            Some(Hold { grip: Grip::Paint { .. }, was, .. }) => was.as_deref().cloned(),
            _ => self.placed_mist().cloned(),
        };
        let new = was.is_none();
        let id = self.fog.placing.picked.clone().filter(|_| self.fog.placing.hold.is_some());
        let id = id.unwrap_or_else(|| free(self.placed_mists(), "mist-1"));
        let place = match was {
            Some(place) => place,
            None if thin && self.placed_mists().is_empty() && self.level_mist().is_none() => return Err(NO_MIST.into()),
            None => {
                let shape = Shape::Painted { at: *first, size: [radius * 2.1; 2] };
                let place = Place::new(id, shape, 0.0, HIGH);
                let floor: Number = if thin { (-HIGH).into() } else { place.floor.clone() };
                self.mist_like(Place { keeps_out: thin, floor, ..place })
            }
        };
        // More of what keeps mist out is less mist.
        let by = if thin == place.keeps_out { DAB } else { -DAB };
        let dabs: Vec<Dab> = places.iter().map(|at| Dab { at: *at, radius, by }).collect();
        let mut next = place.dabbed(&dabs);
        if new {
            let floors = self.mist_floors();
            next = next.laid(self.ground_by(&floors, z));
        }
        let id = next.id.clone();
        self.mist_put(next)?;
        if new {
            self.fog.placing.pick(Some(id));
        }
        Ok(())
    }

    /// The outline that was drawn is mist.
    pub fn mist_close_outline(&mut self) -> Result<(), String> {
        let mut points: Vec<[f32; 2]> = Vec::new();
        let drawn = std::mem::take(&mut self.fog.placing.outline);
        let low = drawn.iter().map(|p| p[2]).fold(f32::INFINITY, f32::min);
        for p in &drawn {
            if points.last() != Some(&[p[0], p[1]]) {
                points.push([p[0], p[1]]);
            }
        }
        if points.len() < 3 {
            return Err("An outline has three corners or more".into());
        }
        self.mist_new(Shape::Outline { points }, low).map(drop)
    }

    /// Takes the picked keys of the day out. With none of those, or none that
    /// Undo has left, it is the picked corner, or the picked mist when no
    /// corner is or the shape could not do without it. An outline that is
    /// being drawn loses its last corner.
    pub fn mist_remove(&mut self) -> Result<(), String> {
        if self.fog.placing.outline.pop().is_some() {
            return Ok(());
        }
        let mut keys = std::mem::take(&mut self.fog.placing.keys);
        keys.retain(|(of, hour)| self.day_has_key(of, *hour));
        if !keys.is_empty() {
            return self.day_unkey(&keys);
        }
        let Some(place) = self.placed_mist().cloned() else { return Err(NO_PICK.into()) };
        let corner = self.fog.placing.corner.take();
        match corner.and_then(|n| place.shape.without(n)) {
            Some(shape) => self.mist_put_alone(place.reshaped(shape)),
            None => self.mist_take_out(&place.id),
        }
    }

    pub fn mist_take_out(&mut self, id: &str) -> Result<(), String> {
        self.fog_let_go();
        self.fog_edit(&format!("the mist {}", words(id)), |fog| fog.places.retain(|p| p.id != id))?;
        self.fog_let_go();
        if self.fog.placing.picked.as_deref() == Some(id) {
            self.fog.placing.pick(None);
        }
        Ok(())
    }

    /// Hides a mist here and in the game, or shows it. No id is the whole
    /// level's.
    pub fn mist_hide(&mut self, id: Option<&str>, hidden: bool) -> Result<(), String> {
        self.fog_let_go();
        let done = self.fog_edit("which mist shows", |fog| match id {
            Some(id) => fog.places.iter_mut().filter(|p| p.id == id).for_each(|p| p.hidden = hidden),
            None => fog.mist.iter_mut().for_each(|m| m.hidden = hidden),
        });
        self.fog_let_go();
        done
    }

    /// Hides every mist but one; again, shows them all.
    pub fn mist_only(&mut self, id: Option<&str>) -> Result<(), String> {
        fn others<'a>(fog: &'a mut LevelFog, id: Option<&str>) -> Vec<(bool, &'a mut bool)> {
            let whole = fog.mist.iter_mut().map(|m| (id.is_none(), &mut m.hidden));
            let placed = fog.places.iter_mut().map(|p| (id == Some(p.id.as_str()), &mut p.hidden));
            whole.chain(placed).collect()
        }
        self.fog_let_go();
        let done = self.fog_edit("which mist shows", |fog| {
            let mut all = others(fog, id);
            let alone = all.iter().all(|(this, hidden)| **hidden != *this);
            all.iter_mut().for_each(|(this, hidden)| **hidden = !alone && !*this);
        });
        self.fog_let_go();
        done
    }

    /// Puts a mist before the one that is at `slot` among those that stand
    /// somewhere, or last.
    pub fn mist_to(&mut self, id: &str, slot: usize) -> Result<(), String> {
        let from = self.placed_mists().iter().position(|p| p.id == id).ok_or(NO_PICK)?;
        // It leaves its own place first.
        let to = (slot - usize::from(slot > from)).min(self.placed_mists().len() - 1);
        if to == from {
            return Ok(());
        }
        self.fog_let_go();
        let done = self.fog_edit("the mists' order", |fog| {
            let place = fog.places.remove(from);
            fog.places.insert(to, place);
        });
        self.fog_let_go();
        done
    }

    /// Calls the picked mist `name`.
    pub fn mist_rename(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        let Some(id) = self.placed_mist().map(|p| p.id.clone()) else { return Err(NO_PICK.into()) };
        if name == id || name == words(&id) {
            return Ok(());
        }
        if self.placed_mists().iter().any(|p| p.id == name) {
            return Err(format!("Another mist is called {name}"));
        }
        self.fog_let_go();
        self.fog_edit("a mist's name", |fog| fog.places.iter_mut().filter(|p| p.id == id).for_each(|p| p.id = name.to_owned()))?;
        self.fog_let_go();
        self.fog.placing.pick(Some(name.to_owned()));
        Ok(())
    }

    /// The picked mist as text, for the clipboard.
    pub fn mist_copy(&self) -> Result<String, String> {
        let place = self.placed_mist().ok_or(NO_PICK)?;
        Ok(Clip { mists: vec![place.clone()] }.text())
    }

    /// Puts the mists `text` has in with the first of them at `at`, on the
    /// ground there, or beside where they were. One step of Undo.
    pub fn mist_paste(&mut self, text: &str, at: Option<Vec3>) -> Result<(), String> {
        let clip = Clip::read(text).ok_or("No mist is copied")?;
        let from = clip.mists[0].shape.middle();
        let by = at.map_or([BESIDE, -BESIDE], |to| [to[0] - from[0], to[1] - from[1]]);
        let floors = self.mist_floors();
        let hour = self.mist_hour();
        let mut all = self.placed_mists().to_vec();
        let mut last = None;
        for mist in &clip.mists {
            let mut next = mist.moved(by);
            next.id = free(&all, &mist.id);
            let near = at.map_or_else(|| next.heights(hour)[0], |to| to[2]);
            if next.ground.is_some() {
                next = self.mist_laid(next, at.map(|_| near));
            } else if at.is_some()
                && let Some(floor) = lowest(&next.shape, self.ground_by(&floors, near))
            {
                let up = floor - next.heights(hour)[0];
                (next.floor, next.ceiling) = (raised(&next.floor, up), raised(&next.ceiling, up));
            }
            last = Some(next.id.clone());
            all.push(next);
        }
        self.fog_let_go();
        self.fog_edit("pasted mist", |fog| fog.places = all)?;
        self.fog_let_go();
        self.fog.placing.pick(last);
        Ok(())
    }

    /// The picked mist lies over the whole level instead.
    pub fn mist_over_all(&mut self) -> Result<(), String> {
        if self.level_mist().is_some() {
            return Err(HAS_ONE.into());
        }
        let place = self.placed_mist().cloned().ok_or(NO_PICK)?;
        if place.keeps_out {
            return Err("It keeps mist out, so there is none of it to lay".into());
        }
        let over = place.ground.as_ref().map_or(0.0, |g| g.at([0.5; 2]));
        let mist = LevelMist {
            hidden: place.hidden,
            height: raised(&place.ceiling, over),
            colour: place.colour,
            sight: place.sight,
            amount: place.amount,
            deep: place.soft.max(0.05),
            body: place.body,
            ..self.usual_mist()
        };
        self.fog_let_go();
        self.fog_edit("the mist", |fog| {
            fog.places.retain(|p| p.id != place.id);
            fog.mist = Some(mist);
        })?;
        self.fog_let_go();
        self.fog.placing.pick(None);
        Ok(())
    }

    /// Sets how high the picked mist goes at this hour, or where it begins.
    pub fn mist_set_end(&mut self, floor: bool, z: f32) -> Result<(), String> {
        let hour = self.mist_hour();
        let mut place = self.placed_mist().cloned().ok_or(NO_PICK)?;
        let [low, high] = place.heights(hour);
        let (end, z) = if floor { (&mut place.floor, z.min(high - 0.01)) } else { (&mut place.ceiling, z.max(low + 0.01)) };
        if let Some(why) = self.keyed_runs(end) {
            return Err(why);
        }
        *end = day::turned(end, hour, z).ok_or("That is no height")?;
        self.mist_put(place)
    }

    /// Raises the ceiling of the picked mist, or the height of the level's.
    pub fn mist_lift(&mut self, by: f32) -> Result<(), String> {
        let hour = self.mist_hour();
        if let Some(place) = self.placed_mist() {
            let high = place.heights(hour)[1];
            return self.mist_set_end(false, high + by);
        }
        let Some(mist) = self.level_mist().cloned() else { return Err(NO_PICK.into()) };
        if let Some(why) = self.keyed_runs(&mist.height) {
            return Err(why);
        }
        let height = day::turned(&mist.height, hour, day::at(&mist.height, hour) + by).ok_or("That is no height")?;
        self.set_level_mist(Some(LevelMist { height, ..mist }))
    }

    /// The picked mist of `fog`, or the level's own, to tell what changes of
    /// it from here on. `None` while that is known.
    pub(super) fn mist_before(&self, fog: &LevelFog) -> Option<Since> {
        let placing = &self.fog.placing;
        match (&placing.picked, &placing.since) {
            (Some(id), Some(Since::Place(was))) if was.id == *id => None,
            (None, Some(Since::Mist(_))) => None,
            (Some(id), _) => fog.places.iter().find(|p| p.id == *id).map(|p| Since::Place(Box::new(p.clone()))),
            (None, _) => fog.mist.clone().map(|mist| Since::Mist(Box::new(mist))),
        }
    }

    /// A key at this hour for what changed of the picked mist, or of the
    /// level's, since it was picked or this was last done.
    pub fn mist_key_here(&mut self) -> Result<(), String> {
        if self.pairing.environment.playing() {
            return Err(RUNS.into());
        }
        let hour = self.mist_hour();
        let since = self.fog.placing.since.clone();
        self.fog_let_go();
        let done = match since {
            Some(Since::Place(was)) => {
                let mut place = self.placed_mist().filter(|p| p.id == was.id).cloned().ok_or(NO_CHANGE)?;
                let mut any = key_changed(&mut place.colour, &was.colour, hour);
                for (number, was) in [
                    (&mut place.floor, &was.floor), (&mut place.ceiling, &was.ceiling),
                    (&mut place.sight, &was.sight), (&mut place.amount, &was.amount),
                ] {
                    any |= key_changed(number, was, hour);
                }
                if !any {
                    return Err(NO_CHANGE.into());
                }
                self.mist_put(place)
            }
            Some(Since::Mist(was)) if self.fog.placing.picked.is_none() => {
                let mut mist = self.level_mist().cloned().ok_or(NO_CHANGE)?;
                let mut any = key_changed(&mut mist.colour, &was.colour, hour);
                for (number, was) in [(&mut mist.height, &was.height), (&mut mist.sight, &was.sight), (&mut mist.amount, &was.amount)] {
                    any |= key_changed(number, was, hour);
                }
                if !any {
                    return Err(NO_CHANGE.into());
                }
                self.set_level_mist(Some(mist))
            }
            _ => {
                let none = self.level_mist().is_none() && self.placed_mist().is_none();
                let why = if none { NO_PICK } else { NO_CHANGE };
                return Err(why.into());
            }
        };
        self.fog_let_go();
        if done.is_ok() {
            self.fog.placing.since = None;
        }
        done
    }

    /// A key at this hour for all of the picked mist that can have one, or of
    /// the level's.
    pub fn mist_key_all(&mut self) -> Result<(), String> {
        if self.pairing.environment.playing() {
            return Err(RUNS.into());
        }
        let hour = self.mist_hour();
        self.fog_let_go();
        let done = if let Some(mut place) = self.placed_mist().cloned() {
            for number in [&mut place.floor, &mut place.ceiling, &mut place.sight, &mut place.amount] {
                key_there(number, hour);
            }
            key_there(&mut place.colour, hour);
            self.mist_put(place)
        } else {
            let mut mist = self.level_mist().cloned().ok_or(NO_PICK)?;
            for number in [&mut mist.height, &mut mist.sight, &mut mist.amount] {
                key_there(number, hour);
            }
            key_there(&mut mist.colour, hour);
            self.set_level_mist(Some(mist))
        };
        self.fog_let_go();
        done
    }

    /// `place` going up and down with the ground, or level. Its floor and
    /// ceiling are over the ground then, and of the world when it is level: it
    /// lies as high as it did over the lowest ground in it.
    pub fn mist_grounded(&self, mut place: Place, on: bool) -> Result<Place, String> {
        let hour = self.mist_hour();
        if on == place.ground.is_some() {
            return Ok(place);
        }
        if on {
            let floors = self.mist_floors();
            let near = place.heights(hour)[0];
            let ground = self.ground_by(&floors, near);
            let low = lowest(&place.shape, &ground).ok_or("There is no ground under it")?;
            place = place.laid(ground);
            (place.floor, place.ceiling) = (raised(&place.floor, -low), raised(&place.ceiling, -low));
        } else if let Some(under) = place.ground.take() {
            let low = under.heights().iter().copied().fold(f32::INFINITY, f32::min);
            (place.floor, place.ceiling) = (raised(&place.floor, low), raised(&place.ceiling, low));
        }
        Ok(place)
    }

    /// [`App::mist_grounded`] of the picked mist.
    pub fn mist_on_ground(&mut self, on: bool) -> Result<(), String> {
        let place = self.placed_mist().cloned().ok_or(NO_PICK)?;
        let place = self.mist_grounded(place, on)?;
        self.mist_put_alone(place)
    }

    /// Turns the camera to the picked mist. Whether there is one.
    pub fn mist_frame(&mut self) -> bool {
        if self.world_tool() != WorldTool::Fog {
            return false;
        }
        let hour = self.mist_hour();
        let Some(place) = self.placed_mist() else { return false };
        let frame = place.shape.frame();
        let over = place.ground.as_ref().map_or(0.0, |g| g.at([0.5; 2]));
        let z = place.heights(hour).iter().sum::<f32>() / 2.0 + over;
        let across = frame.size[0].max(frame.size[1]);
        let camera = self.session.camera_mut();
        camera.exact = None;
        (camera.target, camera.distance) = ([frame.at[0], frame.at[1], z], (across * 1.2).max(5.0));
        true
    }

    /// Escape: lets go of what is held, then of the outline, the brush, the
    /// pick and the way. Whether there was any of them.
    pub(crate) fn mist_step_out(&mut self) -> bool {
        if self.fog.placing.hold.is_some() {
            Mists::hold(self, None);
            return true;
        }
        let placing = &mut self.fog.placing;
        if !placing.outline.is_empty() {
            placing.outline.clear();
        } else if !placing.keys.is_empty() {
            placing.keys.clear();
        } else if placing.brush.is_some() {
            placing.brush = None;
        } else if placing.picked.is_some() {
            placing.pick(None);
        } else if placing.way != Way::Air {
            placing.way = Way::Air;
        } else {
            return false;
        }
        true
    }

    /// What the key for `command` does to mist, while the Fog tool is in hand
    /// and there is something for it. `system` is the clipboard's text.
    pub fn fog_key(&self, command: Command, system: impl FnOnce() -> Option<String>) -> Option<FogAction> {
        if self.world_tool() != WorldTool::Fog {
            return None;
        }
        if command == Command::Delete && self.fog.placing.keys.iter().any(|(of, hour)| self.day_has_key(of, *hour)) {
            return Some(FogAction::Remove);
        }
        if self.mist_off().is_some() {
            return None;
        }
        if command == Command::Paste {
            return system().filter(|text| Clip::read(text).is_some()).map(FogAction::Paste);
        }
        let action = match command {
            Command::Copy => FogAction::Copy,
            Command::Cut => FogAction::Cut,
            Command::Duplicate => FogAction::Duplicate,
            Command::Delete => FogAction::Remove,
            _ => return None,
        };
        let drawing = action == FogAction::Remove && !self.fog.placing.outline.is_empty();
        (drawing || self.placed_mist().is_some()).then_some(action)
    }

    pub fn fog_act(&mut self, action: &FogAction) -> Result<(), String> {
        match action {
            FogAction::Copy | FogAction::Cut => {
                let text = self.mist_copy()?;
                self.interact.hand_over(text);
                if *action == FogAction::Copy {
                    return Ok(());
                }
                let id = self.placed_mist().map(|p| p.id.clone()).ok_or(NO_PICK)?;
                self.mist_take_out(&id)
            }
            FogAction::Paste(text) => {
                let at = self.fog.placing.cursor;
                self.mist_paste(text, at)
            }
            FogAction::Duplicate => {
                let text = self.mist_copy()?;
                self.mist_paste(&text, None)
            }
            FogAction::Remove => self.mist_remove(),
        }
    }

    /// The mist `ray` goes into before the ground at `ground`, the smallest of
    /// several.
    pub fn mist_at(&self, ray: &Ray, ground: Option<Vec3>) -> Option<String> {
        let hour = self.mist_hour();
        let far = |p: Vec3| (0..3).map(|a| (p[a] - ray.origin[a]).powi(2)).sum::<f32>();
        let most = ground.map_or(f32::INFINITY, far);
        let met = |p: &&Place| {
            let ([floor, ceiling], frame) = (p.heights(hour), p.shape.frame());
            let over = |at: Vec3| p.ground.as_ref().map_or(0.0, |g| g.at(frame.share([at[0], at[1]])));
            let inside = |at: Vec3| p.shape.depth([at[0], at[1]]) >= 0.0;
            let on_ground = ground.is_some_and(|at| inside(at) && (floor - NEAR..=ceiling + NEAR).contains(&(at[2] - over(at))));
            let middle = p.ground.as_ref().map_or(0.0, |g| g.at([0.5; 2]));
            let top = ground_hit(ray, ceiling + middle).is_some_and(|at| inside(at) && far(at) <= most);
            on_ground || top
        };
        let across = |p: &&Place| p.shape.frame().size.iter().product::<f32>();
        let seen = self.placed_mists().iter().filter(|p| !p.hidden);
        seen.filter(met).min_by(|a, b| across(a).total_cmp(&across(b))).map(|p| p.id.clone())
    }
}

impl Mists for App {
    fn placing(&self) -> &Placing {
        &self.fog.placing
    }

    fn placing_mut(&mut self) -> &mut Placing {
        &mut self.fog.placing
    }

    fn mists(&self) -> &[Place] {
        self.placed_mists()
    }

    fn picked(&self) -> Option<&Place> {
        self.placed_mist()
    }

    fn hour(&self) -> f32 {
        self.mist_hour()
    }

    fn ground(&self, ray: &Ray) -> Option<Vec3> {
        self.session.surface_hit_visible(ray, &self.layers)
    }

    fn at(&self, ray: &Ray, ground: Option<Vec3>) -> Option<String> {
        self.mist_at(ray, ground)
    }

    fn hold(&mut self, hold: Option<Hold>) {
        self.fog_let_go();
        self.fog.placing.floors = None;
        if hold.is_some() {
            self.fog.placing.floors = Some(self.mist_floors());
        }
        self.fog.placing.hold = hold;
    }

    fn put(&mut self, place: Place) {
        let done = self.mist_put(place);
        self.fog_said(done);
    }

    fn set_end(&mut self, floor: bool, z: f32) {
        let done = self.mist_set_end(floor, z);
        self.fog_said(done);
    }

    fn lay(&mut self, shape: Shape, near: f32) {
        let done = self.mist_new(shape, near).map(drop);
        self.fog_said(done);
    }

    fn fill(&mut self, at: Vec3) {
        let done = self.mist_fill(at).map(drop);
        self.fog_said(done);
    }

    fn dab(&mut self, dabs: &[[f32; 2]], z: f32, thin: bool) {
        let done = self.mist_dab(dabs, self.fog.placing.size, z, thin);
        self.fog_said(done);
    }

    fn close(&mut self) {
        let done = self.mist_close_outline();
        self.fog_said(done);
    }

    fn lift(&mut self, by: f32) {
        self.fog_let_go();
        let done = self.mist_lift(by);
        self.fog_said(done);
        self.fog_let_go();
    }

    fn only(&mut self) {
        let id = self.fog.placing.picked.clone();
        let done = self.mist_only(id.as_deref());
        self.fog_said(done);
    }

    fn hour_by(&mut self, quarters: f32) {
        let done = self.day_step(quarters);
        self.fog_said(done);
    }

    fn look(&mut self, view: FogView) {
        let done = self.fog_look_or_all(view);
        self.fog_said(done);
    }

    fn key_here(&mut self) {
        let done = self.mist_key_here();
        self.fog_said(done);
    }
}

#[cfg(test)]
#[path = "mist_places_tests.rs"]
pub(crate) mod tests;
