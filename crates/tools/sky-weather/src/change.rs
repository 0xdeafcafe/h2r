//! A pick as edits of a sky document.

use sky_edit::{Backdrop, Clock, Clouds, Day, Fog, Kind, Layer, Op, Path, Result, Sky};

use crate::kinds::{self, Made, number};
use crate::now::{around, now};
use crate::{Amount, Pick, Row, USUAL, Weather, When};

/// What a pick comes to.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    /// The edits, for one step of Undo. None when nothing is different.
    pub ops: Vec<Op>,
    /// The sky they give.
    pub sky: Sky,
    /// What the pick sets, the same as before or not.
    pub sets: Vec<Row>,
    /// What they change.
    pub rows: Vec<Row>,
    /// What of the pick did not go, in words.
    pub notes: Vec<String>,
}

/// The layer and the fog a pick adds to a sky that has none.
const CLOUDS: &str = "clouds";
const HAZE: &str = "haze";

/// What `pick` makes of `sky` at `hour`. The `locked` rows are left alone.
pub fn change(sky: &Sky, pick: &Pick, hour: f32, locked: &[Row]) -> Result<Change> {
    let mut to = To { sky: sky.clone(), hour, notes: Vec::new() };
    let free = |row: Row| !locked.contains(&row);
    if let Some(weather) = pick.weather {
        let amount = amount(sky, weather, pick.amount, hour);
        let made = kinds::made(weather, amount);
        for row in Row::ALL.into_iter().filter(|row| free(*row)) {
            to.weather(row, weather, &made);
        }
    } else if let Amount::Of(_) | Amount::By(_) = pick.amount {
        let is = now(sky, hour).weather;
        let again = Pick { weather: Some(is), ..pick.clone() };
        return change(sky, &again, hour, locked);
    }
    to.extras(pick, &free);
    if let Some(when) = pick.hour.filter(|_| free(Row::Hour)) {
        to.stand_at(when);
    }
    let To { sky: next, mut notes, .. } = to;
    if loses_hours(sky, &next) {
        notes.push("What changed over the day in this sky stands at one value: Undo brings it back".into());
    }
    let (ops, rows) = between(sky, &next);
    let mut check = sky.clone();
    for op in &ops {
        check.apply(op)?;
    }
    Ok(Change { ops, sky: check, sets: sets(pick, locked), rows, notes })
}

fn amount(sky: &Sky, weather: Weather, asked: Amount, hour: f32) -> f32 {
    let is = now(sky, hour);
    let kept = if is.weather == weather { is.amount } else { USUAL };
    match asked {
        Amount::Kept => kept,
        Amount::Of(amount) => amount.clamp(0.0, 1.0),
        Amount::By(more) => (kept + more).clamp(0.0, 1.0),
    }
}

struct To {
    sky: Sky,
    hour: f32,
    notes: Vec<String>,
}

impl To {
    fn weather(&mut self, row: Row, weather: Weather, made: &Made) {
        match row {
            Row::Hour => {}
            Row::Clouds => self.clouds(made),
            Row::Sun => {
                self.sky.sun.strength = number(made.sun);
                self.sky.sun.glow = number(made.glow);
            }
            Row::Light => self.light(made),
            Row::Fog => self.fog(made.fog),
            Row::Wind => {
                self.sky.wind.speed = number(made.wind);
                self.sky.wind.gusts = number(made.gusts);
            }
            Row::Falls => {
                self.sky.weather.rain.amount = number(made.rain);
                self.sky.weather.snow.amount = number(made.snow);
                self.sky.weather.ash.amount = number(made.ash);
            }
            Row::Lightning => self.sky.weather.lightning.often = number(made.lightning),
            Row::Sound => self.sky.weather.sound = sound(weather).map(str::to_owned),
        }
    }

    /// The nearest layer of clouds is the weather's. One more covers no more
    /// of the sky than that does.
    fn clouds(&mut self, made: &Made) {
        let is = |hidden: bool| self.sky.layers.iter().rposition(|l| l.hidden == hidden && matches!(l.kind, Kind::Clouds(_)));
        let lead = is(false).or_else(|| is(true));
        for (n, layer) in self.sky.layers.iter_mut().enumerate() {
            let Kind::Clouds(clouds) = &mut layer.kind else { continue };
            if Some(n) == lead {
                *clouds = made.clouds(clouds);
                layer.hidden = false;
            } else if sky_edit::day::at(&clouds.cover, self.hour) > made.cover {
                clouds.cover = number(made.cover);
            }
        }
        if lead.is_none() && made.cover > 0.0 {
            let id = self.sky.free_id(CLOUDS);
            self.sky.layers.push(Layer::new(id, Kind::Clouds(made.clouds(&Clouds::default()))));
        }
    }

    fn light(&mut self, made: &Made) {
        self.sky.light.strength = number(1.0);
        self.sky.light.above = None;
        self.sky.light.below = None;
        let backdrop = made.backdrop(&self.sky);
        match &mut self.sky.backdrop {
            Backdrop::Gradient(_) => self.sky.backdrop = backdrop,
            Backdrop::Picture(picture) => {
                let (dim, tint) = made.over_picture();
                picture.strength = number(dim);
                picture.tint = tint.into();
                self.notes.push("The picture behind this sky stays: it is dimmed and coloured to match".into());
            }
            // Scenery is all round and hides it, but the light and the fog
            // have their colours from it.
            Backdrop::Plain(_) if self.sky.layers.iter().any(|l| matches!(l.kind, Kind::Piece(_))) => {
                self.sky.backdrop = backdrop;
                self.notes.push("The level's own sky stays, and the weather is over it".into());
            }
            Backdrop::Plain(_) => {
                self.notes.push("The colour behind this sky stays as it is: it has no gradient to match to the weather".into());
            }
        }
    }

    fn fog(&mut self, [starts, full, thickest]: [f32; 3]) {
        let id = around(&self.sky).map(|fog| fog.id.clone());
        let Some(id) = id else {
            let fog = Fog::everywhere(self.sky.free_id(HAZE), starts, full, thickest);
            self.sky.fog.push(fog);
            return;
        };
        for fog in self.sky.fog.iter_mut().filter(|fog| fog.id == id) {
            (fog.starts, fog.full, fog.thickest) = (number(starts), number(full), number(thickest));
        }
    }

    /// What was asked for beside the weather.
    fn extras(&mut self, pick: &Pick, free: &impl Fn(Row) -> bool) {
        if let Some(fog) = pick.fog.filter(|_| free(Row::Fog)) {
            self.fog(kinds::mist(fog));
        }
        if let Some(wind) = pick.wind.filter(|_| free(Row::Wind)) {
            self.sky.wind.speed = number(wind);
            if free(Row::Clouds) {
                self.drift(kinds::drift(wind));
            }
        }
        if let Some(often) = pick.lightning.filter(|_| free(Row::Lightning)) {
            self.sky.weather.lightning.often = number(often);
        }
        for row in pick.without.iter().copied().filter(|row| free(*row)) {
            self.take_away(row);
        }
    }

    fn drift(&mut self, speed: f32) {
        for layer in &mut self.sky.layers {
            if let Kind::Clouds(clouds) = &mut layer.kind {
                clouds.drift = number(speed);
            }
        }
    }

    fn take_away(&mut self, row: Row) {
        match row {
            Row::Clouds => {
                for layer in &mut self.sky.layers {
                    if let Kind::Clouds(clouds) = &mut layer.kind {
                        clouds.cover = number(0.0);
                    }
                }
            }
            Row::Fog => {
                if around(&self.sky).is_some() {
                    self.fog([200.0, 3_000.0, 0.0]);
                }
            }
            Row::Wind => {
                self.sky.wind.speed = number(0.0);
                self.sky.wind.gusts = number(0.0);
            }
            Row::Falls => {
                self.sky.weather.rain.amount = number(0.0);
                self.sky.weather.snow.amount = number(0.0);
                self.sky.weather.ash.amount = number(0.0);
            }
            Row::Lightning => self.sky.weather.lightning.often = number(0.0),
            Row::Sound => self.sky.weather.sound = None,
            Row::Sun => self.sky.sun.strength = number(0.0),
            Row::Hour | Row::Light => {}
        }
    }

    /// The clock at `when`: one that runs goes on from there.
    fn stand_at(&mut self, when: When) {
        let day = self.sky.day;
        let hour = hour(&day, when);
        let clock = match day.clock {
            Clock::Still { .. } => Clock::Still { hour },
            Clock::Runs { minutes, .. } => Clock::Runs { from: hour, minutes },
        };
        self.sky.day = Day { clock, ..day };
    }
}

/// The hour `when` is under a day's sun. One that stands still goes by six and
/// eighteen.
pub(crate) fn hour(day: &Day, when: When) -> f32 {
    let rise = match day.path {
        Path::Arc { rise, .. } => rise,
        Path::Fixed { .. } => 6.0,
    };
    let set = 24.0 - rise;
    let hour = match when {
        When::At(hour) => hour,
        When::Dawn => rise - 0.5,
        When::Sunrise => rise + 0.3,
        When::Morning => rise + 2.5,
        When::Noon => 12.0,
        When::Afternoon => 15.0,
        When::Evening => set - 0.5,
        When::Sunset => set - 0.2,
        // The sun is just gone and there is light left: an hour on it is night.
        When::Dusk => set + 1.0 / 6.0,
        When::Night => 23.0_f32.max((set + 23.0) / 2.0),
        When::Midnight => 0.0,
    };
    hour.rem_euclid(24.0)
}

/// The looping sound of the disc's own that goes with a weather. It names none
/// for rain: Halo 2 has rain in its levels and no sound that is only rain.
fn sound(weather: Weather) -> Option<&'static str> {
    match weather {
        Weather::Storm => Some(r"sound\ambience\alphagasgiant\alpha_storm\alpha_storm"),
        Weather::Snow => Some(r"sound\ambience\sentinelhq\sentinel_snow\sentinel_snow"),
        _ => None,
    }
}

/// What a pick sets with the `locked` rows left alone.
fn sets(pick: &Pick, locked: &[Row]) -> Vec<Row> {
    let asked = |row: Row| match row {
        Row::Hour => pick.hour.is_some(),
        Row::Fog => pick.fog.is_some(),
        Row::Wind => pick.wind.is_some(),
        Row::Clouds => pick.wind.is_some(),
        Row::Lightning => pick.lightning.is_some(),
        _ => false,
    };
    let weather = |row: Row| pick.weather.is_some() && row != Row::Hour;
    let set = |row: &Row| weather(*row) || asked(*row) || pick.without.contains(row);
    Row::ALL.into_iter().filter(set).filter(|row| !locked.contains(row)).collect()
}

/// Whether a number or a colour that had keys over the day has none. A low
/// sun warms the horizon in fair weather only, so that one is no loss.
fn loses_hours(sky: &Sky, next: &Sky) -> bool {
    let has: Vec<_> = next.dials(0.0);
    let same = |name: &str| has.iter().any(|dial| dial.name == name && dial.keys.is_empty());
    sky.dials(0.0).iter().any(|dial| dial.name != "sky.horizon" && !dial.keys.is_empty() && same(&dial.name))
}

/// The edits that make `next` of `sky`, and what they change.
fn between(sky: &Sky, next: &Sky) -> (Vec<Op>, Vec<Row>) {
    let mut ops = Vec::new();
    let mut rows = Vec::new();
    if next.day != sky.day {
        ops.push(Op::Day { day: next.day });
        rows.push(Row::Hour);
    }
    let mut clouds = false;
    for layer in next.layers.iter().filter(|layer| sky.layer(&layer.id) != Some(*layer)) {
        ops.push(Op::PutLayer { layer: layer.clone(), at: None });
        clouds = true;
    }
    if clouds {
        rows.push(Row::Clouds);
    }
    if next.sun != sky.sun {
        ops.push(Op::Sun { sun: next.sun.clone() });
        rows.push(Row::Sun);
    }
    if next.backdrop != sky.backdrop {
        ops.push(Op::Backdrop { backdrop: next.backdrop.clone() });
    }
    if next.light != sky.light {
        ops.push(Op::Light { light: next.light.clone() });
    }
    if next.backdrop != sky.backdrop || next.light != sky.light {
        rows.push(Row::Light);
    }
    for fog in next.fog.iter().filter(|fog| !sky.fog.contains(fog)) {
        ops.push(Op::PutFog { fog: fog.clone(), at: None });
        rows.push(Row::Fog);
    }
    if next.wind != sky.wind {
        ops.push(Op::Wind { wind: next.wind.clone() });
        rows.push(Row::Wind);
    }
    let (is, was) = (&next.weather, &sky.weather);
    if is != was {
        ops.push(Op::Weather { weather: is.clone() });
    }
    if (&is.rain, &is.snow, &is.ash) != (&was.rain, &was.snow, &was.ash) {
        rows.push(Row::Falls);
    }
    if is.lightning != was.lightning {
        rows.push(Row::Lightning);
    }
    if is.sound != was.sound {
        rows.push(Row::Sound);
    }
    (ops, rows)
}
