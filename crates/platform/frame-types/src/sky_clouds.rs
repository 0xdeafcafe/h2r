//! A map's volumetric cloud layer, as data a content package's `sky-clouds`
//! item sets per map (docs/engine/native-render/post/clouds.md, "The
//! content item").
//!
//! A map whose package names no item has no clouds: [`get`] is `None` and the
//! renderer's cloud passes draw nothing even with the Graphics row on. Every
//! field shapes what one player sees, none is read by the simulation, so the
//! item has client scope. The loader (`game::sky_clouds_package`) installs the
//! map's item with [`set`] at a map load; the renderer reads [`get`] once a
//! frame, so a changed value reaches it at its next frame. A tuning session
//! sets single fields over it with [`set_override`] (`render.param`'s
//! `clouds.<field>`, [`FIELDS`]); they hold across map loads until reset.
//!
//! Lengths are world units (z up; one unit is about 3 m).

use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

/// The first and only `sky-clouds` format.
pub const FORMAT: u32 = 1;

/// Every tunable of a map's cloud layer.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SkyClouds {
    /// [`FORMAT`].
    pub format: u32,
    /// How much of the sky the layer covers, 0 (clear) to 1 (overcast):
    /// about that share of the sky is cloud, the rest clear.
    pub coverage: f32,
    /// The world z of the layer's base.
    pub altitude: f32,
    /// The layer's depth above its base.
    pub thickness: f32,
    /// Extinction per world unit inside a full cloud.
    pub density: f32,
    /// The wind's drift across the weather map, world units a second (x, y).
    pub wind: [f32; 2],
    /// How much the detail noise erodes the shapes' edges, 0 to 1.
    pub detail: f32,
    /// The layer's cloud type, 0 (stratus, low and flat) through 0.5
    /// (cumulus) to 1 (cumulonimbus, the full thickness); the weather map
    /// varies it a quarter either way.
    pub cloud_type: f32,
    /// The look, 0 (cumulus: dense billows whose detail eats the edges
    /// only) to 1 (wispy: the detail frays the whole cloud into strands),
    /// or a blend; chosen per map to match its retail sky.
    pub style: f32,
    /// The layer's mix of decks and towers, 0 (towers: separate cumulus from
    /// the weather map's cells, the `coverage` share of the sky) to 1
    /// (decks: wide stratocumulus sheets from its broad field, torn by gaps,
    /// with towers standing in the gaps), or a blend.
    pub deck: f32,
    /// How many times longer the clouds are drawn out along the wind than
    /// across it, 1 or more (wisps: 3 to 4).
    pub stretch: f32,
    /// How far the detail curls round the shape, 0 to 2, so frayed edges
    /// swirl into strands.
    pub curl: f32,
    /// March every pixel rather than one in four, for a thin wispy layer
    /// whose fine strands the half-size march and its upsample blur (about
    /// four times the march's cost).
    pub full_res: bool,
    /// The world units one tile of the shape noise, the detail noise and the
    /// weather map spans.
    pub shape_size: f32,
    pub detail_size: f32,
    pub weather_size: f32,
    /// The sun's light on the clouds: a tint and a strength, under the
    /// Dynamic lighting's sun and the item's own alike (the map's sky cube
    /// never sets the sun).
    pub sun_tint: [f32; 3],
    pub sun_strength: f32,
    /// The sky's light on the clouds (at a cloud's top) where the map's sky
    /// cube is not drawn (the cube's upper hemisphere otherwise), and the
    /// share of it left at a cloud's base, 0 to 1.
    pub ambient: [f32; 3],
    pub ambient_bottom: f32,
    /// Where the sun is when the Dynamic lighting gives none: azimuth from
    /// +x towards +y and elevation above the horizon, degrees.
    /// `render.clouds` reports the map's sky cube's brightest lobe (its
    /// painted glow) to set them by.
    pub sun_azimuth_deg: f32,
    pub sun_elevation_deg: f32,
    /// How far the march goes; the coverage ends from 35% to 80% of it
    /// across the ground, and the haze thins a cloud with distance.
    pub max_distance: f32,
    /// The elevation, degrees (0 to 90), below which the layer fades into
    /// the sky towards the horizon, so the painted horizon stays.
    pub horizon_fade_deg: f32,
    /// The stored depth at and above which a pixel is sky (no surface stops
    /// the march).
    pub sky_depth: f32,
    /// The strength of the sun's shafts through the gaps, 0 (none) to 4.
    pub shafts: f32,
    /// The edge erosion, 0 to 1: a finer octave of the detail eats a
    /// cloud where it is thin, more at its base than its top, so rims and
    /// bases fray into wisps and a core keeps its shape.
    pub edge: f32,
    /// The edge noise's tile over the detail's, 0.05 to 4 (smaller: finer
    /// strands, seen up close).
    pub edge_size: f32,
    /// How many times longer the detail and the edge noise are drawn out
    /// along the wind than across it, 1 to 16: torn strands streaming
    /// downwind.
    pub streak: f32,
    /// How much thinner the cloud is where the weather's coverage is low
    /// (a sheet's rim, a small cloud), 0 to 1: thin cloud is see-through
    /// and only the fuller banks are solid.
    pub thin: f32,
    /// The powder term's darkening of the single scattering in the cracks
    /// between billows, 0 to 1.
    pub powder: f32,
    /// Each multiple-scattering octave's light over the last's, 0 to 0.95:
    /// higher lifts a thick cloud's shadowed body and lets a sunward edge
    /// glow.
    pub multi: f32,
    /// The light bounced up from the ground and the lower sky at the
    /// layer's base, over the sky cube's horizon ring, 0 to 2.
    pub bounce: f32,
    /// The forward lobe's weight in the phase (the silver lining round a
    /// cloud in front of the sun), 0 to 1; the rest is the broad back lobe.
    pub silver: f32,
    /// The sky cube's light on the clouds, times, 0 to 8: a cloud lit by the
    /// whole painted dome reads about as bright as the dome at 3.
    pub sky_strength: f32,
    /// The cirrus, a thin sheet of streaks above the layer: the share of the
    /// sky it covers, 0 (none) to 1.
    pub cirrus: f32,
    /// The cirrus's world z.
    pub cirrus_altitude: f32,
    /// The world units one tile of the cirrus's streaks spans.
    pub cirrus_size: f32,
    /// How many times longer the cirrus's streaks are along the wind than
    /// across it, 1 to 16.
    pub cirrus_stretch: f32,
}

impl Default for SkyClouds {
    fn default() -> Self {
        Self {
            format: FORMAT,
            coverage: 0.35,
            altitude: 600.0,
            thickness: 450.0,
            density: 0.1,
            wind: [2.0, 0.6],
            detail: 0.5,
            cloud_type: 0.6,
            style: 0.0,
            deck: 0.0,
            stretch: 1.0,
            curl: 0.0,
            full_res: false,
            shape_size: 700.0,
            detail_size: 70.0,
            weather_size: 12000.0,
            sun_tint: [1.0, 0.96, 0.9],
            sun_strength: 1.0,
            ambient: [0.5, 0.56, 0.66],
            ambient_bottom: 0.4,
            sun_azimuth_deg: 45.0,
            sun_elevation_deg: 40.0,
            max_distance: 8000.0,
            horizon_fade_deg: 5.0,
            sky_depth: 0.999,
            shafts: 1.0,
            edge: 0.5,
            edge_size: 0.35,
            streak: 1.0,
            thin: 0.5,
            powder: 0.3,
            multi: 0.7,
            bounce: 0.35,
            silver: 0.5,
            sky_strength: 3.0,
            cirrus: 0.0,
            cirrus_altitude: 4000.0,
            cirrus_size: 12000.0,
            cirrus_stretch: 6.0,
        }
    }
}

impl SkyClouds {
    /// Reads one `sky-clouds` item's text: every field known by name, a field
    /// left out keeps its default, and the values pass [`Self::check`]. The
    /// item's [`PAINTED_KEY`] list is not the layer's; [`painted_clouds`]
    /// reads it.
    pub fn parse(text: &str) -> Result<Self, String> {
        let c: Self = match without_painted(text) {
            Some(rest) => serde_yaml_ng::from_value(rest).map_err(|e| e.to_string())?,
            None => serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?,
        };
        c.check()?;
        Ok(c)
    }

    /// Whether the values are ones the march can run on.
    pub fn check(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!("format {} is not {FORMAT}", self.format));
        }
        let positive = [
            ("thickness", self.thickness),
            ("density", self.density),
            ("shape_size", self.shape_size),
            ("detail_size", self.detail_size),
            ("weather_size", self.weather_size),
            ("max_distance", self.max_distance),
            ("sky_depth", self.sky_depth),
            ("cirrus_size", self.cirrus_size),
        ];
        for (name, v) in positive {
            if !(v.is_finite() && v > 0.0) {
                return Err(format!("{name} must be a number above 0, not {v}"));
            }
        }
        let unit = [
            ("coverage", self.coverage),
            ("detail", self.detail),
            ("cloud_type", self.cloud_type),
            ("style", self.style),
            ("deck", self.deck),
            ("ambient_bottom", self.ambient_bottom),
            ("sky_depth", self.sky_depth),
            ("edge", self.edge),
            ("thin", self.thin),
            ("powder", self.powder),
            ("silver", self.silver),
            ("cirrus", self.cirrus),
        ];
        for (name, v) in unit {
            if !(0.0..=1.0).contains(&v) {
                return Err(format!("{name} must be in 0..=1, not {v}"));
            }
        }
        let finite = [self.altitude, self.wind[0], self.wind[1], self.sun_azimuth_deg, self.cirrus_altitude];
        if finite.iter().any(|v| !v.is_finite()) {
            return Err("altitude, wind, sun_azimuth_deg and cirrus_altitude must be finite".into());
        }
        let ranged = [
            ("edge_size", self.edge_size, 0.05, 4.0),
            ("streak", self.streak, 1.0, 16.0),
            ("cirrus_stretch", self.cirrus_stretch, 1.0, 16.0),
            ("multi", self.multi, 0.0, 0.95),
            ("bounce", self.bounce, 0.0, 2.0),
            ("sky_strength", self.sky_strength, 0.0, 8.0),
        ];
        for (name, v, lo, hi) in ranged {
            if !(lo..=hi).contains(&v) {
                return Err(format!("{name} must be in {lo}..={hi}, not {v}"));
            }
        }
        if !(0.0..=2.0).contains(&self.curl) {
            return Err(format!("curl must be in 0..=2, not {}", self.curl));
        }
        if !(1.0..=16.0).contains(&self.stretch) {
            return Err(format!("stretch must be in 1..=16, not {}", self.stretch));
        }
        if !(0.0..=90.0).contains(&self.horizon_fade_deg) {
            return Err(format!("horizon_fade_deg must be in 0..=90, not {}", self.horizon_fade_deg));
        }
        if !(-90.0..=90.0).contains(&self.sun_elevation_deg) {
            return Err(format!("sun_elevation_deg must be in -90..=90, not {}", self.sun_elevation_deg));
        }
        if !(0.0..=4.0).contains(&self.shafts) {
            return Err(format!("shafts must be in 0..=4, not {}", self.shafts));
        }
        let light = self.sun_tint.iter().chain(&self.ambient).chain([&self.sun_strength]);
        if light.copied().any(|v| !(v.is_finite() && v >= 0.0)) {
            return Err("sun_tint, sun_strength and ambient must be finite and not below 0".into());
        }
        Ok(())
    }

    /// The value of the field `name` names ([`FIELDS`]): a scalar field by
    /// its name, a vector's part as `wind.x`, `sun_tint.r` and the like,
    /// `full_res` as 0 or 1. `None` for a name no field has.
    pub fn field(&self, name: &str) -> Option<f32> {
        if name == "full_res" {
            return Some(if self.full_res { 1.0 } else { 0.0 });
        }
        let mut c = *self;
        c.slot(name).map(|v| *v)
    }

    /// Sets the field `name` names to `value` (`full_res`: on at 0.5 and
    /// over). False for a name no field has; the value is not checked.
    pub fn set_field(&mut self, name: &str, value: f32) -> bool {
        if name == "full_res" {
            self.full_res = value >= 0.5;
            return true;
        }
        match self.slot(name) {
            Some(v) => {
                *v = value;
                true
            }
            None => false,
        }
    }

    fn slot(&mut self, name: &str) -> Option<&mut f32> {
        Some(match name {
            "coverage" => &mut self.coverage,
            "altitude" => &mut self.altitude,
            "thickness" => &mut self.thickness,
            "density" => &mut self.density,
            "wind.x" => &mut self.wind[0],
            "wind.y" => &mut self.wind[1],
            "detail" => &mut self.detail,
            "cloud_type" => &mut self.cloud_type,
            "style" => &mut self.style,
            "deck" => &mut self.deck,
            "stretch" => &mut self.stretch,
            "curl" => &mut self.curl,
            "shape_size" => &mut self.shape_size,
            "detail_size" => &mut self.detail_size,
            "weather_size" => &mut self.weather_size,
            "sun_tint.r" => &mut self.sun_tint[0],
            "sun_tint.g" => &mut self.sun_tint[1],
            "sun_tint.b" => &mut self.sun_tint[2],
            "sun_strength" => &mut self.sun_strength,
            "ambient.r" => &mut self.ambient[0],
            "ambient.g" => &mut self.ambient[1],
            "ambient.b" => &mut self.ambient[2],
            "ambient_bottom" => &mut self.ambient_bottom,
            "sun_azimuth_deg" => &mut self.sun_azimuth_deg,
            "sun_elevation_deg" => &mut self.sun_elevation_deg,
            "max_distance" => &mut self.max_distance,
            "horizon_fade_deg" => &mut self.horizon_fade_deg,
            "sky_depth" => &mut self.sky_depth,
            "shafts" => &mut self.shafts,
            "edge" => &mut self.edge,
            "edge_size" => &mut self.edge_size,
            "streak" => &mut self.streak,
            "thin" => &mut self.thin,
            "powder" => &mut self.powder,
            "multi" => &mut self.multi,
            "bounce" => &mut self.bounce,
            "silver" => &mut self.silver,
            "sky_strength" => &mut self.sky_strength,
            "cirrus" => &mut self.cirrus,
            "cirrus_altitude" => &mut self.cirrus_altitude,
            "cirrus_size" => &mut self.cirrus_size,
            "cirrus_stretch" => &mut self.cirrus_stretch,
            _ => return None,
        })
    }

    /// The document's text: every field, as an item's YAML file holds it.
    pub fn to_yaml(&self) -> String {
        serde_yaml_ng::to_string(self).unwrap_or_default()
    }

    /// The unit vector towards the fallback sun ([`Self::sun_azimuth_deg`],
    /// [`Self::sun_elevation_deg`]), z up.
    pub fn fallback_sun(&self) -> [f32; 3] {
        let (a, e) = (self.sun_azimuth_deg.to_radians(), self.sun_elevation_deg.to_radians());
        [e.cos() * a.cos(), e.cos() * a.sin(), e.sin()]
    }
}

/// Every field a tuning session can set alone, by the name
/// [`SkyClouds::field`] reads (`render.param` lists each as
/// `clouds.<name>`), and what it does: every field of the document but
/// `format`, a vector field by its parts.
pub const FIELDS: &[(&str, &str)] = &[
    ("coverage", "the share of the sky that is cloud, 0 to 1"),
    ("altitude", "the layer's base, world z"),
    ("thickness", "the layer's depth, world units"),
    ("density", "extinction per world unit in a full cloud"),
    ("wind.x", "the drift along x, world units a second"),
    ("wind.y", "the drift along y, world units a second"),
    ("detail", "how much the detail erodes the edges, 0 to 1"),
    ("cloud_type", "0 stratus, 0.5 cumulus, 1 cumulonimbus"),
    ("style", "0 cumulus billows to 1 wisps"),
    ("deck", "0 towers to 1 decks"),
    ("stretch", "drawn out along the wind, 1 to 16"),
    ("curl", "how far the detail and the shape curl, 0 to 2"),
    ("full_res", "march every pixel: 1 on, 0 off"),
    ("shape_size", "world units a tile of the shape noise"),
    ("detail_size", "world units a tile of the detail noise"),
    ("weather_size", "world units a tile of the weather map"),
    ("sun_tint.r", "the sun's tint, red"),
    ("sun_tint.g", "the sun's tint, green"),
    ("sun_tint.b", "the sun's tint, blue"),
    ("sun_strength", "the sun's strength on the clouds"),
    ("ambient.r", "the sky's light on the clouds without a sky cube, red"),
    ("ambient.g", "the sky's light on the clouds, green"),
    ("ambient.b", "the sky's light on the clouds, blue"),
    ("ambient_bottom", "the share of the sky's light at a cloud's base, 0 to 1"),
    ("sun_azimuth_deg", "the fallback sun's azimuth, degrees"),
    ("sun_elevation_deg", "the fallback sun's elevation, degrees"),
    ("max_distance", "how far the march reaches, world units"),
    ("horizon_fade_deg", "the elevation below which the layer fades, degrees"),
    ("sky_depth", "the stored depth that counts as sky"),
    ("shafts", "the sun's shafts through the gaps, 0 to 4"),
    ("edge", "the edge erosion fraying thin rims and bases, 0 to 1"),
    ("edge_size", "the edge noise's tile over the detail's, 0.05 to 4"),
    ("streak", "the detail drawn out along the wind, 1 to 16"),
    ("thin", "how see-through thin cloud is, 0 to 1"),
    ("powder", "the powder's darkening of the cracks, 0 to 1"),
    ("multi", "each multiple-scattering octave over the last, 0 to 0.95"),
    ("bounce", "the bounce at the layer's base over the horizon's light, 0 to 2"),
    ("silver", "the forward lobe's weight, 0 to 1"),
    ("sky_strength", "the sky cube's light on the clouds, times, 0 to 8"),
    ("cirrus", "the cirrus's share of the sky, 0 to 1"),
    ("cirrus_altitude", "the cirrus's world z"),
    ("cirrus_size", "world units a tile of the cirrus's streaks"),
    ("cirrus_stretch", "the cirrus drawn out along the wind, 1 to 16"),
];

/// The layer of the map loaded now; `None`: the map has no clouds.
static CURRENT: RwLock<Option<SkyClouds>> = RwLock::new(None);

/// The fields a tuning session set over the loaded layer, in the order
/// set.
static OVERRIDES: RwLock<Vec<(&'static str, f32)>> = RwLock::new(Vec::new());

/// The layer in force: the loaded one with the session's [`overrides`]
/// over it, each kept only while the layer still passes
/// [`SkyClouds::check`] with it.
pub fn get() -> Option<SkyClouds> {
    loaded().map(|c| with_overrides(c, &overrides()))
}

/// The layer the map load installed, without the session's overrides.
pub fn loaded() -> Option<SkyClouds> {
    *CURRENT.read().unwrap_or_else(|e| e.into_inner())
}

/// `layer` with each of `overrides` over it that keeps it checking.
pub fn with_overrides(layer: SkyClouds, overrides: &[(&str, f32)]) -> SkyClouds {
    let mut out = layer;
    for (name, value) in overrides {
        let mut next = out;
        if next.set_field(name, *value) && next.check().is_ok() {
            out = next;
        }
    }
    out
}

/// The session's overrides: each field set and its value.
pub fn overrides() -> Vec<(&'static str, f32)> {
    OVERRIDES.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Sets the field `name` ([`FIELDS`]) over the loaded layer, live, or
/// (`None`) puts the loaded value back. Refused by name for a field the
/// layer has not, and for a value the layer in force would not pass
/// [`SkyClouds::check`] with.
pub fn set_override(name: &str, value: Option<f32>) -> Result<(), String> {
    let Some(&(key, _)) = FIELDS.iter().find(|(n, _)| *n == name) else {
        return Err(format!("no cloud field {name:?} (sky_clouds::FIELDS)"));
    };
    if let Some(v) = value {
        let mut probe = get().unwrap_or_default();
        probe.set_field(key, v);
        probe.check().map_err(|e| format!("{key} {v}: {e}"))?;
    }
    let mut o = OVERRIDES.write().unwrap_or_else(|e| e.into_inner());
    o.retain(|(n, _)| *n != key);
    if let Some(v) = value {
        o.push((key, v));
    }
    Ok(())
}

/// Makes `clouds` the layer in force (`None`: no clouds); the renderer sees
/// it at its next frame.
pub fn set(clouds: Option<SkyClouds>) {
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = clouds;
}

/// The item's key for the sky model's painted cloud layers the volumetric
/// layer replaces: a list of `shad` tag names (docs/engine/native-render/
/// post/clouds.md, "The painted clouds").
pub const PAINTED_KEY: &str = "painted_clouds";

/// `text` as a YAML value without its [`PAINTED_KEY`], when it has one.
fn without_painted(text: &str) -> Option<serde_yaml_ng::Value> {
    let Ok(serde_yaml_ng::Value::Mapping(mut map)) = serde_yaml_ng::from_str::<serde_yaml_ng::Value>(text) else {
        return None;
    };
    map.remove(PAINTED_KEY)?;
    Some(serde_yaml_ng::Value::Mapping(map))
}

/// The item's [`PAINTED_KEY`] list: the `shad` tag names of the sky
/// model's painted cloud layers, as written (empty when the item has
/// none). Refused when the key holds anything but a list of names.
pub fn painted_clouds(text: &str) -> Result<Vec<String>, String> {
    let Ok(serde_yaml_ng::Value::Mapping(map)) = serde_yaml_ng::from_str::<serde_yaml_ng::Value>(text) else {
        return Ok(Vec::new());
    };
    match map.get(PAINTED_KEY) {
        None | Some(serde_yaml_ng::Value::Null) => Ok(Vec::new()),
        Some(v) => serde_yaml_ng::from_value::<Vec<String>>(v.clone())
            .map_err(|e| format!("{PAINTED_KEY} must be a list of shad tag names: {e}")),
    }
}

/// Whether the shader tag `name` is one of `painted`: the same path, any
/// case, either slash.
pub fn names_painted(painted: &[String], name: &str) -> bool {
    let norm = |s: &str| s.trim().replace('/', "\\").to_ascii_lowercase();
    let name = norm(name);
    painted.iter().any(|p| norm(p) == name)
}

/// The map's painted cloud layers ([`painted_clouds`]), installed with the
/// layer.
static PAINTED: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// Whether the last frame drew the volumetric layer (the Clouds row On and
/// a layer in force); the frame graph notes it each frame.
static DRAWN: AtomicBool = AtomicBool::new(false);

/// The `clouds.hide_painted` toggle: on (the default), the painted cloud
/// layers draw nothing while the volumetric layer draws; off, both draw.
static HIDE_PAINTED: AtomicBool = AtomicBool::new(true);

/// Makes `painted` the map's painted cloud layers.
pub fn set_painted(painted: Vec<String>) {
    *PAINTED.write().unwrap_or_else(|e| e.into_inner()) = painted;
}

/// The map's painted cloud layers.
pub fn painted() -> Vec<String> {
    PAINTED.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Notes whether this frame draws the volumetric layer.
pub fn note_drawn(drawn: bool) {
    DRAWN.store(drawn, Ordering::Relaxed);
}

/// Whether the last frame drew the volumetric layer.
pub fn drawn() -> bool {
    DRAWN.load(Ordering::Relaxed)
}

/// Sets the `clouds.hide_painted` toggle.
pub fn set_hide_painted(on: bool) {
    HIDE_PAINTED.store(on, Ordering::Relaxed);
}

/// The `clouds.hide_painted` toggle.
pub fn hide_painted() -> bool {
    HIDE_PAINTED.load(Ordering::Relaxed)
}

/// Whether a sky part drawn with the shader tag `name` is left out: the
/// volumetric layer draws ([`drawn`]), the toggle is on and the map's item
/// lists the shader as a painted cloud layer.
pub fn hides(drawn: bool, toggle: bool, painted: &[String], name: &str) -> bool {
    drawn && toggle && names_painted(painted, name)
}

/// [`hides`] for this frame: the last frame's [`drawn`], the toggle and
/// the map's [`painted`] list.
pub fn hides_now(name: &str) -> bool {
    drawn() && hide_painted() && names_painted(&PAINTED.read().unwrap_or_else(|e| e.into_inner()), name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_check_and_a_field_left_out_keeps_its_default() {
        assert_eq!(SkyClouds::default().check(), Ok(()));
        let c = SkyClouds::parse("format: 1\ncoverage: 0.7\n").unwrap();
        assert_eq!(c.coverage, 0.7);
        assert_eq!(c.altitude, SkyClouds::default().altitude);
        assert_eq!(SkyClouds::parse("").unwrap_or_default(), SkyClouds::default());
    }

    #[test]
    fn a_bad_value_or_an_unknown_field_is_refused_by_name() {
        assert!(SkyClouds::parse("coverag: 0.5\n").is_err());
        assert!(SkyClouds::parse("coverage: 1.5\n").unwrap_err().contains("coverage"));
        assert!(SkyClouds::parse("thickness: 0\n").unwrap_err().contains("thickness"));
        assert!(SkyClouds::parse("format: 2\n").unwrap_err().contains("format"));
        assert!(SkyClouds::parse("sun_elevation_deg: 120\n").unwrap_err().contains("sun_elevation_deg"));
        assert!(SkyClouds::parse("cloud_type: 1.2\n").unwrap_err().contains("cloud_type"));
        assert!(SkyClouds::parse("style: 2\n").unwrap_err().contains("style"));
        assert!(SkyClouds::parse("curl: -1\n").unwrap_err().contains("curl"));
        assert!(SkyClouds::parse("curl: 2.5\n").unwrap_err().contains("curl"));
        assert_eq!(SkyClouds::parse("curl: 1.6\n").map(|c| c.curl), Ok(1.6));
        assert!(SkyClouds::parse("deck: 1.5\n").unwrap_err().contains("deck"));
        assert!(SkyClouds::parse("stretch: 0.5\n").unwrap_err().contains("stretch"));
        assert!(SkyClouds::parse("ambient_bottom: -0.1\n").unwrap_err().contains("ambient_bottom"));
        assert!(SkyClouds::parse("horizon_fade_deg: 95\n").unwrap_err().contains("horizon_fade_deg"));
        assert!(SkyClouds::parse("ambient: [0.5, -1, 0.5]\n").unwrap_err().contains("ambient"));
    }

    #[test]
    fn the_fallback_sun_is_a_unit_vector_up_by_its_elevation() {
        let c = SkyClouds { sun_azimuth_deg: 90.0, sun_elevation_deg: 30.0, ..Default::default() };
        let s = c.fallback_sun();
        assert!((s.iter().map(|v| v * v).sum::<f32>() - 1.0).abs() < 1e-6);
        assert!(s[0].abs() < 1e-6 && (s[2] - 0.5).abs() < 1e-6 && s[1] > 0.0, "{s:?}");
    }

    /// Every field the tuning names reads and writes the document's own,
    /// and no other name does.
    #[test]
    fn every_field_reads_and_writes_by_its_name() {
        let base = SkyClouds::default();
        for (name, _) in FIELDS {
            let mut c = base;
            let was = c.field(name).unwrap_or_else(|| panic!("{name} reads"));
            let to = if *name == "full_res" { 1.0 } else { was + 0.25 };
            assert!(c.set_field(name, to), "{name} writes");
            assert_eq!(c.field(name), Some(to), "{name}");
            assert_ne!(c, base, "{name} changes the document");
        }
        assert_eq!(base.field("format"), None);
        assert!(!SkyClouds::default().set_field("nope", 1.0));
        let yaml = base.to_yaml();
        assert_eq!(SkyClouds::parse(&yaml), Ok(base), "the dump reads back: {yaml}");
    }

    /// An override is applied over the loaded layer, a bad one is refused
    /// by name, and a reset puts the loaded value back.
    #[test]
    fn an_override_sets_one_field_over_the_layer_and_a_reset_clears_it() {
        let layer = SkyClouds { coverage: 0.4, ..Default::default() };
        let o = [("coverage", 0.8), ("thickness", -5.0), ("wind.x", 7.0)];
        let c = with_overrides(layer, &o);
        assert_eq!((c.coverage, c.thickness, c.wind[0]), (0.8, layer.thickness, 7.0), "a value that fails the check is skipped");
        assert!(set_override("coverag", Some(0.5)).unwrap_err().contains("coverag"));
        assert!(set_override("coverage", Some(1.5)).unwrap_err().contains("coverage"));
    }

    /// The painted list is the item's, not the layer's: the layer reads the
    /// same with or without it, and a list that is not names is refused.
    #[test]
    fn the_painted_list_reads_apart_from_the_layer() {
        let with = "format: 1\ncoverage: 0.2\npainted_clouds:\n  - scenarios\\skies\\a\\shaders\\a_cloudcover\n";
        let c = SkyClouds::parse(with).unwrap();
        assert_eq!(c.coverage, 0.2);
        assert_eq!(painted_clouds(with).unwrap(), [r"scenarios\skies\a\shaders\a_cloudcover"]);
        assert_eq!(painted_clouds("format: 1\n").unwrap(), Vec::<String>::new());
        assert_eq!(painted_clouds("").unwrap(), Vec::<String>::new());
        assert!(painted_clouds("painted_clouds: 3\n").unwrap_err().contains("painted_clouds"));
        assert!(SkyClouds::parse("painted_clouds: []\ncoverag: 0.5\n").is_err(), "an unknown field is still refused");
        assert!(SkyClouds::parse("painted_clouds: []\ncoverage: 1.5\n").unwrap_err().contains("coverage"));
    }

    /// A painted layer is left out only while the volumetric layer draws
    /// and the toggle is on, matched by its whole tag name in any case and
    /// with either slash.
    #[test]
    fn a_painted_layer_hides_only_under_the_volumetric_layer_with_the_toggle_on() {
        let painted = vec![r"scenarios\skies\multi\halo\coagulation\shaders\coag_cloudcover".to_owned()];
        let cover = r"Scenarios\Skies\multi\halo\coagulation\shaders\COAG_cloudcover";
        assert!(hides(true, true, &painted, cover));
        assert!(hides(true, true, &painted, "scenarios/skies/multi/halo/coagulation/shaders/coag_cloudcover"));
        assert!(!hides(false, true, &painted, cover), "no volumetric layer: the painted one draws");
        assert!(!hides(true, false, &painted, cover), "toggle off: both draw");
        assert!(!hides(true, true, &painted, r"scenarios\skies\multi\halo\coagulation\shaders\coag_stars"));
        assert!(!hides(true, true, &painted, r"scenarios\skies\multi\halo\coagulation\shaders\coag_cloudcover2"), "the whole name");
        assert!(!hides(true, true, &[], cover));
    }

    #[test]
    fn set_and_get_round_trip_and_none_is_no_clouds() {
        set(Some(SkyClouds::default()));
        assert_eq!(get(), Some(SkyClouds::default()));
        set(None);
        assert_eq!(get(), None);
    }
}
