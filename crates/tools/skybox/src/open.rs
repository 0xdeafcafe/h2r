//! A sky of the game's as a document: each part of its model a piece, where
//! it is.

use sky_edit::{Backdrop, Clock, Cut, Day, Fog, Kind, Layer, Lit, Path, Piece, Sky, Sun, Tint};
use tags::defs::Record;

use crate::cut::Cutter;
use crate::library::whole_cut;
use crate::light::LevelLight;
use crate::record::{block, float, floats, int, key, names, read};
use crate::{Result, Sources, bad};

/// The sky's own colour behind everything is used.
const CLEARS: i64 = 1 << 5;

/// A sky opened as a scene.
#[derive(Clone, Debug, PartialEq)]
pub struct Opened {
    pub sky: Sky,
    /// Its fog, which it gives the whole level and `sky` is without: a level
    /// it is put in may keep its own.
    pub fog: Option<Fog>,
    /// What of it did not come across, a line each.
    pub notes: Vec<String>,
}

/// How large a sky tag has its model.
pub(crate) fn scale_of(sky: &Record) -> f32 {
    match float(sky, "model_scale") {
        s if s > 0.0 => s,
        _ => 1.0,
    }
}

/// A game's colour in linear light.
fn linear(c: [f32; 3]) -> [f32; 3] {
    c.map(|v| v.clamp(0.0, 1.0).powf(2.2))
}

fn turn(degrees: f32) -> f32 {
    (degrees + 180.0).rem_euclid(360.0) - 180.0
}

/// The fog the tag `rec` gives a level that has none of its own. The game
/// mixes the first element of each sky one sees.
fn foggy(rec: &Record) -> Option<Fog> {
    let fog = block(rec, "fog_a").first()?;
    let thickest = float(fog, "max_density").clamp(0.0, 1.0);
    let starts = float(fog, "start_distance").clamp(0.0, 9e4);
    let full = float(fog, "opaque_distance").clamp(starts + 1.0, 1e5);
    let colour = Tint::Own(linear(floats(fog, "color")).into());
    (thickest > 0.0).then(|| Fog { colour, ..Fog::everywhere("fog", starts, full, thickest) })
}

/// The light the tag `rec` gives, as a document of nothing else has it. The
/// level's lightmap was baked under it.
fn lit(rec: &Record) -> Sky {
    let round = float(rec, "rotation").to_degrees();
    let (mut sun, mut day) =
        (Sun { size: 0.0.into(), glow: 0.0.into(), redden: 0.0.into(), ..Sun::default() }, Day::default());
    day.clock = Clock::Still { hour: 12.0 };
    match block(rec, "lights").first() {
        Some(light) => {
            let azimuth = turn(float(light, "yaw").to_degrees() + round);
            day.path = Path::Fixed { azimuth, up: float(light, "pitch").to_degrees().clamp(-90.0, 90.0) };
            if let Some(p) = block(light, "parameters").first() {
                sun.colour = linear(floats(p, "color")).into();
                sun.strength = float(p, "power").clamp(0.0, 8.0).into();
            }
        }
        None => sun.strength = 0.0.into(),
    }
    let all_round = linear(floats(rec, "fallback_color"));
    Sky {
        day,
        sun,
        backdrop: Backdrop::Plain([0.0; 3].into()),
        horizon: false,
        layers: Vec::new(),
        light: Lit { above: Some(all_round.into()), below: Some(all_round.into()), ..Lit::default() },
        ..Sky::default()
    }
}

/// The light the level `map` was baked under, as its sky tag `path` has it.
pub fn light(sources: &mut dyn Sources, map: &str, path: &str) -> Result<LevelLight> {
    let rec = read(sources.map(map)?, &key(b"sky ", path))?;
    let now = lit(&rec);
    let light = now.at(12.0, 0.0, None).map_err(|e| bad(e.to_string()))?.light();
    Ok(LevelLight::of(&light))
}

/// The sky tag `path` of `map`.
pub fn open(cutter: &mut Cutter, sources: &mut dyn Sources, map: &str, path: &str) -> Result<Opened> {
    let tag = key(b"sky ", path);
    let rec = read(sources.map(map)?, &tag)?;
    let model = names(&rec, "model").ok_or_else(|| bad(format!("{tag} has no model")))?;
    let scale = scale_of(&rec);
    let mut notes = Vec::new();
    let plain = if int(&rec, "flags") & CLEARS != 0 { linear(floats(&rec, "clear_color")) } else { [0.0; 3] };
    let mut sky = Sky {
        backdrop: Backdrop::Plain(plain.into()),
        turn: turn(float(&rec, "rotation").to_degrees()),
        follows: float(&rec, "camera_translation_scale").clamp(-1.0, 1.0),
        ..lit(&rec)
    };
    let read = cutter.model(sources, map, &model.path)?;
    for part in &read.parts {
        let name = part.shader.path.rsplit('\\').next().unwrap_or("piece");
        if cutter.look(sources, map, &part.shader)?.is_none() {
            notes.push(format!("{name} has nothing to draw in a sky, and the game does not draw it"));
            continue;
        }
        if sky.layers.len() >= sky_edit::piece::MAX_PIECES {
            notes.push(format!("{name} and what is after it: a sky holds {} pieces", sky_edit::piece::MAX_PIECES));
            break;
        }
        let cut = Cut::Game(whole_cut(map, &model.path, part));
        let mut piece = Piece::new(cut, part.shape.middle().map(|v| v * scale));
        piece.size = scale.into();
        let id = sky.free_id(name);
        sky.layers.push(Layer::new(id, Kind::Piece(piece)));
    }
    sky.check().map_err(|e| bad(format!("{tag}: {e}")))?;
    Ok(Opened { fog: foggy(&rec), sky, notes })
}

/// How near the nearest surface of the sky `path` is to the eye, as its tag
/// has it: past all of its level. Nothing when the game draws none of it.
pub fn nearest(cutter: &mut Cutter, sources: &mut dyn Sources, map: &str, path: &str) -> Result<Option<f32>> {
    let tag = key(b"sky ", path);
    let rec = read(sources.map(map)?, &tag)?;
    let Some(model) = names(&rec, "model") else { return Ok(None) };
    let scale = scale_of(&rec);
    Ok(cutter.model(sources, map, &model.path)?.nearest().map(|far| far * scale))
}
