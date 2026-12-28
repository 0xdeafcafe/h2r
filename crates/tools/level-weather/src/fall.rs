//! Which of the disc's `weat` tags a document's rain, snow or ash becomes, and
//! the tag's numbers scaled by the document's.
//!
//! A tag has three parts that matter: drops or flakes round the eye
//! (`particle_system`), up to three sheets of them further off
//! (`background_plates`), and the wind both go with. A document whose speed,
//! size and wind are the ones it starts with ([`sky_edit::Weather::default`])
//! gets them as the disc has them; any other scales them by as much as it is
//! over that.

use sky_edit::{Sky, Weather, day, way};

/// What falls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Rain,
    Snow,
    Ash,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Rain => "rain",
            Kind::Snow => "snow",
            Kind::Ash => "ash",
        }
    }
}

/// A weather tag of the disc.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tag {
    pub kind: Kind,
    /// A map that has it.
    pub map: &'static str,
    pub path: &'static str,
    /// How heavy it is, 0 to 1, as a document counts.
    pub amount: f32,
}

/// The tags a document can become, the lightest first. The disc has no ash:
/// what is nearest are the specks a wind blows round the gas mine, with mist
/// between them. They take the ash's colour, as all of these do.
pub const TAGS: [Tag; 6] = [
    Tag { kind: Kind::Rain, map: "warlock", path: r"scenarios\multi\halo\warlock\light_rain_w", amount: 0.3 },
    Tag { kind: Kind::Rain, map: "08a_deltacliffs", path: r"scenarios\solo\08a_deltacliffs\dcr_rain_heavy", amount: 0.65 },
    Tag { kind: Kind::Rain, map: "08b_deltacontrol", path: r"scenarios\solo\08a_deltacliffs\dcr_rain_monsoon", amount: 1.0 },
    Tag { kind: Kind::Snow, map: "06a_sentinelwalls", path: r"scenarios\solo\06a_sentinelwalls\snow_light", amount: 0.4 },
    Tag { kind: Kind::Snow, map: "06a_sentinelwalls", path: r"scenarios\solo\06a_sentinelwalls\snow_heavy", amount: 1.0 },
    Tag { kind: Kind::Ash, map: "04a_gasgiant", path: r"scenarios\skies\solo\alphagasgiant\weather\alphagas", amount: 0.7 },
];

/// Fields of a `weat` tag's root.
mod root {
    pub const SIZE: usize = 0xb0;
    pub const WIND: usize = 0x14;
    pub const LEAST: usize = 0x24;
    pub const MOST: usize = 0x28;
    pub const GUST: usize = 0x54;
}

/// `weat`: where its particle systems and its plates are.
pub const PARTICLES: u32 = 0x0;
pub const PLATES: u32 = 0x8;

/// Fields of one particle system.
mod drops {
    pub const SIZE: usize = 0x8c;
    pub const FASTEST: usize = 0x18;
    pub const SIZES: [usize; 2] = [0x24, 0x28];
    pub const VELOCITY: usize = 0x30;
    pub const OPACITY: [usize; 2] = [0x70, 0x74];
    pub const STREAK: usize = 0x78;
}

/// Fields of one element of the plates. Each has three of everything.
mod plates {
    pub const SIZE: usize = 0x3a8;
    pub const SPEED: usize = 0x24;
    pub const SCALE: usize = 0x48;
    pub const OPACITY: usize = 0x88;
    pub const TINT: usize = 0x98;
}

/// How far a number of the disc's is scaled either way.
const RANGE: [f32; 2] = [0.1, 8.0];
/// The least light rain is seen by, so it does not go out at night.
const DARKEST: f32 = 0.08;

/// Rain, snow or ash of a document at its hour: a tag of the disc's and what its
/// numbers are multiplied by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Falling {
    pub tag: Tag,
    /// How heavy, 0 to 1.
    pub amount: f32,
    /// How seen it is, how fast it falls and how large it is, of the tag's.
    pub opacity: f32,
    pub speed: f32,
    pub size: f32,
    /// The colour it is lit, 1 where nothing of the tag's own is taken away.
    pub tint: [f32; 3],
    /// The way the wind blows, a unit vector over the ground.
    pub wind: [f32; 3],
    /// The wind's strength and its gusts', of the tag's.
    pub blows: f32,
    pub gusts: f32,
    /// How even it is: the least it blows, of the most.
    pub even: f32,
}

/// What falls of a document at `hour`, how heavy each is, the heaviest first.
/// Of two that are alike rain goes before snow, and snow before ash.
pub fn amounts(sky: &Sky, hour: f32) -> Vec<(Kind, f32)> {
    let Weather { rain, snow, ash, .. } = &sky.weather;
    let all = [(Kind::Rain, rain), (Kind::Snow, snow), (Kind::Ash, ash)];
    let all = all.map(|(kind, fall)| (kind, day::at(&fall.amount, hour).clamp(0.0, 1.0)));
    let mut out: Vec<_> = all.into_iter().filter(|(_, amount)| *amount > 0.0).collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    out
}

/// What falls of a document at `hour` in Halo 2's own terms, and what of it a
/// level cannot have. A level's cluster has one weather, so of two together
/// the heavier falls. `light` is the colour the sky gives what hangs in the air,
/// as the game's bytes have it, for a document with no tint of its own.
pub fn falling(sky: &Sky, hour: f32, light: [f32; 3]) -> (Option<Falling>, Option<String>) {
    let weather = &sky.weather;
    let normal = Weather::default();
    let all = amounts(sky, hour);
    let Some(&(kind, amount)) = all.first() else { return (None, None) };
    let lighter: Vec<&str> = all[1..].iter().map(|(kind, _)| kind.word()).collect();
    let note = (!lighter.is_empty()).then(|| {
        let verb = if lighter.len() == 1 { "is" } else { "are" };
        let (heavier, lighter) = (kind.word(), lighter.join(" and the "));
        format!("Halo 2's own weather is one kind at a time: the {heavier} falls and the {lighter} {verb} left out of it")
    });
    let (fall, usual) = match kind {
        Kind::Rain => (&weather.rain, &normal.rain),
        Kind::Snow => (&weather.snow, &normal.snow),
        Kind::Ash => (&weather.ash, &normal.ash),
    };
    let tag = nearest(kind, amount);
    let of = |now: f32, usual: f32| if usual > 0.0 { (now / usual).clamp(RANGE[0], RANGE[1]) } else { 1.0 };
    let still = |now: f32, usual: f32| if usual > 0.0 { (now / usual).clamp(0.0, RANGE[1]) } else { 0.0 };
    let usual_wind = sky_edit::Wind::default();
    let gusts = day::at(&sky.wind.gusts, hour).clamp(0.0, 1.0);
    let blows = still(day::at(&sky.wind.speed, hour) * fall.taken, day::at(&usual_wind.speed, hour) * usual.taken);
    let light = match &weather.tint {
        Some(tint) => day::at(tint, hour).map(|v| v.max(0.0).powf(1.0 / 2.2)),
        None => light.map(|v| v.max(DARKEST)),
    };
    let falling = Falling {
        tag,
        amount,
        opacity: (amount / tag.amount).clamp(RANGE[0], 2.0),
        speed: of(day::at(&fall.speed, hour), day::at(&usual.speed, hour)),
        size: of(fall.size, usual.size),
        tint: light.map(|v| v.min(1.0)),
        wind: way(day::at(&sky.wind.towards, hour), 0.0),
        blows,
        gusts: blows * still(gusts, day::at(&usual_wind.gusts, hour)),
        even: 1.0 - gusts,
    };
    (Some(falling), note)
}

/// The tag of `kind` nearest to so heavy.
fn nearest(kind: Kind, amount: f32) -> Tag {
    let of_kind = TAGS.iter().filter(|t| t.kind == kind);
    let apart = |t: &&Tag| (t.amount - amount).abs();
    *of_kind.min_by(|a, b| apart(a).total_cmp(&apart(b))).expect("the disc has some of each kind")
}

fn float(bytes: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
}

fn put(bytes: &mut [u8], at: usize, v: f32) {
    bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn scale(disc: &[u8], to: &mut [u8], at: usize, by: f32, within: [f32; 2]) {
    let v = float(disc, at) * by;
    put(to, at, v.clamp(within[0], within[1]));
}

const ANY: [f32; 2] = [f32::MIN, f32::MAX];
const PART: [f32; 2] = [0.0, 1.0];

impl Falling {
    /// Writes the wind of the tag's root: that of `disc`, the same part as
    /// the disc has it, scaled. `false` when either is cut short.
    pub fn blow(&self, disc: &[u8], tag: &mut [u8]) -> bool {
        let (Some(disc), Some(tag)) = (disc.get(..root::SIZE), tag.get_mut(..root::SIZE)) else { return false };
        for (i, v) in self.wind.into_iter().enumerate() {
            put(tag, root::WIND + 4 * i, v);
        }
        scale(disc, tag, root::MOST, self.blows, ANY);
        put(tag, root::LEAST, float(tag, root::MOST) * self.even);
        scale(disc, tag, root::GUST, self.gusts, ANY);
        true
    }

    /// The same of the particle systems, one after another.
    pub fn drops(&self, disc: &[u8], systems: &mut [u8]) -> bool {
        for (disc, one) in disc.chunks_exact(drops::SIZE).zip(systems.chunks_exact_mut(drops::SIZE)) {
            scale(disc, one, drops::FASTEST, self.speed, ANY);
            for axis in 0..3 {
                scale(disc, one, drops::VELOCITY + 4 * axis, self.speed, ANY);
            }
            for at in drops::SIZES {
                scale(disc, one, at, self.size, ANY);
            }
            if self.tag.kind == Kind::Rain {
                scale(disc, one, drops::STREAK, self.size, ANY);
            }
            for at in drops::OPACITY {
                scale(disc, one, at, self.opacity, PART);
            }
        }
        disc.len() == systems.len() && systems.len().is_multiple_of(drops::SIZE)
    }

    /// The same of the plates, one element after another.
    pub fn plates(&self, disc: &[u8], elements: &mut [u8]) -> bool {
        for (disc, one) in disc.chunks_exact(plates::SIZE).zip(elements.chunks_exact_mut(plates::SIZE)) {
            for layer in 0..3 {
                for axis in 0..3 {
                    scale(disc, one, plates::SPEED + 12 * layer + 4 * axis, self.speed, ANY);
                    scale(disc, one, plates::TINT + 12 * layer + 4 * axis, self.tint[axis], PART);
                }
                // The more often a picture repeats, the smaller it is.
                scale(disc, one, plates::SCALE + 4 * layer, 1.0 / self.size, ANY);
                scale(disc, one, plates::OPACITY + 4 * layer, self.opacity, PART);
            }
        }
        disc.len() == elements.len() && elements.len().is_multiple_of(plates::SIZE)
    }
}

#[cfg(test)]
#[path = "fall_tests.rs"]
mod tests;
