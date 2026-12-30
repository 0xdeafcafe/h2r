//! `light.new` and `light.presets` (docs/apps/studio/level-lights.md, "New
//! lights"): a light of any kind the game has, aimed at a point, with its
//! colour, reach, cone, flicker and beam, and settings measured from the
//! game's own lights by place.
//!
//! The level's row holds where the light is, the way it points and its shape.
//! The rest is a light tag's: a new light has its own, written to the package
//! the level is saved in, with a light volume beside it for a beam. The open
//! map does not hold that tag until the package builds, so the level places
//! it as a tag to come (`Scenario::expect_tag`) and [`Coming`] keeps its
//! fields for the Lighting tool. A play copy has it built in ([`play`]).
//! A level that is a file or a map package of its own keeps no package beside
//! it: its new lights' tags are held here and built into it by its save
//! (`App::with_copies`).
//!
//! Lengths are world units here and metres in the calls.
use std::path::Path;

use ::content::package::{Kind, Maps};
use ::map::{FourCC, TagId};
use ::tags::defs::fourcc_text;
use ::tags::effects::function::{Function, FunctionType, Set};
use ::tags::repo::TagKey;
use scenario_edit::BlockKind;
use scenario_edit::edit::Op;
use serde_json::{Value, json};
use serde_yaml_ng::{Mapping, Value as Yaml};

use super::into_package::{CopyRefusal, words, write_tag_item};
use super::lighting::{self, Bake, SHAPES, TagLook, f32_of, field, tag_id_of};
use super::{App, package_doc};
use crate::fields::view_as::WORLD_UNIT_METRES as WORLD_UNIT_M;

#[cfg(feature = "native")]
mod play;
#[cfg(feature = "native")]
pub use play::InPlay;

const LIGHTS: BlockKind = BlockKind::LightFixtures;
const LIGH: FourCC = FourCC(*b"ligh");
const MGS2: FourCC = FourCC(*b"MGS2");

/// Indices of [`SHAPES`], which a row's light type also is.
pub const SPHERE: usize = 0;
pub const ORTHOGONAL: usize = 1;
pub const FRUSTUM: usize = 2;

/// The soft round gels a cone takes the first of that the map holds: the one
/// most of the game's own cones have, the plain round one, and the hand
/// torch's. The game lights nothing with a cone that has none.
const SOFT_GELS: [&str; 3] = [
    r"bitm:scenarios\objects\lights\bitmaps\generic\circular_softfade_gel",
    r"bitm:scenarios\objects\lights\bitmaps\generic\gel_circle_fade",
    r"bitm:objects\characters\masterchief\bitmaps\flashlight_gel",
];
/// The light volume a beam is made from unless the call names one.
const BEAM_LIKE: &str = r"MGS2:objects\characters\masterchief\flashlight";

/// A way a light's brightness changes: a wave of the game's periodic
/// function, and the ends it swings between before they are cut to 0 and 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub name: &'static str,
    pub label: &'static str,
    wave: u8,
    ends: [f32; 2],
}

/// The waves by number: 2 is the cosine, 8, 10 and 11 are noise tables of the
/// executable (docs/formats/tags/effects.md).
pub const STYLES: &[Style] = &[
    Style { name: "flutter", label: "Uneven, as a failing tube", wave: 8, ends: [-1.0, 1.0] },
    Style { name: "pulse", label: "Slowly up and down", wave: 2, ends: [0.0, 1.0] },
    Style { name: "blink", label: "On, then off", wave: 2, ends: [2.0, -2.0] },
    Style { name: "spark", label: "Short flashes, mostly off", wave: 11, ends: [1.0, -2.0] },
    Style { name: "drift", label: "Slow and uneven, as a glow", wave: 10, ends: [0.0, 1.53] },
];

pub fn style(name: &str) -> Option<&'static Style> {
    STYLES.iter().find(|s| s.name == name)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flicker {
    pub style: &'static Style,
    /// How many times a second the wave repeats.
    pub hertz: f32,
    /// The parts of the light's brightness it goes between.
    pub low: f32,
    pub high: f32,
}

/// The light seen in the air: a light volume from the light along its aim.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beam {
    pub length: f32,
    /// Its radius at the light and at its end.
    pub start: f32,
    pub end: f32,
    /// How bright it is at the light; it fades to nothing at its end.
    pub strength: f32,
    /// How far off it starts to fade, and is gone.
    pub seen: [f32; 2],
}

/// Everything a new light is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spec {
    /// An index of [`SHAPES`].
    pub shape: usize,
    pub colour: [f32; 3],
    pub brightness: f32,
    /// A sphere's radius, else how far the light goes.
    pub reach: f32,
    /// Where a cone starts to fade.
    pub falloff: f32,
    /// A cone's full angle, degrees.
    pub cone: f32,
    /// A cone's height over its width.
    pub height: f32,
    /// A cone's width at the light.
    pub near: f32,
    pub bake: Bake,
    pub shadow: bool,
    pub flicker: Option<Flicker>,
    pub beam: Option<Beam>,
}

const BALL: Spec = Spec {
    shape: SPHERE,
    colour: [1.0; 3],
    brightness: 1.0,
    reach: 5.0,
    falloff: 0.0,
    cone: 0.0,
    height: 1.0,
    near: 0.0,
    bake: Bake::Dynamic,
    shadow: false,
    flicker: None,
    beam: None,
};

const CONE: Spec = Spec { shape: FRUSTUM, reach: 6.0, falloff: 4.0, cone: 60.0, near: 1.0, shadow: true, ..BALL };

impl Spec {
    /// A plain white light of shape `shape`.
    pub fn plain(shape: usize) -> Spec {
        if shape == SPHERE { BALL } else { Spec { shape, ..CONE } }
    }

    /// Why the game could not have this light, in the call's words.
    fn refusal(&self) -> Option<&'static str> {
        let positive = |v: f32| v.is_finite() && v > 0.0;
        let not_below = |v: f32| v.is_finite() && v >= 0.0;
        if !self.colour.iter().all(|c| (0.0..=1.0).contains(c)) {
            return Some("colour is [r, g, b], each 0 to 1");
        }
        if !not_below(self.brightness) {
            return Some("brightness is 0 or more");
        }
        if !positive(self.reach) {
            return Some("reach is over 0 metres");
        }
        if self.shape != SPHERE {
            if !not_below(self.falloff) || self.falloff > self.reach {
                return Some("falloff is where the light starts to fade: 0 metres to its reach");
            }
            if !(1.0..=179.0).contains(&self.cone) {
                return Some("cone is 1 to 179 degrees");
            }
            if !positive(self.height) || !not_below(self.near) {
                return Some("height is over 0 and near is 0 metres or more");
            }
        }
        if let Some(f) = &self.flicker
            && !(positive(f.hertz) && not_below(f.low) && f.low <= f.high && f.high.is_finite())
        {
            return Some("a flicker's hertz is over 0, and it goes from low (0 or more) up to high");
        }
        if let Some(b) = &self.beam
            && !(positive(b.length) && not_below(b.start) && positive(b.end) && positive(b.strength))
        {
            return Some("a beam's length, end and strength are over 0, and start is 0 metres or more");
        }
        None
    }

    /// As the calls say it: metres, degrees and hertz.
    pub fn json(&self) -> Value {
        let ball = self.shape == SPHERE;
        let of_cone = |v: f64| if ball { Value::Null } else { json!(v) };
        json!({
            "kind": SHAPES[self.shape],
            "colour": self.colour.map(num),
            "brightness": num(self.brightness),
            "reach": metres(self.reach),
            "falloff": of_cone(metres(self.falloff)),
            "cone": of_cone(num(self.cone)),
            "height": of_cone(num(self.height)),
            "near": of_cone(metres(self.near)),
            "bake": self.bake.name(),
            "shadow": self.shadow,
            "flicker": self.flicker.map(|f| json!({"style": f.style.name, "hertz": num(f.hertz), "low": num(f.low), "high": num(f.high)})),
            "beam": self.beam.map(|b| json!({"length": metres(b.length), "start": metres(b.start), "end": metres(b.end), "strength": num(b.strength)})),
        })
    }
}

/// A light's settings by the place it is for, measured from the game's own
/// lights there (docs/apps/studio/notes/2026-12-26-retail-lights.md).
#[derive(Clone, Copy, Debug)]
pub struct Preset {
    pub name: &'static str,
    pub label: &'static str,
    pub place: &'static str,
    pub spec: Spec,
}

const fn flicker(style: usize, hertz: f32, low: f32, high: f32) -> Option<Flicker> {
    Some(Flicker { style: &STYLES[style], hertz, low, high })
}

pub const PRESETS: &[Preset] = &[
    Preset {
        name: "street_lamp",
        label: "Street lamp",
        place: "A city street at night",
        spec: Spec { colour: [0.73, 0.73, 0.81], reach: 6.0, falloff: 4.5, cone: 60.0, height: 1.5, near: 1.5, ..CONE },
    },
    Preset {
        name: "failing_tube",
        label: "Failing tube",
        place: "Under a broken strip light",
        spec: Spec { brightness: 0.6, reach: 1.0, falloff: 1.0, cone: 15.0, near: 1.0, flicker: flicker(0, 1.0, 0.0, 1.0), ..CONE },
    },
    Preset {
        name: "corridor",
        label: "Corridor",
        place: "A human station's corridors and rooms",
        spec: Spec { colour: [0.64, 0.62, 0.71], brightness: 0.6, reach: 5.0, ..BALL },
    },
    Preset {
        name: "hangar",
        label: "Hangar",
        place: "High up inside a hangar",
        spec: Spec { colour: [0.76, 0.91, 0.99], brightness: 0.5, reach: 6.0, falloff: 3.0, cone: 50.0, near: 1.8, ..CONE },
    },
    Preset {
        name: "work_light",
        label: "Work light",
        place: "Outside a hangar, over a wide floor",
        spec: Spec { colour: [1.0, 0.94, 0.85], brightness: 0.8, reach: 25.0, falloff: 18.0, cone: 20.0, height: 2.5, near: 8.0, ..CONE },
    },
    Preset {
        name: "yard_flood",
        label: "Yard flood",
        place: "Over a yard in a multiplayer map",
        spec: Spec { colour: [0.83, 0.83, 0.83], brightness: 0.5, reach: 20.0, falloff: 12.0, cone: 60.0, near: 2.0, ..CONE },
    },
    Preset {
        name: "temple",
        label: "Temple",
        place: "Warm stone rooms",
        spec: Spec { colour: [0.79, 0.77, 0.55], brightness: 0.6, reach: 5.0, ..BALL },
    },
    Preset {
        name: "underwater",
        label: "Underwater",
        place: "Light coming down through water",
        spec: Spec { colour: [0.32, 0.53, 0.63], reach: 10.0, falloff: 8.0, cone: 20.0, near: 4.0, ..CONE },
    },
    Preset {
        name: "covenant_floodlight",
        label: "Covenant floodlight",
        place: "A Covenant floodlight on its stand",
        spec: Spec { colour: [0.82, 0.84, 0.91], reach: 5.0, falloff: 1.0, cone: 60.0, near: 1.0, ..CONE },
    },
    Preset {
        name: "covenant_panel",
        label: "Covenant panel",
        place: "In front of a lit violet panel",
        spec: Spec { colour: [0.45, 0.45, 0.95], reach: 1.0, falloff: 1.0, cone: 1.0, near: 1.0, flicker: flicker(4, 0.2, 1.2, 2.0), ..CONE },
    },
    Preset {
        name: "forerunner_wall",
        label: "Forerunner wall light",
        place: "A light set in a Forerunner wall",
        spec: Spec { colour: [0.62, 0.64, 0.76], brightness: 1.2, reach: 4.0, falloff: 3.0, cone: 50.0, near: 1.0, flicker: flicker(1, 4.0, 1.0, 1.2), ..CONE },
    },
    Preset {
        name: "forerunner_emergency",
        label: "Forerunner emergency light",
        place: "A failing Forerunner structure",
        spec: Spec { colour: [0.83, 0.71, 0.45], brightness: 0.9, reach: 4.0, falloff: 3.0, cone: 45.0, near: 0.2, flicker: flicker(1, 1.5, 0.0, 2.0), ..CONE },
    },
    Preset {
        name: "warning_beacon",
        label: "Warning beacon",
        place: "A red light on human equipment",
        spec: Spec { colour: [1.0, 0.0, 0.0], brightness: 0.8, reach: 2.0, flicker: flicker(2, 0.5, 0.0, 0.8), ..BALL },
    },
    Preset {
        name: "sparking_cable",
        label: "Sparking cable",
        place: "Beside a broken cable",
        spec: Spec { colour: [0.91, 0.9, 1.0], reach: 2.0, shadow: true, flicker: flicker(3, 4.0, 0.0, 0.8), ..BALL },
    },
    Preset {
        name: "fire",
        label: "Fire",
        place: "Beside flames",
        spec: Spec { colour: [0.98, 0.61, 0.2], brightness: 2.0, reach: 3.0, ..BALL },
    },
    Preset {
        name: "embers",
        label: "Embers",
        place: "A burnt out room",
        spec: Spec { colour: [0.8, 0.49, 0.04], brightness: 0.5, reach: 6.0, ..BALL },
    },
    Preset {
        name: "blue_base",
        label: "Blue base",
        place: "A multiplayer base's blue side",
        spec: Spec { colour: [0.8, 0.8, 0.91], brightness: 1.2, reach: 8.0, ..BALL },
    },
    Preset {
        name: "red_base",
        label: "Red base",
        place: "A multiplayer base's red side",
        spec: Spec { colour: [0.99, 0.65, 0.69], brightness: 1.2, reach: 8.0, ..BALL },
    },
    Preset {
        name: "torch",
        label: "Torch",
        place: "A hand torch's cone and its beam in the air",
        spec: Spec {
            colour: [0.72, 0.74, 0.91],
            reach: 6.0,
            falloff: 2.0,
            cone: 50.0,
            near: 0.1,
            shadow: false,
            beam: Some(Beam { length: 2.0, start: 0.02, end: 1.0, strength: 0.06, seen: [40.0, 50.0] }),
            ..CONE
        },
    },
];

pub fn preset(name: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.name == name)
}

/// `light.presets`' answer.
pub fn presets_json() -> Value {
    let presets: Vec<Value> = PRESETS
        .iter()
        .map(|p| {
            let mut v = p.spec.json();
            v["name"] = json!(p.name);
            v["label"] = json!(p.label);
            v["place"] = json!(p.place);
            v
        })
        .collect();
    json!({
        "presets": presets,
        "kinds": SHAPES,
        "flickers": STYLES.iter().map(|s| json!({"name": s.name, "label": s.label})).collect::<Vec<_>>(),
        "world_unit_m": num(WORLD_UNIT_M),
    })
}

/// What a new light is made from.
#[derive(Clone, Debug, PartialEq)]
pub struct New {
    pub at: [f32; 3],
    /// The point it is aimed at: every light but a sphere needs one.
    pub toward: Option<[f32; 3]>,
    pub spec: Spec,
    /// Use this light tag: only the row is new.
    pub tag: Option<String>,
    /// With `tag`, the row has the spec's shape, not the tag's.
    pub own_shape: bool,
    /// With `tag`, the row's lightmap type; the tag's when there is none.
    pub bake: Option<Bake>,
    pub name: Option<String>,
    /// A cone's gel: `Some(None)` for none, `None` for the usual one.
    pub gel: Option<Option<String>>,
    pub beam_colour: Option<[f32; 3]>,
    pub beam_like: Option<String>,
}

/// The shape and lightmap setting of light tag `tag`, for a row of its own
/// shape to start from. The look stays the tag's.
pub fn spec_of(app: &mut App, tag: &str) -> Result<Spec, String> {
    let id = lighting::light_tag(app, tag)?;
    let coming = app.lighting_tool.coming.get(&id);
    let read = |path: &str| coming.map_or_else(|| field(&app.tags, id, path), |c| c.field(path));
    let shape = read("kind").as_str().and_then(|k| SHAPES.iter().position(|s| *s == k)).ok_or_else(|| format!("{tag}'s kind does not read"))?;
    let of = |path: &str| f32_of(&read(path)).ok_or_else(|| format!("{tag}'s {path} does not read"));
    let look = TagLook::of(&read, false);
    let base = Spec { shape, bake: look.bake.unwrap_or(Bake::Dynamic), ..BALL };
    Ok(if shape == SPHERE {
        Spec { reach: of("radius")?, ..base }
    } else {
        Spec {
            reach: of("cutoff_distance")?,
            falloff: of("falloff_distance")?,
            cone: of("field_of_view")?.to_degrees(),
            height: of("height_stretch")?,
            near: of("near_width")?,
            ..base
        }
    })
}

/// Makes a light: its light tag (and its beam's light volume) in the package
/// of the level, unless it uses one there is, then its row as one undo step.
/// Nothing is left written when the row is refused.
pub fn make(app: &mut App, new: &New) -> Result<Value, String> {
    if !app.session.is_open() {
        return Err("no level is open".into());
    }
    let ball = new.spec.shape == SPHERE;
    let turn = match (ball, new.toward) {
        (true, None) => [0.0; 3],
        (true, Some(_)) => return Err("a sphere light shines every way: leave out toward, or give another kind".into()),
        (false, None) => return Err(format!("a {} light is aimed: give toward, the point it shines at", SHAPES[new.spec.shape])),
        (false, Some(to)) => facing(new.at, to).ok_or("toward is the light's own place: give a point it shines at")?,
    };
    // A light that is all its tag's is one the game has.
    if (new.tag.is_none() || new.own_shape)
        && let Some(why) = new.spec.refusal()
    {
        return Err(why.into());
    }
    if let Some(why) = app.session.add_refusal(LIGHTS) {
        return Err(why.into());
    }

    let mut wrote = Wrote::default();
    let made = match &new.tag {
        Some(tag) => lighting::light_tag(app, tag),
        None => write_tags(app, new, &mut wrote),
    };
    let id = match made.and_then(|tag| place(app, new, turn, tag)) {
        Ok(id) => id,
        Err(why) => return Err(wrote.take_back(app, why)),
    };
    if !wrote.files.is_empty() {
        // The level is saved where its lights' tags are.
        app.level_file.package.get_or_insert_with(|| wrote.package.clone());
        app.packages_changed();
    }
    let row = lighting::find(app, &id);
    Ok(json!({
        "id": id,
        "tag": row.as_ref().and_then(|r| r.tag.clone()),
        "package": (!wrote.files.is_empty()).then_some(&wrote.package),
        "files": wrote.files,
        "beam": wrote.beam,
        "light": row.map(|r| r.json()),
        "notes": wrote.notes,
    }))
}

/// The files a new light wrote, to take out again when its row is refused.
#[derive(Default)]
struct Wrote {
    package: String,
    files: Vec<String>,
    /// The beam's light volume (`MGS2:<path>`).
    beam: Option<String>,
    coming: Option<TagId>,
    notes: Vec<String>,
}

impl Wrote {
    fn take_back(&self, app: &mut App, why: String) -> String {
        let data = app.data_root();
        let mut why = why;
        for file in &self.files {
            if let Err(e) = package_doc::put_item_file(&data, &self.package, Kind::Tag, file, Maps::default(), "") {
                why += &format!(". {file} stays in {}: {e}", self.package);
            }
        }
        if let Some(id) = self.coming {
            app.lighting_tool.coming.remove(&id);
        }
        if !self.files.is_empty() {
            app.packages_changed();
        }
        why
    }
}

/// Writes the light's own tags and answers the light tag's id in the level.
fn write_tags(app: &mut App, new: &New, wrote: &mut Wrote) -> Result<TagId, String> {
    if !app.level_goes_to_package() {
        return Err("this level is not saved in a package, so a light has nowhere to keep a tag of its own: give tag, a light tag of the map".into());
    }
    if let Some(why) = &app.level_file.unread {
        return Err(format!("the level saved in its package did not open ({why}), so a new light could not be saved with it"));
    }
    let map = app.session.map_name().ok_or("the level has no name")?.to_ascii_lowercase();
    // A map saved whole has the tags in its own file.
    let home = if cfg!(feature = "native") && !app.kept_in_package() {
        None
    } else {
        let package = match app.level_file.package.clone() {
            Some(p) => p,
            None => app.save_package(None)?,
        };
        Some(app.package_dir_for(Some(&package))?)
    };
    app.sync_tags();
    let ball = new.spec.shape == SPHERE;
    let gel = match &new.gel {
        _ if ball => None,
        Some(gel) => gel.clone(),
        None => {
            let usual = soft_gel(|key| tag_id_of(&app.tags, key).is_some());
            if usual.is_none() {
                wrote.notes.push("a cone lights nothing in the game without a gel, and this map holds none of the usual ones: name one with gel".into());
            }
            usual
        }
    };
    if let Some(gel) = &gel
        && tag_id_of(&app.tags, gel).is_none()
    {
        return Err(format!("gel {gel} is not in this map"));
    }
    let like = new.beam_like.as_deref().unwrap_or(BEAM_LIKE);
    if new.spec.beam.is_some() && !tag_id_of(&app.tags, like).is_some_and(|id| app.tags.tag(id).is_some_and(|t| t.group == MGS2)) {
        return Err(format!("a beam starts from a light volume of the map, and {like} is none of its: give beam.like, one of its MGS2 tags"));
    }

    let light = free_path(app, home.as_ref().map(|(package, _)| package.as_str()), &map, new)?;
    let maps = || Maps::Names(vec![map.clone()]);
    let package = home.as_ref().map(|(package, _)| package.clone()).unwrap_or_default();
    wrote.package.clone_from(&package);
    let mut own_beam = None;
    let beam = match &new.spec.beam {
        None => None,
        Some(b) => {
            let key = TagKey::new(MGS2, light.path.clone());
            let text = beam_source(b, new.beam_colour.unwrap_or(new.spec.colour), like)?;
            match &home {
                Some((_, dir)) => drop(wrote.write(dir, &key, maps(), &text)?),
                None => own_beam = Some(text),
            }
            let key = format!("{}:{}", fourcc_text(MGS2), key.path);
            wrote.beam = Some(key.clone());
            Some(key)
        }
    };
    let doc = light_source(&new.spec, gel.as_deref(), beam.as_deref())?;
    let source = match &home {
        Some((_, dir)) => wrote.write(dir, &light, maps(), &yaml_text(&doc)?)?,
        None => source_file(&light),
    };

    let id = app.session.expect_tag(LIGH, &light.path).map_err(|e| e.to_string())?;
    let coming = Coming { key: format!("ligh:{}", light.path), package, source, doc, beam: own_beam, unsaved: false };
    app.lighting_tool.coming.insert(id, coming);
    wrote.coming = Some(id);
    if home.is_none() {
        wrote.notes.push("its light tag goes in the level's own file when the level is saved".into());
        return Ok(id);
    }
    let copy = if cfg!(feature = "native") { ", and so has Studio's own play copy the next time the level loads" } else { "" };
    wrote.notes.push(format!(
        "its light tag is built with package {}: a game that loads the level from the package has the light{copy}",
        wrote.package
    ));
    Ok(id)
}

impl Wrote {
    fn write(&mut self, dir: &Path, key: &TagKey, maps: Maps, text: &str) -> Result<String, String> {
        let reply = write_tag_item(dir, &self.package, key, maps, text.as_bytes(), true).map_err(words)?;
        let source = reply["source"].as_str().unwrap_or_default().to_owned();
        self.files.push(source.clone());
        Ok(source)
    }
}

/// The key of a tag of its own at `path`, when no map and no package has it.
#[cfg(feature = "native")]
fn check_path(app: &mut App, package: Option<&str>, group: FourCC, path: &str) -> Result<TagKey, CopyRefusal> {
    let key = app.new_tag_check(package, group, path)?;
    if package.is_none() && coming_id(app, &format!("ligh:{}", key.path)).is_some() {
        return Err(CopyRefusal::Refused(format!("the level has a new light {} already", key.path)));
    }
    Ok(key)
}

/// The same, asked of what the page has: the open map and the package.
#[cfg(not(feature = "native"))]
fn check_path(app: &mut App, package: Option<&str>, group: FourCC, path: &str) -> Result<TagKey, CopyRefusal> {
    let mut path = ::workspace::importer::clean_tag(path).map_err(super::into_package::refusal)?;
    if package.is_some() {
        path = app.own_path(package, &path).map_err(CopyRefusal::Refused)?;
    }
    let key = TagKey::new(group, path);
    if app.tags.tags().iter().any(|t| t.group == group && t.name.eq_ignore_ascii_case(&key.path)) {
        return Err(CopyRefusal::Refused(format!("{group}:{} already exists in the open map", key.path)));
    }
    if let Some(package) = package {
        super::new_asset::package_room(&app.data_root(), package, &key, &source_file(&key))?;
    }
    Ok(key)
}

/// The file a package keeps tag `key`'s source in.
fn source_file(key: &TagKey) -> String {
    format!("tags/{}.{}.yaml", content::package::short_path(&key.path).replace('\\', "/"), fourcc_text(key.group))
}

/// The light tag's key, `lights\<map>\<name>` in the folder of the package,
/// or of the level when it is saved whole. A name that is given is that
/// one or refused; else the kind's, with the first number no tag has.
fn free_path(app: &mut App, package: Option<&str>, map: &str, new: &New) -> Result<TagKey, String> {
    // A level that is saved whole has the tag itself.
    let level = package.is_none().then(|| app.session.form_defaults().space).flatten();
    let mut check = |name: &str| -> Result<TagKey, CopyRefusal> {
        let mut path = format!(r"lights\{map}\{name}");
        if let Some(space) = &level {
            path = content::package::space::place(space, &path);
        }
        if new.spec.beam.is_some() {
            check_path(app, package, MGS2, &path)?;
        }
        check_path(app, package, LIGH, &path)
    };
    if let Some(name) = &new.name {
        return check(name).map_err(words);
    }
    let base = if new.spec.shape == SPHERE { "light" } else { "spot" };
    for n in 1..1000 {
        match check(&format!("{base}_{n}")) {
            Err(CopyRefusal::Refused(_)) => {}
            r => return r.map_err(words),
        }
    }
    Err(format!("the package has a {base}_1 to {base}_999: give name"))
}

/// The light's row, as one undo step with the palette entry it needs.
fn place(app: &mut App, new: &New, turn: [f32; 3], tag: TagId) -> Result<String, String> {
    let slot = lighting::slot_of(app, tag)?;
    if let Some(why) = app.session.palette_slot_refusal(&slot) {
        return Err(why.to_owned());
    }
    let s = app.session.scenario().ok_or("no level is open")?;
    let block = s.block(LIGHTS);
    let n = block.len();
    let mut entry = s.new_entry(LIGHTS, None, Some(new.at)).map_err(|e| e.to_string())?;
    let mut put = |name: &str, bytes: &[u8]| -> Result<(), String> {
        let at = block.def.field(name).ok_or_else(|| format!("a light has no {name}"))?.offset as usize;
        entry[at..at + bytes.len()].copy_from_slice(bytes);
        Ok(())
    };
    let vec3 = |v: [f32; 3]| v.map(f32::to_le_bytes).concat();
    put("palette index", &slot.index.to_le_bytes())?;
    put("rotation", &vec3(turn))?;
    // A point ahead of the light turns its cone exactly; a sphere has none.
    put("target point", &vec3(new.toward.unwrap_or_default()))?;
    let bake = new.bake.or_else(|| new.tag.is_none().then_some(new.spec.bake));
    put("lightmap type", &(bake.map_or(0, Bake::placement_value) as u16).to_le_bytes())?;
    if new.tag.is_none() || new.own_shape {
        let spec = &new.spec;
        put("light flags", &1u16.to_le_bytes())?;
        put("light type", &(spec.shape as u16).to_le_bytes())?;
        put("cutoff distance", &spec.reach.to_le_bytes())?;
        if spec.shape != SPHERE {
            put("width", &spec.near.to_le_bytes())?;
            put("height scale", &spec.height.to_le_bytes())?;
            put("field of view", &spec.cone.to_radians().to_le_bytes())?;
            put("falloff distance", &spec.falloff.to_le_bytes())?;
        }
    }
    let ops = slot.op().into_iter().chain([Op::Add { block: LIGHTS, entry }]).collect();
    lighting::level(app, format!("New light {n}"), ops, None)?;
    Ok(format!("placed:{n}"))
}

/// The yaw, pitch and roll that point a light placed at `from` to `to`. A
/// placed light shines along the up axis of its turn
/// (`scenario_edit::geometry::rotation`), not the forward one: `0x000c0520`
/// copies that row to the light's direction, and the cones of the disc's
/// levels have their targets on it.
fn facing(from: [f32; 3], to: [f32; 3]) -> Option<[f32; 3]> {
    let d: [f32; 3] = std::array::from_fn(|i| to[i] - from[i]);
    let flat = d[0].hypot(d[1]);
    let long = flat.hypot(d[2]);
    (long.is_finite() && long > 1e-4).then(|| [d[1].atan2(d[0]), -flat.atan2(d[2]), 0.0])
}

// ---- the package's sources -------------------------------------------------

/// The first of [`SOFT_GELS`] that is `held`.
fn soft_gel(held: impl Fn(&str) -> bool) -> Option<String> {
    SOFT_GELS.into_iter().find(|key| held(key)).map(str::to_owned)
}

/// A float without the digits its 32 bits do not hold.
fn num(v: f32) -> f64 {
    (f64::from(v) * 1e4).round() / 1e4
}

fn metres(v: f32) -> f64 {
    num(v * WORLD_UNIT_M)
}

/// A field's value: enough digits to give the same float back.
fn exact(v: f32) -> f64 {
    v.to_string().parse().unwrap_or_else(|_| f64::from(v))
}

fn hex(f: &Function) -> String {
    f.to_bytes().iter().map(|b| format!("{b:02x}")).collect()
}

/// A function of type `kind` whose set 0 is `set` and output goes over
/// `range`; `ranged` has the game read both sets, which are the same.
fn function(kind: FunctionType, set: &Set, range: [f32; 2], ranged: bool) -> Result<Function, String> {
    let blank = Function { kind: FunctionType::Identity, flags: u8::from(ranged), sub_types: [0; 2], range, unknown_0c: [0; 8], payload: Vec::new() };
    let mut f = blank.with_kind(kind).map_err(|e| e.to_string())?;
    for i in 0..2 {
        f.write_set(i, set).map_err(|e| e.to_string())?;
    }
    Ok(f)
}

fn flicker_function(f: &Flicker) -> Result<Function, String> {
    let [minimum, maximum] = f.style.ends;
    let set = Set::Periodic { frequency: f.hertz, phase: 0.0, minimum, maximum };
    let mut out = function(FunctionType::Periodic, &set, [f.low, f.high], false)?;
    out.sub_types = [f.style.wave; 2];
    Ok(out)
}

fn mapping(pairs: Vec<(&str, Value)>) -> Result<Mapping, String> {
    pairs.into_iter().map(|(k, v)| Ok((Yaml::from(k), serde_yaml_ng::to_value(v).map_err(|e| e.to_string())?))).collect()
}

fn yaml_text(doc: &Mapping) -> Result<String, String> {
    serde_yaml_ng::to_string(doc).map_err(|e| e.to_string())
}

const FLICKER_BLOCK: &str = "brightness_animation";

/// The light tag's source: every field a light of the game's sets.
fn light_source(spec: &Spec, gel: Option<&str>, beam: Option<&str>) -> Result<Mapping, String> {
    let ball = spec.shape == SPHERE;
    let colour = spec.colour.map(exact);
    let brightness = exact(spec.brightness);
    let mut fields = vec![
        ("flags", json!(if spec.shadow { 0 } else { 8 })),
        ("kind", json!(SHAPES[spec.shape])),
        ("intensity_bounds", json!([1.0, 1.0])),
        ("shadow_tap_bias", json!("1_tap")),
        ("specular_colour_upper", json!(colour)),
        ("diffuse_colour_upper", json!(colour)),
        ("brightness", json!([brightness, brightness])),
        ("specular_mask", json!(if gel.is_some() { "gel_color" } else { "none" })),
        ("specular_mask_header_value", json!(1.0)),
        ("falloff_geometry", json!(if ball { "spherical" } else { "directional" })),
        ("default_lightmap_setting", json!(spec.bake.placement_word())),
        // The placement says the shape too: these are for a light that
        // takes its tag's.
        ("radius", json!(if ball { exact(spec.reach) } else { 0.0 })),
        ("specular_radius", json!(if ball { exact(spec.reach) } else { 0.0 })),
        ("near_width", json!(exact(spec.near))),
        ("height_stretch", json!(exact(spec.height))),
        ("field_of_view", json!(exact(spec.cone.to_radians()))),
        ("falloff_distance", json!(exact(spec.falloff))),
        ("cutoff_distance", json!(if ball { 0.0 } else { exact(spec.reach) })),
    ];
    if let Some(gel) = gel {
        fields.push(("bitmap", json!(gel)));
    }
    if let Some(beam) = beam {
        fields.push(("mgs2", json!(beam)));
    }
    let blob = format!("{FLICKER_BLOCK}[0].function#data");
    let mut top = Vec::new();
    if let Some(f) = &spec.flicker {
        top.push(("block", json!([{"path": FLICKER_BLOCK, "op": "add"}])));
        fields.push((blob.as_str(), json!(hex(&flicker_function(f)?))));
        // Every light of the tag flickers together, as the game's do.
        fields.push(("animation_flags", json!(["synchronized"])));
    }
    let mut doc = mapping(top)?;
    doc.insert("fields".into(), mapping(fields)?.into());
    Ok(doc)
}

/// The beam's light volume: `like` with its length, width, strength and
/// colour changed.
fn beam_source(b: &Beam, colour: [f32; 3], like: &str) -> Result<String, String> {
    let along = Set::Identity;
    let fading = Set::Linear { slope: -1.0, intercept: 1.0 };
    let mut tint = function(FunctionType::Constant, &Set::Words(vec![0.0]), [0.0; 2], true)?;
    // Two stops of one colour: the range input has nothing to choose.
    tint.flags |= 0x20;
    let argb = colour.iter().fold(0u32, |w, c| w << 8 | (c.clamp(0.0, 1.0) * 255.0).round() as u32);
    for stop in 0..2 {
        tint.set_colour_stop(stop, argb).map_err(|e| e.to_string())?;
    }
    let layer = [
        ("offset", function(FunctionType::Identity, &along, [0.0, b.length], true)?),
        ("radius", function(FunctionType::Identity, &along, [b.start, b.end], true)?),
        ("brightness", function(FunctionType::Linear, &fading, [0.0, b.strength], true)?),
        ("color", tint),
    ];
    let paths = layer.map(|(name, f)| (format!("layers[0].{name}_function#data"), json!(hex(&f))));
    let mut fields = vec![("distance_fade", json!(b.seen.map(exact)))];
    fields.extend(paths.iter().map(|(path, v)| (path.as_str(), v.clone())));
    let mut doc = mapping(vec![("like", json!(like))])?;
    doc.insert("fields".into(), mapping(fields)?.into());
    yaml_text(&doc)
}

// ---- light tags to come ----------------------------------------------------

/// A light tag a package adds and the open map does not hold: its source in
/// the package, which the Lighting tool reads and edits in the tag's place.
#[derive(Clone, Debug)]
pub struct Coming {
    /// `ligh:<path>`.
    pub key: String,
    /// Empty for a tag the level's own save builds in.
    pub package: String,
    /// The source's file in the package.
    source: String,
    doc: Mapping,
    /// Its beam's light volume, which no package holds either.
    beam: Option<String>,
    /// Changed since the file was written: a drag that has not ended.
    unsaved: bool,
}

impl Coming {
    /// Whether the level's own save builds the tag in.
    pub fn is_the_levels(&self) -> bool {
        self.package.is_empty()
    }

    /// What says where the tag is kept.
    pub fn kept_in(&self) -> &str {
        if self.is_the_levels() { "the level" } else { &self.package }
    }

    /// A field the source names. One it leaves to its `like`, or to the
    /// tag's defaults, is null.
    pub(super) fn field(&self, path: &str) -> Value {
        let found = self.doc.get("fields").and_then(|f| f.get(path));
        found.and_then(|v| serde_json::to_value(v).ok()).unwrap_or_default()
    }

    fn adds(line: &Yaml, block: &str) -> bool {
        line.get("path").and_then(Yaml::as_str) == Some(block)
    }

    fn animates(&self, block: &str) -> bool {
        self.doc.get("block").and_then(Yaml::as_sequence).is_some_and(|l| l.iter().any(|line| Self::adds(line, block)))
    }

    pub(super) fn look(&self) -> TagLook {
        TagLook::of(&|path| self.field(path), self.animates(FLICKER_BLOCK) || self.animates("colour_animation"))
    }

    pub(super) fn set(&mut self, path: &str, v: &Value) -> Result<(), String> {
        // A float edited in the tool is written as the 32 bits it is.
        let v = match v {
            Value::Number(n) if n.is_f64() => json!(exact(n.as_f64().unwrap_or_default() as f32)),
            Value::Array(a) => a.iter().map(|x| x.as_f64().map_or_else(|| x.clone(), |x| json!(exact(x as f32)))).collect(),
            v => v.clone(),
        };
        let v = serde_yaml_ng::to_value(v).map_err(|e| format!("{path}: {e}"))?;
        let fields = self.doc.entry("fields".into()).or_insert_with(|| Mapping::new().into());
        fields.as_mapping_mut().ok_or_else(|| format!("{}'s fields are not a mapping", self.source))?.insert(path.into(), v);
        self.unsaved = true;
        Ok(())
    }

    /// Takes the animations the source adds out of it, and names them.
    pub(super) fn take_animation_off(&mut self) -> Vec<&'static str> {
        let mut gone = Vec::new();
        for block in [FLICKER_BLOCK, "colour_animation"] {
            if !self.animates(block) {
                continue;
            }
            if let Some(lines) = self.doc.get_mut("block").and_then(Yaml::as_sequence_mut) {
                lines.retain(|line| !Self::adds(line, block));
            }
            if let Some(fields) = self.doc.get_mut("fields").and_then(Yaml::as_mapping_mut) {
                let of = format!("{block}[");
                fields.retain(|k, _| !k.as_str().is_some_and(|k| k.starts_with(&of)));
            }
            gone.push(block);
        }
        self.unsaved |= !gone.is_empty();
        gone
    }
}

/// The id the open level places light tag to come `key` (`ligh:<path>`) by.
pub(super) fn coming_id(app: &App, key: &str) -> Option<TagId> {
    let key = key.replace('/', "\\");
    app.lighting_tool.coming.iter().find(|(_, c)| c.key.eq_ignore_ascii_case(&key)).map(|(id, _)| *id)
}

/// Writes the light tags to come that changed to their packages.
pub(super) fn keep(app: &mut App) -> Result<(), String> {
    let data = app.data_root();
    let mut changed = false;
    let mut failed = None;
    let mut own = 0;
    for c in app.lighting_tool.coming.values_mut().filter(|c| c.unsaved) {
        c.unsaved = false;
        if c.is_the_levels() {
            own += 1;
            continue;
        }
        let put = yaml_text(&c.doc)
            .and_then(|text| package_doc::put_item_file(&data, &c.package, Kind::Tag, &c.source, Maps::default(), &text).map_err(|e| e.to_string()));
        match put {
            Ok(wrote) => changed |= wrote,
            Err(why) => failed = Some(format!("{}: not written to {}: {why}", c.key, c.package)),
        }
    }
    if own > 0 {
        // The level's file has them as they were at its last save.
        app.lighting_tool.own_edits += own;
        app.sync_added();
    }
    if changed {
        app.packages_changed();
    }
    failed.map_or(Ok(()), Err)
}

impl App {
    /// Names the light tags the enabled packages add for the map just opened
    /// and it does not hold, so its level can place them.
    pub(super) fn expect_package_lights(&mut self, map: &str) {
        let data = self.data_root();
        for package in self.stack_packages() {
            // A package that does not load is named by the packages list.
            let Ok((loaded, _)) = package_doc::loaded_local(&data, &package) else { continue };
            for item in loaded.package.manifest.items.iter().filter(|i| i.kind == Kind::Tag && i.maps.takes(map)) {
                let Some(key) = ::workspace::added_tag(item).filter(|k| k.group == LIGH) else { continue };
                let Ok(id) = self.session.expect_tag(LIGH, &key.path) else { return };
                if !self.session.scenario().is_some_and(|s| s.is_expected(id)) {
                    continue;
                }
                let source = item.source.clone().unwrap_or_default();
                let read = loaded
                    .files
                    .get(&source)
                    .ok_or_else(|| format!("{source} is not in the package"))
                    .and_then(|b| serde_yaml_ng::from_slice::<Mapping>(b).map_err(|e| e.to_string()));
                let doc = match read {
                    Ok(doc) => doc,
                    Err(why) => {
                        self.notice(format!("{map}: light tag {} of {package} does not read ({why})", key.path));
                        continue;
                    }
                };
                let coming = Coming { key: format!("ligh:{}", key.path), package: package.clone(), source, doc, beam: None, unsaved: false };
                self.lighting_tool.coming.insert(id, coming);
            }
        }
    }
}

#[cfg(test)]
#[path = "new_light_tests.rs"]
mod tests;
