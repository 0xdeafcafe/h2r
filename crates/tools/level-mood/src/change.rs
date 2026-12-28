//! A mood given to a level: every number of it so far on its way from what the
//! level had to what the mood has.

use key_curves::{Keyed, Value};
use sky_edit::{
    Backdrop, Clock, Clouds, Colour, Day, Fog, Gradient, Kind as Of, Layer, Lights, Number, Orb, Path, Place, Sky, Stop,
    Tint, Wash, Weather,
};
use water_edit::Waters;

use crate::kinds::{Kind, Rgb, mix, mixed};
use crate::{Ask, Lamp, Level, Picture, Row, lamp, tide};

/// What an ask comes to.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub level: Level,
    /// The level's water as it was before any mood, with what was poured or
    /// moved since: the next change counts from it.
    pub water: Option<Waters>,
    /// The same for its lamps.
    pub lamps: Vec<Lamp>,
    /// What of it did not go, in words.
    pub notes: Vec<String>,
}

/// The layers and the fog a mood adds to a sky that has none.
const CLOUDS: &str = "clouds";
const MOON: &str = "moon";
const HAZE: &str = "haze";
/// How far across a mood's moon is, in degrees. The moon is half of one; a
/// smaller disc than this is lost on a screen.
const MOON_SIZE: f32 = 1.6;

/// What `ask` makes of a level.
///
/// `before` is the level as it was before any mood, which every strength is
/// counted from; `last` what the mood before this one, or this one at another
/// strength, made of it (`before` when there was none); `now` the level as it
/// is. The `keep` rows stay as they are now, and so does what was added to the
/// sky, taken from it or moved in it by hand.
pub fn change(before: &Level, last: &Level, now: &Level, ask: &Ask, keep: &[Row]) -> Change {
    let before = &Level { water: tide::based(before.water.as_ref(), now.water.as_ref()), lamps: lamp::based(&before.lamps, &now.lamps), ..before.clone() };
    let mut made = made(before, ask);
    let mut notes = Vec::new();
    if matches!(before.sky.day.clock, Clock::Runs { .. }) && !keep.contains(&Row::Hour) && ask.strong > 0.0 {
        notes.push("The day stood still for the mood: Undo starts it again".to_owned());
    }
    for row in keep {
        take(*row, &mut made, now);
    }
    let by = over(&before.wash, &made.wash);
    let mut sky = made.sky.clone();
    sky.layers = layers(&before.sky.washed(&by), &made.sky, last, now, keep);
    if !keep.contains(&Row::Fog) {
        sky.fog = fogs(&made.sky, &last.sky, &now.sky);
    }
    (sky.horizon, sky.turn, sky.follows) = (now.sky.horizon, now.sky.turn, now.sky.follows);
    // No row is any of these, so they are as they are.
    sky.sun.size = now.sky.sun.size.clone();
    sky.wind.towards = now.sky.wind.towards.clone();
    sky.weather.dry = now.sky.weather.dry.clone();
    sky.weather.tint = now.sky.weather.tint.clone();
    made.sky = sky;
    Change { level: made, water: before.water.clone(), lamps: before.lamps.clone(), notes }
}

/// The rows that are not as `last` left them: what was changed by hand since.
pub fn changed(last: &Level, now: &Level) -> Vec<Row> {
    Row::ALL.into_iter().filter(|row| differs(*row, last, now)).collect()
}

/// What the next change is told by of what was changed by hand: the level
/// `made` of it, but the `hand` rows and what was taken out of the sky are
/// still as `last` left them. Were they as they are now, the next change would
/// take them for the mood's own.
pub fn left(last: &Level, now: &Level, made: &Level, hand: &[Row]) -> Level {
    let mut left = made.clone();
    for row in hand {
        take(*row, &mut left, last);
    }
    let is_clouds = |layer: &Layer| matches!(layer.kind, Of::Clouds(_));
    if hand.contains(&Row::Clouds) {
        left.sky.layers.retain(|layer| !is_clouds(layer));
        left.sky.layers.extend(clouds(&last.sky).cloned());
    }
    for layer in last.sky.layers.iter().filter(|layer| !is_clouds(layer)) {
        if now.sky.layer(&layer.id).is_none() && left.sky.layer(&layer.id).is_none() {
            left.sky.layers.push(layer.clone());
        }
    }
    left
}

fn differs(row: Row, a: &Level, b: &Level) -> bool {
    let (x, y) = (&a.sky, &b.sky);
    match row {
        Row::Hour => x.day != y.day,
        Row::Tint => a.wash.tint != b.wash.tint,
        Row::Temperature => a.wash.warmth != b.wash.warmth,
        Row::Brightness => a.wash.bright != b.wash.bright,
        Row::Clouds => clouds(x).ne(clouds(y)),
        Row::Sun => sun(x) != sun(y) || x.light.moon != y.light.moon || x.light.moon_colour != y.light.moon_colour,
        Row::Light => {
            let of = |sky: &Sky| (sky.light.strength.clone(), sky.light.above.clone(), sky.light.below.clone());
            x.backdrop != y.backdrop || of(x) != of(y) || x.light.keeps_level != y.light.keeps_level
        }
        Row::Fog => x.fog != y.fog,
        Row::Falls => falls(&x.weather) != falls(&y.weather) || x.weather.lightning != y.weather.lightning,
        Row::Wind => (&x.wind.speed, &x.wind.gusts) != (&y.wind.speed, &y.wind.gusts),
        Row::Water => tide::differs(a.water.as_ref(), b.water.as_ref()),
        Row::Lamps => lamp::differs(&a.lamps, &b.lamps),
        Row::Sound => x.weather.sound != y.weather.sound,
        Row::Picture => a.picture.stops != b.picture.stops,
        Row::Contrast => a.picture.contrast != b.picture.contrast,
        Row::Colour => a.picture.colour != b.picture.colour,
    }
}

/// Gives `to` a row as `from` has it. Layers and fogs go by [`layers`] and
/// [`fogs`].
fn take(row: Row, to: &mut Level, from: &Level) {
    let (sky, had) = (&mut to.sky, &from.sky);
    match row {
        Row::Hour => sky.day = had.day,
        Row::Tint => to.wash.tint = from.wash.tint,
        Row::Temperature => to.wash.warmth = from.wash.warmth,
        Row::Brightness => to.wash.bright = from.wash.bright,
        Row::Clouds => {}
        Row::Sun => {
            sky.sun = had.sun.clone();
            sky.light.moon = had.light.moon.clone();
            sky.light.moon_colour = had.light.moon_colour.clone();
        }
        Row::Light => {
            sky.backdrop = had.backdrop.clone();
            sky.light.strength = had.light.strength.clone();
            sky.light.above = had.light.above.clone();
            sky.light.below = had.light.below.clone();
            sky.light.keeps_level = had.light.keeps_level;
        }
        Row::Fog => sky.fog = had.fog.clone(),
        Row::Falls => {
            let kept = had.weather.clone();
            sky.weather = Weather { sound: sky.weather.sound.take(), ..kept };
        }
        Row::Wind => sky.wind = had.wind.clone(),
        Row::Water => to.water = from.water.clone(),
        Row::Lamps => to.lamps = from.lamps.clone(),
        Row::Sound => sky.weather.sound = had.weather.sound.clone(),
        Row::Picture => to.picture.stops = from.picture.stops,
        Row::Contrast => to.picture.contrast = from.picture.contrast,
        Row::Colour => to.picture.colour = from.picture.colour,
    }
}

fn clouds(sky: &Sky) -> impl Iterator<Item = &Layer> {
    sky.layers.iter().filter(|layer| matches!(layer.kind, Of::Clouds(_)))
}

fn sun(sky: &Sky) -> (&Number, &Colour, [&Number; 2]) {
    (&sky.sun.strength, &sky.sun.colour, [&sky.sun.glow, &sky.sun.redden])
}

fn falls(weather: &Weather) -> [&Number; 3] {
    [&weather.rain.amount, &weather.snow.amount, &weather.ash.amount]
}

/// What takes a sky from one wash to another.
pub(crate) fn over(was: &Wash, is: &Wash) -> Wash {
    let (was, is) = (was.colour(), is.colour());
    // A tint alone is as good as any: it is one colour in the end.
    Wash { tint: std::array::from_fn(|c| is[c] / was[c].max(1e-3)), ..Wash::default() }
}

/// The whole mood at its strength, from `before` alone, but for what the wash
/// does to the layers.
fn made(before: &Level, ask: &Ask) -> Level {
    let t = ask.strong.clamp(0.0, 1.0);
    if t == 0.0 {
        return before.clone();
    }
    let kind = ask.mood.kind();
    let blend = ask.mix.as_ref().map(|(other, share)| kind.with(other.kind(), share.clamp(0.0, 1.0)));
    let kind = blend.unwrap_or(*kind);
    let (was, pic) = (&before.wash, &before.picture);
    Level {
        sky: To { was: &before.sky, hour: before.sky.day.hour(0.0), kind: &kind, t }.sky(ask),
        wash: Wash {
            tint: mixed(was.tint, kind.tint, t),
            warmth: mix(was.warmth, kind.warmth, t),
            bright: mix(was.bright, kind.bright, t),
        },
        water: before.water.as_ref().map(|water| tide::under(water, ask, None)),
        lamps: ask.lamps().map_or_else(|| before.lamps.clone(), |to| lamp::lit(&before.lamps, to, t)),
        picture: Picture {
            stops: mix(pic.stops, kind.stops, t),
            contrast: mix(pic.contrast, kind.contrast, t),
            colour: mix(pic.colour, kind.colour, t),
        },
    }
}

struct To<'a> {
    was: &'a Sky,
    hour: f32,
    kind: &'a Kind,
    t: f32,
}

impl To<'_> {
    fn at<V: Value>(&self, had: &Keyed<V>) -> V {
        sky_edit::day::at(had, self.hour)
    }

    fn number(&self, had: &Number, to: f32) -> Number {
        mix(self.at(had), to, self.t).into()
    }

    fn colour(&self, had: &Colour, to: Rgb) -> Colour {
        mixed(self.at(had), to, self.t).into()
    }

    /// What cannot be a little of both is the one there is more of.
    fn most(&self) -> bool {
        self.t >= 0.5
    }

    fn sky(&self, ask: &Ask) -> Sky {
        let (was, kind) = (self.was, self.kind);
        let mut sky = was.clone();
        sky.day = self.day();
        sky.sun.strength = self.number(&was.sun.strength, kind.sun);
        sky.sun.colour = self.colour(&was.sun.colour, kind.sun_colour);
        sky.sun.glow = self.number(&was.sun.glow, kind.glow);
        // The mood's sun has the colour air gives it already.
        sky.sun.redden = self.number(&was.sun.redden, 0.0);
        self.light(&mut sky);
        self.clouds(&mut sky);
        self.moon(&mut sky);
        self.fog(&mut sky);
        for layer in &mut sky.layers {
            if let Of::Piece(piece) = &mut layer.kind {
                piece.haze = self.number(&piece.haze, self.at(&piece.haze).max(kind.hazed[0]));
                piece.foot = self.number(&piece.foot, self.at(&piece.foot).max(kind.hazed[1]));
            }
        }
        let (weather, had) = (&mut sky.weather, &was.weather);
        weather.rain.amount = self.number(&had.rain.amount, kind.rain);
        weather.snow.amount = self.number(&had.snow.amount, kind.snow);
        weather.ash.amount = self.number(&had.ash.amount, kind.ash);
        weather.lightning.often = self.number(&had.lightning.often, kind.lightning);
        if self.most() {
            weather.sound = ask.lead().sound().map(str::to_owned);
        }
        sky.wind.speed = self.number(&was.wind.speed, kind.wind);
        sky.wind.gusts = self.number(&was.wind.gusts, kind.gusts);
        sky
    }

    /// A sun that goes by a path goes along it to where it stands as high as
    /// the mood's. One that stands still is only put higher or lower, for the
    /// shade a level came with lies the way it stands.
    fn day(&self) -> Day {
        let (kind, day) = (self.kind, self.was.day);
        match day.path {
            Path::Fixed { azimuth, up } => Day {
                clock: Clock::Still { hour: mix(self.hour, kind.hour, self.t) },
                path: Path::Fixed { azimuth, up: mix(up, kind.up, self.t) },
            },
            Path::Arc { .. } => {
                let up = |hour: f32| up_at(&day, hour);
                let to = mix(up(self.hour), kind.up, self.t);
                // Down from noon to midnight, or as far up from it backwards.
                let side = if kind.evening >= 0.5 { 1.0 } else { -1.0 };
                let (mut high, mut low) = (0.0f32, 12.0f32);
                for _ in 0..24 {
                    let half = (high + low) / 2.0;
                    if up(12.0 + side * half) > to { high = half } else { low = half }
                }
                let hour = (12.0 + side * high).clamp(0.0, 23.99);
                Day { clock: Clock::Still { hour: (hour * 100.0).round() / 100.0 }, ..day }
            }
        }
    }

    fn light(&self, sky: &mut Sky) {
        let (was, kind) = (self.was, self.kind);
        // What the sky gave until now is what a share of the mood starts from.
        // A sky whose picture is not here has the light of a plain day.
        let gave = was.at(self.hour, 0.0, None).map(|now| now.light());
        let (above, below) = gave.map_or(([0.3; 3], [0.12; 3]), |light| (light.above, light.below));
        sky.light.strength = 1.0.into();
        sky.light.above = Some(mixed(above, kind.above, self.t).into());
        sky.light.below = Some(mixed(below, kind.below, self.t).into());
        if self.most() {
            sky.light.keeps_level = false;
        }
        let to = |up: f32| -> Rgb {
            if up < 30.0 {
                mixed(kind.horizon, kind.middle, up / 30.0)
            } else {
                mixed(kind.middle, kind.top, (up - 30.0) / 60.0)
            }
        };
        let under: Rgb = std::array::from_fn(|c| kind.horizon[c] * 0.35);
        let stop = |up: f32, had: Rgb| Stop::new(up, mixed(had, to(up), self.t));
        match &was.backdrop {
            Backdrop::Gradient(had) => {
                let mut stops: Vec<Stop> = had
                    .stops
                    .iter()
                    .map(|s| self.at(&s.up))
                    .map(|up| stop(up, had.colour(up, self.hour)))
                    .collect();
                if stops.is_empty() {
                    stops.push(stop(30.0, had.colour(30.0, self.hour)));
                }
                sky.backdrop = Backdrop::Gradient(Gradient {
                    top: self.colour(&had.top, kind.top),
                    stops,
                    horizon: self.colour(&had.horizon, kind.horizon),
                    below: self.colour(&had.below, under),
                    strength: self.number(&had.strength, 1.0),
                    // The mood's colours are those of its own hour.
                    darkens: self.number(&had.darkens, 0.0),
                });
            }
            Backdrop::Plain(had) => {
                let had_there = self.at(had);
                sky.backdrop = Backdrop::Gradient(Gradient {
                    top: self.colour(had, kind.top),
                    stops: vec![stop(30.0, had_there)],
                    horizon: self.colour(had, kind.horizon),
                    below: self.colour(had, under),
                    strength: 1.0.into(),
                    darkens: 0.0.into(),
                });
            }
            // The picture is the sky, and the wash is over it.
            Backdrop::Picture(_) => {}
        }
    }

    /// The nearest layer of clouds is the mood's. One more covers no more of
    /// the sky than that does.
    fn clouds(&self, sky: &mut Sky) {
        let kind = self.kind;
        let is = |hidden: bool| sky.layers.iter().rposition(|l| l.hidden == hidden && matches!(l.kind, Of::Clouds(_)));
        let lead = is(false).or_else(|| is(true));
        for (n, layer) in sky.layers.iter_mut().enumerate() {
            let hidden = layer.hidden;
            let Of::Clouds(clouds) = &mut layer.kind else { continue };
            // One that is not shown covers nothing yet.
            let had = if hidden { 0.0 } else { self.at(&clouds.cover) };
            let cover = mix(had, kind.cover, self.t);
            if Some(n) == lead {
                clouds.cover = cover.into();
                clouds.height = self.number(&clouds.height, kind.height);
                clouds.size = mix(clouds.size, kind.size, self.t);
                clouds.ragged = mix(clouds.ragged, kind.ragged, self.t);
                layer.hidden = false;
            } else if had > cover {
                clouds.cover = cover.into();
            }
        }
        if lead.is_none() && kind.cover > 0.0 {
            let clouds = Clouds {
                cover: (kind.cover * self.t).into(),
                height: kind.height.into(),
                size: kind.size,
                ragged: kind.ragged,
                ..Clouds::default()
            };
            let id = sky.free_id(CLOUDS);
            sky.layers.push(Layer::new(id, Of::Clouds(clouds)));
        }
    }

    /// A night needs a moon to see by. It stands the way the sun did, so the
    /// shade a level came with lies right under it too.
    fn moon(&self, sky: &mut Sky) {
        let (was, kind) = (self.was, self.kind);
        if kind.moon <= 0.0 {
            return;
        }
        sky.light.moon = self.number(&was.light.moon, kind.moon);
        sky.light.moon_colour = Some(match &was.light.moon_colour {
            Some(had) => self.colour(had, kind.moon_colour),
            None => kind.moon_colour.into(),
        });
        if was.layers.iter().any(|l| !l.hidden && matches!(l.kind, Of::Moon(_))) {
            return;
        }
        let [azimuth, _] = angles(was.day.sun(self.hour));
        let mut orb = Orb::new(Place::At { azimuth: azimuth.into(), up: kind.moon_up.into() }, MOON_SIZE);
        orb.phase = Some(1.0.into());
        orb.halo.strength = 0.05.into();
        orb.halo.reach = 14.0.into();
        orb.lights = Lights { haze: true, ..Lights::default() };
        let mut moon = Layer::new(sky.free_id(MOON), Of::Moon(orb));
        moon.tint = [0.85, 0.92, 1.0].into();
        // Clouds go before it, and so do hills.
        let at = sky.layers.iter().position(|l| !matches!(l.kind, Of::Stars(_))).unwrap_or(sky.layers.len());
        sky.layers.insert(at, moon);
    }

    fn fog(&self, sky: &mut Sky) {
        let [starts, full, thickest] = self.kind.fog;
        match lead_fog(sky).and_then(|id| sky.fog.iter_mut().find(|fog| fog.id == id)) {
            Some(fog) => {
                fog.starts = self.number(&fog.starts, starts);
                fog.full = self.number(&fog.full, full);
                fog.thickest = self.number(&fog.thickest, thickest);
                if self.most() {
                    fog.colour = Tint::Sky;
                    fog.takes = 1.0.into();
                    fog.beyond = None;
                    fog.heights = None;
                }
            }
            None => {
                let id = sky.free_id(HAZE);
                sky.fog.push(Fog::everywhere(id, starts, full, thickest * self.t));
            }
        }
    }
}

/// The fog of the air: the first that is all round.
pub(crate) fn lead_fog(sky: &Sky) -> Option<String> {
    let all_round = |fog: &&Fog| !fog.hidden && matches!(fog.area, sky_edit::Area::Everywhere);
    sky.fog.iter().find(all_round).map(|fog| fog.id.clone())
}

/// `[azimuth, up]` in degrees.
fn angles([x, y, z]: [f32; 3]) -> [f32; 2] {
    [y.atan2(x).to_degrees(), z.clamp(-1.0, 1.0).asin().to_degrees()]
}

pub(crate) fn up_at(day: &Day, hour: f32) -> f32 {
    angles(day.sun(hour))[1]
}

/// The layers of the level as it is now, with the mood's numbers in them.
/// `washed` is the sky before any mood with the wash over it.
fn layers(washed: &Sky, made: &Sky, last: &Level, now: &Level, keep: &[Row]) -> Vec<Layer> {
    let kept = |layer: &Layer| match layer.kind {
        Of::Clouds(_) => keep.contains(&Row::Clouds),
        Of::Moon(_) => keep.contains(&Row::Sun),
        _ => false,
    };
    let own = |layer: &Layer| washed.layer(&layer.id).is_some();
    // How the pieces differ from what the last mood left only by the wash.
    let moved = over(&last.wash, &now.wash).colour();
    let mut next = Vec::new();
    for is in &now.sky.layers {
        let (Some(mood), Some(left)) = (made.layer(&is.id), last.sky.layer(&is.id)) else {
            // Added by hand, or by a mood that is gone.
            let by_hand = last.sky.layer(&is.id).is_none_or(|left| left != is);
            if by_hand || kept(is) {
                next.push(is.clone());
            }
            continue;
        };
        if kept(is) {
            next.push(is.clone());
            continue;
        }
        if matches!(is.kind, Of::Clouds(_)) || !own(is) {
            next.push(mood.clone());
            continue;
        }
        let mut layer = is.clone();
        if same_colour(&left.tint, &is.tint, moved) {
            layer.tint = washed.layer(&is.id).map_or_else(|| is.tint.clone(), |l| l.tint.clone());
        }
        if let (Of::Piece(piece), Of::Piece(mood), Of::Piece(left)) = (&mut layer.kind, &mood.kind, &left.kind) {
            let fog = !keep.contains(&Row::Fog);
            if fog && piece.haze == left.haze {
                piece.haze = mood.haze.clone();
            }
            if fog && piece.foot == left.foot {
                piece.foot = mood.foot.clone();
            }
        }
        next.push(layer);
    }
    // What the mood adds goes where the mood has it: behind the first of the
    // level's own that comes after it there.
    for (n, layer) in made.layers.iter().enumerate() {
        let there = next.iter().any(|l| l.id == layer.id);
        if there || kept(layer) || last.sky.layer(&layer.id).is_some() {
            continue;
        }
        let after = made.layers[n + 1..].iter().find_map(|l| next.iter().position(|had| had.id == l.id));
        next.insert(after.unwrap_or(next.len()), layer.clone());
    }
    next
}

fn same_colour(left: &Colour, is: &Colour, by: Rgb) -> bool {
    [0.0, 5.0, 10.0, 13.0, 17.0, 21.0].into_iter().all(|hour| {
        let (a, b): (Rgb, Rgb) = (sky_edit::day::at(left, hour), sky_edit::day::at(is, hour));
        (0..3).all(|c| (a[c] * by[c] - b[c]).abs() <= 1e-3 * b[c].abs().max(1.0))
    })
}

fn fogs(made: &Sky, last: &Sky, now: &Sky) -> Vec<Fog> {
    let lead = lead_fog(made);
    let has = |sky: &Sky, id: &str| sky.fog.iter().any(|fog| fog.id == id);
    let mood = made.fog.iter().find(|fog| Some(&fog.id) == lead.as_ref());
    let mut next = Vec::new();
    for fog in &now.fog {
        match mood.filter(|mood| mood.id == fog.id && has(last, &fog.id)) {
            Some(mood) => next.push(mood.clone()),
            // Added by hand, or not the air's.
            None if has(made, &fog.id) || !has(last, &fog.id) => next.push(fog.clone()),
            None => {}
        }
    }
    if let Some(mood) = mood.filter(|mood| !has(now, &mood.id) && !has(last, &mood.id)) {
        next.push(mood.clone());
    }
    next
}
