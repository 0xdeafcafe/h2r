//! The fog document (docs/tools/scenario-edit/fog-document.md): a level's own
//! air, the one mist that lies over it up to a height, and mist that stands
//! somewhere on it, in a package. A `fog` item names one,
//! `levels/<map>.fog.toml`.
//!
//! ```toml
//! version = 1
//! map = "example"
//! scenario = 'scnr:scenarios\test\example'
//!
//! [air.near]
//! colour = [0.35, 0.24, 0.22]
//! starts = 12.0
//! full = 190.0
//! thickest = 0.8
//!
//! [mist]
//! height = 1.5
//! # amount, and other numbers of a mist, may have keys over the day:
//! # amount = { keys = [{ at = 5.0, value = 1.0 }, { at = 11.0, value = 0.0 }] }
//! colour = [0.4, 0.58, 0.29]
//! thickest = 0.85
//! sight = 9.0
//! deep = 2.0
//!
//! [mist.sheets]
//! like = 'fpch:scenarios\test\example\drift'
//! amount = 0.4
//! far = 20.0
//! speed = 0.5
//!
//! [mist.body]
//! glow = 0.6
//! shafts = true
//! patches = { torn = 0.3, size = 9.0 }
//! drift = { towards = 20.0, speed = 0.25 }
//!
//! [[place]]
//! id = "mist-1"
//! floor = -1.0
//! ceiling = 3.0
//! # and the rest of a `Place`
//! ```
//!
//! | Part | Retail | Evolve |
//! |---|---|---|
//! | `air.near`, `air.beyond` | the skies' `fog_a` and `fog_b` | the same |
//! | `air.shafts` | | the volume |
//! | `mist` | a `fog ` tag on a plane of the structures | the volume |
//! | `mist.sheets` | a `fpch` tag | |
//! | `mist.body`, `place` | | the volume |
//!
//! The build writes the middle column in the map's tags. A renderer draws the
//! volume from the document, by [`Volumes`].
use keys::{Held, colour, out_of_range, round};
use serde::{Deserialize, Serialize};

mod clip;
mod floors;
mod hollow;
mod keys;
mod level;
mod made;
pub mod place;
mod shaping;
mod volumes;

pub use clip::Clip;
pub use floors::{Floors, lowest};
pub use keys::by_hours;
pub use level::{LevelMist, MistNow};
pub use made::MADE_FILE;
pub use place::{Body, Dab, Drift, Frame, Number, Patches, Place, Plan, Shape, Under};
pub use volumes::{FogVolume, Over, Volumes, linear, thick_among};

/// The version this build writes, and the newest it reads.
pub const VERSION: u32 = 1;
/// What a fog document's file name ends in.
pub const SUFFIX: &str = ".fog.toml";
/// How the tag drifting sheets are like starts.
pub const DRIFTS: &str = "fpch:";
/// The last part of the path of the `fog ` tag a build writes [`LevelMist`]
/// in, beside the scenario. Its palette entry has this name too. A level's
/// own fog has another.
pub const MIST_TAG: &str = "level_mist";

/// Where a package keeps the document of `map`.
pub fn file(map: &str) -> String {
    format!("levels/{}{SUFFIX}", map.to_ascii_lowercase())
}

/// Fog by distance: none up to `starts`, `thickest` from `full` on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AirFog {
    /// As a screen shows it, 0 to 1: the game has no fog brighter than
    /// white.
    pub colour: [f32; 3],
    /// World units.
    pub starts: f32,
    pub full: f32,
    /// How much it hides, 0 to 1.
    pub thickest: f32,
}

/// The fog of the air, in place of the two the level's sky has. With neither
/// the air is clear.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelAir {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near: Option<AirFog>,
    /// A second one, which lies over the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beyond: Option<AirFog>,
    /// Light and shadow show as shafts in it, where a fog volume is drawn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shafts: bool,
    /// How much of the light that falls on it both give back, of what their
    /// colours do: 0 to 1.
    #[serde(default = "all_of_it", skip_serializing_if = "is_all_of_it")]
    pub takes: f32,
}

fn all_of_it() -> f32 {
    1.0
}

#[allow(clippy::trivially_copy_pass_by_ref)] // As serde asks for it.
fn is_all_of_it(takes: &f32) -> bool {
    *takes == 1.0
}

impl Default for LevelAir {
    fn default() -> Self {
        Self { near: None, beyond: None, shafts: false, takes: all_of_it() }
    }
}

impl LevelAir {
    /// Its two fogs as they are seen, and as the game has them: their colours
    /// in the light they take.
    #[must_use]
    pub fn lit(&self) -> [Option<AirFog>; 2] {
        // A colour is as a screen shows it, which is by this power of light.
        let by = self.takes.clamp(0.0, 1.0).powf(1.0 / 2.2);
        let one = |fog: AirFog| if self.takes == 1.0 { fog } else { AirFog { colour: fog.colour.map(|c| c * by), ..fog } };
        [self.near.clone().map(one), self.beyond.clone().map(one)]
    }
}

fn is_plain(body: &Body) -> bool {
    *body == Body::default()
}

/// Torn sheets that drift by an eye in the mist.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DriftSheets {
    /// The map's own drifting fog they have the look of, `fpch:<tag path>`.
    pub like: String,
    /// How much they hide, 0 to 1.
    pub amount: f32,
    /// How far off they are whole, in world units.
    pub far: f32,
    /// How fast they go, in world units a second.
    pub speed: f32,
}

/// A level's own fog. What is `None` is as the level has it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelFog {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub air: Option<LevelAir>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mist: Option<LevelMist>,
    /// Mist that stands somewhere, in the order a list shows it.
    #[serde(default, rename = "place", skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<Place>,
}

impl AirFog {
    fn held(&self) -> Vec<Held> {
        let mut out = colour(self.colour).to_vec();
        out.extend([
            ("starts", self.starts, 0.0, 1e5),
            ("full", self.full, 0.01, 1e5),
            ("thickest", self.thickest, 0.0, 1.0),
        ]);
        out
    }

    fn numbers(&mut self) -> Vec<&mut f32> {
        let mut out: Vec<&mut f32> = self.colour.iter_mut().collect();
        out.extend([&mut self.starts, &mut self.full, &mut self.thickest]);
        out
    }
}

impl LevelFog {
    /// The level's fog is all its own.
    pub fn is_empty(&self) -> bool {
        self.air.is_none() && self.mist.is_none() && self.places.is_empty()
    }

    /// Some of its mist goes with the wind.
    pub fn takes_wind(&self) -> bool {
        let mut bodies = self.mist.iter().map(|m| &m.body).chain(self.places.iter().map(|p| &p.body));
        bodies.any(|body| body.drift.wind.is_some())
    }

    /// What goes with the wind goes as one does that blows `towards`, in
    /// degrees, at `speed` world units a second.
    pub fn blow(&mut self, towards: f32, speed: f32) {
        let bodies = self.mist.iter_mut().map(|m| &mut m.body).chain(self.places.iter_mut().map(|p| &mut p.body));
        for body in bodies {
            body.drift = body.drift.in_wind(towards, speed);
        }
    }

    /// It as the file keeps it: every number to a thousandth.
    #[must_use]
    pub fn rounded(mut self) -> Self {
        let air = self
            .air
            .iter_mut()
            .flat_map(|a| [&mut a.near, &mut a.beyond]);
        air.flatten().flat_map(AirFog::numbers).for_each(round);
        self.air.iter_mut().for_each(|a| round(&mut a.takes));
        self.mist.iter_mut().for_each(LevelMist::round);
        self.places.iter_mut().for_each(Place::round);
        self
    }

    /// Why it cannot be built, in words for the author.
    pub fn problem(&self) -> Option<String> {
        let air = self
            .air
            .iter()
            .flat_map(|a| [(&a.near, "fog"), (&a.beyond, "fog further off")]);
        let mut parts: Vec<(&str, Vec<Held>)> = air
            .filter_map(|(fog, name)| Some((name, fog.as_ref()?.held())))
            .collect();
        parts.extend(self.air.iter().map(|a| ("air", vec![("light it takes", a.takes, 0.0, 1.0)])));
        parts.extend(self.mist.iter().map(|m| ("mist", m.held())));
        for (part, held) in parts {
            if let Some((what, v, lo, hi)) = out_of_range(held) {
                return Some(format!(
                    "the {part}'s {what} is {v}, and goes from {lo} to {hi}"
                ));
            }
        }
        let fogs = self.air.iter().flat_map(|a| [&a.near, &a.beyond]).flatten();
        if let Some(f) = fogs.into_iter().find(|f| f.full <= f.starts) {
            return Some(format!(
                "a fog starts {} off and is full at {}, which is no further",
                f.starts, f.full
            ));
        }
        if self.places.len() > place::MAX_PLACES {
            return Some(format!(
                "there are {} mists that stand somewhere, and a level takes {}",
                self.places.len(),
                place::MAX_PLACES
            ));
        }
        for (i, p) in self.places.iter().enumerate() {
            if self.places[..i].iter().any(|b| b.id == p.id) {
                return Some(format!("two mists are called {:?}", p.id));
            }
            if let Some(why) = p.problem() {
                return Some(why);
            }
        }
        let like = &self.mist.as_ref()?.sheets.as_ref()?.like;
        (!like.starts_with(DRIFTS) || like.len() == DRIFTS.len())
            .then(|| format!("{like:?} is no drifting fog: {DRIFTS}<path>"))
    }
}

/// A fog document.
#[derive(Clone, Debug, PartialEq)]
pub struct FogDoc {
    /// The map it is for, as the disc names its file.
    pub map: String,
    /// The map's scenario, `scnr:<tag path>`.
    pub scenario: String,
    pub fog: LevelFog,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    version: u32,
    map: String,
    scenario: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    air: Option<LevelAir>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mist: Option<LevelMist>,
    #[serde(default, rename = "place", skip_serializing_if = "Vec::is_empty")]
    places: Vec<Place>,
}

impl FogDoc {
    pub fn parse(text: &str) -> Result<Self, String> {
        /// The version alone, so a newer document is named as one.
        #[derive(Deserialize)]
        struct Newer {
            version: u32,
        }
        let found = toml::from_str::<Newer>(text).map_err(|e| e.message().to_owned())?;
        if found.version > VERSION {
            return Err(format!(
                "the fog document is version {}: this build reads up to {VERSION}",
                found.version
            ));
        }
        let read: Written = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        let fog = LevelFog {
            air: read.air,
            mist: read.mist,
            places: read.places,
        };
        match fog.problem() {
            Some(why) => Err(why),
            None => Ok(Self {
                map: read.map,
                scenario: read.scenario,
                fog,
            }),
        }
    }

    pub fn to_toml(&self) -> Result<String, String> {
        if let Some(why) = self.fog.problem() {
            return Err(why);
        }
        toml::to_string(&Written {
            version: VERSION,
            map: self.map.clone(),
            scenario: self.scenario.clone(),
            air: self.fog.air.clone(),
            mist: self.fog.mist.clone(),
            places: self.fog.places.clone(),
        })
        .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> FogDoc {
        let near = AirFog {
            colour: [0.35, 0.24, 0.22],
            starts: 12.0,
            full: 190.0,
            thickest: 0.8,
        };
        let mist = LevelMist {
            hidden: false,
            height: (1.0 / 3.0).into(),
            colour: [0.4, 0.58, 0.29].into(),
            thickest: 0.85,
            sight: 9.0.into(),
            amount: 1.0.into(),
            deep: 2.0,
            sheets: Some(DriftSheets {
                like: r"fpch:drift".into(),
                amount: 0.4,
                far: 20.0,
                speed: 0.5,
            }),
            body: Body::default(),
        };
        FogDoc {
            map: "example".into(),
            scenario: r"scnr:scenarios\test\example".into(),
            fog: LevelFog {
                air: Some(LevelAir {
                    near: Some(near),
                    beyond: None,
                    shafts: false,
                    takes: 1.0,
                }),
                mist: Some(mist),
                places: Vec::new(),
            }
            .rounded(),
        }
    }

    #[test]
    fn a_level_s_fog_reads_back_as_it_was_saved() {
        let mut doc = doc();
        assert_eq!(doc.fog.mist.as_ref().unwrap().height, Number::Fixed(0.333));
        assert_eq!(FogDoc::parse(&doc.to_toml().unwrap()).unwrap(), doc);
        // Clear air is not the level's own air.
        doc.fog = LevelFog {
            air: Some(LevelAir::default()),
            ..LevelFog::default()
        };
        let text = doc.to_toml().unwrap();
        assert!(!text.contains("mist"), "{text}");
        assert_eq!(FogDoc::parse(&text).unwrap(), doc);
        assert!(!doc.fog.is_empty() && LevelFog::default().is_empty());
    }

    fn placed() -> Place {
        let shape = Shape::Rectangle {
            at: [0.0; 2],
            size: [20.0, 20.0],
            turn: 0.0,
        };
        Place::new("mist-1", shape, 0.0, 4.0)
    }

    #[test]
    fn mist_that_stands_somewhere_reads_back_with_its_keys_and_its_brush() {
        use key_curves::{Curve, Key, Keyed};
        let mut place = placed();
        let keys = vec![Key::new(5.0, 1.0), Key::new(11.0, 0.0), Key::new(20.0, 0.0)];
        place.amount = Keyed::Curve(Curve::new(keys).unwrap());
        place.body.glow = 2.5;
        let place = place
            .dabbed(&[Dab {
                at: [5.0, 5.0],
                radius: 4.0,
                by: -1.0,
            }])
            .laid(|[x, _]| (x < 9.0).then_some(3.0));
        let mut doc = doc();
        doc.fog.places = vec![place.clone()];
        assert_eq!(FogDoc::parse(&doc.to_toml().unwrap()).unwrap(), doc);
        doc.fog.places.push(place);
        assert!(doc.to_toml().unwrap_err().contains("two mists are called"));
        doc.fog.places[1] = Place {
            id: "mist-2".into(),
            edge: f32::NAN,
            ..placed()
        };
        assert!(doc.to_toml().unwrap_err().contains("soft edge"));

        let volumes = Volumes::of(&doc.fog);
        assert_eq!(volumes.at(5.0).len(), 3);
        let noon = volumes.at(12.0).len();
        assert_eq!(noon, 2, "its keys leave none of it at noon");
    }

    #[test]
    fn a_mist_is_whole_low_down_and_thins_at_its_sides_and_upwards() {
        let place = Place {
            edge: 5.0,
            soft: 4.0,
            sight: 10.0.into(),
            ..placed()
        };
        let v = place.volume(&place.plan(), 12.0).unwrap();
        assert!((v.thick_at([0.0, 0.0, 0.0]) - 0.3).abs() < 1e-3);
        assert!((v.thick_at([0.0, 0.0, 2.0]) - 0.15).abs() < 1e-3);
        assert!((v.thick_at([7.5, 0.0, 0.0]) - 0.15).abs() < 0.02);
        assert_eq!(v.thick_at([0.0, 0.0, 4.5]), 0.0);
        assert_eq!(v.thick_at([11.0, 0.0, 1.0]), 0.0);
        let over = doc().fog.mist.unwrap().volume(12.0).unwrap();
        assert!(over.over.is_none() && over.thick_at([900.0, 0.0, -30.0]) > 0.3);
        assert_eq!(over.thick_at([0.0, 0.0, 0.4]), 0.0);
        assert_eq!(over.gives, [0.0; 3]);
    }

    #[test]
    fn the_level_s_mist_lies_at_dawn_and_lifts_by_noon() {
        let mut doc = doc();
        let mist = doc.fog.mist.as_mut().unwrap();
        mist.height = by_hours(&[(5.0, 1.0), (10.0, 4.00049)]);
        mist.amount = by_hours(&[(5.0, 1.0), (10.0, 0.5), (12.0, 0.0), (20.0, 0.0)]);
        doc.fog = doc.fog.rounded();
        assert_eq!(FogDoc::parse(&doc.to_toml().unwrap()).unwrap(), doc);
        let mist = doc.fog.mist.as_mut().unwrap();
        assert_eq!(mist.fullest(), 5.0);
        let now = |hour: f32| mist.at(hour).map(|m| (m.height, m.sight));
        assert_eq!(now(5.0), Some((1.0, 9.0)));
        assert_eq!(
            now(10.0),
            Some((4.0, 18.0)),
            "half of it is seen twice as far in"
        );
        assert_eq!(now(13.0), None);
        mist.hidden = true;
        assert!(mist.at(5.0).is_none() && mist.volume(5.0).is_none());
        mist.height = by_hours(&[(5.0, 1.0), (25.0, 4.0)]);
        assert!(doc.to_toml().unwrap_err().contains("key's hour is 25"));
    }

    #[test]
    fn a_room_the_mist_is_kept_out_of_has_none_in_it() {
        let room = Place {
            keeps_out: true,
            edge: 0.0,
            soft: 0.0,
            ..placed()
        };
        let mut fog = doc().fog;
        fog.places = vec![room];
        fog.mist.as_mut().unwrap().height = 10.0.into();
        let among = |fog: &LevelFog, p| thick_among(&Volumes::of(fog).at(12.0), p);
        assert_eq!(among(&fog, [0.0, 0.0, 1.0]), 0.0);
        assert!(among(&fog, [0.0, 0.0, 6.0]) > 0.3 && among(&fog, [50.0, 0.0, 1.0]) > 0.3);
        fog.places[0].amount = 0.5.into();
        let half = among(&fog, [0.0, 0.0, 1.0]) / among(&fog, [50.0, 0.0, 1.0]);
        assert!((half - 0.5).abs() < 1e-3, "{half}");
    }

    #[test]
    fn a_mist_on_the_ground_goes_up_and_down_with_it() {
        // Ground that rises a unit in two, with nothing under one corner.
        let ground = |[x, y]: [f32; 2]| (x < 8.0 || y < 8.0).then_some(x / 2.0 + 10.0);
        let place = Place {
            edge: 0.0,
            soft: 0.0,
            ..placed().laid(ground)
        };
        let v = place.volume(&place.plan(), 12.0).unwrap();
        for x in [-8.0f32, 0.0, 7.0] {
            let up = |z: f32| v.thick_at([x, 0.0, x / 2.0 + 10.0 + z]);
            assert!(up(0.1) > 0.2 && up(3.8) > 0.2, "{x}");
            assert_eq!((up(-0.2), up(4.2)), (0.0, 0.0), "{x}");
        }
        assert!(v.thick_at([9.0, 9.0, 5.3]) > 0.2, "it lies as low as any");
        assert!(placed().laid(|_| None).ground.is_none());
    }

    #[test]
    fn a_painted_mist_is_where_the_brush_went_and_grows_with_it() {
        let shape = Shape::Painted {
            at: [0.0; 2],
            size: [1.0; 2],
        };
        let dab = |x: f32, by: f32| Dab {
            at: [x, 0.0],
            radius: 5.0,
            by,
        };
        let bare = Place::new("mist-1", shape, 0.0, 2.0);
        assert!(bare.volume(&bare.plan(), 12.0).is_none());
        let there = |p: &Place, x: f32| {
            let v = p.volume(&p.plan(), 12.0).unwrap();
            v.thick_at([x, 0.0, 0.1])
        };
        let one = bare.dabbed(&[dab(0.0, 1.0)]);
        let two = one.dabbed(&[dab(30.0, 1.0)]);
        assert!(there(&one, 0.0) > 0.15 && there(&one, 30.0) == 0.0);
        assert!(there(&two, 30.0) > 0.15 && there(&two, 15.0) < 0.01);
        assert!((there(&two, 0.0) / there(&one, 0.0) - 1.0).abs() < 0.1);
        assert!(there(&two.dabbed(&[dab(0.0, -2.0)]), 0.0) < 0.01);
    }

    #[test]
    fn how_far_inside_a_shape_a_place_is() {
        let round = Shape::Round {
            at: [10.0, 0.0],
            size: [20.0, 10.0],
            turn: 90.0,
        };
        assert!((round.depth([10.0, 0.0]) - 5.0).abs() < 1e-3);
        assert!(round.depth([10.0, 10.0]).abs() < 1e-3 && round.depth([16.0, 0.0]) < 0.0);
        let points = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let outline = Shape::Outline { points };
        assert!((outline.depth([2.0, 5.0]) - 2.0).abs() < 1e-4);
        assert!((outline.depth([-3.0, 5.0]) + 3.0).abs() < 1e-4);
    }

    #[test]
    fn air_that_takes_half_the_light_is_half_as_bright_and_keeps_its_colour() {
        let mut doc = doc();
        assert!(!doc.to_toml().unwrap().contains("takes"), "all of it is not written");
        let air = doc.fog.air.as_mut().unwrap();
        let near = air.near.clone().unwrap();
        air.takes = 0.5;
        let lit = air.lit()[0].clone().unwrap();
        for (is, was) in linear(lit.colour).into_iter().zip(linear(near.colour)) {
            assert!((is - was * 0.5).abs() < 1e-4, "{is} of {was}");
        }
        assert_eq!((lit.full, air.near.as_ref()), (near.full, Some(&near)));
        assert_eq!(FogDoc::parse(&doc.to_toml().unwrap()).unwrap(), doc);
        doc.fog.air.as_mut().unwrap().takes = 1.5;
        assert!(doc.to_toml().unwrap_err().contains("air's light it takes"));
    }

    #[test]
    fn mist_in_the_wind_goes_as_the_wind_does() {
        let mut doc = doc();
        assert!(!doc.fog.takes_wind() && !doc.to_toml().unwrap().contains("wind"));
        let before = doc.fog.clone();
        doc.fog.blow(90.0, 5.0);
        assert_eq!(doc.fog, before, "it goes its own way");
        doc.fog.mist.as_mut().unwrap().body.drift.wind = Some(0.2);
        doc.fog.blow(90.0, 5.0);
        let drift = doc.fog.mist.as_ref().unwrap().body.drift;
        assert_eq!((drift.towards, drift.speed, drift.wind), (90.0, 1.0, Some(0.2)));
        assert_eq!(FogDoc::parse(&doc.to_toml().unwrap()).unwrap(), doc);
    }

    #[test]
    fn what_the_game_does_not_hold_is_refused_by_name() {
        let refuse = |change: &dyn Fn(&mut LevelAir, &mut LevelMist), why: &str| {
            let mut doc = doc();
            change(
                doc.fog.air.as_mut().unwrap(),
                doc.fog.mist.as_mut().unwrap(),
            );
            let said = doc.to_toml().unwrap_err();
            assert!(said.contains(why), "{said}");
        };
        refuse(
            &|_, m| m.colour = [0.0, 1.5, 0.0].into(),
            "mist's green is 1.5",
        );
        refuse(&|_, m| m.sight = f32::NAN.into(), "sight");
        refuse(&|a, _| a.near.as_mut().unwrap().full = 12.0, "no further");
        refuse(
            &|_, m| m.sheets.as_mut().unwrap().like = "bitm:x".into(),
            "no drifting fog",
        );
        let newer = doc()
            .to_toml()
            .unwrap()
            .replace("version = 1", "version = 2");
        assert!(FogDoc::parse(&newer).unwrap_err().contains("reads up to 1"));
    }
}
