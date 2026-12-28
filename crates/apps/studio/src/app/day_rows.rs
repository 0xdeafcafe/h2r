//! The day as rows of keys (docs/apps/studio/design/fog.md, "By the hour"):
//! the air, the mists, and the parts of the level's sky. The Fog tool and the
//! Skybox show the one list, each with its own rows first.
//!
//! ```text
//!  `ui::screens::world::day` ─► a row's keys moved, put in, taken out ─► here
//!     the fog document (`fog_edit`) ◄── mist ──┴── the air, the sky ──► the sky's (`sky_screen`)
//! ```
//!
//! A closed row is all of a part: it has a key at every hour one of its values
//! has, and what is done to that key is done to all of them. Opened it has a
//! row for each value, with the keys of that value alone.

use std::collections::BTreeSet;

use ::content::fog_doc::{LevelFog, LevelMist, Number, Place};
use key_curves::{Curve, Key, Keyed, Value};
use sky_edit::{Dial, Sky, Tint, Worth, day};

use super::App;
use super::environment;
use super::level_fog::{NO_LEVEL, shown};
use super::mist_places::{RUNS, key_there};
use super::pools::words;
use super::sky_screen::has_key;

/// How many hours a row goes over, and the last that can be stood at: the next
/// is the first.
pub const DAY: f32 = 24.0;
pub const LAST: f32 = 23.99;
/// How many times an hour a row with a line is looked at, and one with
/// colours alone.
const EACH: usize = 4;
const COLOURS: usize = 1;
/// Keys this near to each other are one, in hours: as `sky_edit::day` has it.
const SAME: f32 = 0.02;
/// How much is left of the colour of a thing while it is under the horizon,
/// and of a mist's behind its line.
const UNDER: f32 = 0.2;
const BEHIND: f32 = 0.75;
const STANDS: &str = "The air of this level is the same all day. A map made here has a sky whose air goes by the hour";
/// What of a mist a closed row's line is of.
const AMOUNT: &str = "amount";

/// What a row is of.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Line {
    /// The picked fog of the sky, or the level's own air.
    Air,
    /// The mist over the whole level.
    Level,
    /// The mist of this id.
    Place(String),
    /// A part of the sky, as [`Sky::dials`] names them.
    Sky(String),
}

/// A row: all of a line, or the one value of it with this name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Of {
    pub line: Line,
    pub value: Option<String>,
}

impl From<Line> for Of {
    fn from(line: Line) -> Self {
        Self { line, value: None }
    }
}

/// Which rows there are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    /// The sky's come first, and the mists are what [`Self::all`] adds. Else
    /// it is the other way round.
    pub sky: bool,
    /// Every part, with the ones that have no keys.
    pub all: bool,
    /// The ones that show a row for each value.
    pub open: BTreeSet<Line>,
}

/// A key that goes from one hour to another. `value` is what its row's line
/// is to be then, for a key that was moved up or down.
#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    pub of: Of,
    pub from: f32,
    pub to: f32,
    pub value: Option<f32>,
}

/// A row as it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct DayRow {
    pub of: Of,
    pub name: String,
    /// It is in its list and not in the level.
    pub hidden: bool,
    /// Whether its values have rows under it; `None` for a value, and for
    /// what has no keys to show.
    pub open: Option<bool>,
    /// The hours it has keys at.
    pub hours: Vec<f32>,
    /// What it is from one midnight to the next at even steps; empty for one
    /// that is a colour, or many numbers.
    pub line: Vec<f32>,
    /// What the foot and the top of the line are.
    pub ends: [f32; 2],
    pub unit: &'static str,
    /// Its colour as a screen shows it, at even steps too.
    pub washes: Vec<[f32; 4]>,
}

impl DayRow {
    /// How far up the line is at an hour, 0 to 1.
    pub fn share_at(&self, hour: f32) -> Option<f32> {
        let last = self.line.len().checked_sub(1)?;
        let along = (hour / DAY).clamp(0.0, 1.0) * last as f32;
        let (n, part) = (along as usize, along.fract());
        let next = self.line[(n + 1).min(last)];
        Some(self.share(self.line[n] + (next - self.line[n]) * part))
    }

    pub fn share(&self, value: f32) -> f32 {
        let [foot, top] = self.ends;
        ((value - foot) / (top - foot).max(1e-6)).clamp(0.0, 1.0)
    }

    /// What it is so far up.
    pub fn value(&self, share: f32) -> f32 {
        self.ends[0] + (self.ends[1] - self.ends[0]) * share
    }
}

/// The even steps of a day, `each` to an hour.
fn steps(each: usize) -> impl Iterator<Item = f32> + Clone {
    (0..=DAY as usize * each).map(move |n| n as f32 / each as f32)
}

/// The foot and the top for a line: all that a number can be where that is a
/// share, and else with room over and under what it is.
fn ends(line: &[f32], range: [f32; 2]) -> [f32; 2] {
    if range[1] - range[0] <= 1.0 {
        return range;
    }
    let (low, high) = line.iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
    let room = ((high - low) * 0.25).max(high.abs().max(low.abs()).max(1.0) * 0.25);
    [(low - room).max(range[0]), (high + room).min(range[1])]
}

/// A mist, as it was when a key of it was taken.
#[derive(Clone, Debug, PartialEq)]
pub enum Kept {
    Level(LevelMist),
    Place(Place),
}

/// A value of a mist that may have keys.
enum Held<'a> {
    Number(&'a mut Number),
    Colour(&'a mut Keyed<[f32; 3]>),
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < SAME
}

fn hours<V: Value>(value: &Keyed<V>) -> Vec<f32> {
    value.curve().map_or_else(Vec::new, |c| c.keys().iter().map(|k| k.at as f32).collect())
}

/// The hours in their order, with those that are as good as one once.
fn sorted(mut all: Vec<f32>) -> Vec<f32> {
    all.sort_by(f32::total_cmp);
    all.dedup_by(|b, a| near(*a, *b));
    all
}

/// Puts mists of `fog` back as they are given.
fn put_in(fog: &mut LevelFog, all: Vec<Kept>) {
    for kept in all {
        match kept {
            Kept::Level(mist) => fog.mist = Some(mist),
            Kept::Place(place) => {
                if let Some(was) = fog.places.iter_mut().find(|p| p.id == place.id) {
                    *was = place;
                }
            }
        }
    }
}

/// Moves the keys `moves` has of `value`. One that lands on another's hour
/// takes its place. `None` when they make no curve.
fn shift<V: Value>(value: &mut Keyed<V>, moves: &[&Move]) -> Option<()> {
    let to = |k: &Key<V>| moves.iter().find(|m| near(m.from, k.at as f32)).map(|m| f64::from(m.to));
    let Some(curve) = value.curve() else { return Some(()) };
    let (gone, stay): (Vec<Key<V>>, Vec<Key<V>>) = curve.keys().iter().copied().partition(|k| to(k).is_some());
    if gone.is_empty() {
        return Some(());
    }
    let mut keys: Vec<Key<V>> = Vec::new();
    let moved = gone.iter().filter_map(|k| Some(Key { at: to(k)?, ..*k }));
    for key in moved.chain(stay) {
        if !keys.iter().any(|k| near(k.at as f32, key.at as f32)) {
            keys.push(key);
        }
    }
    *value = Keyed::Curve(Curve::new(keys).ok()?);
    Some(())
}

fn without<V: Value>(value: &mut Keyed<V>, at: f32) {
    while let Some(hour) = value.curve().and_then(|c| c.keys().iter().map(|k| k.at).find(|k| near(*k as f32, at))) {
        value.unkey(hour);
    }
}

impl Kept {
    fn line(&self) -> Line {
        match self {
            Kept::Level(_) => Line::Level,
            Kept::Place(p) => Line::Place(p.id.clone()),
        }
    }

    /// Its values by name, in the pane's order.
    fn values(&mut self) -> Vec<(&'static str, Held<'_>)> {
        use Held::{Colour, Number};
        match self {
            Kept::Level(m) => {
                vec![("ceiling", Number(&mut m.height)), ("colour", Colour(&mut m.colour)), ("sight", Number(&mut m.sight)), (AMOUNT, Number(&mut m.amount))]
            }
            Kept::Place(p) => vec![
                ("floor", Number(&mut p.floor)),
                ("ceiling", Number(&mut p.ceiling)),
                ("colour", Colour(&mut p.colour)),
                ("sight", Number(&mut p.sight)),
                (AMOUNT, Number(&mut p.amount)),
            ],
        }
    }

    /// The one value of this name, or all of them.
    fn some(&mut self, name: Option<&str>) -> Vec<Held<'_>> {
        self.values().into_iter().filter(|(n, _)| name.is_none_or(|name| name == *n)).map(|(_, held)| held).collect()
    }

    /// The hours it has a key at, or one value of it has.
    pub fn hours(&self, name: Option<&str>) -> Vec<f32> {
        let mut all = self.clone();
        let at = all.some(name).into_iter().flat_map(|held| match held {
            Held::Number(n) => hours(n),
            Held::Colour(c) => hours(c),
        });
        sorted(at.collect())
    }

    /// It with keys moved; `None` when they make no curve.
    #[must_use]
    pub fn moved(&self, moves: &[Move]) -> Option<Kept> {
        let mut next = self.clone();
        let mut names: Vec<Option<&str>> = moves.iter().map(|m| m.of.value.as_deref()).collect();
        names.sort_unstable();
        names.dedup();
        for name in names {
            let these: Vec<&Move> = moves.iter().filter(|m| m.of.value.as_deref() == name).collect();
            for held in next.some(name) {
                match held {
                    Held::Number(n) => shift(n, &these)?,
                    Held::Colour(c) => shift(c, &these)?,
                }
            }
            let line = name.unwrap_or(AMOUNT);
            let least = if line == "sight" { 0.5 } else { f32::MIN };
            for held in next.some(Some(line)) {
                let Held::Number(n) = held else { continue };
                for m in &these {
                    // Of a key of its height alone there is no amount to change.
                    let Some(to) = m.value.filter(|_| day::key_at(n, m.to).is_some()) else { continue };
                    let to = if line == AMOUNT { to.clamp(0.0, 1.0) } else { to.max(least) };
                    *n = day::turned(n, m.to, to)?;
                }
            }
        }
        Some(next)
    }

    fn keyed(&mut self, name: Option<&str>, hour: f32) {
        for held in self.some(name) {
            match held {
                Held::Number(n) => key_there(n, hour),
                Held::Colour(c) => key_there(c, hour),
            }
        }
    }

    fn unkeyed(&mut self, name: Option<&str>, hour: f32) {
        for held in self.some(name) {
            match held {
                Held::Number(n) => without(n, hour),
                Held::Colour(c) => without(c, hour),
            }
        }
    }

    /// Its rows: one, and when it is `open` one for each value.
    fn rows(&self, name: String, hidden: bool, open: bool) -> Vec<DayRow> {
        let of = Of::from(self.line());
        let mut all = self.clone();
        let (mut amount, mut washes, mut under) = (Vec::new(), Vec::new(), Vec::new());
        for (what, held) in all.values() {
            let of = Of { value: Some(what.to_owned()), ..of.clone() };
            let mut row = DayRow { of, name: named(what), hidden, open: None, hours: Vec::new(), line: Vec::new(), ends: [0.0, 1.0], unit: "", washes: Vec::new() };
            match held {
                Held::Number(n) => {
                    row.hours = hours(n);
                    row.line = steps(EACH).map(|hour| day::at(n, hour)).collect();
                    let range = match what {
                        AMOUNT => [0.0, 1.0],
                        "sight" => [0.5, 200.0],
                        _ => [f32::MIN * 0.25, f32::MAX * 0.25],
                    };
                    row.ends = ends(&row.line, range);
                    row.unit = if what == AMOUNT { "" } else { "units" };
                    if what == AMOUNT {
                        amount.clone_from(&row.line);
                    }
                }
                Held::Colour(c) => {
                    row.hours = hours(c);
                    let at = |hour| {
                        let [r, g, b] = day::at(c, hour).map(|v| v.clamp(0.0, 1.0));
                        [r, g, b, BEHIND]
                    };
                    washes = steps(EACH).map(at).collect();
                    row.washes.clone_from(&washes);
                }
            }
            under.push(row);
        }
        let hours = self.hours(None);
        let mut rows = vec![DayRow { of, name, hidden, open: Some(open), hours, line: amount, ends: [0.0, 1.0], unit: "", washes }];
        if open {
            rows.append(&mut under);
        }
        rows
    }
}

/// A value as the pane calls it.
fn named(value: &str) -> String {
    match value {
        "sight" => "See in it".to_owned(),
        _ => words(value),
    }
}

/// The dials of a part of the sky: where each is among all, and its field.
fn of_part<'a>(dials: &'a [Dial], part: &'a str) -> impl Iterator<Item = (usize, &'a Dial, &'a str)> {
    dials.iter().enumerate().filter_map(move |(n, d)| {
        let (of, field) = d.name.rsplit_once('.')?;
        (of == part).then_some((n, d, field))
    })
}

/// The colour a part of the sky has with `dials` as they are at an hour; none
/// for one that is only numbers.
fn colour(dials: &[Dial], part: &str) -> Option<[f32; 4]> {
    let (mut colour, mut strength) = (None, 1.0f32);
    for (_, dial, field) in of_part(dials, part) {
        match (dial.worth, field) {
            // The horizon's before what else a backdrop has.
            (Worth::Colour(c), "horizon") => colour = Some(c),
            (Worth::Colour(c), "tint" | "colour") => colour = colour.or(Some(c)),
            (Worth::Number { value, .. }, "strength") => strength = value.clamp(0.0, 1.0),
            _ => {}
        }
    }
    let [r, g, b] = shown(colour?.map(|c| c * strength));
    Some([r, g, b, 1.0])
}

/// The names of the dials a new key of a part is a key of.
fn first(sky: &Sky, part: &str) -> Vec<String> {
    let dials = sky.dials(0.0);
    let all = || of_part(&dials, part);
    let names = |keep: &dyn Fn(&Dial, &str) -> bool| all().filter(|(_, d, field)| keep(d, field)).map(|(_, d, _)| d.name.clone()).collect::<Vec<_>>();
    let keyed = names(&|d, _| !d.keys.is_empty());
    let seen = if part == "sky" {
        names(&|d, _| matches!(d.worth, Worth::Colour(_)))
    } else if sky.layer(part).is_some() {
        names(&|_, field| matches!(field, "tint" | "strength"))
    } else {
        names(&|_, _| true)
    };
    if keyed.is_empty() { seen } else { keyed }
}

/// The sky at each of a day's even steps.
struct Days {
    hours: Vec<f32>,
    dials: Vec<Vec<Dial>>,
}

impl Days {
    fn of(sky: &Sky, each: usize) -> Self {
        let hours: Vec<f32> = steps(each).collect();
        let dials = hours.iter().map(|hour| sky.dials(*hour)).collect();
        Self { hours, dials }
    }

    /// The rows of a part, its own with the colours it is given.
    fn rows(&self, line: Line, part: &str, name: String, hidden: bool, open: bool, washes: Vec<[f32; 4]>) -> Vec<DayRow> {
        let now = &self.dials[0];
        let of = Of::from(line);
        let hours = sorted(of_part(now, part).flat_map(|(_, d, _)| d.keys.iter().copied()).collect());
        let mut rows = vec![DayRow { of: of.clone(), name, hidden, open: Some(open), hours, line: Vec::new(), ends: [0.0, 1.0], unit: "", washes }];
        for (n, dial, field) in of_part(now, part).filter(|_| open) {
            let mut row = DayRow {
                of: Of { value: Some(field.to_owned()), ..of.clone() },
                name: words(field),
                hidden,
                open: None,
                hours: dial.keys.clone(),
                line: Vec::new(),
                ends: [0.0, 1.0],
                unit: "",
                washes: Vec::new(),
            };
            for dials in &self.dials {
                match dials[n].worth {
                    Worth::Number { value, .. } => row.line.push(value),
                    Worth::Colour(c) => {
                        let [r, g, b] = shown(c);
                        row.washes.push([r, g, b, 1.0]);
                    }
                }
            }
            if let Worth::Number { range, unit, .. } = dial.worth {
                (row.ends, row.unit) = (ends(&row.line, range), unit);
            }
            rows.push(row);
        }
        rows
    }

    /// The parts of the sky: the horizon, what is in it with the nearest at
    /// the top, and what else has keys, or all of that. `air` has its own row.
    fn sky(&self, sky: &Sky, view: &View, air: Option<&str>) -> Vec<DayRow> {
        let mut parts: Vec<(&str, bool)> = vec![("sky", false)];
        if air != Some("sun") {
            parts.push(("sun", false));
        }
        parts.extend([("light", false), ("wind", false)]);
        parts.extend(sky.layers.iter().rev().map(|layer| (&*layer.id, true)));
        for dial in self.dials[0].iter().filter(|d| view.all || !d.keys.is_empty()) {
            let Some((part, _)) = dial.name.rsplit_once('.') else { continue };
            if Some(part) != air && parts.iter().all(|(of, _)| *of != part) {
                parts.push((part, false));
            }
        }
        let row = |(part, layer): (&str, bool)| {
            let up = |hour: f32| !layer || sky.seen_at(part, hour).is_none_or(|[_, up, _]| up > -2.0);
            let wash = |(hour, dials): (&f32, &Vec<Dial>)| {
                let [r, g, b, a] = colour(dials, part)?;
                Some([r, g, b, if up(*hour) { a } else { a * UNDER }])
            };
            let washes = self.hours.iter().zip(&self.dials).filter_map(wash).collect();
            let name = match part { "sky" => "Horizon".to_owned(), "light" => "Ground light".to_owned(), _ => words(part) };
            let line = Line::Sky(part.to_owned());
            let open = view.open.contains(&line);
            let hidden = sky.layer(part).is_some_and(|l| l.hidden);
            self.rows(line, part, name, hidden, open, washes)
        };
        parts.into_iter().flat_map(row).collect()
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The rows of the day. The game's own tags have one hour of the mist, so
    /// it has rows only where volumes draw it.
    pub fn day_rows(&self, view: &View) -> Vec<DayRow> {
        let air = self.day_air();
        let sky = self.level_sky();
        let opened = view.open.iter().any(|line| matches!(line, Line::Air | Line::Sky(_)));
        let days = sky.map(|sky| Days::of(sky, if opened { EACH } else { COLOURS }));
        let mut fog = Vec::new();
        if let (Some(id), Some(days)) = (&air, &days) {
            let hidden = self.sky_fog().is_some_and(|f| f.hidden);
            let washes = self.fog_air_colours(days.hours.len()).into_iter().map(|[r, g, b]| [r, g, b, 1.0]).collect();
            fog.extend(days.rows(Line::Air, id, "Air".to_owned(), hidden, view.open.contains(&Line::Air), washes));
        } else if self.level_sight().is_some() {
            let washes = self.fog_air_colours(2).into_iter().map(|[r, g, b]| [r, g, b, 1.0]).collect();
            fog.push(DayRow { of: Line::Air.into(), name: "Air".to_owned(), hidden: false, open: None, hours: Vec::new(), line: Vec::new(), ends: [0.0, 1.0], unit: "", washes });
        }
        if view.sky && !view.all {
            // The Skybox has the air for its keys, and none of the mist.
            if fog.first().is_none_or(|row| row.hours.is_empty()) {
                fog.clear();
            }
        } else if self.volumes_off().is_none() {
            let level = self.level_mist().map(|m| (Kept::Level(m.clone()), "Over the level".to_owned(), m.hidden));
            let placed = self.placed_mists().iter().map(|p| (Kept::Place(p.clone()), words(&p.id), p.hidden));
            for (kept, name, hidden) in level.into_iter().chain(placed) {
                fog.extend(kept.rows(name, hidden, view.open.contains(&kept.line())));
            }
        }
        let own = |days: &Days, sky: &Sky| days.sky(sky, view, air.as_deref());
        let sky = days.as_ref().zip(sky).filter(|_| view.sky || view.all).map_or_else(Vec::new, |(days, sky)| own(days, sky));
        if view.sky { sky.into_iter().chain(fog).collect() } else { fog.into_iter().chain(sky).collect() }
    }

    /// The fog of the sky that is the air's row.
    fn day_air(&self) -> Option<String> {
        self.sky_fog().filter(|_| self.fog_in_sky()).map(|f| f.id.clone())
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

    /// The part of the sky a row is of; `None` for a mist's.
    fn day_part(&self, line: &Line) -> Result<Option<String>, String> {
        match line {
            Line::Air => self.day_air().map(Some).ok_or_else(|| STANDS.to_owned()),
            Line::Sky(part) => Ok(Some(part.clone())),
            Line::Level | Line::Place(_) => Ok(None),
        }
    }

    /// The names of the dials a row's keys are of. `new` leaves a part's many
    /// others alone, for a key that is put in.
    fn day_dials(&self, part: &str, of: &Of, new: bool) -> Vec<String> {
        let Some(sky) = self.level_sky() else { return Vec::new() };
        match &of.value {
            Some(field) => vec![format!("{part}.{field}")],
            None if new && of.line != Line::Air => first(sky, part),
            None => of_part(&sky.dials(0.0), part).map(|(_, d, _)| d.name.clone()).collect(),
        }
    }

    fn day_mist(&self, line: &Line) -> Option<Kept> {
        match line {
            Line::Level => self.level_mist().cloned().map(Kept::Level),
            Line::Place(id) => self.placed_mists().iter().find(|p| p.id == *id).cloned().map(Kept::Place),
            Line::Air | Line::Sky(_) => None,
        }
    }

    /// Whether the row `of` has a key at `hour`.
    pub(super) fn day_has_key(&self, of: &Of, hour: f32) -> bool {
        match self.day_part(&of.line) {
            Ok(Some(part)) => {
                let dials = self.day_dials(&part, of, false);
                self.level_sky().is_some_and(|sky| dials.iter().any(|name| has_key(sky, name, hour)))
            }
            Ok(None) => self.day_mist(&of.line).is_some_and(|kept| kept.hours(of.value.as_deref()).iter().any(|at| near(*at, hour))),
            Err(_) => false,
        }
    }

    /// Puts mists back as they are given. Until [`App::fog_let_go`] it is one
    /// step of Undo.
    fn day_put(&mut self, all: Vec<Kept>) -> Result<(), String> {
        if all.is_empty() {
            return Ok(());
        }
        self.fog_edit("the mist over the day", |fog| put_in(fog, all))
    }

    /// Moves keys, each from the hour it stood at when the first was taken.
    /// Until one is `done` all of it is one step of Undo, of the sky and the
    /// mists together where it moves keys of both.
    pub fn day_move(&mut self, moves: &[Move], done: bool) -> Result<(), String> {
        let did = self.day_moved(moves);
        if done {
            self.fog.day_held.clear();
            self.fog.day_run = None;
            self.fog_let_go();
            self.sky_run_over();
        }
        did
    }

    fn day_moved(&mut self, moves: &[Move]) -> Result<(), String> {
        let (mut keys, mut worths, mut lines) = (Vec::new(), Vec::new(), BTreeSet::new());
        for m in moves {
            let Some(part) = self.day_part(&m.of.line)? else {
                lines.insert(m.of.line.clone());
                continue;
            };
            if let (Some(field), Some(value)) = (&m.of.value, m.value) {
                worths.push((format!("{part}.{field}"), m.to, value));
            }
            keys.push((self.day_dials(&part, &m.of, false), m.from, m.to));
        }
        let mut next = Vec::new();
        for line in lines {
            let held = self.fog.day_held.iter().find(|k| k.line() == line).cloned();
            let Some(kept) = held.clone().or_else(|| self.day_mist(&line)) else { continue };
            if held.is_none() {
                self.fog.day_held.push(kept.clone());
            }
            let these: Vec<Move> = moves.iter().filter(|m| m.of.line == line).cloned().collect();
            next.extend(kept.moved(&these));
        }
        if keys.is_empty() {
            return self.day_put(next);
        }
        if next.is_empty() {
            return self.sky_move_keys(&keys, &worths);
        }
        if let Some(why) = self.fog_refusal() {
            return Err(why);
        }
        let mut fog = self.session.fog().cloned().ok_or(NO_LEVEL)?;
        put_in(&mut fog, next);
        let (sky, _) = self.sky_keys_moved(&keys, &worths)?;
        let run = self.fog.day_run.unwrap_or_else(|| self.environment_run());
        self.fog.day_run = Some(run);
        self.level_fog_change(run, &sky, fog.rounded())
    }

    /// A key at an hour for all of a row's values, as they are then, or for
    /// the one it is of.
    pub fn day_key(&mut self, of: &Of, hour: f32) -> Result<(), String> {
        if self.pairing.environment.playing() {
            return Err(RUNS.into());
        }
        // As a key's hour is written.
        let hour = (hour.clamp(0.0, LAST) * 100.0).round() / 100.0;
        if let Some(part) = self.day_part(&of.line)? {
            let dials: Vec<(String, f32)> = self.day_dials(&part, of, true).into_iter().map(|name| (name, hour)).collect();
            return self.sky_keys_at(&dials, false);
        }
        let mut kept = self.day_mist(&of.line).ok_or("That mist is gone")?;
        kept.keyed(of.value.as_deref(), hour);
        self.fog_let_go();
        let done = self.day_put(vec![kept]);
        self.fog_let_go();
        done
    }

    /// Takes the keys at these hours out of their rows. A value without its
    /// last key is the same all day.
    pub fn day_unkey(&mut self, keys: &[(Of, f32)]) -> Result<(), String> {
        let mut dials = Vec::new();
        let mut mists: Vec<Kept> = Vec::new();
        for (of, hour) in keys {
            if let Some(part) = self.day_part(&of.line)? {
                dials.extend(self.day_dials(&part, of, false).into_iter().map(|name| (name, *hour)));
                continue;
            }
            let at = mists.iter().position(|k| k.line() == of.line);
            let at = match at {
                Some(at) => at,
                None => {
                    let Some(kept) = self.day_mist(&of.line) else { continue };
                    mists.push(kept);
                    mists.len() - 1
                }
            };
            mists[at].unkeyed(of.value.as_deref(), *hour);
        }
        self.fog_let_go();
        let done = self.day_put(mists);
        self.fog_let_go();
        done?;
        if dials.is_empty() { Ok(()) } else { self.sky_keys_at(&dials, true) }
    }

    /// Goes so many quarters of an hour on, or back, from the quarter the day
    /// is at.
    pub fn day_step(&mut self, by: f32) -> Result<(), String> {
        let quarters = (self.fog_hour() * EACH as f32).round() + by;
        environment::set_hour(self, (quarters / EACH as f32).rem_euclid(DAY)).map(drop)
    }
}

#[cfg(test)]
#[path = "day_rows_tests.rs"]
mod tests;
