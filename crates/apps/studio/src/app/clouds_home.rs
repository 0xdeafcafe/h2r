//! Where the clouds a person changes are kept, so one set of cards, numbers
//! and marks changes either (docs/apps/studio/clouds-editor.md, "Two homes").
//! A level has one kind: clouds with depth, in a tag of its own, or a layer
//! painted in a sky of its own, which a build gives its depth. A painted layer
//! is shown here as a layer with depth would say it. What it has none of is
//! named by [`lacks`], and is never set.

use sky_clouds::SkyClouds;
use sky_edit::{Clouds, Kind, Layer, Op, Sky, Worth, day};

use super::clouds::{self, CloudTag};
use super::clouds_hands;
use super::clouds_style::{self, STYLES, Style};
use super::{App, sky_list::Item};

/// Where the level's clouds are kept.
#[derive(Clone, Debug, PartialEq)]
pub enum Home {
    /// Its cloud tag.
    Tag(Box<CloudTag>),
    /// The layer of its own sky with this id.
    Sky(String),
    /// It has none yet. They go in its own sky.
    Bare,
}

/// Why a painted layer has none of a number.
const FLAT: &str = "These clouds are painted on the level's sky, which is flat. A build gives them their depth";
const LIT: &str = "The level's own sky lights these: change its sun and its light in the Sky tab";
const HIGH: &str = "Painted clouds have no streaks of their own over them. Add another layer of clouds in the Sky tab";
const FAR: &str = "Painted clouds go all the way to the horizon";
const EDGES: &str = "Painted clouds have one number for their edges: Broken up";

/// The fields of a layer with depth a painted one has, by what it is.
const HAS: [&str; 12] = [
    "coverage", "altitude", "shape_size", "detail", "style", "stretch", "wind.x", "wind.y", "sun_tint.r", "sun_tint.g", "sun_tint.b", "sun_strength",
];

/// Why a painted layer has none of `field`, or `None` when it has it.
pub fn lacks(field: &str) -> Option<&'static str> {
    if HAS.contains(&field) {
        return None;
    }
    Some(match field {
        f if f.starts_with("cirrus") => HIGH,
        "weather_size" | "max_distance" | "horizon_fade_deg" => FAR,
        "softness" | "edge" | "edge_size" | "streak" | "curl" | "thin" | "detail_size" => EDGES,
        "thickness" | "density" | "opacity" | "cloud_type" | "deck" | "offset.x" | "offset.y" | "own_place" => FLAT,
        _ => LIT,
    })
}

/// How large a painted cloud is to one with depth of the same kind, and how
/// high: a painted sky is drawn from the level's middle, so it is the same to
/// the eye when both are as many times smaller.
const SIZE: f32 = 260.0 / 1_800.0;
const HEIGHT: f32 = 240.0 / 1_400.0;

/// The painted layer `had` in a style.
fn painted(had: &Clouds, towards: f32, style: &Style) -> Clouds {
    if style.values.is_none() {
        return Clouds { cover: 0.0.into(), ..had.clone() };
    }
    let to = clouds_style::styled(&SkyClouds::default(), style);
    Clouds {
        cover: to.coverage.into(),
        height: (to.altitude * HEIGHT).round().into(),
        size: (to.shape_size * SIZE).round(),
        ragged: to.detail,
        wisps: to.style,
        stretch: to.stretch,
        along: if to.stretch > 1.0 { towards } else { had.along },
        ..had.clone()
    }
}

/// The nearest layer of clouds that shows, or the nearest there is.
fn nearest(sky: &Sky) -> Option<&Layer> {
    let of = |hidden: bool| sky.layers.iter().rev().find(|l| l.hidden == hidden && matches!(l.kind, Kind::Clouds(_)));
    of(false).or_else(|| of(true))
}

fn clouds_of(layer: &Layer) -> Option<&Clouds> {
    if let Kind::Clouds(clouds) = &layer.kind { Some(clouds) } else { None }
}

/// The painted layer as one with depth would say it, at `hour`.
fn as_deep(sky: &Sky, layer: &Layer, hour: f32) -> Option<SkyClouds> {
    let clouds = clouds_of(layer)?;
    let mut out = SkyClouds {
        coverage: day::at(&clouds.cover, hour),
        altitude: day::at(&clouds.height, hour),
        shape_size: clouds.size,
        detail: clouds.ragged,
        style: clouds.wisps,
        stretch: clouds.stretch,
        sun_tint: day::at(&layer.tint, hour),
        sun_strength: day::at(&layer.strength, hour),
        own_place: true,
        ..SkyClouds::default()
    };
    for (field, v) in clouds_hands::blown(day::at(&sky.wind.towards, hour), day::at(&clouds.drift, hour)) {
        out.set_field(field, v);
    }
    Some(out)
}

/// `sky` with the numbers of `to` its layer `id` has, where they are not those
/// of `was`.
fn taken(sky: &Sky, id: &str, was: &SkyClouds, to: &SkyClouds, hour: f32) -> Result<Sky, String> {
    let mut next = sky.clone();
    let moved = clouds::changed(was, to);
    let has = |field: &str| moved.contains(&field);
    let mut dial = |name: String, v: Worth| -> Result<(), String> {
        let op = next.turn_dial(&name, hour, v).map_err(|e| e.to_string())?;
        next.apply(&op).map(drop).map_err(|e| e.to_string())
    };
    let number = |value: f32| Worth::Number { value, range: [0.0, 0.0], unit: "" };
    if has("coverage") {
        dial(format!("{id}.cover"), number(to.coverage))?;
    }
    if has("altitude") {
        dial(format!("{id}.height"), number(to.altitude.max(1.0)))?;
    }
    if has("sun_strength") {
        dial(format!("{id}.strength"), number(to.sun_strength))?;
    }
    if ["sun_tint.r", "sun_tint.g", "sun_tint.b"].into_iter().any(has) {
        dial(format!("{id}.tint"), Worth::Colour(to.sun_tint))?;
    }
    if has("wind.x") || has("wind.y") {
        let ((_, speed_was), (towards, speed)) = (clouds_hands::blows(was), clouds_hands::blows(to));
        dial("wind.towards".into(), number(towards))?;
        if (speed - speed_was).abs() > 1e-4 {
            dial(format!("{id}.drift"), number(speed))?;
        }
    }
    let towards = day::at(&next.wind.towards, hour);
    let mut layer = next.layer(id).cloned().ok_or("The clouds are not in the sky any more")?;
    if let Kind::Clouds(clouds) = &mut layer.kind {
        clouds.size = to.shape_size;
        clouds.ragged = to.detail;
        clouds.wisps = to.style;
        clouds.stretch = to.stretch;
        if to.stretch > 1.0 && (has("stretch") || has("wind.x") || has("wind.y")) {
            clouds.along = towards;
        }
    }
    next.apply(&Op::PutLayer { layer, at: None }).map_err(|e| e.to_string())?;
    Ok(next)
}

/// The edits that make `next` of `sky`: the layer `id`, and the wind.
fn edits(sky: &Sky, next: &Sky, id: &str) -> Vec<Op> {
    let layer = next.layer(id).filter(|layer| sky.layer(id) != Some(*layer));
    let layer = layer.map(|layer| Op::PutLayer { layer: layer.clone(), at: None });
    let wind = (next.wind != sky.wind).then(|| Op::Wind { wind: next.wind.clone() });
    layer.into_iter().chain(wind).collect()
}

/// Where the level's clouds are. The layer that is picked in the sky's list
/// leads where there are several.
pub fn home(app: &mut App) -> Result<Home, String> {
    let picked = app.sky_picked().lead().and_then(Item::layer).map(str::to_owned);
    if let Some(sky) = app.level_sky() {
        let picked = picked.and_then(|id| sky.layer(&id)).filter(|layer| clouds_of(layer).is_some());
        if let Some(layer) = picked.or_else(|| nearest(sky)) {
            return Ok(Home::Sky(layer.id.clone()));
        }
    }
    if clouds::in_its_sky(app) {
        return Ok(Home::Bare);
    }
    clouds::find(app).map(|tag| Home::Tag(Box::new(tag)))
}

impl Home {
    /// The clouds as they are. None where there are none yet.
    pub fn now(&self, app: &App) -> Option<SkyClouds> {
        match self {
            Home::Tag(tag) => clouds::now(app, tag).filter(|_| tag.found()),
            Home::Sky(id) => {
                let sky = app.level_sky()?;
                as_deep(sky, sky.layer(id)?, app.sky_hour())
            }
            Home::Bare => None,
        }
    }

    /// They are painted, so they have no depth.
    pub fn is_flat(&self) -> bool {
        matches!(self, Home::Sky(_) | Home::Bare)
    }

    /// Why a number cannot be changed here.
    pub fn off(&self, field: &str) -> Option<&'static str> {
        if self.is_flat() { lacks(field) } else { None }
    }

    /// Sets fields, or puts each back that has none given. `begin` begins a
    /// step of Undo, and the rest of a drag joins it.
    pub fn set(&self, app: &mut App, fields: &[(&str, Option<f32>)], label: &str, begin: bool) -> Result<(), String> {
        let id = match self {
            Home::Tag(_) => {
                return match fields {
                    // The sun is dimmer under more cloud.
                    [(clouds::COVERAGE, cover)] => clouds::set_cover(app, *cover, begin).map(drop),
                    _ => clouds::set_fields(app, fields, label, begin).map(drop),
                };
            }
            Home::Bare => return Err("Add clouds to this level first".into()),
            Home::Sky(id) => id,
        };
        if let Some(why) = fields.iter().find_map(|(field, _)| lacks(field)) {
            return Err(why.to_owned());
        }
        let (hour, sky) = (app.sky_hour(), app.own_sky()?);
        let was = self.now(app).ok_or("The clouds are not in the sky any more")?;
        let usual = as_deep(&sky, &Layer::new(id.as_str(), Kind::Clouds(Clouds::default())), hour).unwrap_or(was);
        let mut to = was;
        for (field, value) in fields {
            let value = value.or_else(|| usual.field(field)).ok_or_else(|| format!("no cloud field {field:?}"))?;
            to.set_field(field, value);
        }
        let next = taken(&sky, id, &was, &to, hour)?;
        let drag = if begin { app.sky_list.next_drag() } else { app.sky_list.drags };
        app.level_sky_drag(&edits(&sky, &next, id), drag)
    }

    /// The style they are in, if it is one's exactly.
    pub fn style(&self, app: &App) -> Option<&'static Style> {
        match self {
            Home::Tag(_) => clouds_style::matching(&self.now(app)?).and_then(clouds_style::style),
            Home::Sky(id) => {
                let sky = app.level_sky()?;
                let had = clouds_of(sky.layer(id)?)?;
                let towards = day::at(&sky.wind.towards, app.sky_hour());
                STYLES.iter().find(|style| painted(had, towards, style) == *had)
            }
            Home::Bare => None,
        }
    }

    /// The level's own sky with its clouds in `style`, whose they are.
    fn styled_sky(&self, app: &App, style: &Style) -> Option<(Sky, Vec<Op>)> {
        let sky = app.level_sky().cloned().unwrap_or_default();
        let towards = day::at(&sky.wind.towards, app.sky_hour());
        let layer = match self {
            Home::Tag(_) => return None,
            Home::Sky(id) => {
                let mut layer = sky.layer(id)?.clone();
                let had = clouds_of(&layer)?.clone();
                layer.kind = Kind::Clouds(painted(&had, towards, style));
                layer.hidden = false;
                layer
            }
            Home::Bare => {
                let had = nearest(&sky).and_then(clouds_of).cloned().unwrap_or_default();
                let id = nearest(&sky).map_or_else(|| sky.free_id("clouds"), |layer| layer.id.clone());
                Layer::new(id, Kind::Clouds(painted(&had, towards, style)))
            }
        };
        let op = Op::PutLayer { layer, at: None };
        let mut next = sky;
        next.apply(&op).ok()?;
        Some((next, vec![op]))
    }

    /// The clouds in `style`, one step of Undo. A level with none is given
    /// them.
    pub fn wear(&self, app: &mut App, style: &'static Style) -> Result<(), String> {
        if let Home::Tag(tag) = self {
            if !tag.found() {
                let said = clouds::add(app)?;
                app.info(said);
            }
            return clouds_style::apply(app, style.name).map(drop);
        }
        let (sky, ops) = self.styled_sky(app, style).ok_or("The clouds are not in the sky any more")?;
        if app.level_sky().is_none() { app.level_sky_wear(sky) } else { app.level_sky_edit_all(&ops) }
    }

    /// Shows the level with its clouds in `style`, asked for each frame.
    pub fn show(&self, app: &mut App, style: &Style) {
        if let Home::Tag(_) = self {
            let base = self.now(app).unwrap_or_default();
            clouds::show_now(app, clouds_style::styled(&base, style));
            return;
        }
        if let Some((sky, _)) = self.styled_sky(app, style) {
            app.sky_show(sky);
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The clouds are painted in the level's own sky, so they have no depth of
    /// their own and no place to be dragged to.
    pub fn clouds_flat(&mut self) -> bool {
        home(self).is_ok_and(|home| home.is_flat())
    }

    /// The level's clouds as they are, of either kind.
    pub fn clouds_layer(&mut self) -> Option<SkyClouds> {
        home(self).ok()?.now(self)
    }

    /// The kind of clouds the level has, as the Clouds tab says it.
    pub fn clouds_said(&mut self) -> Option<String> {
        let home = home(self).ok()?;
        let now = home.now(self)?;
        let cover = format!("{:.0}%", now.coverage * 100.0);
        Some(match home.style(self) {
            Some(style) => style.label.to_owned(),
            None => format!("{cover} of the sky"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sky() -> (Sky, String) {
        let sky = Sky::default();
        let id = nearest(&sky).expect("clouds").id.clone();
        (sky, id)
    }

    #[test]
    fn a_painted_layer_takes_each_number_it_has_and_is_read_back() {
        let (sky, id) = sky();
        let was = as_deep(&sky, sky.layer(&id).unwrap(), 13.0).unwrap();
        for (field, v) in [("coverage", 0.8), ("altitude", 500.0), ("shape_size", 90.0), ("detail", 0.2), ("style", 0.7), ("stretch", 3.0), ("sun_strength", 0.5), ("sun_tint.g", 0.25)] {
            assert_eq!(lacks(field), None);
            let mut to = was;
            assert!(to.set_field(field, v));
            let next = taken(&sky, &id, &was, &to, 13.0).unwrap();
            let is = as_deep(&next, next.layer(&id).unwrap(), 13.0).unwrap();
            assert!((is.field(field).unwrap() - v).abs() < 1e-3, "{field}: {is:?}");
            assert_eq!(edits(&sky, &next, &id).len(), 1, "{field}");
        }
    }

    #[test]
    fn a_wind_is_the_skys_way_and_the_layers_speed() {
        let (sky, id) = sky();
        let was = as_deep(&sky, sky.layer(&id).unwrap(), 13.0).unwrap();
        let mut to = was;
        for (field, v) in clouds_hands::blown(90.0, 5.0) {
            to.set_field(field, v);
        }
        let next = taken(&sky, &id, &was, &to, 13.0).unwrap();
        assert!((day::at(&next.wind.towards, 13.0) - 90.0).abs() < 0.01);
        let Kind::Clouds(clouds) = &next.layer(&id).unwrap().kind else { panic!("clouds") };
        assert!((day::at(&clouds.drift, 13.0) - 5.0).abs() < 0.01);
        assert_eq!(next.wind.speed, sky.wind.speed, "the level's wind is as strong as it was");
        assert_eq!(edits(&sky, &next, &id).len(), 2);
    }

    #[test]
    fn every_other_number_says_why_it_has_none() {
        for (field, _) in sky_clouds::FIELDS {
            assert_eq!(lacks(field).is_none(), HAS.contains(field), "{field}");
        }
        assert!(lacks("cirrus").unwrap().contains("another layer"));
        assert!(lacks("thickness").unwrap().contains("flat"));
    }

    #[test]
    fn every_style_is_another_and_a_sky_takes_it() {
        let (sky, id) = sky();
        let had = clouds_of(sky.layer(&id).unwrap()).unwrap();
        let mut all: Vec<Clouds> = Vec::new();
        for style in &STYLES {
            let to = painted(had, 0.0, style);
            assert!(!all.contains(&to), "{}", style.name);
            let layer = Layer::new(id.as_str(), Kind::Clouds(to.clone()));
            sky.clone().apply(&Op::PutLayer { layer, at: None }).expect(style.name);
            assert_eq!(painted(&to, 0.0, style), to, "it is known by its numbers");
            all.push(to);
        }
    }
}
