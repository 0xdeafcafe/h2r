//! A level's weather as the renderer draws it
//! (docs/engine/native-render/post/weather.md): from its sky document
//! ([`LevelAir`]), or, for a level that has none, from its own `weat` tag
//! ([`of_tag`]).
use std::sync::Arc;

use content::air_doc::{self, AirDoc, Area, at};
use native_render::falling::{Cover, Fall, Haze, Kind, Level, Roofs, Weather, Wind};
use native_render::lightning::Storm;
use native_render::mist::Lamp;
use native_render::world::{Owner, World};
/// The bytes of a `weat` tag's root and of one of its sheets.
pub use weather_plates::{ELEMENT, ROOT};

/// The roofs of a built level: the highest of its opaque triangles over each
/// place. Things that move and what is seen through are none.
pub fn roofs_of(world: &World) -> Option<Roofs> {
    roofs(world, |_| true)
}

/// The roofs for a level's own snow or ash, which the wind takes in under an
/// overhang: the walls of a room it falls in (`falls_in`, by the room's
/// index) are no roof, however far over it they lean. The rooms it stays out
/// of and the pieces placed in the level are.
pub fn drift_roofs_of(world: &World, falls_in: &[bool]) -> Option<Roofs> {
    roofs(world, |owner| match owner {
        Owner::Cluster(n) => !falls_in.get(n as usize).copied().unwrap_or(false),
        Owner::Instance(_) => true,
    })
}

fn roofs(world: &World, is_roof: impl Fn(Owner) -> bool + Clone) -> Option<Roofs> {
    let draws = world.draws.iter().filter(move |d| is_roof(d.owner)).filter_map(|d| {
        let start = d.first_index as usize;
        world.indices.get(start..start.checked_add(d.index_count as usize)?)
    });
    let corner = |i: &u32| world.vertices.get(*i as usize).map(|v| v.position);
    let triangles = draws.flat_map(|run| run.chunks_exact(3));
    Roofs::new(triangles.filter_map(move |t| Some([corner(&t[0])?, corner(&t[1])?, corner(&t[2])?])))
}

/// The weather of a sky document over its level.
#[derive(Clone, Debug, Default)]
pub struct LevelAir {
    doc: AirDoc,
    covers: Vec<Cover>,
    /// The level's own roofs, and those with the document's dry places.
    level: Option<Arc<Roofs>>,
    roofs: Option<Arc<Roofs>>,
}

/// What is heard of a weather, for whoever plays it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard {
    /// The sound the document names.
    pub named: Option<String>,
    /// How much rain falls, 0 to 1.
    pub rain: f32,
    /// How fast the wind blows, in world units a second.
    pub wind: f32,
    /// Its storm, when it thunders.
    pub thunder: Option<Storm>,
}

fn fall(of: &air_doc::Fall, hour: f32) -> Fall {
    Fall { amount: at(&of.amount, hour).clamp(0.0, 1.0), speed: at(&of.speed, hour), size: of.size, taken: of.taken.clamp(0.0, 1.0) }
}

impl LevelAir {
    /// Of the text of a document.
    pub fn read(text: &[u8]) -> Result<Self, String> {
        AirDoc::parse(text).map(Self::of)
    }

    pub fn of(doc: AirDoc) -> Self {
        let covers = doc.weather.dry.iter().map(|d| Cover { outline: d.shape.corners(), ceiling: d.ceiling }).collect();
        let mut out = Self { doc, covers, level: None, roofs: None };
        out.cover();
        out
    }

    pub fn doc(&self) -> &AirDoc {
        &self.doc
    }

    fn cover(&mut self) {
        self.roofs = match (&self.level, self.covers.is_empty()) {
            (level, true) => level.clone(),
            (level, false) => Roofs::with(level.as_deref(), &self.covers).map(Arc::new),
        };
    }

    /// It over a level with `roofs`. They are worked out again only for
    /// others than it had.
    pub fn over(&mut self, roofs: Option<Arc<Roofs>>) {
        let same = match (&self.level, &roofs) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.level = roofs;
            self.cover();
        }
    }

    pub fn weather(&self, hour: f32) -> Weather {
        let weather = &self.doc.weather;
        let (s, c) = at(&self.doc.wind.towards, hour).to_radians().sin_cos();
        let speed = at(&self.doc.wind.speed, hour).max(0.0);
        let haze = self.doc.fog.iter().find(|f| !f.hidden && f.area == Area::Everywhere);
        let storm = self.storm(hour);
        Weather {
            rain: fall(&weather.rain, hour),
            snow: fall(&weather.snow, hour),
            ash: fall(&weather.ash, hour),
            wind: Wind { blows: [c * speed, s * speed], gusts: at(&self.doc.wind.gusts, hour).clamp(0.0, 1.0) },
            tint: weather.tint.as_ref().map(|t| at(t, hour)),
            storm: storm.usable().then_some(storm),
            haze: haze.map_or(Haze::default(), |f| Haze {
                starts: at(&f.starts, hour),
                full: at(&f.full, hour),
                thickest: at(&f.thickest, hour).clamp(0.0, 1.0),
            }),
        }
    }

    fn storm(&self, hour: f32) -> Storm {
        let l = &self.doc.weather.lightning;
        Storm { often: at(&l.often, hour), strength: at(&l.strength, hour), near: l.near, far: l.far, seed: l.seed }
    }

    /// What the renderer draws of it at an hour, lit by `lamps`.
    pub fn at(&self, hour: f32, lamps: impl IntoIterator<Item = Lamp>) -> Level {
        Level::new(self.weather(hour), self.roofs.clone(), lamps)
    }

    pub fn heard(&self, hour: f32) -> Heard {
        let weather = &self.doc.weather;
        let storm = self.storm(hour);
        Heard {
            named: weather.sound.clone(),
            rain: at(&weather.rain.amount, hour).clamp(0.0, 1.0),
            wind: at(&self.doc.wind.speed, hour).max(0.0),
            thunder: (weather.lightning.thunder && storm.usable()).then_some(storm),
        }
    }
}

/// What a level's own weather is, by the words in the last part of its tag's
/// name, and how heavy. `None` for one that is none of these (an underwater
/// haze, a gas mine's clouds): it stays the original's.
pub fn kind_of(tag: &str) -> Option<(Kind, f32)> {
    let name = tag.rsplit(['\\', '/']).next().unwrap_or(tag).to_ascii_lowercase();
    let has = |words: &[&str]| name.split(|c: char| !c.is_ascii_alphabetic()).any(|w| words.contains(&w));
    let kind = if has(&["rain", "monsoon", "drizzle"]) {
        Kind::Rain
    } else if has(&["snow", "snowfall", "blizzard"]) {
        Kind::Snow
    } else if has(&["ash", "ashes", "ember", "embers", "soot", "spores", "debris"]) {
        Kind::Ash
    } else {
        return None;
    };
    // The shares Studio counts the disc's own tags by (`level_weather::TAGS`).
    let amount = if has(&["monsoon", "blizzard"]) {
        1.0
    } else if has(&["heavy"]) {
        if kind == Kind::Snow { 1.0 } else { 0.65 }
    } else if has(&["light", "drizzle", "misty"]) {
        if kind == Kind::Snow { 0.4 } else { 0.3 }
    } else {
        0.5
    };
    Some((kind, amount))
}

/// Bytes of one of a weather tag's particle systems, and where it says what it
/// is made of (snow 1, rain 2, rain splash 3, debris 6).
pub const PARTICLES: usize = 0x8c;
const PARTICLE_KIND: usize = 0x6c;

/// What falls by a weather tag's own particle systems: the first that is of a
/// kind that is drawn. For a tag whose name does not say (Lockout's is called
/// `lockout`).
fn made_of(particles: &[u8]) -> Option<(Kind, f32)> {
    let kinds = particles.chunks_exact(PARTICLES).map(|p| u16::from_le_bytes([p[PARTICLE_KIND], p[PARTICLE_KIND + 1]]));
    let kind = kinds.into_iter().find_map(|k| match k {
        1 => Some(Kind::Snow),
        2 | 3 => Some(Kind::Rain),
        6 => Some(Kind::Ash),
        _ => None,
    })?;
    Some((kind, 0.5))
}

/// The weather of a level's own tag `name`, whose root, sheets and particle
/// systems are `root`, `sheets` and `particles`: its kind and how heavy it is
/// by its name, or by what its particles are when the name does not say, how
/// fast it falls and the wind by its numbers. `None` for a kind that is not
/// drawn, or bytes cut short.
pub fn of_tag(name: &str, root: &[u8], sheets: &[u8], particles: &[u8]) -> Option<Weather> {
    let (kind, amount) = kind_of(name).or_else(|| made_of(particles))?;
    let tag = weather_plates::Tag::read(root, sheets)?;
    let usual = AirDoc::default().weather;
    let normal = match kind {
        Kind::Rain => fall(&usual.rain, 0.0),
        Kind::Snow => fall(&usual.snow, 0.0),
        Kind::Ash => fall(&usual.ash, 0.0),
    };
    // Its nearest layer comes down the fastest. It is held near a real drop's
    // or flake's speed: a sheet's picture is larger than what it shows.
    let fastest = tag.plates.iter().flat_map(|p| p.speed).map(|v| -v[2]).filter(|v| v.is_finite()).fold(0.0f32, f32::max);
    let speed = if fastest > 0.0 { fastest.clamp(0.5 * normal.speed, 2.0 * normal.speed) } else { normal.speed };
    let one = Fall { amount, speed, ..normal };
    let air = &tag.air;
    let blows = (0.5 * (air.least + air.most)).clamp(0.0, 4.0);
    let wind = [air.wind[0] * blows, air.wind[1] * blows].map(|v| if v.is_finite() { v } else { 0.0 });
    let gusts = if air.most > 0.0 && air.gust_most.is_finite() { (air.gust_most / air.most).clamp(0.1, 1.0) } else { 0.3 };
    let mut out = Weather { wind: Wind { blows: wind, gusts }, ..Weather::default() };
    match kind {
        Kind::Rain => out.rain = one,
        Kind::Snow => out.snow = one,
        Kind::Ash => out.ash = one,
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> AirDoc {
        AirDoc::parse(
            br#"{
                "weather": {
                    "rain": { "amount": { "keys": [{ "at": 6.0, "value": 0.0 }, { "at": 12.0, "value": 1.0 }] }, "speed": 3.0, "size": 0.12, "taken": 0.35 },
                    "dry": [{ "shape": { "rectangle": { "at": [0.0, 0.0], "size": [10.0, 10.0] } }, "floor": 0.0, "ceiling": 4.0 }],
                    "lightning": { "often": 6.0, "seed": 9 },
                    "sound": "sound\\storm"
                },
                "wind": { "towards": 90.0, "speed": 2.0, "gusts": 0.5 },
                "fog": [{ "area": "everywhere", "starts": 10.0, "full": 200.0, "thickest": 0.7 }]
            }"#,
        )
        .unwrap()
    }

    #[test]
    fn a_document_s_numbers_go_over_at_their_hour() {
        let air = LevelAir::of(doc());
        let noon = air.weather(12.0);
        assert_eq!((noon.rain.amount, air.weather(6.0).rain.amount), (1.0, 0.0));
        assert_eq!((noon.rain.speed, noon.rain.size, noon.rain.taken), (3.0, 0.12, 0.35));
        assert!(noon.wind.blows[0].abs() < 1e-5 && (noon.wind.blows[1] - 2.0).abs() < 1e-5, "towards 90 degrees is y");
        assert_eq!(noon.haze, Haze { starts: 10.0, full: 200.0, thickest: 0.7 });
        assert_eq!(noon.storm.map(|s| (s.often, s.seed)), Some((6.0, 9)));
        let heard = air.heard(12.0);
        assert_eq!((heard.named.as_deref(), heard.rain, heard.wind), (Some(r"sound\storm"), 1.0, 2.0));
        assert_eq!(heard.thunder, noon.storm);
        let nothing = LevelAir::of(AirDoc::default());
        assert!(!nothing.weather(12.0).draws() && nothing.heard(12.0).thunder.is_none());
    }

    #[test]
    fn a_dry_place_is_kept_dry_with_and_without_the_level_s_roofs() {
        let mut air = LevelAir::of(doc());
        let open = |air: &LevelAir, at| air.at(12.0, []).roofs.is_none_or(|r| r.open(at));
        assert!(!open(&air, [0.0, 0.0, 1.0]) && open(&air, [0.0, 0.0, 5.0]) && open(&air, [20.0, 0.0, 1.0]));
        let floor = |half: f32, z: f32| [[[-half, -half, z], [half, -half, z], [half, half, z]], [[-half, -half, z], [half, half, z], [-half, half, z]]];
        let level = Arc::new(Roofs::new(floor(50.0, 0.0).into_iter()).unwrap());
        air.over(Some(level.clone()));
        assert!(!open(&air, [0.0, 0.0, 1.0]) && open(&air, [20.0, 0.0, 1.0]));
        let held = air.at(12.0, []).roofs.unwrap();
        air.over(Some(level));
        assert!(Arc::ptr_eq(&held, &air.at(13.0, []).roofs.unwrap()), "the same roofs are the same memory");
    }

    #[test]
    fn a_level_s_own_weather_is_known_by_its_name() {
        assert_eq!(kind_of(r"scenarios\example\light_rain_w"), Some((Kind::Rain, 0.3)));
        assert_eq!(kind_of(r"scenarios\example\big_rain_monsoon"), Some((Kind::Rain, 1.0)));
        assert_eq!(kind_of(r"scenarios\example\snow_heavy"), Some((Kind::Snow, 1.0)));
        assert_eq!(kind_of(r"scenarios\example\marsh_spores"), Some((Kind::Ash, 0.5)));
        assert_eq!(kind_of(r"scenarios\rain\underwater"), None, "only the last part says it");
    }

    #[test]
    fn a_tag_s_wind_and_speed_go_over_and_a_cut_one_is_refused() {
        let mut root = vec![0u8; weather_plates::ROOT];
        let mut put = |at: usize, v: f32| root[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(0x18, 1.0);
        put(0x24, 1.0);
        put(0x28, 2.0);
        put(0x54, 1.0);
        let mut sheet = vec![0u8; weather_plates::ELEMENT];
        sheet[0x2c..0x30].copy_from_slice(&(-4.0f32).to_le_bytes());
        let weather = of_tag("light_rain", &root, &sheet, &[]).unwrap();
        assert_eq!((weather.rain.amount, weather.rain.speed), (0.3, 4.0));
        assert_eq!((weather.wind.blows, weather.wind.gusts), ([0.0, 1.5], 0.5));
        assert_eq!((weather.snow.amount, weather.ash.amount), (0.0, 0.0));
        assert!(of_tag("light_rain", &root[..8], &sheet, &[]).is_none());
        assert!(of_tag("underwater", &root, &sheet, &[]).is_none());
        // A name that says nothing: the tag's particles do. Bubbles (7) are
        // not drawn, and the name goes first.
        let mut system = vec![0u8; PARTICLES];
        system[PARTICLE_KIND] = 7;
        assert!(of_tag("underwater", &root, &sheet, &system).is_none());
        system[PARTICLE_KIND] = 1;
        let snow = of_tag("lockout", &root, &sheet, &system).unwrap();
        assert_eq!((snow.snow.amount, snow.rain.amount), (0.5, 0.0));
        assert_eq!(of_tag("light_rain", &root, &sheet, &system).unwrap().snow.amount, 0.0);
    }

    /// Lockout's whole playing area is one room under a cliff that leans over
    /// it, and it snows there.
    #[test]
    fn a_level_s_own_snow_falls_under_the_overhang_of_a_room_it_snows_in() {
        use native_render::world::{Aabb, WorldDraw, WorldVertex};
        let floor = |z: f32| [[0.0, 0.0, z], [8.0, 0.0, z], [0.0, 8.0, z]];
        let mut world = World::default();
        for (n, (owner, z)) in [(Owner::Cluster(0), 40.0), (Owner::Cluster(1), 6.0), (Owner::Instance(0), 3.0)].into_iter().enumerate() {
            world.vertices.extend(floor(z).map(|position| WorldVertex { position, ..Default::default() }));
            world.indices.extend((0..3).map(|i| (3 * n + i) as u32));
            world.draws.push(WorldDraw {
                owner,
                part: 0,
                material: 0,
                lightmap: None,
                first_index: 3 * n as u32,
                index_count: 3,
                bounds: Aabb { min: [0.0; 3], max: [8.0; 3] },
                batch: 0,
                inputs: 0,
            });
        }
        let highest = |roofs: Option<Roofs>| roofs.map(|r| r.heights.iter().copied().fold(f32::MIN, f32::max));
        assert_eq!(highest(roofs_of(&world)), Some(40.0));
        assert_eq!(highest(drift_roofs_of(&world, &[true, false])), Some(6.0), "a dry room is a roof");
        assert_eq!(highest(drift_roofs_of(&world, &[true, true])), Some(3.0), "and so is what is placed");
        assert_eq!(highest(drift_roofs_of(&world, &[])), Some(40.0));
    }
}
