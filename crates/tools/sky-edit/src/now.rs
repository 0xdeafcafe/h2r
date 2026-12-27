//! The sky at one moment, and its colour any way one looks.
//!
//! It is the picture the light, the fog and a baked panorama are made from,
//! and what a small preview shows. A view that draws the sky with its own
//! programs takes the document's numbers instead. A body or a ring wears its
//! picture when it is given ([`Pictures`]) and is plain when it is not.
//! Models are for such a view: here one is not there.

use forge_shapes::noise::{fbm, hash, unit as part};

use crate::art::{Art, Pictures};
use crate::doc::{Backdrop, Clouds, Far, Kind, Orb, Place, Ring, Sky, Stars};
use crate::gradient::Rise;
use crate::{
    Number, Panorama, Result, Vec3, angles, apart, bad, cross, day, dot, mix, mix3, plus, scaled, smooth, times, unit,
    way,
};

/// How much light a sky keeps at night when nothing says otherwise.
const NIGHT: f32 = 0.012;
/// The disc of the sun is this much brighter than white ground in its light.
const DISC: f32 = 40.0;
/// How much of a moon's colour the low air right under it takes, when the
/// moon lights it.
const IN_THE_HAZE: f32 = 0.16;

/// How much daylight there is with the sun so far up, 0 to 1: it goes from
/// 8 degrees over the horizon to 8 under it, as the game's own dusk does.
pub fn daylight(up: f32) -> f32 {
    smooth((up + 8.0) / 16.0)
}

/// How bright a colour is.
pub(crate) fn luma(c: Vec3) -> f32 {
    dot(c, [0.2126, 0.7152, 0.0722])
}

/// How much of sunlight comes through the air with the sun so far up, over
/// what does from straight above. The low sun is red, for blue light goes
/// first.
fn through_air(up: f32, redden: f32) -> Vec3 {
    // Kasten and Young's air mass, held where the sun is as good as gone.
    let up = up.max(-1.0);
    let mass = 1.0 / (up.to_radians().sin() + 0.50572 * (up + 6.07995).powf(-1.6364));
    let more = (mass.clamp(1.0, 16.0) - 1.0) * redden;
    [0.055f32, 0.12, 0.27].map(|lost| (-lost * more).exp())
}

/// A sky at one moment.
pub struct Now<'a> {
    pub hour: f32,
    /// The way to the sun, and how far up it is in degrees.
    pub sun: Vec3,
    pub sun_up: f32,
    /// Daylight, 0 to 1 ([`daylight`]).
    pub day: f32,
    /// The colour of sunlight on the map, before clouds: strength, air and
    /// how much of the sun is over the horizon.
    pub sunlight: Vec3,
    /// How much of it clouds leave, 0 to 1.
    pub through_clouds: f32,
    pub(crate) sky: &'a Sky,
    behind: Behind<'a>,
    /// Half the disc across, in degrees.
    disc: f32,
    glow: f32,
    /// Light round the sun, which stays a while after it has set.
    glows: Vec3,
    halos: Vec<Round>,
    shines: Vec<Shine>,
    /// The moons that colour the low air.
    hazes: Vec<Shine>,
    horizon: bool,
    /// The cosine and sine of the sky's turn.
    turn: [f32; 2],
    layers: Vec<Drawn<'a>>,
}

/// The colour one way, and what of it is cloud.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Parts {
    pub whole: Vec3,
    /// With no cloud in it.
    pub clear: Vec3,
    /// The share of that which clouds hide, 0 to 1. Behind what stands before
    /// them they hide none.
    pub clouds: f32,
}

impl Parts {
    /// Light over all there is.
    fn add(&mut self, light: Vec3) {
        self.whole = plus(self.whole, light);
        self.clear = plus(self.clear, light);
    }

    /// Something in front that hides `on` of what is behind it.
    fn cover(&mut self, own: Vec3, on: f32) {
        self.whole = mix3(self.whole, own, on);
        self.clear = mix3(self.clear, own, on);
        self.clouds *= 1.0 - on;
    }

    /// Cloud in front.
    fn cloud(&mut self, own: Vec3, on: f32) {
        self.whole = mix3(self.whole, own, on);
        self.clouds += (1.0 - self.clouds) * on;
    }
}

/// The light round a body.
struct Round {
    way: Vec3,
    /// Half the body across and how far out the light goes, in degrees.
    half: f32,
    reach: f32,
    colour: Vec3,
}

/// A moon that lights clouds, or the low air.
struct Shine {
    way: Vec3,
    colour: Vec3,
}

enum Behind<'a> {
    Gradient(Rise),
    Picture { picture: &'a Panorama, turn: f32, times: Vec3 },
}

/// A layer with its numbers worked out.
struct Drawn<'a> {
    id: &'a str,
    /// Its tint and strength.
    colour: Vec3,
    what: What<'a>,
}

enum What<'a> {
    Stars(Field),
    Orb(Disc, Option<&'a Art>, Option<Vec3>),
    Ring(Band, Option<&'a Art>),
    Clouds(Cover),
    Far(Hills),
}

/// Stars in cells of equal size, one a cell.
struct Field {
    seed: u32,
    /// The height of a row, in radians, and how many rows there are.
    row: f32,
    rows: i32,
    /// Half a large one across, in radians.
    size: f32,
    shown: f32,
}

pub(crate) struct Disc {
    pub way: Vec3,
    right: Vec3,
    up: Vec3,
    /// Half of it across, in degrees.
    half: f32,
    /// Degrees its edge is soft over.
    soft: f32,
    /// The way to what lights it; it is bright all over with none.
    light: Option<Vec3>,
}

struct Band {
    along: Vec3,
    over: Vec3,
    across: Vec3,
    /// The tangent of half its width at its highest.
    half: f32,
}

struct Cover {
    seed: u32,
    height: f32,
    size: f32,
    ragged: f32,
    stretch: f32,
    /// The way streaks lie: north and west parts.
    along: [f32; 2],
    wisps: f32,
    moonlit: f32,
    /// How far the wind has taken them.
    blown: [f32; 2],
    cover: f32,
    /// The noise over which there is cloud.
    from: f32,
}

struct Hills {
    seed: u32,
    high: f32,
    /// Hills round the whole horizon, over a turn.
    round: f32,
    haze: f32,
}

/// Cloud one way.
struct Puff {
    /// Its place in the noise, and the noise there.
    at: [f32; 2],
    noise: f32,
    /// 0 to 1.
    thick: f32,
}

/// The noise changes from clear to cloud over this much.
const EDGE: f32 = 0.3;

impl Sky {
    /// The sky at an hour, `seconds` into play. `picture` is the panorama
    /// its backdrop names; refused without it when it names one. Bodies and
    /// rings are plain.
    pub fn at<'a>(&'a self, hour: f32, seconds: f64, picture: Option<&'a Panorama>) -> Result<Now<'a>> {
        self.drawn(hour, seconds, Pictures { backdrop: picture, art: None })
    }

    /// [`Sky::at`] with the pictures its bodies and its ring name.
    pub fn drawn<'a>(&'a self, hour: f32, seconds: f64, pictures: Pictures<'a>) -> Result<Now<'a>> {
        let of = |n: &Number| day::at(n, hour);
        let sun = self.day.sun(hour);
        let sun_up = angles(sun)[1];
        let day = daylight(sun_up);
        let colour = scaled(day::at(&self.sun.colour, hour), of(&self.sun.strength));
        let air = through_air(sun_up, of(&self.sun.redden));
        let over = if self.horizon { smooth((sun_up + 1.0) / 2.0) } else { 1.0 };
        let behind = match &self.backdrop {
            Backdrop::Gradient(g) => {
                let left = mix(1.0, mix(NIGHT, 1.0, day), of(&g.darkens)) * of(&g.strength);
                Behind::Gradient(Rise::new(g, hour, left))
            }
            Backdrop::Plain(colour) => Behind::Gradient(Rise::even(day::at(colour, hour))),
            Backdrop::Picture(p) => {
                let picture =
                    pictures.backdrop.ok_or_else(|| bad("sky's picture", format!("{:?} is not loaded", p.name)))?;
                let times = scaled(day::at(&p.tint, hour), of(&p.strength));
                Behind::Picture { picture, turn: of(&p.turn) + self.turn, times }
            }
        };
        let painted = matches!(&self.backdrop, Backdrop::Picture(p) if p.has_sun);
        let mut through_clouds = 1.0;
        let (mut layers, mut halos, mut shines, mut hazes) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for layer in self.layers.iter().filter(|l| !l.hidden) {
            let strength = of(&layer.strength);
            if strength <= 0.0 {
                continue;
            }
            if let Kind::Moon(orb) | Kind::Planet(orb) = &layer.kind {
                let disc = self.disc(orb, hour);
                let up = angles(disc.way)[1] + disc.half;
                // It is gone a while after the body is under the ground.
                let risen = if self.horizon { smooth(up / 6.0 + 1.0) } else { 1.0 };
                let shows = risen * disc.full() * if self.horizon { 1.0 - 0.95 * day } else { 1.0 };
                let own = scaled(day::at(&layer.tint, hour), strength * shows);
                let glow = of(&orb.halo.strength);
                if glow > 0.0 && shows > 0.0 {
                    let colour = match &orb.halo.colour {
                        Some(colour) => scaled(day::at(colour, hour), strength * shows * glow),
                        None => scaled(own, glow),
                    };
                    halos.push(Round { way: disc.way, half: disc.half, reach: of(&orb.halo.reach).max(0.1), colour });
                }
                if shows > 0.0 && matches!(layer.kind, Kind::Moon(_)) {
                    shines.push(Shine { way: disc.way, colour: scaled(own, of(&orb.lights.clouds)) });
                    if orb.lights.haze {
                        hazes.push(Shine { way: disc.way, colour: scaled(own, IN_THE_HAZE) });
                    }
                }
            }
            let what = match &layer.kind {
                Kind::Stars(stars) => {
                    Field::new(stars, hour, if self.horizon { 1.0 - day } else { 1.0 }).map(What::Stars)
                }
                Kind::Moon(orb) | Kind::Planet(orb) => {
                    let dark = orb.dark.as_ref().map(|c| scaled(day::at(c, hour), strength));
                    Some(What::Orb(self.disc(orb, hour), pictures.art(orb.art.as_ref()), dark))
                }
                Kind::Ring(ring) => Some(What::Ring(Band::new(ring, self.turn), pictures.art(ring.art.as_ref()))),
                Kind::Clouds(clouds) => {
                    let cover = Cover::new(clouds, hour, self.blown(&clouds.drift, seconds));
                    // Gaps let the sun through until most of the sky is cloud.
                    through_clouds *= 1.0 - 0.85 * smooth((cover.cover - 0.45) / 0.55);
                    (cover.cover > 0.0).then_some(What::Clouds(cover))
                }
                Kind::Far(far) => Some(What::Far(Hills::new(far, hour))),
                // A shape and not paint: the scene of the sky has them.
                Kind::Piece(_) => None,
            };
            let colour = scaled(day::at(&layer.tint, hour), strength);
            layers.extend(what.map(|what| Drawn { id: &layer.id, colour, what }));
        }
        Ok(Now {
            hour,
            sun,
            sun_up,
            day,
            sunlight: scaled(times(colour, air), over),
            through_clouds,
            sky: self,
            behind,
            disc: if painted { 0.0 } else { of(&self.sun.size) / 2.0 },
            glow: if painted { 0.0 } else { of(&self.sun.glow) },
            glows: scaled(times(colour, air), if self.horizon { day } else { 1.0 }),
            halos,
            shines,
            hazes,
            horizon: self.horizon,
            turn: [self.turn.to_radians().cos(), self.turn.to_radians().sin()],
            layers,
        })
    }

    pub(crate) fn disc(&self, orb: &Orb, hour: f32) -> Disc {
        let to = match &orb.place {
            Place::At { azimuth, up } => way(day::at(azimuth, hour) + self.turn, day::at(up, hour)),
            Place::AcrossSun { on } => self.day.across(hour, *on),
        };
        let side = cross(to, [0.0, 0.0, 1.0]);
        let right = if dot(side, side) > 1e-6 { unit(side) } else { [0.0, -1.0, 0.0] };
        let up = cross(right, to);
        let (s, c) = day::at(&orb.roll, hour).to_radians().sin_cos();
        let half = day::at(&orb.size, hour) / 2.0;
        let light = orb.lit.then(|| {
            let sun = self.day.sun(hour);
            let Some(full) = &orb.phase else { return sun };
            // As far behind it as it is short of full, on the side the sun
            // is; on its right when the sun is right behind or across.
            let from = plus(sun, scaled(to, -dot(sun, to)));
            let side = if dot(from, from) > 1e-6 { unit(from) } else { right };
            let on = 1.0 - 2.0 * day::at(full, hour).clamp(0.0, 1.0);
            plus(scaled(to, on), scaled(side, (1.0 - on * on).max(0.0).sqrt()))
        });
        Disc {
            way: to,
            right: plus(scaled(right, c), scaled(up, -s)),
            up: plus(scaled(up, c), scaled(right, s)),
            half,
            // A drawn edge is this much of it, or it has steps.
            soft: day::at(&orb.edge, hour).max(half * 0.03),
            light,
        }
    }

    /// How far something the wind takes at a speed has gone after so many
    /// seconds of play. The speed and the wind may be keyed, so it is summed
    /// over the day and never jumps.
    pub(crate) fn blown(&self, speed: &Number, seconds: f64) -> [f32; 2] {
        /// Steps a day.
        const STEPS: u32 = 96;
        let rate = |seconds: f64| {
            let hour = self.day.hour(seconds);
            let [x, y, _] = way(day::at(&self.wind.towards, hour), 0.0);
            let by = day::at(speed, hour);
            [x * by, y * by].map(f64::from)
        };
        let fixed = !speed.is_keyed() && !self.wind.towards.is_keyed();
        let crate::Clock::Runs { minutes, .. } = self.day.clock else { return rate(0.0).map(|v| (v * seconds) as f32) };
        if fixed {
            return rate(0.0).map(|v| (v * seconds) as f32);
        }
        let long = f64::from(minutes) * 60.0;
        let over = |until: f64| {
            let step = until / f64::from(STEPS);
            (0..STEPS)
                .map(|k| rate((f64::from(k) + 0.5) * step))
                .fold([0.0; 2], |s, r| [s[0] + r[0] * step, s[1] + r[1] * step])
        };
        let (days, rest) = ((seconds / long).floor(), seconds.rem_euclid(long));
        let (whole, last) = (over(long), over(rest));
        [0, 1].map(|a| (whole[a] * days + last[a]) as f32)
    }
}

impl Now<'_> {
    /// The colour one sees looking that way.
    pub fn colour(&self, to: Vec3) -> Vec3 {
        self.seen(unit(to), true).whole
    }

    /// The same with what of it is cloud told apart.
    pub(crate) fn parts(&self, to: Vec3) -> Parts {
        self.seen(unit(to), true)
    }

    /// Whether any of it is cloud.
    pub(crate) fn has_clouds(&self) -> bool {
        self.layers.iter().any(|layer| matches!(layer.what, What::Clouds(_)))
    }

    /// The painted layers there is something of that way, the nearest first:
    /// what a click there picks. A small body is taken from a little beside
    /// it. Stars are all round, and are not among them.
    pub fn under(&self, to: Vec3) -> Vec<&str> {
        const BESIDE: f32 = 1.5;
        let to = unit(to);
        let up = angles(to)[1];
        let [turned, side] = self.turn;
        let still = [to[0] * turned + to[1] * side, to[1] * turned - to[0] * side, to[2]];
        let is = |layer: &&Drawn<'_>| match &layer.what {
            What::Stars(_) => false,
            What::Orb(disc, ..) => apart(to, disc.way) <= disc.half.max(BESIDE),
            What::Ring(band, art) => band.at(to, self.sun, art.is_none()).is_some_and(|(_, on)| on > 0.1),
            What::Clouds(cover) => up > 1.0 && cover.at(to).is_some_and(|puff| puff.thick > 0.15),
            What::Far(hills) => up > -1.0 && hills.height(angles(still)[0]) >= up,
        };
        self.layers.iter().rev().filter(is).map(|layer| layer.id).collect()
    }

    /// The same without the sun's disc: the sky a map is lit by beside the
    /// sun.
    pub fn colour_without_sun(&self, to: Vec3) -> Vec3 {
        self.seen(unit(to), false).whole
    }

    /// The colour the air has that way: the sky low over the horizon, with
    /// the light round the sun and the moons, and no layers.
    pub fn haze(&self, to: Vec3) -> Vec3 {
        let [azimuth, _] = angles(to);
        self.air(way(azimuth, 1.0))
    }

    /// Its moons, with the colour of each and how much of its light the map
    /// takes.
    pub(crate) fn moons(&self) -> impl Iterator<Item = (Disc, Vec3, f32)> + '_ {
        let hour = self.hour;
        self.sky.layers.iter().filter(|l| !l.hidden).filter_map(move |l| match &l.kind {
            Kind::Moon(orb) => {
                let colour = scaled(day::at(&l.tint, hour), day::at(&l.strength, hour).max(0.0));
                Some((self.sky.disc(orb, hour), colour, day::at(&orb.lights.ground, hour)))
            }
            _ => None,
        })
    }

    /// The backdrop and the light round the sun and the bodies.
    fn air(&self, to: Vec3) -> Vec3 {
        plus(self.clear(to), self.round(to))
    }

    /// The light round moons and planets, and what moons light of the low
    /// air.
    fn round(&self, to: Vec3) -> Vec3 {
        let [azimuth, up] = angles(to);
        let shown = if self.horizon { smooth(up / 4.0 + 1.0) } else { 1.0 };
        let round = self.halos.iter().fold([0.0; 3], |sum, halo| {
            let out = (apart(to, halo.way) - halo.half).max(0.0) / halo.reach;
            // Bright by the edge, with a long soft end.
            let near = 0.55 * (-7.0 * out).exp() + 0.45 * (-3.0 * out).exp();
            plus(sum, scaled(halo.colour, near * shown))
        });
        self.hazes.iter().fold(round, |sum, moon| {
            // Round the horizon from under it, and thinner the higher.
            let off = apart(way(azimuth, 0.0), way(angles(moon.way)[0], 0.0));
            let low = (-up.max(0.0) / 9.0).exp() * (0.2 + 0.8 * (-off / 45.0).exp());
            plus(sum, scaled(moon.colour, low * shown))
        })
    }

    /// The backdrop and the light round the sun.
    fn clear(&self, to: Vec3) -> Vec3 {
        let up = angles(to)[1];
        let back = match &self.behind {
            Behind::Gradient(rise) => rise.at(up),
            Behind::Picture { picture, turn, times: by } => {
                let (s, c) = turn.to_radians().sin_cos();
                times(picture.sample([to[0] * c + to[1] * s, to[1] * c - to[0] * s, to[2]]), *by)
            }
        };
        if self.glow <= 0.0 {
            return back;
        }
        let off = apart(to, self.sun);
        let near = 0.8 * (-off / 4.0).exp() + 0.2 * (-off / 26.0).exp();
        let shown = if self.horizon { smooth(up / 4.0 + 1.0) } else { 1.0 };
        plus(back, scaled(self.glows, self.glow * near * shown))
    }

    fn seen(&self, to: Vec3, sun: bool) -> Parts {
        let [azimuth, up] = angles(to);
        let (clear, round) = (self.clear(to), self.round(to));
        let air = plus(clear, round);
        // Most of the light round a body is behind it, so its picture keeps
        // its dark places.
        let before = plus(clear, scaled(round, 0.3));
        // What is over ground: a soft line a tenth of a degree high.
        let above = if self.horizon { smooth(up / 0.1 + 0.5) } else { 1.0 };
        // That way before the sky was turned.
        let [turned, side] = self.turn;
        let still = [to[0] * turned + to[1] * side, to[1] * turned - to[0] * side, to[2]];
        let mut c = air;
        if sun && self.disc > 0.0 {
            let on = smooth((self.disc - apart(to, self.sun)) / (self.disc * 0.1) + 0.5) * above;
            c = plus(c, scaled(self.glows, DISC * on));
        }
        let mut seen = Parts { whole: c, clear: c, clouds: 0.0 };
        for layer in &self.layers {
            let tint = layer.colour;
            match &layer.what {
                What::Stars(field) => {
                    let low = if self.horizon { smooth(up / 14.0) } else { 1.0 };
                    seen.add(times(tint, scaled(field.at(still), field.shown * low)));
                }
                What::Orb(disc, art, dark) => {
                    // It is behind the air: its dark side is sky.
                    if let Some((bright, on)) = disc.at(to) {
                        let (paint, cover) = art.map_or(([1.0; 3], 1.0), |a| disc.paint(a, to));
                        let own = match dark {
                            Some(dark) => mix3(*dark, tint, luma(paint).clamp(0.0, 1.0)),
                            None => times(tint, paint),
                        };
                        seen.cover(plus(before, scaled(own, bright)), on * cover * above);
                    }
                }
                What::Ring(band, art) => {
                    if let Some((bright, on)) = band.at(to, self.sun, art.is_none()) {
                        let low = if self.horizon { smooth(up / 12.0) } else { 1.0 };
                        let (paint, cover) = art.map_or(([1.0; 3], 1.0), |a| band.paint(a, to));
                        seen.cover(plus(air, scaled(times(tint, paint), bright)), on * cover * low);
                    }
                }
                What::Clouds(cover) => {
                    if let Some(puff) = cover.at(to) {
                        // Thin cloud before a light glows with it.
                        let on = puff.thick;
                        let glare = |off: f32| (-off / 14.0).exp() * (1.0 - on * 0.7);
                        let sun = mix(0.3, 0.85, cover.lit(&puff, self.sun)) + glare(apart(to, self.sun));
                        let mut light = plus(scaled(self.glows, sun), scaled(self.air(way(azimuth, 40.0)), 0.7));
                        for moon in &self.shines {
                            // A moon lights what is near it, not the whole
                            // sky as the sun does.
                            let off = apart(to, moon.way);
                            let near = 0.2 + 0.8 * (-off / 40.0).exp();
                            let much = mix(0.06, 1.0, cover.lit(&puff, moon.way)) * near + glare(off);
                            light = plus(light, scaled(moon.colour, cover.moonlit * much));
                        }
                        seen.cloud(times(tint, light), on * 0.96 * smooth((up - 0.5) / 9.0));
                    }
                }
                What::Far(hills) => {
                    let on = smooth((hills.height(angles(still)[0]) - up) / 0.12 + 0.5) * smooth(up / 0.1 + 1.0);
                    let light = plus(scaled(self.sunlight, 0.35), self.air(way(azimuth, 50.0)));
                    let own = times(times([0.13, 0.14, 0.12], tint), light);
                    seen.cover(mix3(own, self.air(way(azimuth, 1.0)), hills.haze), on);
                }
            }
        }
        seen
    }
}

impl Field {
    fn new(stars: &Stars, hour: f32, shown: f32) -> Option<Field> {
        if stars.count == 0 || shown <= 0.0 {
            return None;
        }
        // Rows as high as a cell is wide.
        let cell = (4.0 * std::f32::consts::PI / stars.count as f32).sqrt();
        let rows = (std::f32::consts::PI / cell).ceil().max(2.0);
        let row = std::f32::consts::PI / rows;
        let size = (day::at(&stars.size, hour).to_radians() / 2.0).min(row * 0.5);
        Some(Field { seed: stars.seed, row, rows: rows as i32, size, shown })
    }

    fn cells(&self, row: i32) -> i32 {
        let middle = (row as f32 + 0.5) * self.row;
        ((std::f32::consts::TAU * middle.sin() / self.row).round() as i32).max(1)
    }

    /// The light of the stars that way.
    fn at(&self, to: Vec3) -> Vec3 {
        // Down from the zenith, and round.
        let down = to[2].clamp(-1.0, 1.0).acos();
        let round = to[1].atan2(to[0]).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
        let here = (down / self.row) as i32;
        let mut sum = [0.0; 3];
        for row in (here - 1).max(0)..=(here + 1).min(self.rows - 1) {
            let cells = self.cells(row);
            let near = (round * cells as f32) as i32;
            let reach = if cells < 3 { 0..=cells - 1 } else { near - 1..=near + 1 };
            for cell in reach {
                sum = plus(sum, self.star(row, cell.rem_euclid(cells), cells, to));
            }
        }
        sum
    }

    fn star(&self, row: i32, cell: i32, cells: i32, to: Vec3) -> Vec3 {
        let of = |k: i32| part(hash(self.seed, row, cell, k));
        let down = (row as f32 + of(0)) * self.row;
        let round = (cell as f32 + of(1)) / cells as f32 * std::f32::consts::TAU;
        let (sd, cd) = down.sin_cos();
        let (sr, cr) = round.sin_cos();
        let off = apart(to, [sd * cr, sd * sr, cd]).to_radians();
        // Most are faint, and a faint one is small.
        let bright = of(2).powi(4) * 0.96 + 0.04;
        let across = self.size * (0.45 + 0.55 * bright);
        if off >= across {
            return [0.0; 3];
        }
        let warm = of(3);
        let colour = mix3([0.7, 0.82, 1.0], [1.0, 0.86, 0.68], warm * warm);
        scaled(colour, bright * smooth((1.0 - off / across) * 1.6))
    }
}

impl Disc {
    /// How bright it is that way, and how much of what is behind it hides.
    fn at(&self, to: Vec3) -> Option<(f32, f32)> {
        let off = apart(to, self.way);
        if off > self.half + self.soft * 0.5 {
            return None;
        }
        let wide = self.half.to_radians().sin();
        let (x, y) = (dot(to, self.right) / wide, dot(to, self.up) / wide);
        let flat = (x * x + y * y).min(1.0);
        let bright = self.light.map_or(1.0, |light| {
            let out = plus(plus(scaled(self.right, x), scaled(self.up, y)), scaled(self.way, -(1.0 - flat).sqrt()));
            // Rock is as bright at its edge as in its middle.
            dot(unit(out), light).max(0.0).powf(0.6)
        });
        Some((bright, smooth((self.half - off) / self.soft + 0.5)))
    }

    /// The picture on it that way: a square one, its face filling it.
    fn paint(&self, art: &Art, to: Vec3) -> (Vec3, f32) {
        let wide = 2.0 * self.half.to_radians().sin();
        art.sample(0.5 + dot(to, self.right) / wide, 0.5 - dot(to, self.up) / wide)
    }

    /// The share of the side one sees that is lit: 1 for a full moon.
    pub(crate) fn full(&self) -> f32 {
        self.light.map_or(1.0, |light| (1.0 - dot(self.way, light)) / 2.0)
    }
}

impl Band {
    fn new(ring: &Ring, turn: f32) -> Band {
        let along = way(ring.azimuth + turn, 0.0);
        let side = cross([0.0, 0.0, 1.0], along);
        let (s, c) = ring.tilt.to_radians().sin_cos();
        let over = plus(scaled([0.0, 0.0, 1.0], c), scaled(side, s));
        Band { along, over, across: cross(along, over), half: (ring.width.to_radians() / 2.0).tan() }
    }

    /// One stands on its inside, so it is far overhead and near at both
    /// feet: a place on it at `up` degrees along it is `sin(up)` of the way
    /// across the ring. `land` puts land of its own on it.
    fn at(&self, to: Vec3, sun: Vec3, land: bool) -> Option<(f32, f32)> {
        let (a, b, c) = (dot(to, self.along), dot(to, self.over), dot(to, self.across));
        if b <= 1e-4 {
            return None;
        }
        let flat = (a * a + b * b).sqrt();
        let half = self.half * flat / b;
        let off = c.abs() / flat;
        if off > half * 1.02 {
            return None;
        }
        // The way out of the ground there: towards the ring's middle.
        let round = 2.0 * b.atan2(a);
        let out = plus(scaled(self.over, round.cos()), scaled(self.along, -round.sin()));
        let own = || 0.8 + 0.35 * fbm(41, [round * 9.0, c / half.max(1e-4) * flat * 0.8, 0.0], 4);
        let land = if land { own() } else { 1.0 };
        Some(((0.06 + 0.94 * dot(out, sun).max(0.0)) * land, smooth((1.0 - off / half) / 0.06)))
    }

    /// The picture on it that way: a strip whose bottom is the near end,
    /// whose top is the far one, and whose left is the left of one who faces
    /// the near end.
    fn paint(&self, art: &Art, to: Vec3) -> (Vec3, f32) {
        let (a, b, c) = (dot(to, self.along), dot(to, self.over), dot(to, self.across));
        let flat = (a * a + b * b).sqrt();
        let half = (self.half * flat / b).max(1e-4);
        // `across` is to the right as one faces the near end.
        art.sample(0.5 + c / flat / half / 2.0, 1.0 - b.atan2(a) / std::f32::consts::PI)
    }
}

impl Cover {
    fn new(clouds: &Clouds, hour: f32, blown: [f32; 2]) -> Cover {
        let cover = day::at(&clouds.cover, hour).clamp(0.0, 1.0);
        let height = day::at(&clouds.height, hour);
        let (west, north) = clouds.along.to_radians().sin_cos();
        let mut out = Cover {
            seed: clouds.seed,
            height,
            size: clouds.size,
            ragged: clouds.ragged,
            stretch: clouds.stretch,
            along: [north, west],
            wisps: clouds.wisps,
            moonlit: day::at(&clouds.moonlit, hour),
            blown,
            cover,
            from: 0.0,
        };
        // The cover is a share of the sky, so the noise is asked how much
        // of it is over what.
        let mut some: Vec<f32> =
            (0..1024).map(|k| out.noise([(k % 32) as f32 * 3.37, (k / 32) as f32 * 3.37])).collect();
        some.sort_by(f32::total_cmp);
        out.from = some[((1.0 - cover) * 1023.0) as usize];
        out
    }

    /// A place or a way over the ground, as the noise has it: shorter along
    /// the streaks, which draws the cloud out.
    fn drawn_out(&self, p: [f32; 2]) -> [f32; 2] {
        if self.stretch <= 1.0 {
            return p;
        }
        let [n, w] = self.along;
        [(p[0] * n + p[1] * w) / self.stretch, p[1] * n - p[0] * w]
    }

    fn noise(&self, p: [f32; 2]) -> f32 {
        let p = if self.wisps > 0.0 {
            let by = |k: u32| self.wisps * 0.55 * fbm(self.seed.wrapping_add(k), [p[0] * 1.6, p[1] * 1.6, 0.5], 2);
            [p[0] + by(311), p[1] + by(733)]
        } else {
            p
        };
        let large = fbm(self.seed, [p[0], p[1], 0.5], 2);
        large + self.ragged * 0.55 * fbm(self.seed.wrapping_add(77), [p[0] * 4.0, p[1] * 4.0, 0.5], 3)
    }

    fn at(&self, to: Vec3) -> Option<Puff> {
        if to[2] <= 0.0 {
            return None;
        }
        // Flat overhead and bent down far off, so it has an end.
        let far = self.height / (to[2] + 0.06);
        let at = self.drawn_out([0, 1].map(|a| (to[a] * far - self.blown[a]) / self.size));
        let noise = self.noise(at);
        // A torn edge is a soft one.
        let thick = smooth((noise - self.from) / (EDGE * (1.0 + self.wisps)) + 0.5);
        // At either end there is none, or no gap.
        let thick = mix(thick * smooth(self.cover / 0.08), 1.0, smooth((self.cover - 0.92) / 0.08));
        (thick > 0.0).then_some(Puff { at, noise, thick })
    }

    /// How much of a light that way it catches, 0 to 1.
    fn lit(&self, puff: &Puff, light: Vec3) -> f32 {
        // Less cloud towards the light: this side of it is in it.
        let by = self.drawn_out([light[0] * 0.18, light[1] * 0.18]);
        let towards = self.noise([puff.at[0] + by[0], puff.at[1] + by[1]]);
        (0.6 + (puff.noise - towards) * 1.4 - puff.thick * 0.25).clamp(0.0, 1.0)
    }
}

impl Hills {
    fn new(far: &Far, hour: f32) -> Hills {
        Hills {
            seed: far.seed,
            high: day::at(&far.high, hour),
            round: 360.0 / far.wide / std::f32::consts::TAU,
            haze: day::at(&far.haze, hour),
        }
    }

    /// How far up they stand at an azimuth, in degrees.
    fn height(&self, azimuth: f32) -> f32 {
        let (s, c) = azimuth.to_radians().sin_cos();
        let n = fbm(self.seed, [c * self.round, s * self.round, 0.5], 5);
        self.high * (0.55 + 0.9 * n).clamp(0.05, 1.0)
    }
}
