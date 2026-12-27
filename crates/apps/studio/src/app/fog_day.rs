//! The fog over the day, as rows of keys (docs/apps/studio/design/fog.md, "By
//! the hour"): the air, the mist over the level and each mist that stands in
//! one place. A row has a key at every hour one of its values has, and what is
//! done to that key is done to all of them.
//!
//! ```text
//!  `ui::screens::world::fog::day` ─► a row's keys moved, put in, taken out ─► here
//!        the fog document (`fog_edit`) ◄── mist ──┴── the air ──► the sky's (`level_sky_drag`)
//! ```

use ::content::fog_doc::{LevelMist, Number, Place};
use key_curves::{Curve, Key, Keyed, Value};
use sky_edit::{Fog, Op, Tint, day};

use super::App;
use super::environment;
use super::level_fog::shown;
use super::mist_places::{RUNS, key_there};
use super::pools::words;

/// How many hours a row goes over, and how many times it is looked at in one.
pub const DAY: f32 = 24.0;
const EACH: usize = 4;
/// Keys this near to each other are one, in hours: as `sky_edit::day` has it.
const SAME: f64 = 0.02;
const STANDS: &str = "The air of this level is the same all day. A map made here has a sky whose air goes by the hour";

/// A row of the day.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Air,
    /// The mist over the whole level.
    Level,
    /// The mist of this id.
    Place(String),
}

/// What a row is of, as it was when something of it was taken.
#[derive(Clone, Debug, PartialEq)]
pub enum Kept {
    Air(Fog),
    Level(LevelMist),
    Place(Place),
}

/// A key that goes from one hour to another. `amount` is how much mist there
/// is to be then, for a key that was moved up or down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    pub from: f64,
    pub to: f32,
    pub amount: Option<f32>,
}

/// A row as it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct DayRow {
    pub line: Line,
    pub name: String,
    /// It is in the list and not in the level.
    pub hidden: bool,
    /// The hours it has keys at.
    pub hours: Vec<f64>,
    /// How much mist there is, and its colour as a screen shows it, from one
    /// midnight to the next at even steps. The air has neither here:
    /// [`App::fog_air_colours`].
    pub amounts: Vec<f32>,
    pub colours: Vec<[f32; 3]>,
}

impl DayRow {
    /// How much there is at an hour, on the line that is drawn.
    pub fn amount_at(&self, hour: f32) -> Option<f32> {
        let last = self.amounts.len().checked_sub(1)?;
        let along = (hour / DAY).clamp(0.0, 1.0) * last as f32;
        let (n, part) = (along as usize, along.fract());
        let next = self.amounts[(n + 1).min(last)];
        Some(self.amounts[n] + (next - self.amounts[n]) * part)
    }
}

/// All of a row's values that may have keys.
struct Values<'a> {
    numbers: Vec<&'a mut Number>,
    colours: Vec<&'a mut Keyed<[f32; 3]>>,
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < SAME
}

fn hours<V: Value>(value: &Keyed<V>) -> impl Iterator<Item = f64> + '_ {
    value.curve().into_iter().flat_map(|c| c.keys()).map(|k| k.at)
}

/// Moves the keys `moves` has of `value`. One that lands on another's hour
/// takes its place. `None` when they make no curve.
fn shift<V: Value>(value: &mut Keyed<V>, moves: &[Move]) -> Option<()> {
    let to = |k: &Key<V>| moves.iter().find(|m| near(m.from, k.at)).map(|m| f64::from(m.to));
    let Some(curve) = value.curve() else { return Some(()) };
    let (gone, stay): (Vec<Key<V>>, Vec<Key<V>>) = curve.keys().iter().copied().partition(|k| to(k).is_some());
    if gone.is_empty() {
        return Some(());
    }
    let mut keys: Vec<Key<V>> = Vec::new();
    let moved = gone.iter().filter_map(|k| Some(Key { at: to(k)?, ..*k }));
    for key in moved.chain(stay) {
        if !keys.iter().any(|k| near(k.at, key.at)) {
            keys.push(key);
        }
    }
    *value = Keyed::Curve(Curve::new(keys).ok()?);
    Some(())
}

fn without<V: Value>(value: &mut Keyed<V>, at: &[f64]) {
    let gone: Vec<f64> = hours(value).filter(|h| at.iter().any(|a| near(*a, *h))).collect();
    for hour in gone {
        value.unkey(hour);
    }
}

impl Kept {
    fn values(&mut self) -> Values<'_> {
        match self {
            Kept::Air(Fog { starts, full, thickest, colour, beyond, .. }) => {
                let (mut numbers, mut colours) = (vec![starts, full, thickest], Vec::new());
                let mut tints = vec![colour];
                if let Some(b) = beyond {
                    numbers.extend([&mut b.starts, &mut b.full, &mut b.thickest]);
                    tints.push(&mut b.colour);
                }
                for tint in tints {
                    if let Tint::Own(c) = tint {
                        colours.push(c);
                    }
                }
                Values { numbers, colours }
            }
            Kept::Level(m) => Values { numbers: vec![&mut m.height, &mut m.sight, &mut m.amount], colours: vec![&mut m.colour] },
            Kept::Place(p) => Values { numbers: vec![&mut p.floor, &mut p.ceiling, &mut p.sight, &mut p.amount], colours: vec![&mut p.colour] },
        }
    }

    /// The hours any of it has a key at, in their order.
    pub fn hours(&self) -> Vec<f64> {
        let mut all = self.clone();
        let Values { numbers, colours } = all.values();
        let mut at: Vec<f64> = numbers.iter().flat_map(|n| hours(n)).chain(colours.iter().flat_map(|c| hours(c))).collect();
        at.sort_by(f64::total_cmp);
        at.dedup_by(|b, a| near(*a, *b));
        at
    }

    /// It with keys moved; `None` when they make no curve.
    #[must_use]
    pub fn moved(&self, moves: &[Move]) -> Option<Kept> {
        let mut next = self.clone();
        let Values { numbers, colours } = next.values();
        for number in numbers {
            shift(number, moves)?;
        }
        for colour in colours {
            shift(colour, moves)?;
        }
        if let Kept::Level(LevelMist { amount, .. }) | Kept::Place(Place { amount, .. }) = &mut next {
            for m in moves {
                // Of a key of its height alone there is no amount to change.
                if let Some(to) = m.amount.filter(|_| day::key_at(amount, m.to).is_some()) {
                    *amount = day::turned(amount, m.to, to.clamp(0.0, 1.0))?;
                }
            }
        }
        Some(next)
    }

    fn keyed(mut self, hour: f32) -> Kept {
        let Values { numbers, colours } = self.values();
        for number in numbers {
            key_there(number, hour);
        }
        for colour in colours {
            key_there(colour, hour);
        }
        self
    }

    fn unkeyed(mut self, at: &[f64]) -> Kept {
        let Values { numbers, colours } = self.values();
        for number in numbers {
            without(number, at);
        }
        for colour in colours {
            without(colour, at);
        }
        self
    }
}

fn row(line: Line, name: String, hidden: bool, kept: &Kept) -> DayRow {
    let steps = 0..=DAY as usize * EACH;
    let at = |n: usize| n as f32 / EACH as f32;
    let (amounts, colours) = match kept {
        Kept::Air(_) => (Vec::new(), Vec::new()),
        Kept::Level(LevelMist { amount, colour, .. }) | Kept::Place(Place { amount, colour, .. }) => (
            steps.clone().map(|n| day::at(amount, at(n)).clamp(0.0, 1.0)).collect(),
            steps.map(|n| day::at(colour, at(n)).map(|v| v.clamp(0.0, 1.0))).collect(),
        ),
    };
    DayRow { line, name, hidden, hours: kept.hours(), amounts, colours }
}

impl App {
    /// The rows of the day: the air, and the mist where what draws it goes by
    /// the hour. The game's own tags have one hour of it.
    pub fn fog_day_rows(&self) -> Vec<DayRow> {
        let mut rows = Vec::new();
        if let Some(kept) = self.fog_day_kept(&Line::Air) {
            let hidden = matches!(&kept, Kept::Air(fog) if fog.hidden);
            rows.push(row(Line::Air, "Air".to_owned(), hidden, &kept));
        } else if self.level_sight().is_some() {
            rows.push(DayRow { line: Line::Air, name: "Air".to_owned(), hidden: false, hours: Vec::new(), amounts: Vec::new(), colours: Vec::new() });
        }
        if self.volumes_off().is_some() {
            return rows;
        }
        if let Some(mist) = self.level_mist() {
            rows.push(row(Line::Level, "Over the level".to_owned(), mist.hidden, &Kept::Level(mist.clone())));
        }
        rows.extend(self.placed_mists().iter().map(|p| row(Line::Place(p.id.clone()), words(&p.id), p.hidden, &Kept::Place(p.clone()))));
        rows
    }

    /// The colour of the air near the eye over the day, as a screen shows it:
    /// one for each of `count` even steps from midnight to midnight.
    pub fn fog_air_colours(&self, count: usize) -> Vec<[f32; 3]> {
        let still = self.level_air().ramps.near.map(|r| shown(r.colour));
        let Some(fog) = self.sky_fog().filter(|_| self.fog_in_sky()) else {
            return still.map_or_else(Vec::new, |c| vec![c; count]);
        };
        let hour = |n: usize| n as f32 / count.saturating_sub(1).max(1) as f32 * DAY;
        let sky = |hour: f32| match &fog.colour {
            Tint::Own(_) => [0.0; 3],
            Tint::Sky => self.level_sky_now(Some(hour)).map_or([0.0; 3], |now| now.light().horizon),
        };
        let at = |hour: f32| fog.ramps_at(hour, sky(hour)).near.map_or([0.0; 3], |r| shown(r.colour));
        (0..count).map(hour).map(at).collect()
    }

    /// What a row is of now; `None` for air that no document of the level's
    /// has by the hour.
    pub fn fog_day_kept(&self, line: &Line) -> Option<Kept> {
        match line {
            Line::Air => self.sky_fog().filter(|_| self.fog_in_sky()).cloned().map(Kept::Air),
            Line::Level => self.level_mist().cloned().map(Kept::Level),
            Line::Place(id) => self.placed_mists().iter().find(|p| p.id == *id).cloned().map(Kept::Place),
        }
    }

    /// Puts rows back as they are given. Until [`App::fog_let_go`] it is one
    /// step of Undo for the mists, and one for the air, which is the sky's.
    pub fn fog_day_put(&mut self, all: Vec<Kept>) -> Result<(), String> {
        let mut ops = Vec::new();
        let mut mists = Vec::new();
        for kept in all {
            match kept {
                Kept::Air(fog) => ops.push(Op::PutFog { fog, at: None }),
                other => mists.push(other),
            }
        }
        if !mists.is_empty() {
            self.fog_edit("the mist over the day", |fog| {
                for kept in mists {
                    match kept {
                        Kept::Level(mist) => fog.mist = Some(mist),
                        Kept::Place(place) => {
                            if let Some(was) = fog.places.iter_mut().find(|p| p.id == place.id) {
                                *was = place;
                            }
                        }
                        Kept::Air(_) => {}
                    }
                }
            })?;
        }
        if !ops.is_empty() {
            // From the top down: the Sky tool's own drags count up.
            let number = u64::MAX - self.fog_run("the air over the day");
            self.level_sky_drag(&ops, number)?;
        }
        Ok(())
    }

    /// A key at an hour for all of a row's values, as they are then.
    pub fn fog_day_key(&mut self, line: &Line, hour: f32) -> Result<(), String> {
        if self.pairing.environment.playing() {
            return Err(RUNS.into());
        }
        // As a key's hour is written.
        let hour = (hour.clamp(0.0, DAY) * 100.0).round() / 100.0;
        let kept = self.fog_day_kept(line).ok_or(STANDS)?;
        self.fog_let_go();
        let done = self.fog_day_put(vec![kept.keyed(hour)]);
        self.fog_let_go();
        done
    }

    /// Takes the keys at these hours out of their rows. A value without its
    /// last key is the same all day.
    pub fn fog_day_unkey(&mut self, keys: &[(Line, f64)]) -> Result<(), String> {
        let mut lines: Vec<&Line> = Vec::new();
        for (line, _) in keys {
            if !lines.contains(&line) {
                lines.push(line);
            }
        }
        let gone = |line: &Line| keys.iter().filter(|(of, _)| of == line).map(|(_, at)| *at).collect::<Vec<f64>>();
        let all = lines.into_iter().filter_map(|line| Some(self.fog_day_kept(line)?.unkeyed(&gone(line)))).collect();
        self.fog_let_go();
        let done = self.fog_day_put(all);
        self.fog_let_go();
        done
    }

    /// Goes so many quarters of an hour on, or back, from the quarter the day
    /// is at.
    pub fn fog_day_step(&mut self, by: f32) -> Result<(), String> {
        let quarters = (self.fog_hour() * EACH as f32).round() + by;
        environment::set_hour(self, (quarters / EACH as f32).rem_euclid(DAY)).map(drop)
    }
}

#[cfg(test)]
#[path = "fog_day_tests.rs"]
mod tests;
