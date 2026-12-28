//! A map's volumetric cloud layer, as the map's `clds` tag holds it
//! (docs/engine/native-render/post/clouds.md, "The cloud tag").
//!
//! A map with no `clds` tag has no clouds: [`get`] is `None` and the
//! renderer's cloud passes draw nothing even with the Graphics row on. Every
//! field shapes what one player sees, none is read by the simulation. The
//! loader (`game_core::sky_tag_store`) installs the map's tag with [`set`] at a
//! map load and again whenever a live edit writes the tag; the renderer
//! reads [`get`] once a frame, so a changed value reaches it at its next
//! frame. A tuning session sets single fields over it with
//! [`set_override`] (`render.param`'s `clouds.<field>`, [`FIELDS`]); they
//! hold across map loads until reset. [`tag`] is the group's byte layout.
//!
//! [`SkyClouds::parse`] reads the same fields as a YAML document: the form
//! a converted store level's `clouds.yaml` and a Halo 3 level's `[clouds]`
//! take, and what `render.clouds` dumps.
//!
//! Lengths are world units (z up; one unit is about 3 m).

use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

pub mod tag;

// The tag definitions for `tag`'s test of the `clds` file.
#[cfg(test)]
tag_defs_data::install_for_tests!();

/// The first and only format of the YAML document.
pub const FORMAT: u32 = 1;

/// Names a saved document may still hold and no layer reads: the dials of
/// a blend between painted clouds and clouds with depth. A sky has one kind
/// of cloud, and a layer that stands in for painted clouds takes its shape
/// from the painting itself, or all of it from its own fields
/// ([`SkyClouds::own_place`]).
pub const RETIRED: [&str; 13] = [
    "keep_painted",
    "blend_low_deg",
    "blend_high_deg",
    "paint_shape",
    "paint_mean",
    "paint_spread",
    "paint_gain",
    "paint_detail",
    "paint_height",
    "paint_slant",
    "paint_clear_share",
    "paint_opaque_share",
    "paint_grain",
];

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
    /// Over a sky whose painted clouds the layer stands in for, place its own
    /// by its cover and its noise rather than where the painting has them.
    /// The painted ones are left out either way.
    pub own_place: bool,
    /// The world units one tile of the shape noise, the detail noise and the
    /// weather map spans.
    pub shape_size: f32,
    pub detail_size: f32,
    pub weather_size: f32,
    /// The sun's light on the clouds: a tint and a strength, under the
    /// Dynamic lighting's sun and the tag's own alike (the map's sky cube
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
    /// The edge's softness, 0.1 to 1: the share of the eroded cloud over
    /// which the density rises to full. Low is a solid body with a crisp
    /// rim; high (0.8 to 1) a soft shell that thins into the sky, Halo
    /// 2's veil.
    pub softness: f32,
    /// The contrast, 0 to 1: the volumetric light's luma pulled towards
    /// [`Self::mid_tone`]'s (`L' = m + contrast (L - m)`); 1 leaves it, a
    /// painted veil's spread is about 0.4.
    pub contrast: f32,
    /// The opacity a full column of the layer reaches, 0 to 0.95: the
    /// march's density is set from it and the thickness
    /// (`native_render::clouds::light::density_of`). 0 leaves
    /// [`Self::density`] in force.
    pub opacity: f32,
    /// The paint grade, 0 to 1: the volumetric light (0) blended to the
    /// painted tones (1), [`Self::shadow_tone`] through
    /// [`Self::mid_tone`] to [`Self::lit_tone`] by how lit each part is.
    pub paint: f32,
    /// How far the sky tints the painted tones, 0 to 1: the lit tone
    /// warmed by the sky's glow on the sun's side, the shadow tone cooled
    /// by the sky opposite the sun on the far side.
    pub side: f32,
    /// The painted layer's tones as display colours: the mean of its
    /// darkest, middle and brightest thirds of texels
    /// (docs/engine/native-render/notes/2026-12-07-halo-style-volumetric-clouds.md).
    pub shadow_tone: [f32; 3],
    pub mid_tone: [f32; 3],
    pub lit_tone: [f32; 3],
    /// Where the weather stands at time 0, world units (x, y): the whole
    /// layer slid across the ground, so a bank sits where the map wants it.
    /// The wind's drift adds to it.
    pub offset: [f32; 2],
    /// How much of the clouds' shadow falls on the level and in its mist, 0
    /// (none) to 1 (all the sun they keep out).
    pub ground_shadow: f32,
}

/// The base height [`SkyClouds::sheet`]'s lengths are given for, world units.
pub const SHEET_HEIGHT: f32 = 700.0;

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
            own_place: false,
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
            softness: 0.3,
            contrast: 1.0,
            opacity: 0.0,
            paint: 0.0,
            side: 0.0,
            shadow_tone: [0.6, 0.62, 0.66],
            mid_tone: [0.76, 0.78, 0.8],
            lit_tone: [0.88, 0.9, 0.91],
            offset: [0.0, 0.0],
            ground_shadow: 1.0,
        }
    }
}

impl SkyClouds {
    /// The body of a layer that stands in for a sky's painted clouds: one
    /// deep sheet whose base is `height` world units up, its other lengths in
    /// proportion. The painting gives the place, the cover and the colour;
    /// this gives the depth, the lumps and the soft edges
    /// (docs/engine/native-render/post/clouds.md, "In the painting's place").
    /// Every layer of `content/sky` has it at [`SHEET_HEIGHT`], with its own
    /// wind and sun.
    pub fn sheet(height: f32) -> Self {
        let k = height / SHEET_HEIGHT;
        Self {
            coverage: 1.0,
            deck: 1.0,
            altitude: height,
            thickness: 700.0 * k,
            density: 0.08 / k,
            cloud_type: 0.45,
            shape_size: 650.0 * k,
            detail_size: 160.0 * k,
            detail: 0.7,
            softness: 0.6,
            edge: 0.4,
            edge_size: 0.35,
            streak: 1.5,
            stretch: 1.3,
            curl: 0.4,
            style: 0.15,
            thin: 0.4,
            ambient_bottom: 0.6,
            powder: 0.0,
            bounce: 0.75,
            silver: 0.4,
            sky_strength: 2.0,
            max_distance: 40000.0 * k,
            horizon_fade_deg: 1.0,
            ..Self::default()
        }
    }

    /// Reads the layer as a YAML document: every field known by name, a
    /// field left out keeps its default, and the values pass
    /// [`Self::check`]. A name in [`RETIRED`] is passed over.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut doc: serde_yaml_ng::Value = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
        if let Some(fields) = doc.as_mapping_mut() {
            fields.retain(|name, _| !name.as_str().is_some_and(|n| RETIRED.contains(&n)));
        }
        let c: Self = serde_yaml_ng::from_value(doc).map_err(|e| e.to_string())?;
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
            ("contrast", self.contrast),
            ("paint", self.paint),
            ("side", self.side),
        ];
        for (name, v) in unit {
            if !(0.0..=1.0).contains(&v) {
                return Err(format!("{name} must be in 0..=1, not {v}"));
            }
        }
        let finite = [self.altitude, self.wind[0], self.wind[1], self.sun_azimuth_deg, self.cirrus_altitude, self.offset[0], self.offset[1]];
        if finite.iter().any(|v| !v.is_finite()) {
            return Err("altitude, wind, sun_azimuth_deg, cirrus_altitude and offset must be finite".into());
        }
        let ranged = [
            ("edge_size", self.edge_size, 0.05, 4.0),
            ("streak", self.streak, 1.0, 16.0),
            ("cirrus_stretch", self.cirrus_stretch, 1.0, 16.0),
            ("multi", self.multi, 0.0, 0.95),
            ("bounce", self.bounce, 0.0, 2.0),
            ("sky_strength", self.sky_strength, 0.0, 8.0),
            ("softness", self.softness, 0.1, 1.0),
            ("opacity", self.opacity, 0.0, 0.95),
            ("ground_shadow", self.ground_shadow, 0.0, 1.0),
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
        let tones = self.shadow_tone.iter().chain(&self.mid_tone).chain(&self.lit_tone);
        if tones.copied().any(|v| !(0.0..=1.0).contains(&v)) {
            return Err("shadow_tone, mid_tone and lit_tone must be in 0..=1".into());
        }
        Ok(())
    }

    /// The flag `name` names.
    fn flag(&mut self, name: &str) -> Option<&mut bool> {
        match name {
            "full_res" => Some(&mut self.full_res),
            "own_place" => Some(&mut self.own_place),
            _ => None,
        }
    }

    /// The value of the field `name` names ([`FIELDS`]): a scalar field by
    /// its name, a vector's part as `wind.x`, `sun_tint.r` and the like,
    /// a flag ([`tag::FLAG_NAMES`]) as 0 or 1. `None` for a name no field has.
    pub fn field(&self, name: &str) -> Option<f32> {
        let mut c = *self;
        if let Some(on) = c.flag(name) {
            return Some(if *on { 1.0 } else { 0.0 });
        }
        c.slot(name).map(|v| *v)
    }

    /// Sets the field `name` names to `value` (a flag: on at 0.5 and
    /// over). False for a name no field has; the value is not checked.
    pub fn set_field(&mut self, name: &str, value: f32) -> bool {
        if let Some(on) = self.flag(name) {
            *on = value >= 0.5;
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
            "softness" => &mut self.softness,
            "contrast" => &mut self.contrast,
            "opacity" => &mut self.opacity,
            "paint" => &mut self.paint,
            "side" => &mut self.side,
            "shadow_tone.r" => &mut self.shadow_tone[0],
            "shadow_tone.g" => &mut self.shadow_tone[1],
            "shadow_tone.b" => &mut self.shadow_tone[2],
            "mid_tone.r" => &mut self.mid_tone[0],
            "mid_tone.g" => &mut self.mid_tone[1],
            "mid_tone.b" => &mut self.mid_tone[2],
            "lit_tone.r" => &mut self.lit_tone[0],
            "lit_tone.g" => &mut self.lit_tone[1],
            "lit_tone.b" => &mut self.lit_tone[2],
            "offset.x" => &mut self.offset[0],
            "offset.y" => &mut self.offset[1],
            "ground_shadow" => &mut self.ground_shadow,
            _ => return None,
        })
    }

    /// The layer as a YAML document: every field.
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
    ("own_place", "in a painting's place, its own cover and noise: 1 on, 0 the painting's"),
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
    ("softness", "the edge's soft shell, 0.1 crisp to 1 a veil"),
    ("contrast", "the light's luma pulled towards the mid tone's, 0 to 1 (1: none)"),
    ("opacity", "a full column's opacity, 0 to 0.95 (0: density rules)"),
    ("paint", "the light blended to the painted tones, 0 to 1"),
    ("side", "the sky's warm sun side and cool far side on the tones, 0 to 1"),
    ("shadow_tone.r", "the painted shadow tone, red"),
    ("shadow_tone.g", "the painted shadow tone, green"),
    ("shadow_tone.b", "the painted shadow tone, blue"),
    ("mid_tone.r", "the painted middle tone, red"),
    ("mid_tone.g", "the painted middle tone, green"),
    ("mid_tone.b", "the painted middle tone, blue"),
    ("lit_tone.r", "the painted lit tone, red"),
    ("lit_tone.g", "the painted lit tone, green"),
    ("lit_tone.b", "the painted lit tone, blue"),
    ("offset.x", "where the weather stands at time 0 along x, world units"),
    ("offset.y", "where the weather stands at time 0 along y, world units"),
    ("ground_shadow", "how much of their shadow falls on the level, 0 to 1"),
];

/// The layer of the map loaded now; `None`: the map has no clouds.
static CURRENT: RwLock<Option<SkyClouds>> = RwLock::new(None);

/// The fields a tuning session set over the loaded layer, in the order
/// set.
static OVERRIDES: RwLock<Vec<(&'static str, f32)>> = RwLock::new(Vec::new());

/// The loaded layer is shown as it is, without the session's overrides.
static ALONE: AtomicBool = AtomicBool::new(false);

/// The layer in force: the loaded one with the session's [`overrides`]
/// over it, each kept only while the layer still passes
/// [`SkyClouds::check`] with it. None is over it while it is shown
/// [`set_alone`].
pub fn get() -> Option<SkyClouds> {
    let layer = loaded()?;
    Some(if ALONE.load(Ordering::Relaxed) { layer } else { with_overrides(layer, &overrides()) })
}

/// Shows the loaded layer without the session's overrides, which are kept:
/// for an editor that shows another layer for a moment.
pub fn set_alone(on: bool) {
    ALONE.store(on, Ordering::Relaxed);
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

/// Whether the shader tag `shader` (its datum) is one of `painted`: the
/// same tag index (a datum's low half), as the map's tags are matched
/// elsewhere (`tags_material::Material::uses`).
pub fn lists_painted(painted: &[u32], shader: u32) -> bool {
    shader != u32::MAX && painted.iter().any(|p| *p != u32::MAX && p & 0xffff == shader & 0xffff)
}

/// The map's painted cloud layers: the datums of the `shad` tags the map's
/// `clds` tag lists ([`tag::PAINTED_BLOCK`]), installed with the layer.
static PAINTED: RwLock<Vec<u32>> = RwLock::new(Vec::new());

/// Whether the frame draws the clouds with depth ([`drawn`]).
static DRAWN: AtomicBool = AtomicBool::new(false);

/// Whether the frame's sky has painted clouds for them to stand in for
/// ([`over_painted`]).
static OVER_PAINTED: AtomicBool = AtomicBool::new(false);

/// Makes `painted` (shader datums) the map's painted cloud layers.
pub fn set_painted(painted: Vec<u32>) {
    *PAINTED.write().unwrap_or_else(|e| e.into_inner()) = painted;
}

/// The map's painted cloud layers, as shader datums.
pub fn painted() -> Vec<u32> {
    PAINTED.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Notes whether this frame draws the clouds with depth, and whether its sky
/// has painted ones for them to stand in for, before its stages.
pub fn note_drawn(drawn: bool, over_painted: bool) {
    DRAWN.store(drawn, Ordering::Relaxed);
    OVER_PAINTED.store(over_painted, Ordering::Relaxed);
}

/// Whether the last frame's sky had painted clouds that the clouds with depth
/// stand in for, drawn or not: the painting then says where they are, but
/// for [`SkyClouds::own_place`].
pub fn over_painted() -> bool {
    OVER_PAINTED.load(Ordering::Relaxed)
}

/// Whether the frame being drawn has the clouds with depth: the frame graph
/// says so before its first stage, and the sky's stage then leaves the
/// painted clouds they stand in for ([`painted`]) out of the view, so no
/// frame has both and none has neither. Between frames, the last one's.
pub fn drawn() -> bool {
    DRAWN.load(Ordering::Relaxed)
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
            let to = if tag::FLAG_NAMES.contains(name) { 1.0 } else { was + 0.25 };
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

    /// The YAML document holds the layer only: a painted list is the tag's
    /// block, not a document field.
    #[test]
    fn the_document_has_no_painted_list() {
        assert!(SkyClouds::parse("painted_clouds: []\ncoverage: 0.5\n").is_err());
    }

    /// A part is listed by its shader's tag index (the datum's low half); a
    /// null reference lists nothing.
    #[test]
    fn a_painted_layer_is_listed_by_its_tag_index() {
        let painted = [0xe1a4_0123];
        assert!(lists_painted(&painted, 0xe1a4_0123) && lists_painted(&painted, 0x0000_0123));
        assert!(!lists_painted(&painted, 0xe1a4_0124) && !lists_painted(&painted, u32::MAX));
        assert!(!lists_painted(&[u32::MAX], 0xffff) && !lists_painted(&[], 0xe1a4_0123));
    }

    /// The veil and grade fields' bounds: the tones are display colours.
    #[test]
    fn the_veil_and_grade_fields_are_checked() {
        assert_eq!(SkyClouds::default().check(), Ok(()));
        assert!(SkyClouds::parse("softness: 0.05\n").unwrap_err().contains("softness"));
        assert!(SkyClouds::parse("opacity: 0.99\n").unwrap_err().contains("opacity"));
        assert!(SkyClouds::parse("paint: 1.5\n").unwrap_err().contains("paint"));
        assert!(SkyClouds::parse("contrast: -0.1\n").unwrap_err().contains("contrast"));
        assert!(SkyClouds::parse("side: 2\n").unwrap_err().contains("side"));
        assert!(SkyClouds::parse("lit_tone: [1.2, 0.9, 0.9]\n").unwrap_err().contains("lit_tone"));
        let c = SkyClouds::parse("softness: 0.9\nopacity: 0.3\npaint: 1\n").unwrap();
        assert_eq!((c.softness, c.opacity, c.paint), (0.9, 0.3, 1.0));
    }

    /// A document that still names the retired dials reads without them; a
    /// name no layer ever had is refused.
    #[test]
    fn a_document_with_the_retired_dials_still_reads() {
        let c = SkyClouds::parse("coverage: 0.3\nkeep_painted: true\nblend_low_deg: 40\npaint_shape: 1\npaint_grain: 9\n").unwrap();
        assert_eq!(c, SkyClouds { coverage: 0.3, ..Default::default() });
        assert!(RETIRED.iter().all(|name| c.field(name).is_none()));
        assert!(SkyClouds::parse("paint_shap: 1\n").is_err());
    }

    #[test]
    fn set_and_get_round_trip_and_none_is_no_clouds() {
        set(Some(SkyClouds::default()));
        assert_eq!(get(), Some(SkyClouds::default()));
        set(None);
        assert_eq!(get(), None);
    }
}
